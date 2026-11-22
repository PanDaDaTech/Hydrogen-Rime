#pragma once

#include "resource.h"
#include <resource.h>
#include <HRimeIPC.h>
#include <HRimeUI.h>
#include <RimeWithHRime.h>
#include <HRimeUtility.h>
#include <filesystem>
#include <functional>
#include <memory>

#include "HRimeTrayIcon.h"

namespace fs = std::filesystem;

class HRimeServerApp {
 public:
  static bool execute(const fs::path& cmd, const std::wstring& args) {
    const int show = cmd.filename().wstring() == L"WeaselDeployer.exe"
                         ? SW_HIDE
                         : SW_SHOWNORMAL;
    return (uintptr_t)ShellExecuteW(NULL, NULL, cmd.c_str(), args.c_str(), NULL,
                                    show) > 32;
  }

  static bool explore(const fs::path& path) {
    std::wstring quoted_path(L"\"" + path.wstring() + L"\"");
    return (uintptr_t)ShellExecuteW(NULL, L"explore", quoted_path.c_str(), NULL,
                                    NULL, SW_SHOWNORMAL) > 32;
  }

  static fs::path install_dir() {
    WCHAR exe_path[MAX_PATH] = {0};
    GetModuleFileNameW(GetModuleHandle(NULL), exe_path, _countof(exe_path));
    return fs::path(exe_path).remove_filename();
  }

 public:
  HRimeServerApp();
  ~HRimeServerApp();
  int Run();

 protected:
  void SetupMenuHandlers();

  hrime::Server m_server;
  hrime::UI m_ui;
  HRimeTrayIcon tray_icon;
  std::unique_ptr<RimeWithHRimeHandler> m_handler;
};
