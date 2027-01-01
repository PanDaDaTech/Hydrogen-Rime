#include <HRimeUI.h>

#include <aclapi.h>
#include <sddl.h>
#include <cstdarg>
#include <cstdio>
#include <string>
#include <vector>

#pragma comment(lib, "advapi32.lib")

namespace hrime {
namespace {

// 共享 UI 日志：除 %TEMP% 外同步写 C:\ProgramData\HRime\hrime_ui.log。
// AppContainer（SearchApp.exe 等）的 %TEMP% 被重定向到沙箱目录，用户拿不到；
// 共享文件给 Everyone / AC / 受限应用包 开放写权限并降 Low 完整性标签。
HANDLE OpenSharedUiLog() {
  static PSECURITY_DESCRIPTOR s_sd = nullptr;
  static PACL s_dacl = nullptr;
  static HANDLE s_h = INVALID_HANDLE_VALUE;
  static bool s_tried = false;
  if (s_tried)
    return s_h;
  s_tried = true;
  if (!ConvertStringSecurityDescriptorToSecurityDescriptorW(
          L"D:(A;OICI;GA;;;WD)(A;OICI;GA;;;AC)(A;OICI;GA;;;S-1-15-2-2)(A;OICI;GA;;;SY)(A;OICI;GA;;;BA)S:(ML;;NW;;;LW)",
          SDDL_REVISION_1, &s_sd, nullptr))
    return INVALID_HANDLE_VALUE;
  BOOL present = FALSE, def = FALSE;
  GetSecurityDescriptorDacl(s_sd, &present, &s_dacl, &def);
  SECURITY_ATTRIBUTES sa = {sizeof(sa), s_sd, FALSE};
  const wchar_t* dir = L"C:\\ProgramData\\HRime";
  const wchar_t* file = L"C:\\ProgramData\\HRime\\hrime_ui.log";
  CreateDirectoryW(dir, &sa);
  if (s_dacl)
    SetNamedSecurityInfoW(const_cast<LPWSTR>(dir), SE_FILE_OBJECT,
                          DACL_SECURITY_INFORMATION, nullptr, nullptr, s_dacl,
                          nullptr);
  s_h = CreateFileW(file, FILE_APPEND_DATA, FILE_SHARE_READ | FILE_SHARE_WRITE,
                    &sa, OPEN_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
  if (s_h != INVALID_HANDLE_VALUE && s_dacl) {
    SetNamedSecurityInfoW(const_cast<LPWSTR>(file), SE_FILE_OBJECT,
                          DACL_SECURITY_INFORMATION, nullptr, nullptr, s_dacl,
                          nullptr);
  }
  return s_h;
}

// 追加写 `%TEMP%\hrime_ui.log` 和共享 UI 日志（UTF-8）。
void LogUi(const wchar_t* format, ...) {
  wchar_t body[1024] = {0};
  va_list args;
  va_start(args, format);
  _vsnwprintf_s(body, _countof(body), _TRUNCATE, format, args);
  va_end(args);

  SYSTEMTIME now;
  GetLocalTime(&now);
  wchar_t line[1200] = {0};
  _snwprintf_s(line, _countof(line), _TRUNCATE,
               L"[%02u:%02u:%02u.%03u] [ui:%lu] %s\r\n", now.wHour, now.wMinute,
               now.wSecond, now.wMilliseconds, (unsigned long)GetCurrentProcessId(),
               body);

  char utf8[3600] = {0};
  int n = WideCharToMultiByte(CP_UTF8, 0, line, -1, utf8, sizeof(utf8) - 1,
                              nullptr, nullptr);
  if (n <= 0)
    return;

  static SRWLOCK lock = SRWLOCK_INIT;
  AcquireSRWLockExclusive(&lock);
  wchar_t temp[MAX_PATH] = {0};
  if (GetTempPathW(MAX_PATH, temp) > 0) {
    std::wstring path = std::wstring(temp) + L"hrime_ui.log";
    HANDLE h = CreateFileW(path.c_str(), FILE_APPEND_DATA,
                           FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr,
                           OPEN_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (h != INVALID_HANDLE_VALUE) {
      DWORD written = 0;
      WriteFile(h, utf8, static_cast<DWORD>(n - 1), &written, nullptr);
      CloseHandle(h);
    }
  }
  HANDLE hs = OpenSharedUiLog();
  if (hs != INVALID_HANDLE_VALUE) {
    DWORD written = 0;
    WriteFile(hs, utf8, static_cast<DWORD>(n - 1), &written, nullptr);
  }
  ReleaseSRWLockExclusive(&lock);
}

typedef void* UiHandle;
typedef void (*RustUiCallback)(void*, int, int);

typedef UiHandle (*CreateFn)(void*, int);
typedef void (*DestroyFn)(UiHandle, int);
typedef void (*SetCallbackFn)(UiHandle, RustUiCallback, void*);
typedef void (*SetPreviewFn)(UiHandle, int);
typedef void (*SetOwnerFn)(UiHandle, void*);
typedef void (*UpdateFn)(UiHandle, const unsigned char*, unsigned int);
typedef void (*ShowTimeoutFn)(UiHandle, unsigned long long);
typedef void (*UpdateInputPositionFn)(UiHandle, int, int, int, int);
typedef void (*AnchorFn)(UiHandle, int, int, int, int);
typedef void (*QueryIntFn)(UiHandle);
typedef int (*BoolFn)(UiHandle);
typedef void* (*HwndFn)(UiHandle);
typedef void* (*ToolbarCreateFn)();
typedef void (*ToolbarDestroyFn)(void*);
typedef void (*ToolbarUpdateFn)(void*, int, int, int, int, int, int, int);

const UINT kCallbackMessage = WM_APP + 0x4A1;
const UINT kToolbarCallbackMessage = WM_APP + 0x4A2;

HMODULE TryLoadUi(const std::wstring& path, bool quiet = false) {
  HMODULE module = LoadLibraryW(path.c_str());
  if (module) {
    LogUi(L"loaded %s", path.c_str());
  } else if (!quiet) {
    LogUi(L"LoadLibrary(%s) failed: %lu", path.c_str(), GetLastError());
  }
  return module;
}

/// 安装目录（`HRimeRoot`，由 HRimeSetup 写入注册表）。
std::wstring RegHrimeRoot() {
  const wchar_t* const keys[] = {L"Software\\Rime\\HRime",
                                 L"Software\\WOW6432Node\\Rime\\HRime"};
  for (const wchar_t* key : keys) {
    wchar_t buffer[MAX_PATH] = {0};
    DWORD size = sizeof(buffer);
    if (RegGetValueW(HKEY_LOCAL_MACHINE, key, L"HRimeRoot", RRF_RT_REG_SZ,
                     nullptr, buffer, &size) == ERROR_SUCCESS &&
        buffer[0] != L'\0') {
      return std::wstring(buffer);
    }
  }
  return std::wstring();
}

HMODULE LoadUiModule() {
  // 系统目录里可能同时有多个架构的候选窗 DLL（ARM64 的 System32 里还放着
  // x64 的 hrime_ui_x64.dll），先按当前进程架构挑带后缀的名字再退回通用名；
  // System32 里没找到时（复制被拦截、绿色版等）再去注册表的安装目录找。
#if defined(_M_X64)
  const wchar_t* const variant = L"hrime_ui_x64.dll";
#elif defined(_M_ARM64)
  const wchar_t* const variant = L"hrime_ui_ARM64.dll";
#else
  const wchar_t* const variant = nullptr;
#endif
  std::wstring directory;
  HMODULE self = nullptr;
  if (GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS |
                             GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                         reinterpret_cast<LPCWSTR>(&LoadUiModule), &self) &&
      self) {
    wchar_t path[MAX_PATH] = {0};
    const DWORD length = GetModuleFileNameW(self, path, MAX_PATH);
    if (length > 0 && length < MAX_PATH) {
      std::wstring full(path, length);
      const size_t pos = full.find_last_of(L"\\/");
      if (pos != std::wstring::npos) {
        directory = full.substr(0, pos + 1);
      }
    }
  }
  if (variant) {
    // 带架构后缀的名字在多数安装里不存在，静默尝试即可，避免误导性报错日志。
    if (!directory.empty()) {
      if (HMODULE module = TryLoadUi(directory + variant, true)) {
        return module;
      }
    }
    if (HMODULE module = TryLoadUi(variant, true)) {
      return module;
    }
  }
  if (!directory.empty()) {
    if (HMODULE module = TryLoadUi(directory + L"hrime_ui.dll")) {
      return module;
    }
  }
  if (HMODULE module = TryLoadUi(L"hrime_ui.dll")) {
    return module;
  }
  const std::wstring root = RegHrimeRoot();
  if (!root.empty()) {
    if (variant) {
      if (HMODULE module = TryLoadUi(root + L"\\" + variant)) {
        return module;
      }
    }
    if (HMODULE module = TryLoadUi(root + L"\\hrime_ui.dll")) {
      return module;
    }
  } else {
    LogUi(L"HRimeRoot not found in registry");
  }
  LogUi(L"hrime_ui.dll could not be loaded");
  return nullptr;
}

struct UiApi {
  HMODULE module = nullptr;
  CreateFn create = nullptr;
  DestroyFn destroy = nullptr;
  SetCallbackFn set_callback = nullptr;
  SetPreviewFn set_preview = nullptr;
  SetOwnerFn set_owner = nullptr;
  UpdateFn update = nullptr;
  ShowTimeoutFn show_with_timeout = nullptr;
  UpdateInputPositionFn update_input_position = nullptr;
  AnchorFn set_anchor = nullptr;
  QueryIntFn reposition_preview = nullptr;
  QueryIntFn show = nullptr;
  QueryIntFn hide = nullptr;
  QueryIntFn refresh = nullptr;
  BoolFn is_counting_down = nullptr;
  BoolFn is_shown = nullptr;
  BoolFn get_is_reposition = nullptr;
  HwndFn hwnd = nullptr;
  ToolbarCreateFn toolbar_create = nullptr;
  ToolbarDestroyFn toolbar_destroy = nullptr;
  SetCallbackFn toolbar_set_callback = nullptr;
  ToolbarUpdateFn toolbar_update = nullptr;
  QueryIntFn toolbar_show = nullptr;
  QueryIntFn toolbar_hide = nullptr;
  bool loaded = false;

  bool EnsureLoaded() {
    if (loaded)
      return create != nullptr && update != nullptr;
    loaded = true;
    module = LoadUiModule();
    if (!module)
      return false;
    create = reinterpret_cast<CreateFn>(
        GetProcAddress(module, "hrime_ui_create"));
    destroy = reinterpret_cast<DestroyFn>(
        GetProcAddress(module, "hrime_ui_destroy"));
    set_callback = reinterpret_cast<SetCallbackFn>(
        GetProcAddress(module, "hrime_ui_set_callback"));
    set_preview = reinterpret_cast<SetPreviewFn>(
        GetProcAddress(module, "hrime_ui_set_preview"));
    set_owner = reinterpret_cast<SetOwnerFn>(
        GetProcAddress(module, "hrime_ui_set_owner"));
    update = reinterpret_cast<UpdateFn>(
        GetProcAddress(module, "hrime_ui_update"));
    show_with_timeout = reinterpret_cast<ShowTimeoutFn>(
        GetProcAddress(module, "hrime_ui_show_with_timeout"));
    update_input_position = reinterpret_cast<UpdateInputPositionFn>(
        GetProcAddress(module, "hrime_ui_update_input_position"));
    set_anchor = reinterpret_cast<AnchorFn>(
        GetProcAddress(module, "hrime_ui_set_preview_anchor"));
    reposition_preview = reinterpret_cast<QueryIntFn>(
        GetProcAddress(module, "hrime_ui_reposition_preview"));
    show = reinterpret_cast<QueryIntFn>(
        GetProcAddress(module, "hrime_ui_show"));
    hide = reinterpret_cast<QueryIntFn>(
        GetProcAddress(module, "hrime_ui_hide"));
    refresh = reinterpret_cast<QueryIntFn>(
        GetProcAddress(module, "hrime_ui_refresh"));
    is_counting_down = reinterpret_cast<BoolFn>(
        GetProcAddress(module, "hrime_ui_is_counting_down"));
    is_shown = reinterpret_cast<BoolFn>(
        GetProcAddress(module, "hrime_ui_is_shown"));
    get_is_reposition = reinterpret_cast<BoolFn>(
        GetProcAddress(module, "hrime_ui_get_is_reposition"));
    hwnd = reinterpret_cast<HwndFn>(GetProcAddress(module, "hrime_ui_hwnd"));
    toolbar_create = reinterpret_cast<ToolbarCreateFn>(
        GetProcAddress(module, "hrime_toolbar_create"));
    toolbar_destroy = reinterpret_cast<ToolbarDestroyFn>(
        GetProcAddress(module, "hrime_toolbar_destroy"));
    toolbar_set_callback = reinterpret_cast<SetCallbackFn>(
        GetProcAddress(module, "hrime_toolbar_set_callback"));
    toolbar_update = reinterpret_cast<ToolbarUpdateFn>(
        GetProcAddress(module, "hrime_toolbar_update"));
    toolbar_show = reinterpret_cast<QueryIntFn>(
        GetProcAddress(module, "hrime_toolbar_show"));
    toolbar_hide = reinterpret_cast<QueryIntFn>(
        GetProcAddress(module, "hrime_toolbar_hide"));
    return create != nullptr && destroy != nullptr && update != nullptr;
  }
};

UiApi& GetUiApi() {
  static UiApi api;
  api.EnsureLoaded();
  return api;
}

// 与 rust/crates/hrime-ui/src/protocol.rs 严格一致的二进制状态编码。
class StateWriter {
 public:
  explicit StateWriter(std::vector<unsigned char>& out) : out_(out) {}

  void U8(unsigned char value) { out_.push_back(value); }
  void Bool(bool value) { U8(value ? 1 : 0); }
  void U32(unsigned int value) {
    U8(static_cast<unsigned char>(value & 0xff));
    U8(static_cast<unsigned char>((value >> 8) & 0xff));
    U8(static_cast<unsigned char>((value >> 16) & 0xff));
    U8(static_cast<unsigned char>((value >> 24) & 0xff));
  }
  void I32(int value) { U32(static_cast<unsigned int>(value)); }
  void WString(const std::wstring& text) {
    U32(static_cast<unsigned int>(text.size()));
    const unsigned char* bytes =
        reinterpret_cast<const unsigned char*>(text.data());
    out_.insert(out_.end(), bytes, bytes + text.size() * sizeof(wchar_t));
  }
  void Text(const hrime::Text& text) {
    WString(text.str);
    U32(static_cast<unsigned int>(text.attributes.size()));
    for (const auto& attr : text.attributes) {
      I32(attr.range.start);
      I32(attr.range.end);
      I32(attr.range.cursor);
      I32(static_cast<int>(attr.type));
    }
  }
  void Texts(const std::vector<hrime::Text>& list) {
    U32(static_cast<unsigned int>(list.size()));
    for (const auto& item : list)
      Text(item);
  }

 private:
  std::vector<unsigned char>& out_;
};

void WriteState(const Context& ctx,
                const Status& status,
                const UIStyle& style,
                std::vector<unsigned char>& out) {
  out.clear();
  out.reserve(4096);
  StateWriter w(out);
  w.U32(0x49555248u);  // "HRUI"
  w.U32(1u);

  // Context
  w.Text(ctx.preedit);
  w.Text(ctx.aux);
  w.I32(ctx.cinfo.currentPage);
  w.I32(ctx.cinfo.totalPages);
  w.I32(ctx.cinfo.highlighted);
  w.Bool(ctx.cinfo.is_last_page);
  w.Texts(ctx.cinfo.candies);
  w.Texts(ctx.cinfo.comments);
  w.Texts(ctx.cinfo.labels);

  // Status
  w.WString(status.schema_name);
  w.WString(status.schema_id);
  w.Bool(status.ascii_mode);
  w.Bool(status.composing);
  w.Bool(status.disabled);
  w.Bool(status.full_shape);
  w.I32(static_cast<int>(status.type));

  // UIStyle：字段顺序与 struct UIStyle 声明一致
  w.WString(style.font_face);
  w.WString(style.label_font_face);
  w.WString(style.comment_font_face);
  w.I32(style.font_point);
  w.I32(style.label_font_point);
  w.I32(style.comment_font_point);
  w.I32(style.candidate_abbreviate_length);
  w.Bool(style.inline_preedit);
  w.Bool(style.auto_pair);
  w.Bool(style.show_comment);
  w.Bool(style.display_tray_icon);
  w.Bool(style.ascii_tip_follow_cursor);
  w.Bool(style.paging_on_scroll);
  w.Bool(style.enhanced_position);
  w.Bool(style.click_to_capture);
  w.I32(static_cast<int>(style.hover_type));
  w.I32(static_cast<int>(style.antialias_mode));
  w.I32(static_cast<int>(style.preedit_type));
  w.WString(style.current_zhung_icon);
  w.WString(style.current_ascii_icon);
  w.WString(style.current_half_icon);
  w.WString(style.current_full_icon);
  w.WString(style.label_text_format);
  w.WString(style.mark_text);
  w.I32(static_cast<int>(style.layout_type));
  w.I32(static_cast<int>(style.align_type));
  w.Bool(style.vertical_text_left_to_right);
  w.Bool(style.vertical_text_with_wrap);
  w.Bool(style.vertical_right_to_left);
  w.I32(style.min_width);
  w.I32(style.max_width);
  w.I32(style.min_height);
  w.I32(style.max_height);
  w.I32(style.border);
  w.I32(style.margin_x);
  w.I32(style.margin_y);
  w.I32(style.spacing);
  w.I32(style.candidate_spacing);
  w.I32(style.hilite_spacing);
  w.I32(style.hilite_padding_x);
  w.I32(style.hilite_padding_y);
  w.I32(style.round_corner);
  w.I32(style.round_corner_ex);
  w.I32(style.shadow_radius);
  w.I32(style.shadow_offset_x);
  w.I32(style.shadow_offset_y);
  w.Bool(style.vertical_auto_reverse);
  w.I32(style.text_color);
  w.I32(style.candidate_text_color);
  w.I32(style.candidate_back_color);
  w.I32(style.candidate_shadow_color);
  w.I32(style.candidate_border_color);
  w.I32(style.label_text_color);
  w.I32(style.comment_text_color);
  w.I32(style.back_color);
  w.I32(style.shadow_color);
  w.I32(style.border_color);
  w.I32(style.hilited_text_color);
  w.I32(style.hilited_back_color);
  w.I32(style.hilited_shadow_color);
  w.I32(style.hilited_candidate_text_color);
  w.I32(style.hilited_candidate_back_color);
  w.I32(style.hilited_candidate_shadow_color);
  w.I32(style.hilited_candidate_border_color);
  w.I32(style.hilited_label_text_color);
  w.I32(style.hilited_comment_text_color);
  w.I32(style.hilited_mark_color);
  w.I32(style.prevpage_color);
  w.I32(style.nextpage_color);
  w.I32(style.client_caps);
  w.I32(style.baseline);
  w.I32(style.linespacing);
}

HWND CreateCallbackWindow(UI* ui) {
  HWND hwnd = CreateWindowExW(0, L"STATIC", L"HRimeUICallback", 0, 0, 0, 0, 0,
                              HWND_MESSAGE, nullptr, GetModuleHandleW(nullptr),
                              nullptr);
  if (!hwnd)
    return nullptr;
  SetWindowLongPtrW(hwnd, GWLP_WNDPROC,
                    reinterpret_cast<LONG_PTR>(&UiCallbackProc));
  SetWindowLongPtrW(hwnd, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(ui));
  return hwnd;
}

}  // namespace

LRESULT CALLBACK UiCallbackProc(HWND hwnd,
                                UINT msg,
                                WPARAM wParam,
                                LPARAM lParam) {
  if (msg == kCallbackMessage) {
    auto* ui = reinterpret_cast<UI*>(GetWindowLongPtrW(hwnd, GWLP_USERDATA));
    if (ui) {
      const int kind = static_cast<int>(wParam & 0xffff);
      const int value = static_cast<int>((wParam >> 16) & 0xffff);
      ui->HandleUiCallback(kind, value);
    }
    return 0;
  }
  return DefWindowProcW(hwnd, msg, wParam, lParam);
}

void OnHrimeUiCallback(void* userdata, int kind, int value) {
  static bool logged_callback = false;
  if (!logged_callback) {
    logged_callback = true;
    LogUi(L"callback(first) kind=%d value=%d", kind, value);
  }
  auto* ui = static_cast<UI*>(userdata);
  if (ui)
    ui->PostUiCallback(kind, value);
}

UI::UI() : handle_(nullptr), callback_hwnd_(nullptr), in_server_(false) {}

UI::~UI() {
  Destroy(true);
}

void UI::PostUiCallback(int kind, int value) {
  if (!callback_hwnd_)
    return;
  const WPARAM wparam =
      (static_cast<WPARAM>(value & 0xffff) << 16) | static_cast<WPARAM>(kind & 0xffff);
  PostMessageW(reinterpret_cast<HWND>(callback_hwnd_), kCallbackMessage, wparam,
               0);
}

void UI::HandleUiCallback(int kind, int value) {
  if (!_uiCallback)
    return;
  switch (kind) {
    case 0: {
      size_t index = static_cast<size_t>(value);
      _uiCallback(&index, nullptr, nullptr, nullptr);
      break;
    }
    case 1: {
      size_t index = static_cast<size_t>(value);
      _uiCallback(nullptr, &index, nullptr, nullptr);
      break;
    }
    case 2: {
      bool next = value != 0;
      _uiCallback(nullptr, nullptr, &next, nullptr);
      break;
    }
    case 3: {
      bool down = value != 0;
      _uiCallback(nullptr, nullptr, nullptr, &down);
      break;
    }
    default:
      break;
  }
}

void UI::PushState() {
  if (!handle_)
    return;
  UiApi& api = GetUiApi();
  if (!api.update)
    return;
  std::vector<unsigned char> bytes;
  WriteState(ctx_, status_, style_, bytes);
  api.update(handle_, bytes.data(), static_cast<unsigned int>(bytes.size()));
}

BOOL UI::IsCountingDown() const {
  if (!handle_)
    return FALSE;
  UiApi& api = GetUiApi();
  if (!api.is_counting_down)
    return FALSE;
  return api.is_counting_down(handle_) ? TRUE : FALSE;
}

BOOL UI::IsShown() const {
  if (!handle_)
    return FALSE;
  UiApi& api = GetUiApi();
  return api.is_shown ? (api.is_shown(handle_) ? TRUE : FALSE) : FALSE;
}

void UI::UpdateInputPosition(RECT const& rc) {
  if (!handle_)
    return;
  UiApi& api = GetUiApi();
  if (api.update_input_position)
    api.update_input_position(handle_, rc.left, rc.top, rc.right, rc.bottom);
}

void UI::Update(const Context& ctx, const Status& status) {
  ctx_ = ctx;
  status_ = status;
  if (style_.candidate_abbreviate_length > 0) {
    for (auto& c : ctx_.cinfo.candies) {
      if (c.str.length() > (size_t)style_.candidate_abbreviate_length) {
        c.str =
            c.str.substr(0, (size_t)style_.candidate_abbreviate_length - 1) +
            L"..." + c.str.substr(c.str.length() - 1);
      }
    }
  }
  PushState();
}

void UI::Refresh() {
  if (!handle_)
    return;
  PushState();
  UiApi& api = GetUiApi();
  if (api.refresh)
    api.refresh(handle_);
}

void UI::RepositionPreview() {
  if (!handle_)
    return;
  UiApi& api = GetUiApi();
  if (api.reposition_preview)
    api.reposition_preview(handle_);
}

void UI::SetPreviewAnchor(RECT const& rc) {
  if (!handle_)
    return;
  UiApi& api = GetUiApi();
  if (api.set_anchor)
    api.set_anchor(handle_, rc.left, rc.top, rc.right, rc.bottom);
}

void UI::ShowWithTimeout(size_t millisec) {
  if (!handle_)
    return;
  PushState();
  UiApi& api = GetUiApi();
  if (api.show_with_timeout)
    api.show_with_timeout(handle_, static_cast<unsigned long long>(millisec));
}

void UI::Show() {
  if (!handle_) {
    LogUi(L"show skipped: handle null");
    return;
  }
  static bool logged_show = false;
  if (!logged_show) {
    logged_show = true;
    LogUi(L"show(first)");
  }
  PushState();
  UiApi& api = GetUiApi();
  if (api.show)
    api.show(handle_);
  HWND h = api.hwnd ? reinterpret_cast<HWND>(api.hwnd(handle_)) : nullptr;
  LogUi(L"show call handle=%p hwnd=%p cands=%u vis32=%d", handle_, (void*)h,
        (unsigned)ctx_.cinfo.candies.size(), h ? (int)IsWindowVisible(h) : -1);
}

void UI::Hide() {
  if (!handle_)
    return;
  UiApi& api = GetUiApi();
  if (api.hide)
    api.hide(handle_);
}

void UI::Destroy(bool full) {
  if (!handle_)
    return;
  UiApi& api = GetUiApi();
  if (api.destroy)
    api.destroy(handle_, full ? 1 : 0);
  if (full) {
    handle_ = nullptr;
    if (callback_hwnd_) {
      DestroyWindow(reinterpret_cast<HWND>(callback_hwnd_));
      callback_hwnd_ = nullptr;
    }
  }
}

bool UI::Create(HWND parent, bool preview_mode) {
  UiApi& api = GetUiApi();
  if (!api.create || !api.update) {
    LogUi(L"create failed: ui api not loaded (module=%p create=%p update=%p)",
          (void*)api.module, (void*)api.create, (void*)api.update);
    return false;
  }
  if (handle_) {
    if (api.set_preview)
      api.set_preview(handle_, preview_mode ? 1 : 0);
    if (api.set_owner)
      api.set_owner(handle_, parent);
    PushState();
    return true;
  }
  if (!callback_hwnd_)
    callback_hwnd_ = CreateCallbackWindow(this);
  handle_ = api.create(parent, preview_mode ? 1 : 0);
  LogUi(L"create(preview=%d parent=%p) -> %p", preview_mode ? 1 : 0, (void*)parent,
        handle_);
  if (!handle_)
    return false;
  if (api.set_callback)
    api.set_callback(handle_, &OnHrimeUiCallback, this);
  PushState();
  return true;
}

bool UI::GetIsReposition() {
  if (!handle_)
    return false;
  UiApi& api = GetUiApi();
  return api.get_is_reposition ? api.get_is_reposition(handle_) != 0 : false;
}

HWND UI::hwnd() {
  if (!handle_)
    return nullptr;
  UiApi& api = GetUiApi();
  if (api.hwnd) {
    return reinterpret_cast<HWND>(api.hwnd(handle_));
  }
  return nullptr;
}

LRESULT CALLBACK ToolbarCallbackProc(HWND hwnd,
                                     UINT msg,
                                     WPARAM wParam,
                                     LPARAM lParam) {
  if (msg == kToolbarCallbackMessage) {
    auto* tb = reinterpret_cast<Toolbar*>(GetWindowLongPtrW(hwnd, GWLP_USERDATA));
    if (tb && tb->_callback)
      tb->_callback(static_cast<int>(wParam));
    return 0;
  }
  return DefWindowProcW(hwnd, msg, wParam, lParam);
}

void OnHrimeToolbarCallback(void* userdata, int kind, int value) {
  (void)value;
  auto* tb = static_cast<Toolbar*>(userdata);
  if (tb)
    tb->PostAction(kind);
}

Toolbar::Toolbar()
    : handle_(nullptr),
      callback_hwnd_(nullptr),
      visible_(false),
      ascii_mode_(false),
      ascii_punct_(false),
      full_shape_(false),
      has_state_(false) {}

Toolbar::~Toolbar() {
  Destroy();
}

void Toolbar::PostAction(int action) {
  if (!callback_hwnd_)
    return;
  PostMessageW(reinterpret_cast<HWND>(callback_hwnd_), kToolbarCallbackMessage,
               static_cast<WPARAM>(action), 0);
}

void Toolbar::PushState() {
  if (!handle_)
    return;
  UiApi& api = GetUiApi();
  if (!api.toolbar_update)
    return;
  api.toolbar_update(handle_, ascii_mode_ ? 1 : 0, ascii_punct_ ? 1 : 0,
                     full_shape_ ? 1 : 0, style_.back_color, style_.text_color,
                     style_.hilited_candidate_back_color, style_.border_color);
}

bool Toolbar::Create() {
  UiApi& api = GetUiApi();
  if (!api.toolbar_create || !api.toolbar_update || !api.toolbar_show ||
      !api.toolbar_hide) {
    LogUi(L"toolbar create skipped: toolbar exports missing (module=%p)",
          (void*)api.module);
    return false;
  }
  if (handle_)
    return true;
  if (!callback_hwnd_) {
    callback_hwnd_ = CreateWindowExW(0, L"STATIC", L"HRimeToolbarCallback", 0, 0,
                                     0, 0, 0, HWND_MESSAGE, nullptr,
                                     GetModuleHandleW(nullptr), nullptr);
    if (!callback_hwnd_) {
      LogUi(L"toolbar callback window create failed gle=%lu", GetLastError());
      return false;
    }
    SetWindowLongPtrW(callback_hwnd_, GWLP_WNDPROC,
                      reinterpret_cast<LONG_PTR>(&ToolbarCallbackProc));
    SetWindowLongPtrW(callback_hwnd_, GWLP_USERDATA,
                      reinterpret_cast<LONG_PTR>(this));
  }
  handle_ = api.toolbar_create();
  LogUi(L"toolbar create handle=%p", handle_);
  if (!handle_)
    return false;
  if (api.toolbar_set_callback)
    api.toolbar_set_callback(handle_, &OnHrimeToolbarCallback, this);
  PushState();
  has_state_ = true;
  return true;
}

void Toolbar::Destroy() {
  if (handle_) {
    UiApi& api = GetUiApi();
    if (api.toolbar_destroy)
      api.toolbar_destroy(handle_);
    handle_ = nullptr;
  }
  visible_ = false;
  has_state_ = false;
  if (callback_hwnd_) {
    DestroyWindow(reinterpret_cast<HWND>(callback_hwnd_));
    callback_hwnd_ = nullptr;
  }
}

void Toolbar::Show() {
  if (!handle_) {
    if (!Create())
      return;
  }
  if (visible_)
    return;
  PushState();
  UiApi& api = GetUiApi();
  if (api.toolbar_show)
    api.toolbar_show(handle_);
  visible_ = true;
  LogUi(L"toolbar show requested");
}

void Toolbar::Hide() {
  if (!handle_ || !visible_)
    return;
  UiApi& api = GetUiApi();
  if (api.toolbar_hide)
    api.toolbar_hide(handle_);
  visible_ = false;
}

void Toolbar::Update(bool ascii_mode,
                     bool ascii_punct,
                     bool full_shape,
                     const UIStyle& style) {
  bool changed = !has_state_ || ascii_mode_ != ascii_mode ||
                 ascii_punct_ != ascii_punct || full_shape_ != full_shape ||
                 style_.back_color != style.back_color ||
                 style_.text_color != style.text_color ||
                 style_.hilited_candidate_back_color !=
                     style.hilited_candidate_back_color ||
                 style_.border_color != style.border_color;
  ascii_mode_ = ascii_mode;
  ascii_punct_ = ascii_punct;
  full_shape_ = full_shape;
  style_ = style;
  if (changed && handle_) {
    PushState();
    has_state_ = true;
  }
}
}  // namespace hrime
