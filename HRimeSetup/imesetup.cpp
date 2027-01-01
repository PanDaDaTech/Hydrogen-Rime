#include "stdafx.h"
#include <string>
#include <cstdarg>
#include <msctf.h>
#include <strsafe.h>
#include <StringAlgorithm.hpp>
#include <HRimeConstants.h>
#include <HRimeUtility.h>
#include "InstallOptionsDlg.h"

// {A3F4CDED-B1E9-41EE-9CA6-7B4D0DE6CB0A}
static const GUID c_clsidTextService = {
    0xa3f4cded,
    0xb1e9,
    0x41ee,
    {0x9c, 0xa6, 0x7b, 0x4d, 0xd, 0xe6, 0xcb, 0xa}};

// {3D02CAB6-2B8E-4781-BA20-1C9267529467}
static const GUID c_guidProfile = {
    0x3d02cab6,
    0x2b8e,
    0x4781,
    {0xba, 0x20, 0x1c, 0x92, 0x67, 0x52, 0x94, 0x67}};

#define HRIME_WER_KEY                             \
  L"SOFTWARE\\Microsoft\\Windows\\Windows Error " \
  L"Reporting\\LocalDumps\\HRimeServer.exe"

static bool file_exists(const std::wstring& path) {
  return GetFileAttributesW(path.c_str()) != INVALID_FILE_ATTRIBUTES;
}

// 真实 C:\Windows\System32：不受 32 位调用进程的文件系统重定向影响。
static std::wstring NativeSystem32Dir() {
  WCHAR win[MAX_PATH] = {0};
  GetSystemWindowsDirectoryW(win, _countof(win));
  return std::wstring(win) + L"\\System32";
}

// 真实 C:\Windows\SysWOW64（64 位系统上的 32 位系统目录）。
static std::wstring SysWow64Dir() {
  WCHAR wow[MAX_PATH] = {0};
  if (GetSystemWow64DirectoryW(wow, _countof(wow)) > 0)
    return std::wstring(wow);
  WCHAR sys[MAX_PATH] = {0};
  GetSystemDirectoryW(sys, _countof(sys));
  return std::wstring(sys);
}

// 安装/卸载 DLL 路径诊断：与 HRimeSetup 的 /launch 日志写同一文件，方便回传核对。
static void ImeInstallLog(const wchar_t* fmt, ...) {
  wchar_t msg[512];
  va_list args;
  va_start(args, fmt);
  vswprintf_s(msg, _countof(msg), fmt, args);
  va_end(args);
  SYSTEMTIME st;
  GetLocalTime(&st);
  wchar_t line[700];
  int n = _snwprintf_s(line, _countof(line), _TRUNCATE,
                       L"[%02u:%02u:%02u.%03u] [%lu] %s\r\n", st.wHour,
                       st.wMinute, st.wSecond, st.wMilliseconds,
                       (unsigned long)GetCurrentProcessId(), msg);
  if (n <= 0)
    return;
  wchar_t temp[MAX_PATH] = {0};
  if (GetEnvironmentVariableW(L"TEMP", temp, MAX_PATH) == 0)
    return;
  std::wstring path = std::wstring(temp) + L"\\hrime_setup.log";
  HANDLE h = CreateFileW(path.c_str(), FILE_APPEND_DATA,
                         FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_ALWAYS,
                         FILE_ATTRIBUTE_NORMAL, NULL);
  if (h == INVALID_HANDLE_VALUE)
    return;
  DWORD written = 0;
  WriteFile(h, line, (DWORD)(wcslen(line) * sizeof(wchar_t)), &written, NULL);
  CloseHandle(h);
}

BOOL copy_file(const std::wstring& src, const std::wstring& dest) {
  // 源文件不存在就直接返回失败；调用方会据此判断「这一份没随包发布」，
  // 而不是把整个输入法注册流程一起中断（x64-only 安装包就是这样）。
  if (GetFileAttributesW(src.c_str()) == INVALID_FILE_ATTRIBUTES)
    return FALSE;
  BOOL ret = CopyFile(src.c_str(), dest.c_str(), FALSE);
  if (!ret) {
    for (int i = 0; i < 10; ++i) {
      std::wstring old = dest + L".old." + std::to_wstring(i);
      if (MoveFileEx(dest.c_str(), old.c_str(), MOVEFILE_REPLACE_EXISTING)) {
        MoveFileEx(old.c_str(), NULL, MOVEFILE_DELAY_UNTIL_REBOOT);
        break;
      }
    }
    ret = CopyFile(src.c_str(), dest.c_str(), FALSE);
  }
  return ret;
}

BOOL delete_file(const std::wstring& file) {
  BOOL ret = DeleteFile(file.c_str());
  if (!ret) {
    for (int i = 0; i < 10; ++i) {
      std::wstring old = file + L".old." + std::to_wstring(i);
      if (MoveFileEx(file.c_str(), old.c_str(), MOVEFILE_REPLACE_EXISTING)) {
        MoveFileEx(old.c_str(), NULL, MOVEFILE_DELAY_UNTIL_REBOOT);
        return TRUE;
      }
    }
  }
  return ret;
}

typedef BOOL(WINAPI* PISWOW64P2)(HANDLE, USHORT*, USHORT*);
BOOL is_arm64_machine() {
  PISWOW64P2 fnIsWow64Process2 = (PISWOW64P2)GetProcAddress(
      GetModuleHandle(_T("kernel32.dll")), "IsWow64Process2");

  if (fnIsWow64Process2 == NULL) {
    return FALSE;
  }

  USHORT processMachine;
  USHORT nativeMachine;

  if (!fnIsWow64Process2(GetCurrentProcess(), &processMachine,
                         &nativeMachine)) {
    return FALSE;
  }
  return nativeMachine == IMAGE_FILE_MACHINE_ARM64;
}

typedef HRESULT(WINAPI* PISWOWGMS)(USHORT, BOOL*);
typedef UINT(WINAPI* PGSW64DIR2)(LPWSTR, UINT, WORD);
INT get_wow_arm32_system_dir(LPWSTR lpBuffer, UINT uSize) {
  PISWOWGMS fnIsWow64GuestMachineSupported = (PISWOWGMS)GetProcAddress(
      GetModuleHandle(_T("kernel32.dll")), "IsWow64GuestMachineSupported");
  PGSW64DIR2 fnGetSystemWow64Directory2W = (PGSW64DIR2)GetProcAddress(
      GetModuleHandle(_T("kernelbase.dll")), "GetSystemWow64Directory2W");

  if (fnIsWow64GuestMachineSupported == NULL ||
      fnGetSystemWow64Directory2W == NULL) {
    return 0;
  }

  BOOL supported;
  if (fnIsWow64GuestMachineSupported(IMAGE_FILE_MACHINE_ARMNT, &supported) !=
      S_OK) {
    return 0;
  }

  if (!supported) {
    return 0;
  }

  return fnGetSystemWow64Directory2W(lpBuffer, uSize, IMAGE_FILE_MACHINE_ARMNT);
}

typedef int (*ime_register_func)(const std::wstring& ime_path,
                                 bool register_ime,
                                 bool is_wow64,
                                 bool is_wowarm,
                                 const std::wstring& profile,
                                 bool silent);

static LANGID profile_to_lang_id(const std::wstring&) {
  return MAKELANGID(LANG_CHINESE, SUBLANG_CHINESE_SIMPLIFIED);
}

static std::wstring profile_to_title(const std::wstring& profile) {
  WCHAR clsidTextService[64] = {0};
  WCHAR profileGuid[64] = {0};
  WCHAR langidText[5] = {0};

  if (StringFromGUID2(c_clsidTextService, clsidTextService,
                      _countof(clsidTextService)) <= 0 ||
      StringFromGUID2(c_guidProfile, profileGuid, _countof(profileGuid)) <= 0 ||
      FAILED(StringCchPrintfW(langidText, _countof(langidText), L"%04X",
                              profile_to_lang_id(profile)))) {
    return L"";
  }

  return std::wstring(langidText) + L":" + clsidTextService + profileGuid;
}

enum class user_language_profile_result {
  updated,
  language_not_found,
  failed,
};

static std::wstring module_directory() {
  WCHAR path[MAX_PATH] = {0};
  DWORD length = GetModuleFileNameW(NULL, path, _countof(path));
  if (length == 0 || length >= _countof(path))
    return L"";

  std::wstring result(path, length);
  const auto separator = result.find_last_of(L"\\/");
  return separator == std::wstring::npos ? L"" : result.substr(0, separator);
}

static user_language_profile_result update_user_language_profile(
    const std::wstring& profile,
    bool uninstall) {
  const std::wstring title = profile_to_title(profile);
  if (title.empty())
    return user_language_profile_result::failed;

  const std::wstring directory = module_directory();
  if (directory.empty())
    return user_language_profile_result::failed;

  WCHAR system_directory[MAX_PATH] = {0};
  const UINT system_directory_length =
      GetSystemDirectoryW(system_directory, _countof(system_directory));
  if (system_directory_length == 0 ||
      system_directory_length >= _countof(system_directory))
    return user_language_profile_result::failed;

  const std::wstring powershell = std::wstring(system_directory) +
                                  L"\\WindowsPowerShell\\v1.0\\powershell.exe";
  const std::wstring script = directory + L"\\HRimeLanguageProfile.ps1";

  std::wstring command =
      L"\"" + powershell +
      L"\" -NoLogo -NoProfile -NonInteractive "
      L"-ExecutionPolicy Bypass -WindowStyle Hidden -File \"" +
      script + L"\" -Tip \"" + title + L"\"";
  if (uninstall) {
    command += L" -Uninstall";
  }

  STARTUPINFOW startup_info = {sizeof(startup_info)};
  PROCESS_INFORMATION process_info = {0};
  if (!CreateProcessW(powershell.c_str(), command.data(), NULL, NULL, FALSE,
                      CREATE_NO_WINDOW, NULL, directory.c_str(), &startup_info,
                      &process_info))
    return user_language_profile_result::failed;

  WaitForSingleObject(process_info.hProcess, INFINITE);
  DWORD exit_code = 1;
  GetExitCodeProcess(process_info.hProcess, &exit_code);
  CloseHandle(process_info.hThread);
  CloseHandle(process_info.hProcess);

  if (exit_code == 0)
    return user_language_profile_result::updated;
  if (!uninstall && exit_code == 2)
    return user_language_profile_result::language_not_found;
  return user_language_profile_result::failed;
}

int install_ime_file(std::wstring& srcPath,
                     const std::wstring& ext,
                     const std::wstring& profile,
                     bool silent,
                     ime_register_func func) {
  WCHAR modPath[MAX_PATH];
  GetModuleFileNameW(GetModuleHandle(NULL), modPath, _countof(modPath));
  WCHAR drive[_MAX_DRIVE];
  WCHAR dir[_MAX_DIR];
  _wsplitpath_s(modPath, drive, _countof(drive), dir, _countof(dir), NULL, 0,
                NULL, 0);
  const std::wstring srcDir = std::wstring(drive) + dir;
  const std::wstring srcX86 = srcDir + L"hrime" + ext;
  // 供 install() 计算 rootDir 用，保持源目录前缀不变。
  srcPath = srcX86;

  int retval = 0;
  if (!is_wow64()) {
    WCHAR sys[MAX_PATH];
    GetSystemDirectoryW(sys, _countof(sys));
    const std::wstring dest32 = std::wstring(sys) + L"\\hrime" + ext;
    if (file_exists(srcX86)) {
      ImeInstallLog(L"install: native32 copy %ls -> %ls", srcX86.c_str(),
                    dest32.c_str());
      if (!copy_file(srcX86, dest32)) {
        MSG_NOT_SILENT_ID_CAP(silent, dest32.c_str(), IDS_STR_INSTALL_FAILED,
                              MB_ICONERROR | MB_OK);
        return 1;
      }
      if (func)
        retval += func(dest32, true, false, false, profile, silent);
    }
    return retval;
  }

  PVOID OldValue = NULL;
  if (Wow64DisableWow64FsRedirection(&OldValue) == FALSE) {
    MSG_NOT_SILENT_BY_IDS(silent, IDS_STR_ERRCANCELFSREDIRECT,
                          IDS_STR_INSTALL_FAILED, MB_ICONERROR | MB_OK);
    return 1;
  }

  const std::wstring sys32 = NativeSystem32Dir();
  const std::wstring syswow = SysWow64Dir();
  ImeInstallLog(L"install: sys32=%ls syswow=%ls arm64=%d", sys32.c_str(),
                syswow.c_str(), is_arm64_machine() ? 1 : 0);

  if (is_arm64_machine()) {
    WCHAR sysarm32[MAX_PATH];
    if (get_wow_arm32_system_dir(sysarm32, _countof(sysarm32)) > 0) {
      std::wstring srcPathARM32 = srcDir + L"hrimeARM" + ext;
      std::wstring destPathARM32 = syswow + L"\\hrime" + ext;
      if (file_exists(srcPathARM32)) {
        if (!copy_file(srcPathARM32, destPathARM32)) {
          MSG_NOT_SILENT_ID_CAP(silent, destPathARM32.c_str(),
                                IDS_STR_INSTALL_FAILED, MB_ICONERROR | MB_OK);
          Wow64RevertWow64FsRedirection(OldValue);
          return 1;
        }
        if (func)
          retval += func(destPathARM32, true, true, true, profile, silent);
      }
    }

    const std::wstring srcX64 = srcDir + L"hrimex64" + ext;
    const std::wstring destX64 = sys32 + L"\\hrimex64" + ext;
    if (!copy_file(srcX64, destX64)) {
      MSG_NOT_SILENT_ID_CAP(silent, destX64.c_str(), IDS_STR_INSTALL_FAILED,
                            MB_ICONERROR | MB_OK);
      Wow64RevertWow64FsRedirection(OldValue);
      return 1;
    }

    const std::wstring srcARM64 = srcDir + L"hrimeARM64" + ext;
    const std::wstring destARM64 = sys32 + L"\\hrimeARM64" + ext;
    if (file_exists(srcARM64)) {
      if (!copy_file(srcARM64, destARM64)) {
        MSG_NOT_SILENT_ID_CAP(silent, destARM64.c_str(), IDS_STR_INSTALL_FAILED,
                              MB_ICONERROR | MB_OK);
        Wow64RevertWow64FsRedirection(OldValue);
        return 1;
      }
    }

    // ARM64X 重定向器放真实 System32\hrime.dll，最后注册它。
    const std::wstring srcARM64X = srcDir + L"hrimeARM64X" + ext;
    const std::wstring dstMain = sys32 + L"\\hrime" + ext;
    if (!copy_file(srcARM64X, dstMain)) {
      MSG_NOT_SILENT_ID_CAP(silent, dstMain.c_str(), IDS_STR_INSTALL_FAILED,
                            MB_ICONERROR | MB_OK);
      Wow64RevertWow64FsRedirection(OldValue);
      return 1;
    }
    if (func)
      retval += func(dstMain, true, true, false, profile, silent);
  } else {
    // x64 系统：
    // 1) 32 位 TSF 放真实 SysWOW64\hrime.dll，并用 32 位注册工具注册。
    if (file_exists(srcX86)) {
      const std::wstring dstX86 = syswow + L"\\hrime" + ext;
      ImeInstallLog(L"install: x86 copy %ls -> %ls", srcX86.c_str(),
                    dstX86.c_str());
      if (!copy_file(srcX86, dstX86)) {
        MSG_NOT_SILENT_ID_CAP(silent, dstX86.c_str(), IDS_STR_INSTALL_FAILED,
                              MB_ICONERROR | MB_OK);
        Wow64RevertWow64FsRedirection(OldValue);
        return 1;
      }
      if (func)
        retval += func(dstX86, true, false, false, profile, silent);
    } else {
      ImeInstallLog(L"install: 32-bit src not in package: %ls", srcX86.c_str());
    }

    // 2) 64 位 TSF 放真实 System32\hrime.dll（并同步一份 hrimex64.dll 兼容旧引用）。
    //    最后注册 System32\hrime.dll，让 InprocServer32 指向它：64 位进程原生读
    //    System32 得 64 位 DLL，32 位进程经文件系统重定向读 SysWOW64 得 32 位 DLL。
    //    旧代码把 64 位 hrimex64.dll 拷进了 SysWOW64\hrime.dll，且 System32 里的
    //    hrime.dll / hrimex64.dll 从未更新（残留旧版本或缺失）。
    const std::wstring srcX64 = srcDir + L"hrimex64" + ext;
    const std::wstring dstSysMain = sys32 + L"\\hrime" + ext;
    const std::wstring dstSysX64 = sys32 + L"\\hrimex64" + ext;
    ImeInstallLog(L"install: x64 copy %ls -> %ls", srcX64.c_str(),
                  dstSysMain.c_str());
    if (!copy_file(srcX64, dstSysMain)) {
      ImeInstallLog(L"install: FAILED copy to %ls err=%lu",
                    dstSysMain.c_str(), (unsigned long)GetLastError());
      MSG_NOT_SILENT_ID_CAP(silent, dstSysMain.c_str(), IDS_STR_INSTALL_FAILED,
                            MB_ICONERROR | MB_OK);
      Wow64RevertWow64FsRedirection(OldValue);
      return 1;
    }
    copy_file(srcX64, dstSysX64);
    if (func)
      retval += func(dstSysMain, true, true, false, profile, silent);
  }

  if (Wow64RevertWow64FsRedirection(OldValue) == FALSE) {
    MSG_NOT_SILENT_BY_IDS(silent, IDS_STR_ERRRECOVERFSREDIRECT,
                          IDS_STR_INSTALL_FAILED, MB_ICONERROR | MB_OK);
    return 1;
  }
  return retval;
}

int uninstall_ime_file(const std::wstring& ext,
                       const std::wstring& profile,
                       bool silent,
                       ime_register_func func) {
  if (!is_wow64()) {
    WCHAR sys[MAX_PATH];
    GetSystemDirectoryW(sys, _countof(sys));
    const std::wstring p32 = std::wstring(sys) + L"\\hrime" + ext;
    if (func && file_exists(p32))
      func(p32, false, false, false, profile, silent);
    delete_file(p32);
    return 0;
  }

  PVOID OldValue = NULL;
  if (Wow64DisableWow64FsRedirection(&OldValue) == FALSE)
    return 1;

  const std::wstring sys32 = NativeSystem32Dir();
  const std::wstring syswow = SysWow64Dir();
  const std::wstring p64Main = sys32 + L"\\hrime" + ext;
  const std::wstring p64X64 = sys32 + L"\\hrimex64" + ext;
  const std::wstring p32 = syswow + L"\\hrime" + ext;
  ImeInstallLog(L"uninstall: cleaning %ls / %ls / %ls", p64Main.c_str(),
                p64X64.c_str(), p32.c_str());

  // 反注册尽力而为：卸载时不因某个旧文件缺失而让整个卸载返回失败。
  if (func && file_exists(p32))
    func(p32, false, false, false, profile, silent);
  if (func && file_exists(p64Main))
    func(p64Main, false, true, false, profile, silent);
  if (is_arm64_machine()) {
    WCHAR sysarm32[MAX_PATH];
    if (get_wow_arm32_system_dir(sysarm32, _countof(sysarm32)) > 0) {
      std::wstring pARM32 = std::wstring(sysarm32) + L"\\hrime" + ext;
      if (func && file_exists(pARM32))
        func(pARM32, false, true, true, profile, silent);
      delete_file(pARM32);
    }
    delete_file(sys32 + L"\\hrimeARM64" + ext);
  }
  delete_file(p64Main);
  delete_file(p64X64);
  delete_file(p32);

  Wow64RevertWow64FsRedirection(OldValue);
  return 0;
}
// 注册IME输入法
// `register_ime` (IMM/.ime) support removed — TSF-only build

void enable_profile(BOOL fEnable, const std::wstring& profile) {
  HRESULT hr;
  ITfInputProcessorProfiles* pProfiles = NULL;

  hr = CoCreateInstance(CLSID_TF_InputProcessorProfiles, NULL,
                        CLSCTX_INPROC_SERVER, IID_ITfInputProcessorProfiles,
                        (LPVOID*)&pProfiles);

  if (SUCCEEDED(hr)) {
    LANGID lang_id = profile_to_lang_id(profile);
    if (fEnable) {
      pProfiles->EnableLanguageProfile(c_clsidTextService, lang_id,
                                       c_guidProfile, fEnable);
      pProfiles->EnableLanguageProfileByDefault(c_clsidTextService, lang_id,
                                                c_guidProfile, fEnable);
    } else {
      pProfiles->RemoveLanguageProfile(c_clsidTextService, lang_id,
                                       c_guidProfile);
    }

    pProfiles->Release();
  }
}

// 注册TSF输入法
int register_text_service(const std::wstring& tsf_path,
                          bool register_ime,
                          bool is_wow64,
                          bool is_wowarm32,
                          const std::wstring& profile,
                          bool silent) {
  if (!register_ime)
    enable_profile(FALSE, profile);

  std::wstring params = L" \"" + tsf_path + L"\"";
  if (!register_ime) {
    params = L" /u " + params;  // unregister
  }
  params = L" /s " + params;

  if (!SetEnvironmentVariable(L"TEXTSERVICE_PROFILE", profile.c_str())) {
    throw std::runtime_error("SetEnvironmentVariable failed");
  }

  // 显式指定注册工具位数与绝对路径，避免 32 位 HRimeSetup 调用 System32
  // 时被重定向成 32 位进程去加载 64 位 TSF DLL。
  std::wstring app;
  if (is_wowarm32) {
    WCHAR sysarm32[MAX_PATH];
    if (get_wow_arm32_system_dir(sysarm32, _countof(sysarm32)) > 0)
      app = std::wstring(sysarm32) + L"\\regsvr32.exe";
  } else if (is_wow64) {
    app = NativeSystem32Dir() + L"\\regsvr32.exe";  // 64 位
  } else {
    app = SysWow64Dir() + L"\\regsvr32.exe";  // 32 位
    if (!file_exists(app)) {
      WCHAR sys[MAX_PATH];
      GetSystemDirectoryW(sys, _countof(sys));
      app = std::wstring(sys) + L"\\regsvr32.exe";
    }
  }

  SHELLEXECUTEINFOW shExInfo = {0};
  shExInfo.cbSize = sizeof(shExInfo);
  shExInfo.fMask = SEE_MASK_NOCLOSEPROCESS;
  shExInfo.hwnd = 0;
  shExInfo.lpVerb = L"open";
  shExInfo.lpFile = app.c_str();
  shExInfo.lpParameters = params.c_str();
  shExInfo.lpDirectory = 0;
  shExInfo.nShow = SW_SHOW;
  shExInfo.hInstApp = 0;
  DWORD exit_code = 1;
  DWORD gle = 0;

  // 64 位 System32 路径若在重定向开启状态下会被映射到 SysWOW64，这里临时关一下。
  PVOID redirOld = NULL;
  const BOOL redirOff =
      (!is_wowarm32 && Wow64DisableWow64FsRedirection(&redirOld)) != FALSE;
  ImeInstallLog(L"regsvr32: file=%ls params=%ls", app.c_str(), params.c_str());
  if (ShellExecuteExW(&shExInfo)) {
    WaitForSingleObject(shExInfo.hProcess, INFINITE);
    GetExitCodeProcess(shExInfo.hProcess, &exit_code);
    CloseHandle(shExInfo.hProcess);
  } else {
    gle = GetLastError();
  }
  if (redirOff)
    Wow64RevertWow64FsRedirection(redirOld);
  ImeInstallLog(L"regsvr32: exit=%lu gle=%lu", (unsigned long)exit_code,
                (unsigned long)gle);

  if (exit_code != 0) {
    WCHAR msg[100];
    CString str;
    str.LoadStringW(IDS_STR_ERRREGTSF);
    StringCchPrintfW(msg, _countof(msg), str, params.c_str());
    MSG_NOT_SILENT_ID_CAP(silent, msg, IDS_STR_INORUN_FAILED,
                          MB_ICONERROR | MB_OK);
    return 1;
  }

  if (register_ime)
    enable_profile(TRUE, profile);

  return 0;
}

// 候选窗 DLL 也放系统目录（TSF 按架构去 System32 加载）。旧版可能被运行中的
// 候选窗/TSF 进程锁住，走 copy_file 的改名兜底，不能直接 CopyFile 静默失败。
static void install_ui_files() {
  const std::wstring dir = module_directory();
  if (dir.empty())
    return;
  PVOID old_value = NULL;
  const bool redirected = Wow64DisableWow64FsRedirection(&old_value) != FALSE;
  WCHAR sys[MAX_PATH] = {0};
  if (GetSystemDirectoryW(sys, _countof(sys)) != 0) {
    const std::wstring sys_dir(sys);
    const std::wstring src = dir + L"\\hrime_ui.dll";
    if (file_exists(src))
      copy_file(src, sys_dir + L"\\hrime_ui.dll");
    if (is_arm64_machine()) {
      const std::wstring src_x64 = dir + L"\\hrime_ui_x64.dll";
      if (file_exists(src_x64))
        copy_file(src_x64, sys_dir + L"\\hrime_ui_x64.dll");
    }
  }
  if (redirected)
    Wow64RevertWow64FsRedirection(old_value);
}

int install(const std::wstring& profile, bool silent) {
  std::wstring ime_src_path;
  int retval = 0;

  install_ui_files();
  retval += install_ime_file(ime_src_path, L".dll", profile, silent,
                             &register_text_service);

  // 写注册表
  WCHAR drive[_MAX_DRIVE];
  WCHAR dir[_MAX_DIR];
  _wsplitpath_s(ime_src_path.c_str(), drive, _countof(drive), dir,
                _countof(dir), NULL, 0, NULL, 0);
  std::wstring rootDir = std::wstring(drive) + dir;
  rootDir.pop_back();
  auto ret = SetRegKeyValue(HKEY_LOCAL_MACHINE, HRIME_REG_KEY, L"HRimeRoot",
                            rootDir.c_str(), REG_SZ);
  if (FAILED(HRESULT_FROM_WIN32(ret))) {
    MSG_NOT_SILENT_BY_IDS(silent, IDS_STR_ERRWRITEHRIMEROOT,
                          IDS_STR_INSTALL_FAILED, MB_ICONERROR | MB_OK);
    return 1;
  }

  const std::wstring executable = L"HRimeServer.exe";
  ret = SetRegKeyValue(HKEY_LOCAL_MACHINE, HRIME_REG_KEY, L"ServerExecutable",
                       executable.c_str(), REG_SZ);
  if (FAILED(HRESULT_FROM_WIN32(ret))) {
    MSG_NOT_SILENT_BY_IDS(silent, IDS_STR_ERRREGIMEWRITESVREXE,
                          IDS_STR_INSTALL_FAILED, MB_ICONERROR | MB_OK);
    return 1;
  }

  // persist the installing profile so that uninstall removes the right one
  const WCHAR PROFILE_KEY[] = L"Software\\Rime\\HRime";
  ret = SetRegKeyValue(HKEY_CURRENT_USER, PROFILE_KEY, L"Profile",
                       profile.c_str(), REG_SZ);
  if (FAILED(HRESULT_FROM_WIN32(ret))) {
    MSG_NOT_SILENT_BY_IDS(silent, IDS_STR_ERR_WRITE_PROFILE,
                          IDS_STR_INSTALL_FAILED, MB_ICONERROR | MB_OK);
    return 1;
  }

  if (retval == 0) {
    const auto language_result = update_user_language_profile(profile, false);
    if (language_result == user_language_profile_result::language_not_found) {
      MSG_NOT_SILENT_BY_IDS(silent, IDS_STR_LANGUAGE_NOT_FOUND,
                            IDS_STR_INSTALL_SUCCESS_CAP,
                            MB_ICONWARNING | MB_OK);
    } else if (language_result == user_language_profile_result::failed) {
      MSG_NOT_SILENT_BY_IDS(silent, IDS_STR_LANGUAGE_PROFILE_FAILED,
                            IDS_STR_INSTALL_SUCCESS_CAP,
                            MB_ICONWARNING | MB_OK);
    }
  }

  // https://learn.microsoft.com/zh-cn/windows/win32/wer/collecting-user-mode-dumps
  const std::wstring dmpPathW = HRimeLogPath().wstring();
  // DumpFolder
  SetRegKeyValue(HKEY_LOCAL_MACHINE, HRIME_WER_KEY, L"DumpFolder",
                 dmpPathW.c_str(), REG_SZ, true);
  // dump type 0
  SetRegKeyValue(HKEY_LOCAL_MACHINE, HRIME_WER_KEY, L"DumpType", 0, REG_DWORD,
                 true);
  // CustomDumpFlags, MiniDumpNormal
  SetRegKeyValue(HKEY_LOCAL_MACHINE, HRIME_WER_KEY, L"CustomDumpFlags", 0,
                 REG_DWORD, true);
  // maximium dump count 10
  SetRegKeyValue(HKEY_LOCAL_MACHINE, HRIME_WER_KEY, L"DumpCount", 10, REG_DWORD,
                 true);

  if (retval)
    return 1;

  MSG_NOT_SILENT_BY_IDS(silent, IDS_STR_INSTALL_SUCCESS_INFO,
                        IDS_STR_INSTALL_SUCCESS_CAP,
                        MB_ICONINFORMATION | MB_OK);
  return 0;
}

int uninstall(bool silent) {
  // 注销输入法
  int retval = 0;

  const std::wstring profile = L"hans";

  if (update_user_language_profile(profile, true) ==
      user_language_profile_result::updated) {
    retval += uninstall_ime_file(L".ime", profile, silent, nullptr);
  } else {
    retval++;
  }

  // IMM/.ime support removed; only uninstall TSF/.dll
  retval +=
      uninstall_ime_file(L".dll", profile, silent, &register_text_service);

  // 清除注册信息
  RegDeleteKey(HKEY_LOCAL_MACHINE, HRIME_REG_KEY);
  RegDeleteKey(HKEY_LOCAL_MACHINE, RIME_REG_KEY);

  // delete WER register,

  auto flag_wow64 = is_wow64() ? KEY_WOW64_64KEY : 0;
  RegDeleteKeyEx(HKEY_LOCAL_MACHINE, HRIME_WER_KEY, flag_wow64, 0);
  if (retval)
    return 1;

  MSG_NOT_SILENT_BY_IDS(silent, IDS_STR_UNINSTALL_SUCCESS_INFO,
                        IDS_STR_UNINSTALL_SUCCESS_CAP,
                        MB_ICONINFORMATION | MB_OK);
  return 0;
}

bool has_installed() {
  PVOID OldValue = NULL;
  const BOOL off = Wow64DisableWow64FsRedirection(&OldValue) != FALSE;
  std::wstring sysPath = NativeSystem32Dir();
  DWORD attr = GetFileAttributesW((sysPath + L"\\hrime.dll").c_str());
  if (off)
    Wow64RevertWow64FsRedirection(OldValue);
  return (attr != INVALID_FILE_ATTRIBUTES &&
          !(attr & FILE_ATTRIBUTE_DIRECTORY));
}
