#pragma once
#include <HRimeIPCData.h>
#include <functional>
#include <memory>
#include <string>
#include <windows.h>
#include <wrl.h>

namespace hrime {
using namespace Microsoft::WRL;

template <typename T>
using an = std::shared_ptr<T>;
template <typename T>
using the = std::unique_ptr<T>;
typedef std::function<
    void(size_t* const, size_t* const, bool* const, bool* const)>
    UICallbackFunc;

enum ClientCapabilities {
  INLINE_PREEDIT_CAPABLE = 1,
};

// 候选窗本体迁到了 Rust + CPUI 的 `hrime_ui.dll`（源码在 rust/crates/
// hrime-ui），这里只保留薄胶水：把调用转发给 DLL，并把 DLL 线程里的鼠标
// 回调经消息窗口转回创建 UI 的线程。两个回调相关的函数是给 cpp 里的消息
// 窗口过程与 Rust 回调 thunk 用的。
LRESULT CALLBACK UiCallbackProc(HWND hwnd,
                                UINT msg,
                                WPARAM wParam,
                                LPARAM lParam);
void OnHrimeUiCallback(void* userdata, int kind, int value);
LRESULT CALLBACK ToolbarCallbackProc(HWND hwnd,
                                     UINT msg,
                                     WPARAM wParam,
                                     LPARAM lParam);
void OnHrimeToolbarCallback(void* userdata, int kind, int value);

class UI {
 public:
  UI();
  virtual ~UI();
  // 创建输入法界面
  bool Create(HWND parent, bool preview_mode = false);
  // 销毁界面
  void Destroy(bool full = false);
  // 界面显隐
  void Show();
  void Hide();
  void ShowWithTimeout(size_t millisec);
  BOOL IsCountingDown() const;
  BOOL IsShown() const;
  // 重绘界面
  void Refresh();
  // Reattach an undragged preview window to its parent dialog.
  void RepositionPreview();
  // Anchor the preview window inside a screen rectangle of the host dialog.
  void SetPreviewAnchor(RECT const& rc);
  // 置输入焦点位置（光标跟随时移动候选窗）但不重绘
  void UpdateInputPosition(RECT const& rc);
  // 更新界面显示内容
  void Update(Context const& ctx, Status const& status);
  Context& ctx() { return ctx_; }
  Status& status() { return status_; }
  UIStyle& style() { return style_; }
  UIStyle& ostyle() { return ostyle_; }
  bool GetIsReposition();
  UICallbackFunc& uiCallback() { return _uiCallback; }
  // compatibility shim for existing call sites
  void SetUICallBack(const UICallbackFunc& func) { _uiCallback = func; }
  void SetCallback(const UICallbackFunc& func) { _uiCallback = func; }
  bool& InServer() { return in_server_; }
  HWND hwnd();

 private:
  friend LRESULT CALLBACK UiCallbackProc(HWND hwnd,
                                         UINT msg,
                                         WPARAM wParam,
                                         LPARAM lParam);
  friend void OnHrimeUiCallback(void* userdata, int kind, int value);
  void PushState();
  void PostUiCallback(int kind, int value);
  void HandleUiCallback(int kind, int value);

  void* handle_;
  void* callback_hwnd_;
  Context ctx_;
  Status status_;
  UIStyle style_;
  UIStyle ostyle_;
  bool in_server_;
  UICallbackFunc _uiCallback;
};

// PE / 手动开启的悬浮工具栏薄胶水：运行在 `hrime_ui.dll` 自己的窗口线程上，
// 按钮点击经消息窗口 PostMessage 转回调用方（TSF）线程执行。
class Toolbar {
 public:
  Toolbar();
  ~Toolbar();

  bool Create();
  void Destroy();
  void Show();
  void Hide();
  void SetCallback(const std::function<void(int)>& cb) { _callback = cb; }
  void Update(bool ascii_mode, bool ascii_punct, bool full_shape,
              const UIStyle& style);

 private:
  friend LRESULT CALLBACK ToolbarCallbackProc(HWND hwnd,
                                              UINT msg,
                                              WPARAM wParam,
                                              LPARAM lParam);
  friend void OnHrimeToolbarCallback(void* userdata, int kind, int value);
  void PostAction(int action);
  void PushState();

  void* handle_;
  HWND callback_hwnd_;
  bool visible_;
  bool ascii_mode_;
  bool ascii_punct_;
  bool full_shape_;
  bool has_state_;
  UIStyle style_;
  std::function<void(int)> _callback;
};
}  // namespace hrime
