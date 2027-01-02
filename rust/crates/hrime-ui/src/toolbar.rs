//! 悬浮工具栏：与候选窗共用宿主事件循环（`crate::host`），窗口/状态进程内单例；
//! `visible_owner` 防非焦点句柄误 Hide，动作只回调给显示所有者，回调经 C++ PostMessage 回 TSF 线程。

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use cpui::{
    App, AppControl, Color, ColorStop, Font, FontKind, GradientShape, Options, Painter, Rect, Ui,
    Waker, Window,
};

use crate::log_ui;

/// 工具栏动作码（C++ `Toolbar::SetCallback` 收到同一个整数）：
/// 1 切换中/英，2 切换中/英标点，3 切换全/半角，4 打开输入法设置，5 打开软键盘，6 右键菜单。
pub const TOOLBAR_ACTION_ASCII: i32 = 1;
pub const TOOLBAR_ACTION_PUNCT: i32 = 2;
pub const TOOLBAR_ACTION_FULL_SHAPE: i32 = 3;
pub const TOOLBAR_ACTION_SETTINGS: i32 = 4;
pub const TOOLBAR_ACTION_KEYBOARD: i32 = 5;
pub const TOOLBAR_ACTION_CONTEXT_MENU: i32 = 6;

/// 窗口逻辑尺寸（含四周透明阴影留白）。参考 175% DPI 下微信状态栏：卡片约 124×24 逻辑像素。
const WIN_W: f32 = 132.0;
const WIN_H: f32 = 34.0;
/// 卡片外框 `(x, y, w, h)` 与圆角。
const CARD_X: f32 = 4.0;
const CARD_Y: f32 = 4.0;
const CARD_W: f32 = 124.0;
const CARD_H: f32 = 24.0;
const CARD_RADIUS: f32 = 6.0;

/// 五个点击热区 x 与宽度，顺序：logo、中/英、全/半角、软键盘、标点（最右），各 24px 等宽。
const ZONE_X: [f32; 5] = [4.0, 28.0, 52.0, 76.0, 100.0];
const ZONE_W: [f32; 5] = [24.0; 5];
const ZONE_Y: f32 = 5.0;
const ZONE_H: f32 = 22.0;
const ZONE_ACTIONS: [i32; 5] = [
    TOOLBAR_ACTION_SETTINGS,
    TOOLBAR_ACTION_ASCII,
    TOOLBAR_ACTION_FULL_SHAPE,
    TOOLBAR_ACTION_KEYBOARD,
    TOOLBAR_ACTION_PUNCT,
];

/// 置顶重申间隔：显示期间周期把工具栏提回 `HWND_TOPMOST` 最顶，避免被其它置顶窗压住。
const TOPMOST_ASSERT_INTERVAL: Duration = Duration::from_millis(800);

pub(crate) fn toolbar_window() -> Window {
    Window::named("hrime-toolbar")
}

pub(crate) fn toolbar_window_options() -> Options {
    Options::new("HRime Toolbar")
        .size(WIN_W, WIN_H)
        .resizable(false)
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .focused(false)
        .skip_taskbar(true)
        .visible(false)
}

#[derive(Clone, Copy)]
struct Callback {
    func: usize,
    data: usize,
}

#[derive(Clone)]
struct ToolbarState {
    visible: bool,
    ascii_mode: bool,
    ascii_punct: bool,
    full_shape: bool,
    back_color: i32,
    text_color: i32,
    hilited_back_color: i32,
    border_color: i32,
    custom_pos: Option<(i32, i32)>,
    callbacks: HashMap<u64, Callback>,
    visible_owner: Option<u64>,
}

impl Default for ToolbarState {
    fn default() -> Self {
        Self {
            visible: false,
            ascii_mode: false,
            ascii_punct: false,
            full_shape: false,
            back_color: 0xffff_ffffu32 as i32,
            text_color: 0xff2a_2023u32 as i32,
            hilited_back_color: 0xfffc_eef3u32 as i32,
            border_color: 0,
            custom_pos: None,
            callbacks: HashMap::new(),
            visible_owner: None,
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

    pub fn set_callback(&self, id: u64, func: usize, data: usize) {
        {
            let mut state = self.lock();
            if func != 0 {
                state.callbacks.insert(id, Callback { func, data });
            } else {
                state.callbacks.remove(&id);
            }
        }
        self.wake();
    }

    pub fn remove_handle(&self, id: u64) {
        {
            let mut state = self.lock();
            state.callbacks.remove(&id);
            if state.visible_owner == Some(id) {
                state.visible_owner = state.callbacks.keys().min().copied();
                if state.visible_owner.is_none() {
                    state.visible = false;
                }
            }
        }
        self.wake();
    }

    /// 只有当前显示所有者本人才能 Hide，防非焦点实例晚到的 Hide 误关工具栏。
    pub fn set_visible(&self, id: u64, visible: bool) {
        {
            let mut state = self.lock();
            if visible {
                state.visible = true;
                state.visible_owner = Some(id);
            } else if state.visible_owner == Some(id) || state.visible_owner.is_none() {
                state.visible = false;
                state.visible_owner = None;
            }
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

    /// 动作发给 `visible_owner`，无所有者时兜底最早注册的句柄；不广播以免多实例重复响应。
    fn emit(&self, action: i32) {
        let callback = {
            let state = self.lock();
            state
                .visible_owner
                .and_then(|owner| state.callbacks.get(&owner).copied())
                .or_else(|| {
                    state
                        .callbacks
                        .iter()
                        .min_by_key(|(id, _)| **id)
                        .map(|(_, cb)| *cb)
                })
        };
        if let Some(Callback { func, data }) = callback {
            let func: extern "C" fn(*mut c_void, i32, i32) =
                unsafe { std::mem::transmute(func) };
            func(data as *mut c_void, action, 0);
        }
    }
}

static GLOBAL_TOOLBAR: OnceLock<Arc<ToolbarShared>> = OnceLock::new();
static NEXT_TOOLBAR_HANDLE_ID: AtomicU64 = AtomicU64::new(1);

pub fn global_toolbar() -> Arc<ToolbarShared> {
    Arc::clone(GLOBAL_TOOLBAR.get_or_init(|| {
        Arc::new(ToolbarShared {
            state: Mutex::new(ToolbarState::default()),
            waker: Mutex::new(None),
            hwnd: AtomicIsize::new(0),
        })
    }))
}

/// FFI 句柄：指向进程内共享的工具栏单例，句柄销毁只注销自己的回调，不关共享窗口或事件循环。
pub struct ToolbarHandle {
    pub shared: Arc<ToolbarShared>,
    pub id: u64,
}

impl ToolbarHandle {
    pub fn spawn() -> Box<Self> {
        let shared = global_toolbar();
        let id = NEXT_TOOLBAR_HANDLE_ID.fetch_add(1, Ordering::Relaxed);
        crate::host::ensure_host_started();
        shared.wake();
        log_ui(&format!("toolbar handle registered id={id}"));
        Box::new(Self { shared, id })
    }

    pub fn destroy(&mut self) {
        self.shared.remove_handle(self.id);
    }
}

impl Drop for ToolbarHandle {
    fn drop(&mut self) {
        self.destroy();
    }
}

pub(crate) struct ToolbarApp {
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
    last_topmost_assert: Option<Instant>,
}

impl ToolbarApp {
    pub(crate) fn new(shared: Arc<ToolbarShared>, misans_kind: FontKind) -> Self {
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
            last_topmost_assert: None,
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
            let margin_x = (18.0 * scale) as i32;
            let margin_y = (16.0 * scale) as i32;
            let bottom_limit = work_bottom_limit(&info, scale);
            (info.work.right - phys_w - margin_x, bottom_limit - phys_h - margin_y)
        }
    }

    #[cfg(not(windows))]
    fn compute_default_pos(&self) -> (i32, i32) {
        (100, 100)
    }

    fn draw(&self, p: &mut Painter<'_>, state: &ToolbarState) {
        // 软阴影：与候选窗相同的同心圆角叠加法，限制在窗口透明留白内不外溢硬边。
        let shadow_alpha = 0.018_f32;
        for step in 0..8 {
            let t = step as f32 / 7.0;
            let spread = 4.0 * (1.0 - t);
            p.rounded(
                Rect::new(
                    CARD_X - spread,
                    CARD_Y - spread + 0.8,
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
            ring_color = Color { r: 0.45, g: 0.38, b: 0.41, a: 0.20 };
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
        back.a = 1.0;
        p.rounded(
            Rect::new(CARD_X, CARD_Y, CARD_W, CARD_H),
            CARD_RADIUS,
            back,
        );

        let mut hilite = abgr_color(state.hilited_back_color);
        if hilite.a < 0.15 {
            hilite = Color { r: 0.988, g: 0.933, b: 0.953, a: 1.0 };
        }

        for zone in 0..5 {
            let hovered = self.hover_zone == Some(zone);
            if hovered {
                p.rounded(
                    Rect::new(ZONE_X[zone] + 1.0, ZONE_Y, ZONE_W[zone] - 2.0, ZONE_H),
                    4.0,
                    hilite,
                );
            }
        }

        // 1) 品牌 logo：与 `hrime.svg` / `hrime.ico` 一致（紫渐变圆角方块 + 三条白竖条），点击打开设置。
        let logo_size = 14.0;
        draw_brand_logo(
            p,
            ZONE_X[0] + (ZONE_W[0] - logo_size) * 0.5,
            CARD_Y + (CARD_H - logo_size) * 0.5,
            logo_size,
        );

        // 参考上一版（R13）样式：图标/文字统一用样式文字色 `text_color`，悬停铺 `hilited_back_color` 淡粉。
        let mut icon_color = abgr_color(state.text_color);
        icon_color.a = 1.0;
        let cy = CARD_Y + CARD_H * 0.5;

        // 2) 中/英切换：裁剪 MiSans 字形，按真实墨盒中心对齐热区中心。
        let ascii_text = if state.ascii_mode { "英" } else { "中" };
        let ascii_size = 13.5;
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

        // 3) 全/半角：Sogou 月相图标，月牙=半角、满月=全角。
        let half_cx = ZONE_X[2] + ZONE_W[2] * 0.5;
        let half_bg = if self.hover_zone == Some(2) {
            blend_over(hilite, back)
        } else {
            back
        };
        draw_full_shape_icon(p, half_cx, cy, state.full_shape, icon_color, half_bg);

        // 4) 软键盘：圆角键盘体 + 键位网格（键位透出所在热区底色），点击调 HKeyboard / FreeVK / OSK。
        let kbd_cx = ZONE_X[3] + ZONE_W[3] * 0.5;
        let key_bg = if self.hover_zone == Some(3) {
            blend_over(hilite, back)
        } else {
            back
        };
        draw_keyboard_icon(p, kbd_cx, cy, icon_color, key_bg);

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
        let (visible, custom_pos) = {
            let state = self.shared.lock();
            (state.visible, state.custom_pos)
        };
        if visible != self.shown {
            if visible {
                app.show_window(Window::MAIN);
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
            } else if !self.positioned && self.pending_move.is_none() && self.hwnd != 0 {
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
        if !snapshot.visible {
            return;
        }

        // 右键：交回 TSF 线程弹原生 Win32 菜单（同 TSF 语言栏菜单风格）。
        if ui.input().secondary {
            self.shared.emit(TOOLBAR_ACTION_CONTEXT_MENU);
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
        } else {
            // 低频重绘驱动 `after_frame` 周期重申置顶，防被其它置顶窗盖住。
            ui.request_repaint_after(Duration::from_millis(400));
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
            let mut moved = false;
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
                    let bottom_limit = work_bottom_limit(&info, (phys_h as f32 / WIN_H).max(0.5));
                    if y + phys_h > bottom_limit {
                        y = bottom_limit - phys_h;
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
                self.last_topmost_assert = Some(Instant::now());
                moved = true;
            }
            // 显示期间节流重申置顶；前台弹出原生菜单（#32768）时跳过，避免工具栏盖住菜单项。
            if !moved
                && self
                    .last_topmost_assert
                    .map_or(true, |at| at.elapsed() >= TOPMOST_ASSERT_INTERVAL)
                && !popup_menu_foreground()
            {
                unsafe {
                    if IsWindowVisible(hwnd) == 0 {
                        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                    }
                    SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                }
                self.last_topmost_assert = Some(Instant::now());
            }
        }
    }
}

/// 工作区下沿：若任务栏未上报工作区（如部分精简系统），按 48 逻辑像素预估任务栏高度避开。
#[cfg(windows)]
fn work_bottom_limit(info: &MonitorInfo, scale: f32) -> i32 {
    if info.work.bottom < info.monitor.bottom {
        info.work.bottom
    } else {
        info.monitor.bottom - (48.0 * scale) as i32
    }
}

#[cfg(windows)]
fn popup_menu_foreground() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_null() {
            return false;
        }
        let mut buf = [0u16; 16];
        let len = GetClassNameW(fg, buf.as_mut_ptr(), 16);
        len > 0 && String::from_utf16_lossy(&buf[..len as usize]) == "#32768"
    }
}

#[cfg(not(windows))]
fn popup_menu_foreground() -> bool {
    false
}

/// 把前景半透明色按 source-over 合成到不透明背景色上，得到与视觉完全一致的不透明底色。
fn blend_over(fg: Color, bg: Color) -> Color {
    let a = fg.a + bg.a * (1.0 - fg.a);
    if a <= 0.0001 {
        return Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };
    }
    Color {
        r: (fg.r * fg.a + bg.r * bg.a * (1.0 - fg.a)) / a,
        g: (fg.g * fg.a + bg.g * bg.a * (1.0 - fg.a)) / a,
        b: (fg.b * fg.a + bg.b * bg.a * (1.0 - fg.a)) / a,
        a,
    }
}

/// 画 `hrime.svg` 品牌标（与设置页标题栏、任务栏图标同源）：紫渐变圆角底 + 三条白竖条。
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

/// 月相全/半角：实心外圆 + 热区底色内圆覆盖出月牙（避开 EvenOdd 挖空异常）；全角为实心圆。
fn draw_full_shape_icon(
    p: &mut Painter<'_>,
    cx: f32,
    cy: f32,
    full_shape: bool,
    color: Color,
    bg: Color,
) {
    let r = 5.4_f32;
    p.rounded(Rect::new(cx - r, cy - r, r * 2.0, r * 2.0), r, color);
    if !full_shape {
        let ir = r * 0.98;
        let icx = cx - 0.52 * r;
        let icy = cy - 0.45 * r;
        p.rounded(Rect::new(icx - ir, icy - ir, ir * 2.0, ir * 2.0), ir, bg);
    }
}

/// 软键盘：镂空键盘外框 + 顶行四键与底行「小键 + 空格长键」。
fn draw_keyboard_icon(p: &mut Painter<'_>, cx: f32, cy: f32, color: Color, key_bg: Color) {
    p.rounded(Rect::new(cx - 6.5, cy - 4.6, 13.0, 9.2), 1.8, color);
    p.rounded(Rect::new(cx - 5.15, cy - 3.25, 10.3, 6.5), 0.9, key_bg);
    for dx in [-3.85, -1.3, 1.3, 3.85] {
        p.rounded(Rect::new(cx + dx - 0.725, cy - 2.375, 1.45, 1.45), 0.25, color);
    }
    p.rounded(Rect::new(cx - 4.45, cy + 0.9, 1.45, 1.45), 0.25, color);
    p.rounded(Rect::new(cx - 2.35, cy + 0.9, 6.8, 1.45), 0.25, color);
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
        let fs = 11.5;
        let font = Font::new(kind, fs);
        // 墨盒中心偏移：。 = (0.25, 0.985) em，， = (0.24, 1.075) em。
        p.text(font, (cx - 2.4 - 0.25 * fs, cy - 2.3 - 0.985 * fs), "。", color);
        p.text(font, (cx + 2.4 - 0.24 * fs, cy + 2.4 - 1.075 * fs), "，", color);
    } else {
        let fs = 13.5;
        let font = Font::new(kind, fs);
        // 墨盒中心偏移：. = (0.125, 0.995) em，, = (0.13, 1.075) em。
        p.text(font, (cx - 2.1 - 0.125 * fs, cy + 1.8 - 0.995 * fs), ".", color);
        p.text(font, (cx + 2.1 - 0.13 * fs, cy + 2.2 - 1.075 * fs), ",", color);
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
const SWP_SHOWWINDOW: u32 = 0x0040;
#[cfg(windows)]
const SW_SHOWNOACTIVATE: i32 = 4;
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
    fn IsWindowVisible(hwnd: *mut c_void) -> i32;
    fn ShowWindow(hwnd: *mut c_void, cmd_show: i32) -> i32;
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
    fn GetForegroundWindow() -> *mut c_void;
    fn GetClassNameW(hwnd: *mut c_void, buf: *mut u16, max: i32) -> i32;
}
