//! PE 悬浮工具栏：品牌菜单、中/英、全/半角（Sogou 月相）、软键盘与标点。
//!
//! 独立于候选窗的第二个 CPUI 小窗口（自带线程与事件循环），配色跟随 `hrime` 主题样式。
//! 点击回调通过 `Callback` 跨线程抛回 C++ 胶水层，由胶水层 PostMessage 回 TSF 线程执行。

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use cpui::{
    App, AppControl, Color, ColorStop, FillRule, Font, FontKind, FontSpec, FontStack, GradientShape,
    Options, Painter, Path, Rect, Ui, Waker, Window,
};

use crate::log_ui;

/// 工具栏动作码（C++ `Toolbar::SetCallback` 收到同一个整数）：
/// 1 切换中/英，2 切换中/英标点，3 切换全/半角，4 打开输入法设置，5 打开软键盘。
pub const TOOLBAR_ACTION_ASCII: i32 = 1;
pub const TOOLBAR_ACTION_PUNCT: i32 = 2;
pub const TOOLBAR_ACTION_FULL_SHAPE: i32 = 3;
pub const TOOLBAR_ACTION_SETTINGS: i32 = 4;
pub const TOOLBAR_ACTION_KEYBOARD: i32 = 5;

/// 窗口逻辑尺寸（含四周透明阴影留白）。
const WIN_W: f32 = 232.0;
const WIN_H: f32 = 48.0;
/// 卡片外框 `(x, y, w, h)` 与圆角。
const CARD_X: f32 = 6.0;
const CARD_Y: f32 = 6.0;
const CARD_W: f32 = 220.0;
const CARD_H: f32 = 36.0;
const CARD_RADIUS: f32 = 10.0;

/// 五个点击热区 x 与宽度，顺序：logo、中/英、全/半角、软键盘、标点（最右）。
const ZONE_X: [f32; 5] = [16.0, 52.0, 93.0, 134.0, 175.0];
const ZONE_W: [f32; 5] = [36.0, 41.0, 41.0, 41.0, 41.0];
const ZONE_Y: f32 = 8.0;
const ZONE_H: f32 = 32.0;
const ZONE_ACTIONS: [i32; 5] = [
    TOOLBAR_ACTION_SETTINGS,
    TOOLBAR_ACTION_ASCII,
    TOOLBAR_ACTION_FULL_SHAPE,
    TOOLBAR_ACTION_KEYBOARD,
    TOOLBAR_ACTION_PUNCT,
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
    // 中/英与标点固定走内嵌裁剪 MiSans，保证 WinPE 缺系统字体时字形仍与图标风格一致。
    let mut fonts = crate::window::candidate_font_set();
    let misans_kind = fonts.add(FontStack::proportional(vec![FontSpec::Bytes(
        crate::window::EMBEDDED_FALLBACK_FONT,
    )]));
    let app = ToolbarApp::new(shared, misans_kind);
    let options = Options::new("HRime Toolbar")
        .size(WIN_W, WIN_H)
        .resizable(false)
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .focused(false)
        .skip_taskbar(true)
        .visible(false)
        .fonts(fonts);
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
    misans_kind: FontKind,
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
    fn new(shared: Arc<ToolbarShared>, misans_kind: FontKind) -> Self {
        Self {
            shared,
            misans_kind,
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
        (0..5).find(|i| {
            let start = ZONE_X[*i];
            let end = start + ZONE_W[*i];
            if *i + 1 == 5 {
                x >= start && x <= end
            } else {
                x >= start && x < end
            }
        })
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

        let mut hilite = abgr_color(state.hilited_back_color);
        if hilite.a < 0.15 {
            hilite = Color { r: 0.678, g: 0.373, b: 0.490, a: 0.14 };
        }

        for zone in 0..5 {
            let hovered = self.hover_zone == Some(zone);
            if hovered {
                p.rounded(
                    Rect::new(ZONE_X[zone] + 2.0, ZONE_Y, ZONE_W[zone] - 4.0, ZONE_H),
                    6.0,
                    hilite,
                );
            }
        }

        // 1) 品牌 logo：与 `hrime.svg` / `hrime.ico` 一致（紫渐变圆角方块 + 三条白竖条），点击打开设置。
        let logo_size = 22.0;
        draw_brand_logo(
            p,
            ZONE_X[0] + (ZONE_W[0] - logo_size) * 0.5,
            CARD_Y + (CARD_H - logo_size) * 0.5,
            logo_size,
        );

        // Sogou 图标蓝 #5194d2：中/英、全/半角、软键盘、标点四个功能图标统一色调。
        let icon_color = rgb_color(0x51, 0x94, 0xd2);
        let cy = CARD_Y + CARD_H * 0.5;

        // 2) 中/英切换（第 1 个功能键）：裁剪 MiSans 字形，按真实墨盒中心对齐热区中心。
        let ascii_text = if state.ascii_mode { "英" } else { "中" };
        let ascii_size = 19.0;
        let ascii_font = Font::new(self.misans_kind, ascii_size);
        let ascii_cx = ZONE_X[1] + ZONE_W[1] * 0.5;
        let ascii_rel_cy = if state.ascii_mode { 0.670 } else { 0.660 };
        p.text(
            ascii_font,
            (
                ascii_cx - 0.5 * ascii_size,
                cy - ascii_rel_cy * ascii_size,
            ),
            ascii_text,
            icon_color,
        );

        // 3) 全/半角（第 2 个功能键）：Sogou 月相图标，月牙=半角、满月=全角。
        let half_cx = ZONE_X[2] + ZONE_W[2] * 0.5;
        draw_full_shape_icon(p, half_cx, cy, state.full_shape, icon_color);

        // 4) 软键盘（第 3 个功能键）：Sogou 蓝底圆角键盘 + 白色键位网格，点击调 HKeyboard / OSK。
        let kbd_cx = ZONE_X[3] + ZONE_W[3] * 0.5;
        draw_keyboard_icon(p, kbd_cx, cy, icon_color);

        // 5) 标点（最右一处）：裁剪 MiSans 字符，中文仿 Sogou 左上 `。` + 右下 `，` 错位布局。
        let punct_cx = ZONE_X[4] + ZONE_W[4] * 0.5;
        draw_punct_misans(p, self.misans_kind, punct_cx, cy, state.ascii_punct, icon_color);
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

/// 向 `path` 追加一个闭合圆（4 段三次贝塞尔逼近，k = 4*(√2-1)/3）。
fn push_circle(path: &mut Path, cx: f32, cy: f32, r: f32) {
    const K: f32 = 0.552_284_8;
    let kr = r * K;
    path.move_to(cx, cy - r)
        .cubic_to(cx + kr, cy - r, cx + r, cy - kr, cx + r, cy)
        .cubic_to(cx + r, cy + kr, cx + kr, cy + r, cx, cy + r)
        .cubic_to(cx - kr, cy + r, cx - r, cy + kr, cx - r, cy)
        .cubic_to(cx - r, cy - kr, cx - kr, cy - r, cx, cy - r)
        .close();
}

/// 画 `hrime.svg` 品牌标（与设置页标题栏、任务栏图标同源）：紫渐变超椭圆感圆角底 + 三条白竖条。
fn draw_brand_logo(p: &mut Painter<'_>, x: f32, y: f32, size: f32) {
    p.fill_gradient(
        Rect::new(x, y, size, size),
        size * (52.0 / 256.0),
        GradientShape::Linear(180.0),
        &[
            ColorStop::new(rgb_color(0xbf, 0xac, 0xe4), 0.0),
            ColorStop::new(rgb_color(0xa5, 0x83, 0xdf), 0.5),
            ColorStop::new(rgb_color(0x7f, 0x56, 0xbc), 1.0),
        ],
    );
    let s = size / 256.0;
    for (bx, by, bw, bh) in [
        (54.75, 77.0, 34.0, 102.0),
        (111.0, 46.5, 34.0, 163.0),
        (167.25, 67.0, 34.0, 122.0),
    ] {
        p.rounded(
            Rect::new(x + bx * s, y + by * s, bw * s, bh * s),
            17.0 * s,
            rgb_color(0xff, 0xff, 0xff),
        );
    }
}

/// Sogou 月相全/半角：双圆参数对参考像素拟合 IoU = 1.0（外圆 r=6.5，内圆相对外圆偏移 (-4.5, -3.5)、r=7.0）。
/// 半角用 EvenOdd 挖空内圆（凸弧朝右下、缺口朝左上，自动透出悬停底色），全角画实心满月。
fn draw_full_shape_icon(p: &mut Painter<'_>, cx: f32, cy: f32, full_shape: bool, color: Color) {
    // 参考像素墨迹外接框为 12×12，缩放到 14×14；墨迹外接框中心相对外圆心偏移 (+0.5, +0.25)。
    let s = 14.0 / 12.0;
    let ox = cx - 0.5 * s;
    let oy = cy - 0.25 * s;
    if full_shape {
        let r = 6.5 * s;
        p.rounded(Rect::new(cx - r, cy - r, r * 2.0, r * 2.0), r, color);
    } else {
        let mut path = Path::new();
        push_circle(&mut path, ox, oy, 6.5 * s);
        push_circle(&mut path, ox - 4.5 * s, oy - 3.5 * s, 7.0 * s);
        p.fill_path(&path, FillRule::EvenOdd, color);
    }
}

/// Sogou 风格软键盘：蓝色圆角键盘体（16.5×15）+ 上两行各四键与底行「小键 + 长空格」白键。
fn draw_keyboard_icon(p: &mut Painter<'_>, cx: f32, cy: f32, color: Color) {
    p.rounded(Rect::new(cx - 8.25, cy - 7.5, 16.5, 15.0), 2.2, color);
    let white = rgb_color(0xff, 0xff, 0xff);
    for row_y in [-5.1, -1.4] {
        for col_x in [-6.25, -2.88, 0.49, 3.86] {
            p.rounded(Rect::new(cx + col_x, cy + row_y, 2.4, 2.8), 0.4, white);
        }
    }
    p.rounded(Rect::new(cx - 6.25, cy + 2.3, 2.4, 2.8), 0.4, white);
    p.rounded(Rect::new(cx - 2.88, cy + 2.3, 9.14, 2.8), 0.4, white);
}

/// 用内嵌裁剪 MiSans 画标点图标：中文仿 Sogou 左上 `。` + 右下 `，` 错位布局，英文为错位 `.` + `,`。
/// `x/y` 按各字符光栅化实测的真实墨盒中心相对 `p.text` 顶点的 em 偏移换算。
fn draw_punct_misans(
    p: &mut Painter<'_>,
    kind: FontKind,
    cx: f32,
    cy: f32,
    ascii_punct: bool,
    color: Color,
) {
    if !ascii_punct {
        let fs = 15.0;
        let font = Font::new(kind, fs);
        // 墨盒中心偏移：。 = (0.25, 0.985) em，， = (0.24, 1.075) em。
        p.text(font, (cx - 3.2 - 0.25 * fs, cy - 3.4 - 0.985 * fs), "。", color);
        p.text(font, (cx + 3.2 - 0.24 * fs, cy + 3.3 - 1.075 * fs), "，", color);
    } else {
        let fs = 18.0;
        let font = Font::new(kind, fs);
        // 墨盒中心偏移：. = (0.125, 0.995) em，, = (0.13, 1.075) em。
        p.text(font, (cx - 3.0 - 0.125 * fs, cy + 2.2 - 0.995 * fs), ".", color);
        p.text(font, (cx + 2.8 - 0.13 * fs, cy + 2.6 - 1.075 * fs), ",", color);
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
