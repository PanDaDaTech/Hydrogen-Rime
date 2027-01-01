//! PE 悬浮工具栏：图标菜单、中/英、标点与全/半角。
//!
//! 独立于候选窗的第二个 CPUI 小窗口（自带线程与事件循环），配色跟随 `hrime` 主题样式。
//! 点击回调通过 `Callback` 跨线程抛回 C++ 胶水层，由胶水层 PostMessage 回 TSF 线程执行。

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use cpui::{App, AppControl, Color, Font, Options, Painter, Rect, Ui, Waker, Window};

use crate::log_ui;

/// 工具栏动作码（C++ `Toolbar::SetCallback` 收到同一个整数）：
/// 1 切换中/英，2 切换中/英标点，3 切换全/半角，4 打开输入法设置。
pub const TOOLBAR_ACTION_ASCII: i32 = 1;
pub const TOOLBAR_ACTION_PUNCT: i32 = 2;
pub const TOOLBAR_ACTION_FULL_SHAPE: i32 = 3;
pub const TOOLBAR_ACTION_SETTINGS: i32 = 4;

/// 窗口逻辑尺寸（含四周透明阴影留白）。
const WIN_W: f32 = 196.0;
const WIN_H: f32 = 48.0;
/// 卡片外框 `(x, y, w, h)` 与圆角。
const CARD_X: f32 = 6.0;
const CARD_Y: f32 = 6.0;
const CARD_W: f32 = 184.0;
const CARD_H: f32 = 36.0;
const CARD_RADIUS: f32 = 10.0;

/// 四个点击热区 x 与宽度，顺序：logo、中/英、标点、全/半角。
const ZONE_X: [f32; 4] = [14.0, 46.0, 90.0, 142.0];
const ZONE_W: [f32; 4] = [28.0, 40.0, 48.0, 38.0];
const ZONE_Y: f32 = 8.0;
const ZONE_H: f32 = 32.0;
const ZONE_ACTIONS: [i32; 4] = [
    TOOLBAR_ACTION_SETTINGS,
    TOOLBAR_ACTION_ASCII,
    TOOLBAR_ACTION_PUNCT,
    TOOLBAR_ACTION_FULL_SHAPE,
];

#[derive(Clone, Copy)]
struct Callback {
    func: usize,
    data: usize,
}

#[derive(Clone)]
pub struct ToolbarState {
    visible: bool,
    closed: bool,
    ascii_mode: bool,
    ascii_punct: bool,
    full_shape: bool,
    back_color: i32,
    text_color: i32,
    hilited_back_color: i32,
    border_color: i32,
    custom_pos: Option<(i32, i32)>,
    callback: Option<Callback>,
}

impl Default for ToolbarState {
    fn default() -> Self {
        Self {
            visible: false,
            closed: false,
            ascii_mode: false,
            ascii_punct: false,
            full_shape: false,
            back_color: 0xffff_ffffu32 as i32,
            text_color: 0xff2a_2023u32 as i32,
            hilited_back_color: 0xfffc_eef3u32 as i32,
            border_color: 0,
            custom_pos: None,
            callback: None,
        }
    }
}

pub struct ToolbarShared {
    state: Mutex<ToolbarState>,
    waker: Mutex<Option<Waker>>,
    pub hwnd: AtomicIsize,
}

impl ToolbarShared {
    fn lock(&self) -> std::sync::MutexGuard<'_, ToolbarState> {
        match self.state.lock() {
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

    pub fn set_visible(&self, visible: bool) {
        {
            let mut state = self.lock();
            state.visible = visible;
        }
        self.wake();
    }

    pub fn update_status(
        &self,
        ascii_mode: bool,
        ascii_punct: bool,
        full_shape: bool,
        back_color: i32,
        text_color: i32,
        hilited_back_color: i32,
        border_color: i32,
    ) {
        {
            let mut state = self.lock();
            state.ascii_mode = ascii_mode;
            state.ascii_punct = ascii_punct;
            state.full_shape = full_shape;
            state.back_color = back_color;
            state.text_color = text_color;
            state.hilited_back_color = hilited_back_color;
            state.border_color = border_color;
        }
        self.wake();
    }

    fn emit(&self, action: i32) {
        let callback = self.lock().callback;
        if let Some(Callback { func, data }) = callback {
            let func: extern "C" fn(*mut c_void, i32, i32) =
                unsafe { std::mem::transmute(func) };
            func(data as *mut c_void, action, 0);
        }
    }
}

/// FFI 句柄：共享状态 + 工具栏窗口线程。
pub struct ToolbarHandle {
    pub shared: Arc<ToolbarShared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl ToolbarHandle {
    pub fn spawn() -> Box<Self> {
        let shared = Arc::new(ToolbarShared {
            state: Mutex::new(ToolbarState::default()),
            waker: Mutex::new(None),
            hwnd: AtomicIsize::new(0),
        });
        let thread_shared = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("hrime-toolbar".to_string())
            .spawn(move || {
                log_toolbar_start();
                match run_toolbar_loop(Arc::clone(&thread_shared)) {
                    Ok(()) => log_ui("toolbar event loop exited normally"),
                    Err(first_err) => {
                        log_ui(&format!("toolbar event loop failed ({first_err}), retrying"));
                        match run_toolbar_loop(thread_shared) {
                            Ok(()) => log_ui("toolbar retry loop exited normally"),
                            Err(second_err) => {
                                log_ui(&format!("toolbar retry loop failed ({second_err})"));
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
            Err(err) => {
                log_ui(&format!("toolbar thread spawn failed: {err}"));
                Box::new(Self {
                    shared,
                    thread: None,
                })
            }
        }
    }

    pub fn destroy(&mut self) {
        {
            let mut state = self.shared.lock();
            state.closed = true;
            state.visible = false;
        }
        self.shared.wake();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for ToolbarHandle {
    fn drop(&mut self) {
        self.destroy();
    }
}

fn log_toolbar_start() {
    log_ui("toolbar thread started");
}

fn run_toolbar_loop(shared: Arc<ToolbarShared>) -> Result<(), String> {
    let app = ToolbarApp::new(shared);
    let options = Options::new("HRime Toolbar")
        .size(WIN_W, WIN_H)
        .resizable(false)
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .focused(false)
        .skip_taskbar(true)
        .visible(false)
        .fonts(crate::window::candidate_font_set());
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| cpui::run(options, app))) {
        Ok(result) => result.map_err(|err| format!("{err}")),
        Err(payload) => {
            let msg = if let Some(s) = payload.downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = payload.downcast_ref::<String>() {
                s.clone()
            } else {
                "non-string panic payload".to_string()
            };
            Err(format!("toolbar thread panicked: {msg}"))
        }
    }
}

struct ToolbarApp {
    shared: Arc<ToolbarShared>,
    shown: bool,
    hwnd: isize,
    positioned: bool,
    last_applied_custom: Option<(i32, i32)>,
    hover_zone: Option<usize>,
    pressed_zone: Option<usize>,
    held: bool,
    dragging: bool,
    press_screen: (i32, i32),
    origin_win: (i32, i32),
    pending_move: Option<(i32, i32)>,
}

impl ToolbarApp {
    fn new(shared: Arc<ToolbarShared>) -> Self {
        Self {
            shared,
            shown: false,
            hwnd: 0,
            positioned: false,
            last_applied_custom: None,
            hover_zone: None,
            pressed_zone: None,
            held: false,
            dragging: false,
            press_screen: (0, 0),
            origin_win: (0, 0),
            pending_move: None,
        }
    }

    fn zone_at(x: f32, y: f32) -> Option<usize> {
        if y < ZONE_Y || y > ZONE_Y + ZONE_H {
            return None;
        }
        (0..4).find(|i| x >= ZONE_X[*i] && x <= ZONE_X[*i] + ZONE_W[*i])
    }

    #[cfg(windows)]
    fn compute_default_pos(&self) -> (i32, i32) {
        unsafe {
            let hwnd = self.hwnd as *mut c_void;
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY);
            let mut info = MonitorInfo {
                cb_size: std::mem::size_of::<MonitorInfo>() as u32,
                monitor: WinRect::default(),
                work: WinRect::default(),
                flags: 0,
            };
            if GetMonitorInfoW(monitor, &mut info) == 0 {
                return (100, 100);
            }
            let mut wr = WinRect::default();
            GetWindowRect(hwnd, &mut wr);
            let phys_w = (wr.right - wr.left).max(1);
            let phys_h = (wr.bottom - wr.top).max(1);
            let scale = (phys_h as f32 / WIN_H).max(0.5);
            let margin_x = (16.0 * scale) as i32;
            let margin_y = (14.0 * scale) as i32;
            (info.work.right - phys_w - margin_x, info.work.bottom - phys_h - margin_y)
        }
    }

    #[cfg(not(windows))]
    fn compute_default_pos(&self) -> (i32, i32) {
        (100, 100)
    }

    fn draw(&self, p: &mut Painter<'_>, state: &ToolbarState) {
        // 软阴影：与候选窗相同的同心圆角叠加法，限制在窗口透明留白内不外溢硬边。
        let shadow_alpha = 0.018_f32;
        for step in 0..10 {
            let t = step as f32 / 9.0;
            let spread = 6.0 * (1.0 - t);
            p.rounded(
                Rect::new(
                    CARD_X - spread,
                    CARD_Y - spread + 1.0,
                    CARD_W + spread * 2.0,
                    CARD_H + spread * 2.0,
                ),
                CARD_RADIUS + spread,
                Color {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: shadow_alpha,
                },
            );
        }

        // 细描边：优先用样式边框色，透明/未配置时回退低透明度深灰保证白底可见。
        let mut ring_color = abgr_color(state.border_color);
        if ring_color.a < 0.05 {
            ring_color = Color { r: 0.45, g: 0.38, b: 0.41, a: 0.22 };
        }
        p.rounded(
            Rect::new(CARD_X - 0.75, CARD_Y - 0.75, CARD_W + 1.5, CARD_H + 1.5),
            CARD_RADIUS + 0.75,
            ring_color,
        );
        let mut back = abgr_color(state.back_color);
        if back.a < 0.9 {
            back.a = 1.0;
        }
        p.rounded(
            Rect::new(CARD_X, CARD_Y, CARD_W, CARD_H),
            CARD_RADIUS,
            back,
        );

        let text_color = abgr_color(state.text_color);
        let mut hilite = abgr_color(state.hilited_back_color);
        if hilite.a < 0.15 {
            hilite = Color { r: 0.678, g: 0.373, b: 0.490, a: 0.14 };
        }

        for zone in 0..4 {
            let hovered = self.hover_zone == Some(zone);
            if hovered {
                p.rounded(
                    Rect::new(ZONE_X[zone], ZONE_Y, ZONE_W[zone], ZONE_H),
                    6.0,
                    hilite,
                );
            }
        }

        // Logo：品牌主色圆角小方块 + 白字「轻」，点击打开设置。
        let logo_x = ZONE_X[0] + (ZONE_W[0] - 22.0) * 0.5;
        let logo_y = CARD_Y + (CARD_H - 22.0) * 0.5;
        p.rounded(
            Rect::new(logo_x, logo_y, 22.0, 22.0),
            5.5,
            rgb_color(0xad, 0x5f, 0x7d),
        );
        let logo_font = Font::ui(12.5);
        let logo_w = p.measure(logo_font, "轻");
        p.text(
            logo_font,
            (logo_x + (22.0 - logo_w) * 0.5, logo_y + (22.0 - 12.5 * 1.32) * 0.5),
            "轻",
            Color {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 1.0,
            },
        );

        let ascii_text = if state.ascii_mode { "英" } else { "中" };
        let punct_text = if state.ascii_punct { ".," } else { "。，" };
        let full_text = if state.full_shape { "全" } else { "半" };
        let labels = [(1, ascii_text, 15.0), (2, punct_text, 14.0), (3, full_text, 15.0)];
        for (zone, text, size) in labels {
            let font = Font::ui(size);
            let tw = p.measure(font, text);
            let x = ZONE_X[zone] + (ZONE_W[zone] - tw) * 0.5;
            let y = CARD_Y + (CARD_H - size * 1.32) * 0.5;
            p.text(font, (x, y), text, text_color);
        }

        // 两段轻分隔线，靠近图标图2的干净分段感。
        for sx in [ZONE_X[2] - 2.0, ZONE_X[3] - 2.0] {
            p.rounded(
                Rect::new(sx, CARD_Y + 11.0, 1.0, 14.0),
                0.5,
                Color {
                    r: 0.35,
                    g: 0.3,
                    b: 0.32,
                    a: 0.16,
                },
            );
        }
    }

    #[cfg(windows)]
    fn ensure_non_activate_exstyle(&self) {
        if self.hwnd == 0 {
            return;
        }
        unsafe {
            let hwnd = self.hwnd as *mut c_void;
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let want = (ex | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW;
            if want != ex {
                SetWindowLongW(hwnd, GWL_EXSTYLE, want as i32);
                SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
    }
}

impl App for ToolbarApp {
    fn update(&mut self, app: &mut AppControl<'_>) {
        {
            let mut slot = match self.shared.waker.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            *slot = Some(app.waker());
        }
        let (visible, closed, custom_pos) = {
            let state = self.shared.lock();
            (state.visible && !state.closed, state.closed, state.custom_pos)
        };
        if closed {
            app.quit();
            return;
        }
        if visible != self.shown {
            if visible {
                app.show_window(Window::MAIN);
                self.positioned = false;
            } else {
                app.hide_window(Window::MAIN);
            }
            self.shown = visible;
        }
        if visible {
            if let Some(pos) = custom_pos {
                if self.last_applied_custom != Some(pos) && self.pending_move.is_none() {
                    self.pending_move = Some(pos);
                }
            } else if !self.positioned && self.pending_move.is_none() {
                self.pending_move = Some(self.compute_default_pos());
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui<'_>) {
        if self.hwnd == 0 {
            if let Ok(handle) = ui.window_handle() {
                if let RawWindowHandle::Win32(win32) = handle.as_raw() {
                    let hwnd = win32.hwnd.get();
                    self.hwnd = hwnd as isize;
                    self.shared.hwnd.store(self.hwnd, Ordering::SeqCst);
                    self.ensure_non_activate_exstyle();
                    log_ui(&format!("toolbar hwnd ready 0x{:x}", self.hwnd as usize));
                }
            }
        }

        let snapshot = { self.shared.lock().clone() };
        if !snapshot.visible || snapshot.closed {
            return;
        }

        let pointer = ui.input().pointer;
        let pressed = ui.input().pressed;
        let released = ui.input().released;

        let hit_zone = pointer.and_then(|(x, y)| Self::zone_at(x, y));
        if hit_zone != self.hover_zone {
            self.hover_zone = hit_zone;
            ui.request_repaint();
        }

        if pressed {
            self.held = true;
            self.dragging = false;
            self.pressed_zone = hit_zone;
            #[cfg(windows)]
            unsafe {
                let mut pt = WinPoint { x: 0, y: 0 };
                GetCursorPos(&mut pt);
                self.press_screen = (pt.x, pt.y);
                if self.hwnd != 0 {
                    let mut wr = WinRect::default();
                    GetWindowRect(self.hwnd as *mut c_void, &mut wr);
                    self.origin_win = (wr.left, wr.top);
                }
            }
        }

        if self.held {
            #[cfg(windows)]
            unsafe {
                let mut pt = WinPoint { x: 0, y: 0 };
                GetCursorPos(&mut pt);
                let dx = pt.x - self.press_screen.0;
                let dy = pt.y - self.press_screen.1;
                if !self.dragging && dx * dx + dy * dy > 16 {
                    self.dragging = true;
                }
                if self.dragging {
                    self.pending_move = Some((
                        self.origin_win.0 + dx,
                        self.origin_win.1 + dy,
                    ));
                }
            }
            // 按住期间连续请求重绘驱动拖拽帧。
            ui.request_repaint_after(Duration::from_millis(16));
        }

        if released {
            if self.dragging {
                if let Some(pos) = self.pending_move {
                    self.shared.lock().custom_pos = Some(pos);
                    self.last_applied_custom = Some(pos);
                }
            } else if let (Some(pressed_zone), Some(release_zone)) =
                (self.pressed_zone, hit_zone)
            {
                if pressed_zone == release_zone {
                    self.shared.emit(ZONE_ACTIONS[release_zone]);
                }
            }
            self.held = false;
            self.dragging = false;
            self.pressed_zone = None;
        }

        ui.canvas(WIN_W, WIN_H).track_pointer().paint(|p| {
            self.draw(p, &snapshot);
        });
    }

    fn after_frame(&mut self, _window: Window, raw_handle: usize) {
        #[cfg(windows)]
        {
            let hwnd = if raw_handle != 0 {
                raw_handle as *mut c_void
            } else if self.hwnd != 0 {
                self.hwnd as *mut c_void
            } else {
                std::ptr::null_mut()
            };
            if hwnd.is_null() || !self.shown {
                return;
            }
            self.hwnd = hwnd as isize;
            self.ensure_non_activate_exstyle();
            if let Some((mut x, mut y)) = self.pending_move.take() {
                // 夹紧到工作区内，避免拖出屏幕后找不回来。
                let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY) };
                let mut info = MonitorInfo {
                    cb_size: std::mem::size_of::<MonitorInfo>() as u32,
                    monitor: WinRect::default(),
                    work: WinRect::default(),
                    flags: 0,
                };
                if unsafe { GetMonitorInfoW(monitor, &mut info) } != 0 {
                    let mut wr = WinRect::default();
                    unsafe { GetWindowRect(hwnd, &mut wr) };
                    let phys_w = (wr.right - wr.left).max(1);
                    let phys_h = (wr.bottom - wr.top).max(1);
                    if x < info.work.left {
                        x = info.work.left;
                    }
                    if y < info.work.top {
                        y = info.work.top;
                    }
                    if x + phys_w > info.work.right {
                        x = info.work.right - phys_w;
                    }
                    if y + phys_h > info.work.bottom {
                        y = info.work.bottom - phys_h;
                    }
                }
                unsafe {
                    SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        x,
                        y,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
                self.positioned = true;
                self.last_applied_custom = self.shared.lock().custom_pos;
            }
        }
    }
}

fn rgb_color(r: u8, g: u8, b: u8) -> Color {
    Color {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: 1.0,
    }
}

fn abgr_color(abgr: i32) -> Color {
    let value = abgr as u32;
    Color {
        r: (value & 0xff) as f32 / 255.0,
        g: ((value >> 8) & 0xff) as f32 / 255.0,
        b: ((value >> 16) & 0xff) as f32 / 255.0,
        a: ((value >> 24) & 0xff) as f32 / 255.0,
    }
}

#[cfg(windows)]
const GWL_EXSTYLE: i32 = -20;
#[cfg(windows)]
const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
#[cfg(windows)]
const WS_EX_TOOLWINDOW: u32 = 0x0008_0000;
#[cfg(windows)]
const WS_EX_APPWINDOW: u32 = 0x0004_0000;
#[cfg(windows)]
const MONITOR_DEFAULTTOPRIMARY: u32 = 1;
#[cfg(windows)]
const SWP_NOSIZE: u32 = 0x0001;
#[cfg(windows)]
const SWP_NOMOVE: u32 = 0x0002;
#[cfg(windows)]
const SWP_NOZORDER: u32 = 0x0004;
#[cfg(windows)]
const SWP_NOACTIVATE: u32 = 0x0010;
#[cfg(windows)]
const SWP_FRAMECHANGED: u32 = 0x0020;
#[cfg(windows)]
const HWND_TOPMOST: *mut c_void = -1isize as *mut c_void;

#[cfg(windows)]
#[derive(Default, Clone, Copy)]
#[repr(C)]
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
    monitor: WinRect,
    work: WinRect,
    flags: u32,
}

#[cfg(windows)]
#[link(name = "user32")]
unsafe extern "system" {
    fn GetWindowRect(hwnd: *mut c_void, rect: *mut WinRect) -> i32;
    fn GetMonitorInfoW(monitor: *mut c_void, info: *mut MonitorInfo) -> i32;
    fn MonitorFromWindow(hwnd: *mut c_void, flags: u32) -> *mut c_void;
    fn GetWindowLongW(hwnd: *mut c_void, index: i32) -> i32;
    fn SetWindowLongW(hwnd: *mut c_void, index: i32, value: i32) -> i32;
    fn SetWindowPos(
        hwnd: *mut c_void,
        insert_after: *mut c_void,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        flags: u32,
    ) -> i32;
    fn GetCursorPos(point: *mut WinPoint) -> i32;
}
