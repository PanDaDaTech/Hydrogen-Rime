#include "stdafx.h"
#include "SettingsActions.h"
#include <HRimeConstants.h>
#include <HRimeIPC.h>
#include <HRimeUtility.h>
#pragma warning(disable : 4005)
#include <rime_api.h>
#include <rime_levers_api.h>
#pragma warning(default : 4005)
#include <filesystem>

namespace settings_actions {

namespace {

namespace fs = std::filesystem;

RimeLeversApi* Levers() {
  RimeModule* levers = rime_get_api()->find_module("levers");
  if (!levers)
    return nullptr;
  return (RimeLeversApi*)levers->get_api();
}

// 与 Configurator 用的是同一把命名互斥量：部署和词典操作不能并行，否则
// 两个进程会同时改用户目录。
struct MaintenanceSession {
  HANDLE mutex = nullptr;
  hrime::Client client;
  bool ready = false;

  MaintenanceSession() {
    mutex = CreateMutex(NULL, TRUE, L"HRimeDeployerMutex");
    if (!mutex)
      return;
    if (GetLastError() == ERROR_ALREADY_EXISTS) {
      CloseHandle(mutex);
      mutex = nullptr;
      return;
    }
    if (client.Connect())
      client.StartMaintenance();
    ready = true;
  }

  ~MaintenanceSession() {
    if (!mutex)
      return;
    CloseHandle(mutex);  // 必须在恢复服务之前关闭
    if (client.Connect())
      client.EndMaintenance();
  }
};

fs::path SyncDir(RimeApi* rime) {
  char dir[MAX_PATH] = {0};
  rime->get_user_data_sync_dir(dir, _countof(dir));
  return fs::path(u8tow(dir));
}

bool EnsureLeversReady() {
  RimeApi* rime = rime_get_api();
  if (!Levers())
    return false;
  if (RIME_API_AVAILABLE(rime, run_task))
    rime->run_task("installation_update");
  return true;
}

// ShellExecuteW 的 lpFile 不接受带引号的路径：把 "\"C:\...\HRimeServer.exe\""
// 传进去会返回 SE_ERR_FNF，于是「重启」「退出」一律报失败——服务其实没被
// 碰过。改成 CreateProcess，路径与命令行分开传，返回值就是真实结果。
bool Launch(const wchar_t* exe, const wchar_t* args) {
  const std::wstring path = (fs::path(InstallDir()) / exe).wstring();
  if (!fs::exists(path))
    return false;
  std::wstring command_line = L"\"" + path + L"\"";
  if (args && *args) {
    command_line += L" ";
    command_line += args;
  }
  STARTUPINFOW startup = {sizeof(startup)};
  PROCESS_INFORMATION process = {};
  if (!CreateProcessW(path.c_str(), command_line.data(), nullptr, nullptr,
                      FALSE, CREATE_UNICODE_ENVIRONMENT, nullptr, nullptr,
                      &startup, &process))
    return false;
  CloseHandle(process.hThread);
  CloseHandle(process.hProcess);
  return true;
}

// 服务是异步接管的：新进程要先关掉旧的再自己上岗，/q 也一样。所以「成功」
// 不能只看进程有没有起来，得看 IPC 到底连得上/连不上。
bool WaitForService(bool expect_running) {
  for (int i = 0; i < 25; ++i) {
    hrime::Client probe;
    if (probe.Connect() == expect_running)
      return true;
    Sleep(120);
  }
  return false;
}

}  // namespace

std::wstring UserDataDir() {
  return HRimeUserDataPath().wstring();
}

std::wstring LogDir() {
  return HRimeLogPath().wstring();
}

std::wstring InstallDir() {
  WCHAR exe_path[MAX_PATH] = {0};
  GetModuleFileNameW(GetModuleHandle(NULL), exe_path, _countof(exe_path));
  return fs::path(exe_path).remove_filename().wstring();
}

std::vector<std::wstring> ListUserDicts() {
  std::vector<std::wstring> result;
  RimeLeversApi* api = Levers();
  if (!api)
    return result;
  MaintenanceSession session;
  EnsureLeversReady();
  RimeUserDictIterator iter = {0};
  if (!api->user_dict_iterator_init(&iter))
    return result;
  while (const char* dict = api->next_user_dict(&iter))
    result.push_back(u8tow(dict));
  api->user_dict_iterator_destroy(&iter);
  return result;
}

bool BackupUserDict(const std::wstring& dict, std::wstring* snapshot) {
  RimeLeversApi* api = Levers();
  if (!api)
    return false;
  MaintenanceSession session;
  if (!session.ready)
    return false;
  EnsureLeversReady();
  const std::string name = wtou8(dict);
  if (!api->backup_user_dict(name.c_str()))
    return false;
  if (snapshot) {
    *snapshot = (SyncDir(rime_get_api()) / (dict + L".userdb.txt")).wstring();
  }
  return true;
}

bool RestoreUserDict(const std::wstring& snapshot) {
  RimeLeversApi* api = Levers();
  if (!api)
    return false;
  MaintenanceSession session;
  if (!session.ready)
    return false;
  EnsureLeversReady();
  return api->restore_user_dict(wtou8(snapshot).c_str()) != 0;
}

int ExportUserDict(const std::wstring& dict, const std::wstring& path) {
  RimeLeversApi* api = Levers();
  if (!api)
    return -1;
  MaintenanceSession session;
  if (!session.ready)
    return -1;
  EnsureLeversReady();
  return api->export_user_dict(wtou8(dict).c_str(), wtou8(path).c_str());
}

int ImportUserDict(const std::wstring& dict, const std::wstring& path) {
  RimeLeversApi* api = Levers();
  if (!api)
    return -1;
  MaintenanceSession session;
  if (!session.ready)
    return -1;
  EnsureLeversReady();
  return api->import_user_dict(wtou8(dict).c_str(), wtou8(path).c_str());
}

bool SyncUserData() {
  MaintenanceSession session;
  if (!session.ready)
    return false;
  RimeApi* rime = rime_get_api();
  if (!rime->sync_user_data())
    return false;
  rime->join_maintenance_thread();
  return true;
}

bool Redeploy() {
  MaintenanceSession session;
  if (!session.ready)
    return false;
  RimeApi* rime = rime_get_api();
  rime->deploy();
  rime->deploy_config_file("weasel.yaml", "config_version");
  return true;
}

bool RestartService() {
  if (!Launch(L"HRimeServer.exe", nullptr))
    return false;
  return WaitForService(true);
}

bool QuitService() {
  if (!Launch(L"HRimeServer.exe", L"/q"))
    return false;
  return WaitForService(false);
}

}  // namespace settings_actions
