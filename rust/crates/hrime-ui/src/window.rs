//! CPUI 候选窗窗口、交互与绘制。

use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use cpui::{
    App, AppControl, Color, Font, FontSet, FontSpec, FontWeight, FontWeights, Options, Painter, Rect,
    Ui, Waker, Window,
};
use hrime_ipc::model::HoverType;

use crate::layout::{self, LayoutPlan};
use crate::protocol::Snapshot;

/// C 回调种类：0 选词，1 悬停，2 翻页（value 是 C++ 的 `nextPage` 布尔），
/// 3 滚轮（value 是 C++ 的 `scroll_down` 布尔）。
pub const CB_SELECT: i32 = 0;
pub const CB_HOVER: i32 = 1;
pub const CB_PAGE: i32 = 2;
pub const CB_SCROLL: i32 = 3;

/// 回调函数指针与 userdata，都以整数保存以便跨线程共享。
#[derive(Clone, Copy)]
struct Callback {
    func: usize,
    data: usize,
}

pub struct Inner {
    pub snapshot: Option<Snapshot>,
    pub visible: bool,
    pub deadline: Option<Instant>,
    /// 光标矩形（屏幕物理像素：left, top, right, bottom）。
    pub input_phys: Option<[i32; 4]>,
    /// 预览窗锚点矩形（屏幕物理像素）。
    pub preview_anchor: Option<[i32; 4]>,
    pub preview: bool,
    pub closed: bool,
    /// 最近一次已知的屏幕缩放（物理/逻辑）。
    pub scale: f32,
    pub reposition: bool,
    pub force_reposition: bool,
    callback: Option<Callback>,
}

pub struct Shared {
    pub inner: Mutex<Inner>,
    waker: Mutex<Option<Waker>>,
    /// CPUI 窗口创建后的原生 HWND（`hrime_ui_hwnd` 读取）。
    pub hwnd: AtomicIsize,
    /// 所属窗口（旧 C++ `Create(parent, ...)` 把宿主活动窗口当 owner）。
    pub owner: AtomicIsize,
}

impl Shared {
    fn new(preview: bool, owner: isize) -> Self {
        Self {
            inner: Mutex::new(Inner {
                snapshot: None,
                visible: false,
                deadline: None,
                input_phys: None,
                preview_anchor: None,
                preview,
                closed: false,
                scale: 0.0,
                reposition: false,
                force_reposition: false,
                callback: None,
            }),
            waker: Mutex::new(None),
            hwnd: AtomicIsize::new(0),
            owner: AtomicIsize::new(owner),
        }
    }

    pub fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    pub fn wake(&self) {
        let waker = match self.waker.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    pub fn set_callback(&self, func: usize, data: usize) {
        self.lock().callback = if func != 0 {
            Some(Callback { func, data })
        } else {
            None
        };
    }

    fn emit(&self, kind: i32, value: i32) {
        let callback = self.lock().callback;
        if let Some(Callback { func, data }) = callback {
            let func: extern "C" fn(*mut std::ffi::c_void, i32, i32) =
                unsafe { std::mem::transmute(func) };
            func(data as *mut std::ffi::c_void, kind, value);
        }
    }
}

/// FFI 句柄：共享状态 + 窗口线程。
pub struct UiHandle {
    pub shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// 内嵌兜底字体（复用设置页的 MiSans 子集，纯内存映射，不依赖系统字体目录）。
pub(crate) const EMBEDDED_FALLBACK_FONT: &[u8] =
    include_bytes!("../../hrime-deployer/assets/MiSans-Medium.ttf");

/// 候选窗字体栈：优先微软雅黑（名称 + 文件路径），并以宋体路径、内嵌字节字体兜底。
///
/// CPUI 默认 `FontSet` 的 `ui` 候选只有 `segoeui.ttf`，`mono` 只有 `CascadiaMono.ttf`/`consola.ttf`
/// （`msyh.ttc` 仅在 fallbacks 里，不参与主字体挑选）。WinPE 精简掉 `segoeui.ttf`/`consola.ttf`
/// 后 `Fonts::load` 直接返回 `Err(NoFont)`，`cpui::run` 在窗口 `create()` 阶段失败退出，候选窗
/// 原生窗口根本建不出来（`hwnd` 恒为 0）。这里补上雅黑/宋体 `Path` 候选（按路径直开，不依赖
/// 注册表索引）和 `FontSpec::Bytes` 保底，保证精简 PE 下 `ui` 槽必有可用主字体。
pub(crate) fn candidate_font_set() -> FontSet {
    let fonts_dir = std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("windir"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("Fonts");
    let mut fonts = FontSet::default();
    fonts.ui = vec![
        FontSpec::Name("Microsoft YaHei".to_string()),
        FontSpec::Path(fonts_dir.join("msyh.ttc")),
        FontSpec::Path(fonts_dir.join("msyh.ttf")),
        FontSpec::Path(fonts_dir.join("simsun.ttc")),
        FontSpec::Bytes(EMBEDDED_FALLBACK_FONT),
    ];
    fonts.mono = vec![
        FontSpec::Name("Consolas".to_string()),
        FontSpec::Path(fonts_dir.join("consola.ttf")),
        FontSpec::Bytes(EMBEDDED_FALLBACK_FONT),
    ];
    fonts.weights = FontWeights::uniform(FontWeight::NORMAL);
    fonts.cjk_language = Some("zh-CN".to_string());
    fonts
}

fn candidate_window_options(owner: isize, offscreen_origin: bool) -> Options {
    let mut options = Options::new("HRime Candidate")
        .size(2.0, 2.0)
        .resizable(false)
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .focused(false)
        .skip_taskbar(true)
        .visible(false)
        .fonts(candidate_font_set());
    if offscreen_origin {
        options = options.position(-10000.0, -10000.0);
    }
    // 建窗时直接传 Win32 owner（CreateWindowEx 的 hWndParent 对 WS_POPUP 即 owner），
    // 避免事后跨线程 SetWindowLongPtr(GWLP_HWNDPARENT) 在 SearchApp 中报 gle=87 失败。
    // owner=0（重试兜底）时传 0 保持 winit POPUP 标志。
    options.owner_window(owner)
}

fn run_ui_loop(shared: Arc<Shared>, owner: isize, offscreen_origin: bool) -> Result<(), String> {
    let app = UiApp::new(shared);
    let options = candidate_window_options(owner, offscreen_origin);
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| cpui::run(options, app))) {
        Ok(result) => result.map_err(|e| format!("{e}")),
        Err(payload) => {
            let msg = if let Some(s) = payload.downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = payload.downcast_ref::<String>() {
                s.clone()
            } else {
                "non-string panic payload".to_string()
            };
            Err(format!("thread panicked: {msg}"))
        }
    }
}

impl UiHandle {
    pub fn spawn(preview: bool, owner: isize) -> Box<Self> {
        let shared = Arc::new(Shared::new(preview, owner));
        let thread_shared = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("hrime-ui".to_string())
            .spawn(move || {
                crate::log_ui(&format!(
                    "ui thread started owner=0x{:x} preview={}",
                    owner as usize, preview
                ));
                match run_ui_loop(Arc::clone(&thread_shared), owner, true) {
                    Ok(()) => crate::log_ui("ui event loop exited normally"),
                    Err(first_err) => {
                        crate::log_ui(&format!(
                            "ui event loop failed ({first_err}), retrying without owner/position"
                        ));
                        match run_ui_loop(Arc::clone(&thread_shared), 0, false) {
                            Ok(()) => crate::log_ui("ui retry event loop exited normally"),
                            Err(second_err) => {
                                crate::log_ui(&format!("ui retry event loop failed ({second_err})"));
                            }
                        }
                    }
                }
            });
        match thread {
            Ok(thread) => Box::new(Self {
                shared,
                thread: Some(thread),
            }),
            Err(_) => Box::new(Self {
                shared,
                thread: None,
            }),
        }
    }

    /// `full=false` 只隐藏窗口（保留线程与窗口，下次 `Create` 还能用）；
    /// `full=true` 退出事件循环并回收线程。
    pub fn destroy(&mut self, full: bool) {
        if full {
            {
                let mut inner = self.shared.lock();
                inner.closed = true;
                inner.visible = false;
            }
            self.shared.wake();
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        } else {
            {
                let mut inner = self.shared.lock();
                inner.visible = false;
                inner.deadline = None;
            }
            self.shared.wake();
        }
    }
}

impl Drop for UiHandle {
    fn drop(&mut self) {
        self.destroy(true);
    }
}

struct UiApp {
    shared: Arc<Shared>,
    shown: bool,
    hwnd_ready: bool,
    native_hwnd: isize,
    hover_local: Option<usize>,
    last_pointer: Option<(f32, f32)>,
    pressed_item: Option<usize>,
    logged_show: bool,
    last_win_check: Option<Instant>,
    last_canvas: Option<(u32, u32)>,
    last_want_pos: Option<(i32, i32)>,
    last_sent_logical: Option<(i32, i32)>,
    last_dbg_info: (Option<[i32; 4]>, usize, bool),
    #[cfg(windows)]
    attached_owner_tid: u32,
    #[cfg(windows)]
    last_owner_try: Option<(isize, Instant)>,
}

impl UiApp {
    fn new(shared: Arc<Shared>) -> Self {
        Self {
            shared,
            shown: false,
            hwnd_ready: false,
            native_hwnd: 0,
            hover_local: None,
            last_pointer: None,
            pressed_item: None,
            logged_show: false,
            last_win_check: None,
            last_canvas: None,
            last_want_pos: None,
            last_sent_logical: None,
            last_dbg_info: (None, 0, false),
            #[cfg(windows)]
            attached_owner_tid: 0,
            #[cfg(windows)]
            last_owner_try: None,
        }
    }
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy)]
struct WinRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[cfg(windows)]
#[repr(C)]
struct WinPoint {
    x: i32,
    y: i32,
}

#[cfg(windows)]
#[repr(C)]
struct MonitorInfo {
    cb_size: u32,
    rc_monitor: WinRect,
    rc_work: WinRect,
    dw_flags: u32,
}

#[cfg(windows)]
#[link(name = "user32")]
unsafe extern "system" {
    fn IsWindow(hwnd: *mut std::ffi::c_void) -> i32;
    fn IsWindowVisible(hwnd: *mut std::ffi::c_void) -> i32;
    fn GetAncestor(hwnd: *mut std::ffi::c_void, flags: u32) -> *mut std::ffi::c_void;
    fn GetWindowRect(hwnd: *mut std::ffi::c_void, rect: *mut WinRect) -> i32;
    fn MonitorFromPoint(point: WinPoint, flags: u32) -> *mut std::ffi::c_void;
    fn GetMonitorInfoW(monitor: *mut std::ffi::c_void, info: *mut MonitorInfo) -> i32;
    fn GetWindowLongW(hwnd: *mut std::ffi::c_void, index: i32) -> i32;
    fn GetTopWindow(hwnd: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    fn GetWindow(hwnd: *mut std::ffi::c_void, cmd: u32) -> *mut std::ffi::c_void;
    fn GetWindowThreadProcessId(hwnd: *mut std::ffi::c_void, pid: *mut u32) -> u32;
    fn GetClassNameW(hwnd: *mut std::ffi::c_void, buf: *mut u16, max: i32) -> i32;
    fn SetWindowLongW(hwnd: *mut std::ffi::c_void, index: i32, value: i32) -> i32;
    fn GetWindowLongPtrW(hwnd: *mut std::ffi::c_void, index: i32) -> isize;
    fn SetWindowLongPtrW(hwnd: *mut std::ffi::c_void, index: i32, value: isize) -> isize;
    fn AttachThreadInput(id_attach: u32, id_attach_to: u32, f_attach: i32) -> i32;
    fn SetWindowPos(
        hwnd: *mut std::ffi::c_void,
        insert_after: *mut std::ffi::c_void,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> i32;
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLastError() -> u32;
    fn SetLastError(err: u32);
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
    fn CloseHandle(h: *mut std::ffi::c_void) -> i32;
    fn QueryFullProcessImageNameW(
        process: *mut std::ffi::c_void,
        flags: u32,
        buf: *mut u16,
        size: *mut u32,
    ) -> i32;
}

#[cfg(windows)]
fn proc_basename(pid: u32) -> String {
    if pid == 0 {
        return String::new();
    }
    unsafe {
        // PROCESS_QUERY_LIMITED_INFORMATION = 0x1000
        let h = OpenProcess(0x1000, 0, pid);
        if h.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 260];
        let mut size = 260u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut size);
        CloseHandle(h);
        if ok == 0 || size == 0 {
            return String::new();
        }
        let path = String::from_utf16_lossy(&buf[..size as usize]);
        path.rsplit('\\').next().unwrap_or(&path).to_string()
    }
}

/// 返回从 Z 序顶端到我们窗口之间、矩形与我们相交的可见窗口（最多 4 个），
/// 带类名与进程名，用来直接定位是谁盖住了候选窗。
#[cfg(windows)]
fn windows_above_us(
    me: *mut std::ffi::c_void,
    mr: &WinRect,
) -> (usize, String) {
    unsafe {
        let mut cur = GetTopWindow(std::ptr::null_mut());
        let mut count_above = 0usize;
        let mut list = String::new();
        let mut steps = 0;
        while !cur.is_null() && cur != me && steps < 512 {
            steps += 1;
            if IsWindowVisible(cur) != 0 {
                let mut r = WinRect { left: 0, top: 0, right: 0, bottom: 0 };
                if GetWindowRect(cur, &mut r) != 0
                    && r.left < mr.right
                    && r.right > mr.left
                    && r.top < mr.bottom
                    && r.bottom > mr.top
                {
                    count_above += 1;
                    if count_above <= 4 {
                        let mut pid: u32 = 0;
                        GetWindowThreadProcessId(cur, &mut pid);
                        let ex = GetWindowLongW(cur, -20) as u32; // GWL_EXSTYLE
                        let mut cls = [0u16; 64];
                        let cn = GetClassNameW(cur, cls.as_mut_ptr(), 64);
                        let cls_s = if cn > 0 {
                            String::from_utf16_lossy(&cls[..cn as usize])
                        } else {
                            String::new()
                        };
                        if !list.is_empty() {
                            list.push(',');
                        }
                        list.push_str(&format!(
                            "0x{:x}/pid{}:{}/cls={}/ex{:x}({},{},{},{})",
                            cur as usize,
                            pid,
                            proc_basename(pid),
                            cls_s,
                            ex,
                            r.left,
                            r.top,
                            r.right,
                            r.bottom
                        ));
                    }
                }
            }
            cur = GetWindow(cur, 2); // GW_HWNDNEXT
        }
        (count_above, list)
    }
}

#[cfg(windows)]
#[link(name = "shcore")]
unsafe extern "system" {
    fn GetScaleFactorForMonitor(monitor: *mut std::ffi::c_void, scale: *mut i32) -> i32;
}

/// `GA_ROOT`：取窗口的顶层祖先。
#[cfg(windows)]
const GA_ROOT: u32 = 2;

/// 把 owner 规整成顶层且可见的祖先窗口。
///
/// TSF 交来的 `GetWnd` 可能是 Explorer 搜索框这种子窗口、甚至是隐藏的辅助
/// 窗口；直接把它设成 owner 会让候选窗随隐藏的 owner 一起不显示。统一换成
/// 顶层可见窗口，owner 自己不可见时就退回无 owner（候选窗仍按 topmost 显示）。
#[cfg(windows)]
fn normalize_owner(owner: isize) -> isize {
    if owner == 0 {
        return 0;
    }
    unsafe {
        if IsWindow(owner as *mut std::ffi::c_void) == 0 {
            return 0;
        }
        let root = GetAncestor(owner as *mut std::ffi::c_void, GA_ROOT);
        let target = if root.is_null() { owner } else { root as isize };
        if IsWindowVisible(target as *mut std::ffi::c_void) == 0 {
            return 0;
        }
        target
    }
}

/// 还没有收到光标矩形时的兜底位置：贴着 owner 顶层窗口左上角。
#[cfg(windows)]
fn owner_fallback_cursor(owner: isize) -> Option<[i32; 4]> {
    let root = normalize_owner(owner);
    if root == 0 {
        return None;
    }
    unsafe {
        let mut rect = WinRect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetWindowRect(root as *mut std::ffi::c_void, &mut rect) == 0 {
            return None;
        }
        let left = rect.left + 24;
        let top = rect.top + 24;
        Some([left, top, left + 2, top + 24])
    }
}

#[cfg(windows)]
fn fallback_cursor(owner: isize) -> Option<[i32; 4]> {
    owner_fallback_cursor(owner)
}

#[cfg(not(windows))]
fn fallback_cursor(_owner: isize) -> Option<[i32; 4]> {
    None
}

#[cfg(windows)]
fn root_of(owner: isize) -> isize {
    normalize_owner(owner)
}

#[cfg(not(windows))]
fn root_of(_owner: isize) -> isize {
    0
}

/// 物理坐标点的显示器信息：工作区（物理像素）与缩放倍率。
#[cfg(windows)]
fn physical_monitor_at(x: i32, y: i32, fallback_scale: f32) -> Option<(WinRect, f32)> {
    const MONITOR_DEFAULTTONEAREST: u32 = 2;
    unsafe {
        let mon = MonitorFromPoint(WinPoint { x, y }, MONITOR_DEFAULTTONEAREST);
        if mon.is_null() {
            return None;
        }
        let mut info = MonitorInfo {
            cb_size: std::mem::size_of::<MonitorInfo>() as u32,
            rc_monitor: WinRect { left: 0, top: 0, right: 0, bottom: 0 },
            rc_work: WinRect { left: 0, top: 0, right: 0, bottom: 0 },
            dw_flags: 0,
        };
        if GetMonitorInfoW(mon, &mut info) == 0 {
            return None;
        }
        let mut scale_pct: i32 = 0;
        let scale = if GetScaleFactorForMonitor(mon, &mut scale_pct) == 0 && scale_pct > 0 {
            scale_pct as f32 / 100.0
        } else if fallback_scale > 0.0 {
            fallback_scale
        } else {
            1.0
        };
        Some((info.rc_work, scale))
    }
}

#[cfg(windows)]
#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(
        hwnd: *mut std::ffi::c_void,
        attribute: u32,
        value: *const std::ffi::c_void,
        size: u32,
    ) -> i32;
}

#[cfg(windows)]
#[link(name = "comctl32")]
unsafe extern "system" {
    fn SetWindowSubclass(
        hwnd: *mut std::ffi::c_void,
        callback: Option<
            unsafe extern "system" fn(*mut std::ffi::c_void, u32, usize, isize, usize, usize) -> isize,
        >,
        subclass_id: usize,
        data: usize,
    ) -> i32;
    fn DefSubclassProc(
        hwnd: *mut std::ffi::c_void,
        msg: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize;
}

#[cfg(windows)]
unsafe extern "system" fn no_erase_subclass(
    hwnd: *mut std::ffi::c_void,
    msg: u32,
    wparam: usize,
    lparam: isize,
    _subclass_id: usize,
    _data: usize,
) -> isize {
    // WM_ERASEBKGND：分层窗口位图只由 UpdateLayeredWindow 提交，禁止系统擦背景色，
    // 避免样式/可见性切换瞬间以非分层方式擦出黑底造成黑闪。
    if msg == 0x0014 {
        return 1;
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// 关掉窗口的 DWM 过渡动画：候选窗只是跟着光标出现/消失，不需要淡入淡出。
/// 在窗口第一次显示前调用（TSF 输入里每次显示都做动画会很碍眼）。
#[cfg(windows)]
fn disable_dwm_transitions(hwnd: isize) {
    const DWMWA_TRANSITIONS_FORCEDISABLED: u32 = 3;
    let disabled: i32 = 1;
    unsafe {
        DwmSetWindowAttribute(
            hwnd as *mut std::ffi::c_void,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            std::ptr::addr_of!(disabled).cast(),
            std::mem::size_of::<i32>() as u32,
        );
    }
}

impl App for UiApp {
    fn update(&mut self, app: &mut AppControl<'_>) {
        // 锁只在读取状态的小块内持有，show/hide 由 CPUI 在自身循环里按序处理。
        {
            let mut slot = match self.shared.waker.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            *slot = Some(app.waker());
        }
        let inner = self.shared.lock();
        if inner.closed {
            drop(inner);
            app.quit();
            return;
        }
        let now = Instant::now();
        let mut visible = inner.visible;
        if visible && inner.deadline.is_some_and(|deadline| now >= deadline) {
            visible = false;
        }
        // 空上下文或纯内联无候选时没有可绘内容：即使 TSF 焦点回调又触发 Show，
        // 也保持原生窗口隐藏，绝不把只剩阴影边距的空壳窗口亮出来（黑框根因之一）。
        if visible && inner.snapshot.as_ref().is_none_or(|s| !snapshot_should_draw(s)) {
            visible = false;
        }
        #[cfg(windows)]
        if !visible && self.attached_owner_tid != 0 && self.native_hwnd != 0 {
            let wnd_tid = unsafe {
                GetWindowThreadProcessId(
                    self.native_hwnd as *mut std::ffi::c_void,
                    std::ptr::null_mut(),
                )
            };
            if wnd_tid != 0 {
                unsafe { AttachThreadInput(wnd_tid, self.attached_owner_tid, 0) };
            }
            self.attached_owner_tid = 0;
        }
        if visible != inner.visible {
            drop(inner);
            {
                let mut inner = self.shared.lock();
                inner.visible = false;
                inner.deadline = None;
            }
            if self.shown {
                app.hide_window(Window::MAIN);
                self.shown = false;
            }
            self.logged_show = false;
            return;
        }
        if visible && !self.shown {
            app.show_window(Window::MAIN);
            self.shown = true;
        } else if !visible && self.shown {
            app.hide_window(Window::MAIN);
            self.shown = false;
            self.logged_show = false;
        }
    }

    fn ui(&mut self, ui: &mut Ui<'_>) {
        if !self.hwnd_ready {
            if let Ok(handle) = ui.window_handle() {
                if let RawWindowHandle::Win32(win32) = handle.as_raw() {
                    let hwnd = win32.hwnd.get();
                    self.native_hwnd = hwnd;
                    self.shared.hwnd.store(hwnd, Ordering::SeqCst);
                    crate::log_ui(&format!("ui hwnd ready 0x{:x}", hwnd as usize));
                    #[cfg(windows)]
                    {
                        disable_dwm_transitions(hwnd);
                        unsafe {
                            SetWindowSubclass(
                                hwnd as *mut std::ffi::c_void,
                                Some(no_erase_subclass),
                                0x4852_494d,
                                0,
                            );
                        }
                    }
                    self.hwnd_ready = true;
                }
            }
        }
        let owner = self.shared.owner.load(Ordering::SeqCst);
        let (snapshot, input_phys, preview, anchor, deadline, force_reposition, scale_hint) = {
            let inner = self.shared.lock();
            if !inner.visible {
                return;
            }
            (
                inner.snapshot.clone(),
                inner.input_phys,
                inner.preview,
                inner.preview_anchor,
                inner.deadline,
                inner.force_reposition,
                inner.scale,
            )
        };
        let Some(snapshot) = snapshot else {
            return;
        };
        let style = snapshot.style.clone();

        // 先量字宽再排版；`font_system()` 的借用在本块结束后释放。
        let plan = {
            let fs = ui.font_system();
            let measure = |size: f32, text: &str| fs.measure(Font::ui(size.max(8.0)), text);
            layout::compute(&snapshot.context, &style, &measure)
        };
        let plan_w = plan.window_w;
        let plan_h = plan.window_h;

        // 全程在物理屏幕像素下计算位置与尺寸；排版结果 plan_w/plan_h 是 96DPI
        // 逻辑像素，乘目标显示器缩放得到物理像素。
        let fallback_scale = ui
            .window_monitor()
            .map(|monitor| monitor.scale)
            .filter(|scale| *scale > 0.0)
            .unwrap_or(if scale_hint > 0.0 { scale_hint } else { 1.0 });
        let cursor_phys = input_phys.or_else(|| {
            if preview {
                None
            } else {
                fallback_cursor(owner)
            }
        });
        let target_rect = if preview { anchor.or(cursor_phys) } else { cursor_phys };
        let (want_x, want_y, phys_w, phys_h, reposition, pos_scale) = {
            let probe = target_rect.map_or((0, 0), |r| ((r[0] + r[2]) / 2, (r[1] + r[3]) / 2));
            let (work, scale) = match physical_monitor_at(probe.0, probe.1, fallback_scale) {
                Some((work, scale)) => (work, scale),
                None => (
                    WinRect { left: 0, top: 0, right: 1920, bottom: 1040 },
                    fallback_scale.max(0.1),
                ),
            };
            let pw = (plan_w * scale).round().max(1.0) as i32;
            let ph = (plan_h * scale).round().max(1.0) as i32;
            let mut wx = work.left;
            let mut wy = work.top;
            let mut flipped = false;
            if let Some(rect) = target_rect {
                let (l, t, r, b) = (rect[0], rect[1], rect[2], rect[3]);
                if preview {
                    wx = (l + r) / 2 - pw / 2;
                    wy = (t + b) / 2 - ph / 2;
                } else {
                    wx = l;
                    wy = b;
                    if wy + ph > work.bottom {
                        wy = t - ph;
                        flipped = true;
                    }
                }
            }
            if wx + pw > work.right {
                wx = work.right - pw;
            }
            if wx < work.left {
                wx = work.left;
            }
            if wy + ph > work.bottom {
                wy = work.bottom - ph;
            }
            if wy < work.top {
                wy = work.top;
            }
            (wx, wy, pw, ph, flipped, scale)
        };

        if !self.logged_show {
            self.logged_show = true;
            let preedit_len = snapshot.context.preedit.str_.chars().count();
            crate::log_ui(&format!(
                "show owner=0x{:x} root=0x{:x} cursor_phys={:?} pos=({},{}) size=({},{}) cands={} preedit_chars={} inline={}",
                owner as usize,
                root_of(owner) as usize,
                input_phys,
                want_x,
                want_y,
                phys_w,
                phys_h,
                plan.items.len(),
                preedit_len,
                layout::is_inline_preedit(&style)
            ));
        }
        // 交给 CPUI 原生机制改尺寸和位置（在 ctx.draw 之后、View::show 显示窗口之前应用）。
        // 仅在尺寸/位置实际变化时才请求：无变化也反复 set_window_size 会让 CPUI 每帧走
        // request_inner_size → resize()，清掉已提交的分层位图（Layered.drawn=false），
        // 造成窗口透明空白。最终的物理坐标置顶与位置校准放在 after_frame（落位后）执行。
        let canvas_w = plan_w.ceil().max(1.0);
        let canvas_h = plan_h.ceil().max(1.0);
        let canvas_px = (canvas_w as u32, canvas_h as u32);
        if self.last_canvas != Some(canvas_px) {
            self.last_canvas = Some(canvas_px);
            ui.set_window_size(canvas_w, canvas_h);
        }
        self.last_want_pos = Some((want_x, want_y));
        let sent_key = (want_x, want_y);
        if self.last_sent_logical != Some(sent_key) {
            self.last_sent_logical = Some(sent_key);
            let pos_s = pos_scale.max(0.1);
            ui.set_window_position(want_x as f32 / pos_s, want_y as f32 / pos_s);
        }
        self.last_dbg_info = (input_phys, plan.items.len(), snapshot.status.composing);
        // 搜索面板有时会在输入过程中短暂抬升自己的置顶顺序；可见期间低频自检并重置顶，
        // 一旦压住能自动浮回最上层（不可见时不会走到这里）。
        ui.request_repaint_after(std::time::Duration::from_millis(250));
        {
            let mut inner = self.shared.lock();
            inner.reposition = reposition;
            if force_reposition {
                inner.force_reposition = false;
            }
        }

        // 输入：悬停、点击选词、点分页、滚轮翻页。
        let pointer = ui.input().pointer;
        let pressed = ui.input().pressed;
        let released = ui.input().released;
        let scroll = ui.input().scroll;
        let hover_type = style.hover_type;
        let pointer_logical = pointer;

        let hit_item = pointer_logical.and_then(|(x, y)| {
            plan.items
                .iter()
                .position(|item| item.rect.contains(x, y))
        });
        if pointer_logical != self.last_pointer && !preview {
            self.last_pointer = pointer_logical;
            match hover_type {
                HoverType::HILITE => {
                    if let Some(index) = hit_item {
                        if !plan.items[index].highlighted {
                            self.shared.emit(CB_HOVER, index as i32);
                        }
                    }
                }
                HoverType::SEMI_HILITE => {
                    if self.hover_local != hit_item {
                        self.hover_local = hit_item;
                        ui.request_repaint();
                    }
                }
                _ => {}
            }
        }

        if pressed && !preview {
            self.pressed_item = None;
            if let Some((x, y)) = pointer_logical {
                if let Some(pages) = &plan.pages {
                    if pages.show_prev && pages.prev.contains(x, y) {
                        self.shared.emit(CB_PAGE, 0);
                        self.pressed_item = None;
                    } else if pages.show_next && pages.next.contains(x, y) {
                        self.shared.emit(CB_PAGE, 1);
                        self.pressed_item = None;
                    } else if let Some(index) = hit_item {
                        self.pressed_item = Some(index);
                        if !plan.items[index].highlighted {
                            self.shared.emit(CB_HOVER, index as i32);
                        }
                    }
                } else if let Some(index) = hit_item {
                    self.pressed_item = Some(index);
                    if !plan.items[index].highlighted {
                        self.shared.emit(CB_HOVER, index as i32);
                    }
                }
            }
        }
        if released && !preview {
            if let (Some(pressed_index), Some(index)) = (self.pressed_item, hit_item) {
                if pressed_index == index {
                    self.shared.emit(CB_SELECT, index as i32);
                }
            }
            self.pressed_item = None;
        }
        if scroll != 0.0 && !preview {
            // CPUI 的 scroll 正方向向下，与 C++ 的 delta < 0（向下滚）一致。
            self.shared.emit(CB_SCROLL, if scroll > 0.0 { 1 } else { 0 });
        }

        let hover_local = self.hover_local;
        let content = plan.content;
        ui.canvas(canvas_w, canvas_h).track_pointer().paint(|p| {
            draw_candidate(p, &plan, &snapshot, hover_local);
            let _ = content;
        });

        if let Some(deadline) = deadline {
            let now = Instant::now();
            if now < deadline {
                ui.request_repaint_after(deadline - now);
            } else {
                let mut inner = self.shared.lock();
                if inner.visible && inner.deadline == Some(deadline) {
                    inner.visible = false;
                    inner.deadline = None;
                }
                drop(inner);
                ui.hide_window();
                self.shown = false;
            }
        }
    }

    /// 每帧在 CPUI 完成 resize / move / show / 分层位图恢复之后调用：
    /// 此时窗口已真正落位，在这里校准 Z 序与物理位置不会被后续框架动作覆盖，
    /// 测到的 IsWindowVisible / GWL_EXSTYLE 也是用户屏幕上最终的真实状态。
    #[cfg(windows)]
    fn after_frame(&mut self, _window: cpui::Window, raw_handle: usize) {
        let hwnd_val = if raw_handle != 0 {
            raw_handle as isize
        } else {
            self.native_hwnd
        };
        if hwnd_val == 0 {
            return;
        }
        self.native_hwnd = hwnd_val;
        let hwnd = hwnd_val as *mut std::ffi::c_void;
        let should_show = {
            let inner = self.shared.lock();
            inner.visible
                && !inner.closed
                && inner.snapshot.as_ref().is_some_and(snapshot_should_draw)
        };
        // owner 直接用 TSF 活动视图窗口原值（与 main 分支 CreateWindowEx(..., parent) 一致）：
        // 爬 GA_ROOT 会爬到别的顶层窗口上，反而失去相对输入框宿主的 Z 序约束。
        let raw_owner = self.shared.owner.load(Ordering::SeqCst);
        let want_owner = unsafe {
            if raw_owner != 0
                && raw_owner != hwnd_val
                && IsWindow(raw_owner as *mut std::ffi::c_void) != 0
            {
                raw_owner
            } else {
                0
            }
        };
        let wnd_tid = unsafe { GetWindowThreadProcessId(hwnd, std::ptr::null_mut()) };

        // 跨线程 owner 维护：Windows 不允许在输入队列未共享时跨线程 SetWindowLongPtr(GWLP_HWNDPARENT)
        // （本机实测报 1400 ERROR_INVALID_WINDOW_HANDLE，导致 SearchApp 下 own 恒为 0、候选窗被面板压住）。
        // AttachThreadInput 共享两线程输入队列后即可正常设置；窗口隐藏或 owner 变化时及时解绑。
        let target_attach_tid = if should_show && want_owner != 0 {
            let t = unsafe { GetWindowThreadProcessId(want_owner as *mut std::ffi::c_void, std::ptr::null_mut()) };
            if t == wnd_tid { 0 } else { t }
        } else {
            0
        };
        unsafe {
            if target_attach_tid == 0 {
                if self.attached_owner_tid != 0 && wnd_tid != 0 {
                    AttachThreadInput(wnd_tid, self.attached_owner_tid, 0);
                    self.attached_owner_tid = 0;
                }
            } else if self.attached_owner_tid != target_attach_tid {
                if self.attached_owner_tid != 0 && wnd_tid != 0 {
                    AttachThreadInput(wnd_tid, self.attached_owner_tid, 0);
                }
                self.attached_owner_tid = 0;
                if wnd_tid != 0 && AttachThreadInput(wnd_tid, target_attach_tid, 1) != 0 {
                    self.attached_owner_tid = target_attach_tid;
                } else {
                    crate::log_ui(&format!(
                        "attach-thread-input failed wnd_tid={} owner_tid={} gle={}",
                        wnd_tid,
                        target_attach_tid,
                        GetLastError()
                    ));
                }
            }
        }

        if !should_show {
            // 兜底硬隐藏：任何残留原生可见的空窗口立即收回（SWP_HIDEWINDOW，不激活不抢焦点）。
            unsafe {
                if IsWindowVisible(hwnd) != 0 {
                    SetWindowPos(
                        hwnd,
                        std::ptr::null_mut(),
                        0,
                        0,
                        0,
                        0,
                        0x0001 | 0x0002 | 0x0010 | 0x0080, // SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE | SWP_HIDEWINDOW
                    );
                }
            }
            return;
        }
        let mut swp_ok = 1;
        let mut style_changed = false;
        unsafe {
            // 清除 winit 样式模板遗留的非弹窗样式（WS_CAPTION/WS_BORDER/WS_SYSMENU 等）与边框扩展位
            // （WS_EX_WINDOWEDGE/CLIENTEDGE/ACCEPTFILES）。否则 GetWindowRect 外框大于客户区位图尺寸，
            // cpui-render 的 Layered::present 严格比对尺寸失败而拒绝提交位图，窗口露出黑底/黑框。
            // 同时确保 WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE 在位。
            let style = GetWindowLongW(hwnd, -16) as u32; // GWL_STYLE
            let remove_style: u32 = 0x4000_0000
                | 0x00C0_0000 // WS_CAPTION
                | 0x0080_0000 // WS_BORDER
                | 0x0040_0000 // WS_DLGFRAME
                | 0x0008_0000 // WS_SYSMENU
                | 0x0004_0000 // WS_SIZEBOX
                | 0x0002_0000 // WS_MINIMIZEBOX
                | 0x0001_0000; // WS_MAXIMIZEBOX
            let want_style = (style & !remove_style) | 0x8000_0000; // 确保 WS_POPUP

            let ex = GetWindowLongW(hwnd, -20) as u32; // GWL_EXSTYLE
            let remove_ex: u32 = 0x0000_0310; // WINDOWEDGE | CLIENTEDGE | ACCEPTFILES
            // WS_EX_TOPMOST(0x8) 不能靠 SetWindowLongW 改（本机实测 SetWindowLongW 会保留原 0x8 位），
            // 若把它放进比较条件，0x8 被 winit 洗掉后将永远 want_ex != ex，每帧 SetWindowLong +
            // SWP_FRAMECHANGED + wake 自旋。TOPMOST 只交给下面的 SetWindowPos Z 序恢复。
            let non_tm_ex = (ex & !remove_ex) | (0x0800_0000 | 0x0008_0000 | 0x0080);
            let cur_non_tm = ex & !(0x0000_0310 | 0x0000_0008);
            let want_non_tm = non_tm_ex & !0x0000_0008;

            if want_style != style || cur_non_tm != want_non_tm {
                if want_style != style {
                    SetWindowLongW(hwnd, -16, want_style as i32);
                }
                if cur_non_tm != want_non_tm {
                    SetWindowLongW(hwnd, -20, want_non_tm as i32);
                }
                SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    0x0001 | 0x0002 | 0x0004 | 0x0010 | 0x0020, // SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED
                );
                style_changed = true;
            }

            let cur_owner = GetWindowLongPtrW(hwnd, -8); // GWLP_HWNDPARENT = -8
            if cur_owner != want_owner {
                let try_now = self
                    .last_owner_try
                    .map_or(true, |(last_target, at)| {
                        last_target != want_owner
                            || at.elapsed() >= std::time::Duration::from_millis(1000)
                    });
                if try_now {
                    self.last_owner_try = Some((want_owner, Instant::now()));
                    SetLastError(0);
                    let ret = SetWindowLongPtrW(hwnd, -8, want_owner);
                    let after_owner = GetWindowLongPtrW(hwnd, -8);
                    let gle = GetLastError();
                    if after_owner != want_owner {
                        let wstyle = GetWindowLongW(want_owner as *mut std::ffi::c_void, -16) as u32;
                        let otid = GetWindowThreadProcessId(want_owner as *mut std::ffi::c_void, std::ptr::null_mut());
                        crate::log_ui(&format!(
                            "after-frame owner sync failed 0x{:x} -> 0x{:x} ret=0x{:x} now=0x{:x} gle={} attached_tid={} wnd_tid={} otid={} wstyle={:x}",
                            cur_owner as usize,
                            want_owner as usize,
                            ret as usize,
                            after_owner as usize,
                            gle,
                            self.attached_owner_tid,
                            wnd_tid,
                            otid,
                            wstyle
                        ));
                    } else {
                        crate::log_ui(&format!(
                            "after-frame owner sync ok 0x{:x} -> 0x{:x}",
                            cur_owner as usize, want_owner as usize
                        ));
                    }
                }
            }
            if let Some((want_x, want_y)) = self.last_want_pos {
                // 若 owner 有效，显式把候选窗插到 owner 当前的前一窗口之后（即紧贴 owner 上方）；
                // 本机实测 insertAfter=X 会把窗口放在 X 的下方，所以传 GetWindow(owner, GW_HWNDPREV)。
                let has_topmost_ex = (GetWindowLongW(hwnd, -20) as u32) & 0x8 != 0;
                let insert_after = if !has_topmost_ex {
                    -1isize as *mut std::ffi::c_void // HWND_TOPMOST(-1)：先经 SetWindowPos 补回 0x8 位
                } else if want_owner != 0 {
                    let prev = GetWindow(want_owner as *mut std::ffi::c_void, 3); // GW_HWNDPREV = 3
                    if prev.is_null() || prev == hwnd {
                        -1isize as *mut std::ffi::c_void // 已在最顶：保持 HWND_TOPMOST 而不是掉到非置顶 HWND_TOP
                    } else if (GetWindowLongW(prev, -20) as u32) & 0x8 != 0 {
                        prev // prev 也是置顶窗：插到它紧后（owner 紧上方）
                    } else {
                        -1isize as *mut std::ffi::c_void // 避免跨非置顶窗被摘掉 TOPMOST
                    }
                } else {
                    -1isize as *mut std::ffi::c_void // HWND_TOPMOST(-1)
                };
                swp_ok = SetWindowPos(
                    hwnd,
                    insert_after,
                    want_x,
                    want_y,
                    0,
                    0,
                    0x0001 | 0x0010 | 0x0008, // SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOREDRAW
                );
            }
        }
        if style_changed {
            // 样式刚改完，唤醒 event loop 立即按干净纯 WS_POPUP 样式重交一帧分层位图。
            self.shared.wake();
        }
        let need_check = self
            .last_win_check
            .is_none_or(|t| t.elapsed() >= std::time::Duration::from_millis(1000));
        if need_check {
            self.last_win_check = Some(Instant::now());
            let mut r = WinRect { left: 0, top: 0, right: 0, bottom: 0 };
            let (vis32, exstyle, style) = unsafe {
                GetWindowRect(hwnd, &mut r);
                (
                    IsWindowVisible(hwnd),
                    GetWindowLongW(hwnd, -20) as u32,
                    GetWindowLongW(hwnd, -16) as u32,
                )
            };
            let (above_n, above_list) = windows_above_us(hwnd, &r);
            let (input_phys, cands, composing) = self.last_dbg_info;
            let (want_x, want_y) = self.last_want_pos.unwrap_or((r.left, r.top));
            let cur_own = unsafe { GetWindowLongPtrW(hwnd, -8) };
            crate::log_ui(&format!(
                "win-state(after) hwnd=0x{:x} vis32={} swp={} st={:x} ex={:x} own=0x{:x} wown=0x{:x} att={} above={} [{}] rect=({},{},{},{}) want=({},{}) cursor_phys={:?} cands={} uishown={} appupdate_shown={}",
                hwnd_val as usize,
                vis32,
                swp_ok,
                style,
                exstyle,
                cur_own as usize,
                want_owner as usize,
                self.attached_owner_tid,
                above_n,
                above_list,
                r.left,
                r.top,
                r.right,
                r.bottom,
                want_x,
                want_y,
                input_phys,
                cands,
                self.shown,
                composing
            ));
        }
    }
}

fn to_color(abgr: i32) -> Color {
    let value = abgr as u32;
    Color {
        r: (value & 0xff) as f32 / 255.0,
        g: ((value >> 8) & 0xff) as f32 / 255.0,
        b: ((value >> 16) & 0xff) as f32 / 255.0,
        a: ((value >> 24) & 0xff) as f32 / 255.0,
    }
}

fn rect_of(rect: layout::RectF) -> Rect {
    Rect::new(rect.x, rect.y, rect.w, rect.h)
}

/// 把 UTF-16 码元区间转成字符下标区间（属性区间是 C++ `wstring` 下标）。
fn utf16_range(text: &str, start: i32, end: i32) -> Option<(usize, usize)> {
    if start < 0 || end <= start {
        return None;
    }
    let mut units = 0usize;
    let mut char_start = None;
    let mut char_end = None;
    for (char_index, ch) in text.chars().enumerate() {
        if char_start.is_none() && units as i32 == start {
            char_start = Some(char_index);
        }
        units += ch.len_utf16();
        if units as i32 >= end {
            if char_start.is_some() {
                char_end = Some(char_index + 1);
                break;
            }
        }
    }
    match (char_start, char_end) {
        (Some(a), Some(b)) if a < b => Some((a, b)),
        _ => None,
    }
}

/// 画一行带高亮属性的文字（预编辑、辅助）。返回占用宽度。
fn draw_rich_line(
    p: &mut Painter<'_>,
    text: &hrime_ipc::model::Text,
    rect: layout::RectF,
    size: f32,
    normal: Color,
    hilite: Color,
    hilite_back: Option<Color>,
) {
    if text.str_.is_empty() || size <= 0.0 {
        return;
    }
    let font = Font::ui(size);
    let highlight = text
        .attributes
        .iter()
        .find(|attr| attr.type_ == hrime_ipc::model::TextAttributeType::Highlighted)
        .and_then(|attr| utf16_range(&text.str_, attr.range.start, attr.range.end));
    match highlight {
        Some((start_char, end_char)) => {
            let boundary = |char_index: usize| -> usize {
                text.str_
                    .char_indices()
                    .nth(char_index)
                    .map(|(byte, _)| byte)
                    .unwrap_or(text.str_.len())
            };
            let before = &text.str_[..boundary(start_char)];
            let middle = &text.str_[boundary(start_char)..boundary(end_char)];
            let after = &text.str_[boundary(end_char)..];
            let before_w = p.measure(font, before);
            let middle_w = p.measure(font, middle);
            let middle_h = layout::line_height(size, 0);
            if let Some(back) = hilite_back {
                p.rounded(
                    Rect::new(
                        rect.x + before_w - 2.0,
                        rect.y + (rect.h - middle_h) / 2.0,
                        middle_w + 4.0,
                        middle_h,
                    ),
                    3.0,
                    back,
                );
            }
            if !before.is_empty() {
                p.text(font, (rect.x, rect.y), before, normal);
            }
            if !middle.is_empty() {
                p.text(font, (rect.x + before_w, rect.y), middle, hilite);
            }
            if !after.is_empty() {
                p.text(font, (rect.x + before_w + middle_w, rect.y), after, normal);
            }
        }
        None => {
            p.text(font, (rect.x, rect.y), &text.str_, normal);
        }
    }
}

fn snapshot_should_draw(snapshot: &Snapshot) -> bool {
    let style = &snapshot.style;
    let context = &snapshot.context;
    let has_candidates = !context.cinfo.candies.is_empty();
    let inline_preedit = layout::is_inline_preedit(style);
    let context_empty = context.preedit.str_.is_empty() && context.aux.str_.is_empty() && !has_candidates;
    (!context_empty && !inline_preedit)
        || (inline_preedit && (has_candidates || !context.aux.str_.is_empty()))
}

fn draw_candidate(p: &mut Painter<'_>, plan: &LayoutPlan, snapshot: &Snapshot, hover_local: Option<usize>) {
    let style = &snapshot.style;
    // 与 C++ DoPaint 一致：内联预编辑且没有候选/注释时不画任何东西（窗口全
    // 透明），避免输入初期闪出一个空白候选框。窗口显隐在 update()/after_frame
    // 也按同一 predicate 收敛，因此走到这里基本是真正有内容的帧。
    if !snapshot_should_draw(snapshot) {
        return;
    }
    // 外框圆角（C++ `round_corner_ex`）与高亮块圆角（`round_corner`）是两套值。
    let outer_radius = style.round_corner_ex.max(0) as f32;
    let radius = style.round_corner.max(0) as f32;

    // 阴影：C++ 用 D2D 高斯模糊（标准差 = shadow_radius，向外约 2σ 渐隐）。
    // 这里没有模糊 API，用 16 层由外向内缩进的同心圆角叠加：外层先铺、越靠
    // 内容层数越多，形成向外渐淡的软阴影，范围覆盖布局预留的 shadow 边距。
    if style.shadow_radius > 0 {
        let shadow = to_color(style.shadow_color);
        if shadow.a > 0.0 {
            let blur = style.shadow_radius as f32;
            // 布局给的阴影留白约 1.5 * shadow_radius + 偏移；铺太宽会被窗口边界
            // 硬裁出一条边，取 1.5 倍正好落在预留范围内。
            let spread = blur * 1.5;
            let base_x = plan.content.x + style.shadow_offset_x as f32 - spread;
            let base_y = plan.content.y + style.shadow_offset_y as f32 - spread;
            let base_w = plan.content.w + spread * 2.0;
            let base_h = plan.content.h + spread * 2.0;
            let steps = 16usize;
            let layer_alpha = shadow.a / steps as f32;
            for step in 0..steps {
                let t = step as f32 / (steps - 1) as f32;
                let inset = spread * t;
                let w = (base_w - inset * 2.0).max(0.0);
                let h = (base_h - inset * 2.0).max(0.0);
                let layer = Color {
                    r: shadow.r,
                    g: shadow.g,
                    b: shadow.b,
                    a: layer_alpha,
                };
                p.rounded(
                    Rect::new(base_x + inset, base_y + inset, w, h),
                    (outer_radius + spread - inset).max(0.0),
                    layer,
                );
            }
        }
    }
    let border = style.border.max(0) as f32;
    if border > 0.0 {
        let border_color = to_color(style.border_color);
        if border_color.a > 0.0 {
            p.rounded(
                Rect::new(
                    plan.content.x - border,
                    plan.content.y - border,
                    plan.content.w + border * 2.0,
                    plan.content.h + border * 2.0,
                ),
                outer_radius + border,
                border_color,
            );
        }
    }
    p.rounded(rect_of(plan.content), outer_radius, to_color(style.back_color));

    if let Some((rect, _)) = &plan.preedit {
        draw_rich_line(
            p,
            &snapshot.context.preedit,
            *rect,
            plan.fonts.preedit,
            to_color(style.text_color),
            to_color(style.hilited_text_color),
            Some(to_color(style.hilited_back_color)),
        );
    }
    if let Some((rect, _)) = &plan.aux {
        draw_rich_line(
            p,
            &snapshot.context.aux,
            *rect,
            plan.fonts.preedit,
            to_color(style.text_color),
            to_color(style.hilited_text_color),
            Some(to_color(style.hilited_back_color)),
        );
    }

    let chip_border = style.border.max(0) as f32;
    for (index, item) in plan.items.iter().enumerate() {
        let hovered = matches!(style.hover_type, HoverType::SEMI_HILITE)
            && hover_local == Some(index)
            && !item.highlighted;
        let active = item.highlighted || hovered;
        let fill = if active {
            to_color(style.hilited_candidate_back_color)
        } else {
            to_color(style.candidate_back_color)
        };
        let border_color = if active {
            to_color(style.hilited_candidate_border_color)
        } else {
            to_color(style.candidate_border_color)
        };
        let chip_radius = radius.max(2.0).min(item.rect.h / 2.0);
        if chip_border > 0.0 && border_color.a > 0.0 {
            if fill.a > 0.0 {
                // 外扩 border 再盖填色 → 等价于 C++ 的圆角描边。
                p.rounded(
                    Rect::new(
                        item.rect.x - chip_border,
                        item.rect.y - chip_border,
                        item.rect.w + chip_border * 2.0,
                        item.rect.h + chip_border * 2.0,
                    ),
                    chip_radius + chip_border,
                    border_color,
                );
            } else {
                // 没有填充色（透明候选底）时只能画四条边示意边框。
                let r = rect_of(item.rect);
                let t = chip_border.max(1.0);
                p.line((r.x, r.y), (r.x + r.w, r.y), t, border_color);
                p.line((r.x, r.y + r.h), (r.x + r.w, r.y + r.h), t, border_color);
                p.line((r.x, r.y), (r.x, r.y + r.h), t, border_color);
                p.line((r.x + r.w, r.y), (r.x + r.w, r.y + r.h), t, border_color);
            }
        }
        if fill.a > 0.0 {
            p.rounded(rect_of(item.rect), chip_radius, fill);
        }
        let label_color = if active {
            to_color(style.hilited_label_text_color)
        } else {
            to_color(style.label_text_color)
        };
        let text_color = if active {
            to_color(style.hilited_candidate_text_color)
        } else {
            to_color(style.candidate_text_color)
        };
        let comment_color = if active {
            to_color(style.hilited_comment_text_color)
        } else {
            to_color(style.comment_text_color)
        };
        if !item.label_str.is_empty() && plan.fonts.label > 0.0 {
            p.text(
                Font::ui(plan.fonts.label),
                (item.label.x, item.label.y),
                &item.label_str,
                label_color,
            );
        }
        if !item.text_str.is_empty() && plan.fonts.preedit > 0.0 {
            p.text(
                Font::ui(plan.fonts.preedit),
                (item.text.x, item.text.y),
                &item.text_str,
                text_color,
            );
        }
        if !item.comment_str.is_empty() && plan.fonts.comment > 0.0 {
            p.text(
                Font::ui(plan.fonts.comment),
                (item.comment.x, item.comment.y),
                &item.comment_str,
                comment_color,
            );
        }
        // 高亮候选左侧的标记（`mark_text` 或主题色小竖条），C++ 在文字之后画。
        if item.highlighted {
            draw_highlight_mark(p, plan, style, item.rect);
        }
    }

    if let Some(pages) = &plan.pages {
        let prev_or_next_color_valid = |raw: i32| (raw as u32) >> 24 != 0;
        let text_color = to_color(style.text_color);
        let fallback_page_color = if prev_or_next_color_valid(style.prevpage_color) {
            to_color(style.prevpage_color)
        } else {
            text_color
        };
        let next_page_color = if prev_or_next_color_valid(style.nextpage_color) {
            to_color(style.nextpage_color)
        } else {
            text_color
        };
        let dim = |mut c: Color| {
            c.a *= 0.4;
            c
        };
        let prev_color = if pages.show_prev { fallback_page_color } else { dim(fallback_page_color) };
        let next_color = if pages.show_next { next_page_color } else { dim(next_page_color) };
        p.text(
            Font::ui(plan.fonts.preedit.max(8.0)),
            (pages.prev.x, pages.prev.y),
            "<",
            prev_color,
        );
        p.text(
            Font::ui(plan.fonts.preedit.max(8.0)),
            (pages.next.x, pages.next.y),
            ">",
            next_color,
        );
    }
}

/// 高亮候选的标记，对应 C++ `_DrawCandidates` 的 `hilited_mark_color` 段：
/// 有 `mark_text` 就居中画文字，否则在候选块左侧画一根竖向圆角小条。
fn draw_highlight_mark(
    p: &mut Painter<'_>,
    plan: &LayoutPlan,
    style: &hrime_ipc::model::UIStyle,
    rect: layout::RectF,
) {
    let Some(mark) = &plan.mark else {
        return;
    };
    let color = to_color(style.hilited_mark_color);
    if color.a <= 0.0 {
        return;
    }
    if let Some(text) = &mark.text {
        if text.is_empty() || plan.fonts.preedit <= 0.0 {
            return;
        }
        let font = Font::ui(plan.fonts.preedit);
        let text_w = p.measure(font, text);
        let text_h = layout::line_height(plan.fonts.preedit, style.linespacing);
        p.text(
            font,
            (
                rect.x + (rect.w - text_w) / 2.0,
                rect.y + (rect.h - text_h) / 2.0,
            ),
            text,
            color,
        );
        return;
    }
    let radius = style.round_corner.max(0) as f32;
    let pad_y = style.hilite_padding_y.max(0) as f32;
    let mut height = (rect.h - pad_y * 2.0).min(rect.h - radius * 2.0);
    height = height.min(rect.h * 0.618);
    if height <= 0.0 || mark.width <= 0.0 {
        return;
    }
    let y = rect.y + (rect.h - height) / 2.0;
    p.rounded(
        Rect::new(rect.x, y, mark.width, height),
        mark.width / 2.0,
        color,
    );
}

#[cfg(test)]
mod tests {
    use super::utf16_range;

    #[test]
    fn utf16_range_handles_ascii_and_surrogates() {
        assert_eq!(utf16_range("zhuti", 0, 3), Some((0, 3)));
        assert_eq!(utf16_range("zhuti", 2, 5), Some((2, 5)));
        assert_eq!(utf16_range("zhuti", 3, 3), None);
        assert_eq!(utf16_range("zhuti", -1, 2), None);
        // 汉字各占 1 个 UTF-16 码元。
        assert_eq!(utf16_range("主题词", 1, 2), Some((1, 2)));
    }
}
