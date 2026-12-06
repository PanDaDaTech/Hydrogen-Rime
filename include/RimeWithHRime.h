#pragma once
#include <HRimeIPC.h>
#include <HRimeUI.h>
#include <map>
#include <string>
#include <mutex>

#include <rime_api.h>

struct CaseInsensitiveCompare {
  bool operator()(const std::string& str1, const std::string& str2) const {
    std::string str1Lower, str2Lower;
    std::transform(str1.begin(), str1.end(), std::back_inserter(str1Lower),
                   [](char c) { return std::tolower(c); });
    std::transform(str2.begin(), str2.end(), std::back_inserter(str2Lower),
                   [](char c) { return std::tolower(c); });
    return str1Lower < str2Lower;
  }
};

typedef std::map<std::string, bool> AppOptions;
typedef std::map<std::string, AppOptions, CaseInsensitiveCompare>
    AppOptionsByAppName;

struct SessionStatus {
  SessionStatus() : style(hrime::UIStyle()), __synced(false), session_id(0) {
    RIME_STRUCT(RimeStatus, status);
  }
  hrime::UIStyle style;
  RimeStatus status;
  bool __synced;
  RimeSessionId session_id;
};
typedef std::map<DWORD, SessionStatus> SessionStatusMap;
typedef DWORD HRimeSessionId;

void LoadHRimeUIStyle(RimeConfig* config,
                      hrime::UIStyle& style,
                      bool initialize = true,
                      const std::string& color_scheme = std::string());

class RimeWithHRimeHandler : public hrime::RequestHandler {
 public:
  RimeWithHRimeHandler(hrime::UI* ui);
  virtual ~RimeWithHRimeHandler();
  virtual void Initialize();
  virtual void Finalize();
  virtual DWORD FindSession(HRimeSessionId ipc_id);
  virtual DWORD AddSession(LPWSTR buffer, EatLine eat = 0);
  virtual DWORD RemoveSession(HRimeSessionId ipc_id);
  virtual BOOL ProcessKeyEvent(hrime::KeyEvent keyEvent,
                               HRimeSessionId ipc_id,
                               EatLine eat);
  virtual void CommitComposition(HRimeSessionId ipc_id);
  virtual void ClearComposition(HRimeSessionId ipc_id);
  virtual void SelectCandidateOnCurrentPage(size_t index,
                                            HRimeSessionId ipc_id);
  virtual bool HighlightCandidateOnCurrentPage(size_t index,
                                               HRimeSessionId ipc_id,
                                               EatLine eat);
  virtual bool ChangePage(bool backward, HRimeSessionId ipc_id, EatLine eat);
  virtual void FocusIn(DWORD param, HRimeSessionId ipc_id);
  virtual void FocusOut(DWORD param, HRimeSessionId ipc_id);
  virtual void UpdateInputPosition(RECT const& rc, HRimeSessionId ipc_id);
  virtual void StartMaintenance();
  virtual void EndMaintenance();
  virtual void SetOption(HRimeSessionId ipc_id,
                         const std::string& opt,
                         bool val);
  virtual void UpdateColorTheme(BOOL darkMode);

  void OnUpdateUI(std::function<void()> const& cb);

 private:
  void _Setup();
  bool _IsDeployerRunning();
  void _UpdateUI(HRimeSessionId ipc_id);
  void _LoadSchemaSpecificSettings(HRimeSessionId ipc_id,
                                   const std::string& schema_id);
  void _LoadAppInlinePreeditSet(HRimeSessionId ipc_id,
                                bool ignore_app_name = false);
  bool _ShowMessage(hrime::Context& ctx, hrime::Status& status);
  bool _Respond(HRimeSessionId ipc_id, EatLine eat);
  void _ReadClientInfo(HRimeSessionId ipc_id, LPWSTR buffer);
  void _GetCandidateInfo(hrime::CandidateInfo& cinfo, RimeContext& ctx);
  void _GetStatus(hrime::Status& stat,
                  HRimeSessionId ipc_id,
                  hrime::Context& ctx);
  void _GetContext(hrime::Context& ctx, RimeSessionId session_id);
  void _UpdateShowNotifications(RimeConfig* config, bool initialize = false);

  void _UpdateInlinePreeditStatus(HRimeSessionId ipc_id);

  RimeSessionId to_session_id(HRimeSessionId ipc_id) {
    return m_session_status_map[ipc_id].session_id;
  }
  SessionStatus& get_session_status(HRimeSessionId ipc_id) {
    return m_session_status_map[ipc_id];
  }
  SessionStatus& new_session_status(HRimeSessionId ipc_id) {
    return m_session_status_map[ipc_id] = SessionStatus();
  }

  AppOptionsByAppName m_app_options;
  // 按程序固定方案：app_schemas/<exe 名> -> schema id
  std::map<std::string, std::string> m_app_schemas;
  hrime::UI* m_ui;  // reference
  DWORD m_active_session;
  bool m_disabled;
  std::string m_last_schema_id;
  std::string m_last_app_name;
  hrime::UIStyle m_base_style;
  std::map<std::string, bool> m_show_notifications;
  std::map<std::string, bool> m_show_notifications_base;
  std::function<void()> _UpdateUICallback;

  static void OnNotify(void* context_object,
                       uintptr_t session_id,
                       const char* message_type,
                       const char* message_value);
  static std::string m_message_type;
  static std::string m_message_value;
  static std::string m_message_label;
  static std::string m_option_name;
  static std::mutex m_notifier_mutex;
  SessionStatusMap m_session_status_map;
  bool m_current_dark_mode;
  bool m_global_ascii_mode;
  int m_show_notifications_time;
  DWORD m_pid;
};
