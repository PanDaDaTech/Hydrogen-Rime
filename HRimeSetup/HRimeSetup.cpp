// HRimeSetup.cpp : main source file for HRimeSetup.exe
//

#include "stdafx.h"

#include "resource.h"
#include "HRimeUtility.h"
#include <thread>

#include "InstallOptionsDlg.h"

#include <ShellScalingApi.h>
#include <userenv.h>
#include <vector>
#include <cstdarg>
#include <cstdio>
#pragma comment(lib, "Shcore.lib")
#pragma comment(lib, "userenv.lib")
#pragma comment(lib, "advapi32.lib")
CAppModule _Module;

static int Run(LPTSTR lpCmdLine);
static bool IsProcAdmin();
static int RestartAsAdmin(LPTSTR lpCmdLine);

int WINAPI _tWinMain(HINSTANCE hInstance,
                     HINSTANCE /*hPrevInstance*/,
                     LPTSTR lpstrCmdLine,
                     int /*nCmdShow*/) {
  HRESULT hRes = ::CoInitialize(NULL);
  ATLASSERT(SUCCEEDED(hRes));
  SetProcessDpiAwareness(PROCESS_PER_MONITOR_DPI_AWARE);

  AtlInitCommonControls(
      ICC_BAR_CLASSES);  // add flags to support other controls

  hRes = _Module.Init(NULL, hInstance);
  ATLASSERT(SUCCEEDED(hRes));

  LANGID langId = get_language_id();
  SetThreadUILanguage(langId);
  SetThreadLocale(langId);

  int nRet = Run(lpstrCmdLine);

  _Module.Term();
  ::CoUninitialize();

  return nRet;
}
int install(const std::wstring& profile, bool silent);
int uninstall(bool silent);
bool has_installed();

static std::wstring install_dir() {
  WCHAR exe_path[MAX_PATH] = {0};
  GetModuleFileNameW(GetModuleHandle(NULL), exe_path, _countof(exe_path));
  std::wstring dir(exe_path);
  size_t pos = dir.find_last_of(L"\\");
  dir.resize(pos);
  return dir;
}

// /launch 的诊断日志：追加写 %TEMP%\hrime_setup.log。
static void SetupLog(const wchar_t* fmt, ...) {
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
  int bytes = WideCharToMultiByte(CP_UTF8, 0, line, n, NULL, 0, NULL, NULL);
  if (bytes > 0) {
    std::vector<char> utf8(bytes);
    WideCharToMultiByte(CP_UTF8, 0, line, n, utf8.data(), bytes, NULL, NULL);
    WriteFile(h, utf8.data(), (DWORD)bytes, &written, NULL);
  }
  CloseHandle(h);
}

// 用桌面 shell（explorer.exe）的令牌拉起进程。
//
// 安装器是提权进程，直接拉起的部署器 / 算法服务会带管理员令牌：它们读写的
// 注册表、用户目录和命名管道都在高完整性上下文里，普通权限的 TSF 客户端
// （Explorer、Edge）连不上管道，表现就是安装后必须注销、等开机自启的普通权限
// 服务接管才能打字和打开设置。这里照 weasel-rs 的做法，以 explorer 的令牌启动
// 部署器和算法服务，让它们和 TSF 在同一个普通权限上下文里。
static bool RunAsShellUser(const std::wstring& command_line,
                           const std::wstring& workdir,
                           bool wait,
                           DWORD* exit_code) {
  if (exit_code)
    *exit_code = (DWORD)-1;
  HWND shell = GetShellWindow();
  if (!shell)
    return false;
  DWORD pid = 0;
  GetWindowThreadProcessId(shell, &pid);
  if (!pid)
    return false;
  HANDLE process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
  if (!process) {
    SetupLog(L"shell token: OpenProcess(%lu) failed err=%lu", pid,
             GetLastError());
    return false;
  }
  HANDLE token = NULL;
  BOOL ok = OpenProcessToken(process, TOKEN_DUPLICATE | TOKEN_QUERY, &token);
  CloseHandle(process);
  if (!ok) {
    SetupLog(L"shell token: OpenProcessToken failed err=%lu", GetLastError());
    return false;
  }
  HANDLE primary = NULL;
  ok = DuplicateTokenEx(token,
                        TOKEN_ASSIGN_PRIMARY | TOKEN_DUPLICATE | TOKEN_QUERY |
                            TOKEN_ADJUST_DEFAULT | TOKEN_ADJUST_SESSIONID,
                        NULL, SecurityImpersonation, TokenPrimary, &primary);
  CloseHandle(token);
  if (!ok) {
    SetupLog(L"shell token: DuplicateTokenEx failed err=%lu", GetLastError());
    return false;
  }
  LPVOID env = NULL;
  if (!CreateEnvironmentBlock(&env, primary, FALSE))
    env = NULL;
  std::vector<wchar_t> cmd(command_line.begin(), command_line.end());
  cmd.push_back(0);
  STARTUPINFOW si = {0};
  si.cb = sizeof(si);
  PROCESS_INFORMATION pi = {0};
  ok = CreateProcessWithTokenW(primary, 0, NULL, cmd.data(),
                               env ? CREATE_UNICODE_ENVIRONMENT : 0, env,
                               workdir.c_str(), &si, &pi);
  DWORD err = ok ? 0 : GetLastError();
  if (!ok) {
    // WinPE 默认不运行 Secondary Logon 服务（seclogon），CreateProcessWithTokenW
    // 经其代理创建进程会失败（如 err=1069）。SYSTEM/管理员持有
    // SeAssignPrimaryTokenPrivilege，直接用 CreateProcessAsUserW 本地建进程。
    DWORD asuser_err = 0;
    ok = CreateProcessAsUserW(primary, NULL, cmd.data(), NULL, NULL, FALSE,
                              (env ? CREATE_UNICODE_ENVIRONMENT : 0) |
                                  CREATE_NEW_PROCESS_GROUP,
                              env, workdir.c_str(), &si, &pi);
    asuser_err = ok ? 0 : GetLastError();
    if (!ok) {
      SetupLog(L"shell token: CreateProcessWithTokenW(shell=%lu) failed err=%lu, "
               L"CreateProcessAsUserW also failed err=%lu",
               pid, err, asuser_err);
    } else {
      SetupLog(L"shell token: CreateProcessAsUserW fallback spawned pid=%lu "
               L"(WithTokenW err=%lu)",
               pi.dwProcessId, err);
    }
  }
  if (env)
    DestroyEnvironmentBlock(env);
  CloseHandle(primary);
  if (!ok) {
    return false;
  }
  SetupLog(L"shell token: spawned pid=%lu", pi.dwProcessId);
  if (wait) {
    WaitForSingleObject(pi.hProcess, INFINITE);
    if (exit_code)
      GetExitCodeProcess(pi.hProcess, exit_code);
  }
  CloseHandle(pi.hThread);
  CloseHandle(pi.hProcess);
  return true;
}

// 探测算法服务的命名管道是否已经就绪（ECHO 一条，读回 4 字节即通）。
static bool ProbeServerPipe() {
  WCHAR user[256] = {0};
  DWORD len = _countof(user);
  if (!GetUserNameW(user, &len))
    return false;
  std::wstring name = L"\\\\.\\pipe\\";
  name += user;
  name += L"\\HRimeNamedPipe";
  HANDLE h = CreateFileW(name.c_str(), GENERIC_READ | GENERIC_WRITE, 0, NULL,
                         OPEN_EXISTING, 0, NULL);
  if (h == INVALID_HANDLE_VALUE)
    return false;
  DWORD msg[3] = {0x8001, 0, 0};
  DWORD written = 0;
  BOOL ok = WriteFile(h, msg, sizeof(msg), &written, NULL);
  DWORD resp = 0;
  DWORD read = 0;
  if (ok)
    ok = ReadFile(h, &resp, sizeof(resp), &read, NULL);
  CloseHandle(h);
  return ok && read == 4;
}

// 安装收尾：以当前桌面用户的身份部署数据并启动算法服务，然后确认管道可用。
// 返回 0 表示服务已按普通用户身份拉起。
static int LaunchProvision() {
  std::wstring dir = install_dir();
  SetupLog(L"launch: dir=%ls", dir.c_str());
  DWORD code = 1;
  std::wstring deploy = L"\"" + dir + L"\\HRimeDeployer.exe\" /deploy";
  if (RunAsShellUser(deploy, dir, TRUE, &code)) {
    SetupLog(L"launch: deployer exit=%lu", code);
  } else {
    SetupLog(L"launch: deployer launch failed, fallback to direct");
    STARTUPINFOW si = {0};
    si.cb = sizeof(si);
    PROCESS_INFORMATION pi = {0};
    std::vector<wchar_t> cmd(deploy.begin(), deploy.end());
    cmd.push_back(0);
    if (CreateProcessW(NULL, cmd.data(), NULL, NULL, FALSE, 0, NULL,
                       dir.c_str(), &si, &pi)) {
      WaitForSingleObject(pi.hProcess, INFINITE);
      CloseHandle(pi.hThread);
      CloseHandle(pi.hProcess);
    }
  }
  std::wstring server = L"\"" + dir + L"\\HRimeServer.exe\"";
  if (!RunAsShellUser(server, dir, FALSE, NULL)) {
    SetupLog(L"launch: server launch failed");
    return 1;
  }
  for (int i = 0; i < 40; ++i) {
    if (ProbeServerPipe()) {
      SetupLog(L"launch: pipe ready after %d ms", i * 250);
      // Notify shell / input framework that default input method settings changed.
      DWORD_PTR dwResult = 0;
      ::SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0,
                            reinterpret_cast<LPARAM>(L"intl"),
                            SMTO_ABORTIFHUNG | SMTO_BLOCK, 2000, &dwResult);
      return 0;
    }
    Sleep(250);
  }
  SetupLog(L"launch: pipe not ready after 10s (server may still be starting)");
  return 0;
}

static int CustomInstall(bool installing) {
  std::wstring profile = L"hans";
  bool silent = true;
  std::wstring user_dir;
  (void)installing;

  const WCHAR KEY[] = L"Software\\Rime\\HRime";
  HKEY hKey;
  LSTATUS ret = RegOpenKey(HKEY_CURRENT_USER, KEY, &hKey);
  if (ret == ERROR_SUCCESS) {
    WCHAR value[MAX_PATH];
    DWORD len = sizeof(value);
    DWORD type = 0;
    ret =
        RegQueryValueEx(hKey, L"RimeUserDir", NULL, &type, (LPBYTE)value, &len);
    if (ret == ERROR_SUCCESS && type == REG_SZ) {
      user_dir = value;
    }
    RegCloseKey(hKey);
  }
  // HRime is Simplified Chinese only; ignore any legacy Profile/Hant
  // value left by upstream HRime.
  bool _has_installed = !installing && has_installed();
  // The installer collects the user directory and input mode before calling
  // us, so never prompt here (also keeps the PE / silent install unattended).
  if (!_has_installed)
    if (0 != install(profile, silent))
      return 1;

  if (user_dir.empty()) {
    // 默认用户目录跟官方小狼毫分开：共用 %APPDATA%\Rime 的话，两套输入法
    // 会写同一份 userdb 和 default.custom.yaml，互相踩。
    WCHAR _path[MAX_PATH] = {0};
    ExpandEnvironmentStringsW(L"%APPDATA%\\HRime", _path, _countof(_path));
    user_dir = std::wstring(_path);
  }
  ret = SetRegKeyValue(HKEY_CURRENT_USER, KEY, L"RimeUserDir", user_dir.c_str(),
                       REG_SZ, false);
  if (FAILED(HRESULT_FROM_WIN32(ret))) {
    MSG_BY_IDS(IDS_STR_ERR_WRITE_USER_DIR, IDS_STR_INSTALL_FAILED,
               MB_ICONERROR | MB_OK);
    return 1;
  }
  ret = SetRegKeyValue(HKEY_CURRENT_USER, KEY, L"Profile", profile.c_str(),
                       REG_SZ, false);
  if (FAILED(HRESULT_FROM_WIN32(ret))) {
    MSG_BY_IDS(IDS_STR_ERR_WRITE_PROFILE, IDS_STR_INSTALL_FAILED,
               MB_ICONERROR | MB_OK);
    return 1;
  }

  // When the installer drives this run (/i), it restarts HRimeServer and
  // runs HRimeDeployer /deploy itself right after; spawning a second
  // (racing) deployment here would double the slowest install step. Only
  // the standalone "modify settings" flow needs the restart + redeploy.
  if (_has_installed && !installing) {
    std::wstring dir(install_dir());
    std::thread th([dir]() {
      ShellExecuteW(NULL, NULL, (dir + L"\\HRimeServer.exe").c_str(), L"/q",
                    NULL, SW_SHOWNORMAL);
      Sleep(500);
      ShellExecuteW(NULL, NULL, (dir + L"\\HRimeServer.exe").c_str(), L"", NULL,
                    SW_SHOWNORMAL);
      Sleep(500);
      ShellExecuteW(NULL, NULL, (dir + L"\\HRimeDeployer.exe").c_str(),
                    L"/deploy", NULL, SW_HIDE);
    });
    th.detach();
    MSG_BY_IDS(IDS_STR_MODIFY_SUCCESS_INFO, IDS_STR_MODIFY_SUCCESS_CAP,
               MB_ICONINFORMATION | MB_OK);
  }

  return 0;
}

LPCTSTR GetParamByPrefix(LPCTSTR lpCmdLine, LPCTSTR prefix) {
  return (wcsncmp(lpCmdLine, prefix, wcslen(prefix)) == 0)
             ? (lpCmdLine + wcslen(prefix))
             : 0;
}

static int Run(LPTSTR lpCmdLine) {
  constexpr bool silent = true;
  // parameter /? or /help to show commandline args
  if (!wcscmp(L"/?", lpCmdLine) || !wcscmp(L"/help", lpCmdLine)) {
    WCHAR msg[1024] = {0};
    if (LoadString(GetModuleHandle(NULL), IDS_STR_HELP, msg,
                   sizeof(msg) / sizeof(TCHAR))) {
      MessageBox(NULL, msg, L"HRime 安装程序", MB_ICONINFORMATION | MB_OK);
    } else {
      MessageBox(
          NULL,
          L"Usage: HRimeSetup.exe [options]\n"
          L"/? or /help    - Show this help message\n"
          L"/u             - Uninstall HRime\n"
          L"/i             - Install HRime\n"
          L"/s             - Install HRime (Simplified Chinese)\n"
          L"/ls            - Set UI language to Simplified Chinese\n"
          L"/le            - Set UI language to English\n"
          L"/toggleime     - Keep Chinese mode when switching to this IME\n"
          L"/toggleascii   - Keep ASCII mode when switching to this IME\n"
          L"/userdir:<dir> - Set user directory\n",
          L"HRime 安装程序", MB_ICONINFORMATION | MB_OK);
    }
    return 0;
  }
  if (!wcscmp(L"/launch", lpCmdLine)) {
    return LaunchProvision();
  }

  bool uninstalling = !wcscmp(L"/u", lpCmdLine);
  if (uninstalling) {
    if (IsProcAdmin())
      return uninstall(silent);
    else
      return RestartAsAdmin(lpCmdLine);
  }

  if (auto res = GetParamByPrefix(lpCmdLine, L"/userdir:")) {
    return SetRegKeyValue(HKEY_CURRENT_USER, L"Software\\Rime\\HRime",
                          L"RimeUserDir", res, REG_SZ);
  }

  if (!wcscmp(L"/ls", lpCmdLine)) {
    return SetRegKeyValue(HKEY_CURRENT_USER, L"Software\\Rime\\HRime",
                          L"Language", L"chs", REG_SZ);
  } else if (!wcscmp(L"/le", lpCmdLine)) {
    return SetRegKeyValue(HKEY_CURRENT_USER, L"Software\\Rime\\HRime",
                          L"Language", L"eng", REG_SZ);
  }

  if (!wcscmp(L"/toggleime", lpCmdLine)) {
    return SetRegKeyValue(HKEY_CURRENT_USER, L"Software\\Rime\\HRime",
                          L"ToggleImeOnOpenClose", L"yes", REG_SZ);
  }
  if (!wcscmp(L"/toggleascii", lpCmdLine)) {
    return SetRegKeyValue(HKEY_CURRENT_USER, L"Software\\Rime\\HRime",
                          L"ToggleImeOnOpenClose", L"no", REG_SZ);
  }
  if (!IsProcAdmin()) {
    return RestartAsAdmin(lpCmdLine);
  }

  bool hans = !wcscmp(L"/s", lpCmdLine);
  if (hans)
    return install(L"hans", silent);
  bool installing = !wcscmp(L"/i", lpCmdLine);
  return CustomInstall(installing);
}

// https://learn.microsoft.com/zh-cn/windows/win32/api/securitybaseapi/nf-securitybaseapi-checktokenmembership
bool IsProcAdmin() {
  BOOL b = FALSE;
  SID_IDENTIFIER_AUTHORITY NtAuthority = SECURITY_NT_AUTHORITY;
  PSID AdministratorsGroup;
  b = AllocateAndInitializeSid(&NtAuthority, 2, SECURITY_BUILTIN_DOMAIN_RID,
                               DOMAIN_ALIAS_RID_ADMINS, 0, 0, 0, 0, 0, 0,
                               &AdministratorsGroup);

  if (b) {
    if (!CheckTokenMembership(NULL, AdministratorsGroup, &b)) {
      b = FALSE;
    }
    FreeSid(AdministratorsGroup);
  }

  return (b);
}

int RestartAsAdmin(LPTSTR lpCmdLine) {
  SHELLEXECUTEINFO execInfo{0};
  TCHAR path[MAX_PATH];
  GetModuleFileName(GetModuleHandle(NULL), path, _countof(path));
  execInfo.lpFile = path;
  execInfo.lpParameters = lpCmdLine;
  execInfo.lpVerb = _T("runas");
  execInfo.cbSize = sizeof(execInfo);
  execInfo.nShow = SW_SHOWNORMAL;
  execInfo.fMask = SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS;
  execInfo.hwnd = NULL;
  execInfo.hProcess = NULL;
  if (::ShellExecuteEx(&execInfo) && execInfo.hProcess != NULL) {
    ::WaitForSingleObject(execInfo.hProcess, INFINITE);
    DWORD dwExitCode = 0;
    ::GetExitCodeProcess(execInfo.hProcess, &dwExitCode);
    ::CloseHandle(execInfo.hProcess);
    return dwExitCode;
  }
  return -1;
}
