//! CPUI 候选窗窗口：状态共享、事件循环与绘制。
//!
//! 每个 `hrime::UI` 实例对应一个 [`UiHandle`]：它起一个独立线程跑 CPUI 的
//! 窗口循环（`cpui::run` 的窗口带 `focused(false)` / `skip_taskbar`，不抢
//! 焦点、不进任务栏），TSF 线程通过共享状态与 [`Waker`] 驱动它。
//!
//! 鼠标交互（点击选词、滚轮翻页、悬停高亮）在 CPUI 线程判定后经 C 回调交回
//! C++ 薄胶水，后者用 `PostMessage` 转到 TSF 线程再调原来的 `UICallbackFunc`，
//! 保持与旧版窗口同线程回调的语义。

use std::sync::{Arc, Mutex};
use std::time::Instant;

use cpui::{App, AppControl, Color, Font, Options, Painter, Rect, Ui, Waker, Window};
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
}

impl Shared {
    fn new(preview: bool) -> Self {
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

impl UiHandle {
    pub fn spawn(preview: bool) -> Box<Self> {
        let shared = Arc::new(Shared::new(preview));
        let thread_shared = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("hrime-ui".to_string())
            .spawn(move || {
                let app = UiApp::new(thread_shared);
                let options = Options::new("HRime Candidate")
                    .size(2.0, 2.0)
                    .position(-10000.0, -10000.0)
                    .resizable(false)
                    .decorations(false)
                    .transparent(true)
                    .always_on_top(true)
                    .focused(false)
                    .skip_taskbar(true)
                    .visible(false);
                let _ = cpui::run(options, app);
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
    last_pos: Option<(f32, f32)>,
    last_size: Option<(f32, f32)>,
    hover_local: Option<usize>,
    last_pointer: Option<(f32, f32)>,
    pressed_item: Option<usize>,
}

impl UiApp {
    fn new(shared: Arc<Shared>) -> Self {
        Self {
            shared,
            shown: false,
            last_pos: None,
            last_size: None,
            hover_local: None,
            last_pointer: None,
            pressed_item: None,
        }
    }
}

impl App for UiApp {
    fn update(&mut self, app: &mut AppControl<'_>) {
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
            return;
        }
        if visible && !self.shown {
            app.show_window(Window::MAIN);
            self.shown = true;
        } else if !visible && self.shown {
            app.hide_window(Window::MAIN);
            self.shown = false;
        }
    }

    fn ui(&mut self, ui: &mut Ui<'_>) {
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

        // 逻辑屏幕坐标：CPUI 的窗口位置/尺寸以逻辑像素计，物理光标矩形除以缩放。
        let mut scale = scale_hint;
        if scale <= 0.0 {
            scale = ui
                .window_monitor()
                .map(|monitor| monitor.scale)
                .filter(|scale| *scale > 0.0)
                .unwrap_or(1.0);
            self.shared.lock().scale = scale;
        }
        let logical_rect = |rect: [i32; 4]| -> (f32, f32, f32, f32) {
            (
                rect[0] as f32 / scale,
                rect[1] as f32 / scale,
                rect[2] as f32 / scale,
                rect[3] as f32 / scale,
            )
        };

        let mut reposition = false;
        let (mut want_x, mut want_y) = self.last_pos.unwrap_or((-10000.0, -10000.0));
        if preview {
            if let Some(anchor) = anchor {
                let (l, t, r, b) = logical_rect(anchor);
                want_x = l + ((r - l) - plan_w) / 2.0;
                want_y = t + ((b - t) - plan_h) / 2.0;
            }
        } else if let Some(cursor) = input_phys {
            let (l, t, r, b) = logical_rect(cursor);
            let _ = r;
            want_x = l;
            want_y = b;
            let monitor = ui
                .monitors()
                .iter()
                .find(|m| m.work_area.contains(l, t))
                .copied()
                .or_else(|| ui.window_monitor());
            if let Some(monitor) = monitor {
                let area = monitor.work_area;
                let right = area.x + area.w - plan_w;
                let bottom = area.y + area.h - plan_h;
                if want_x > right {
                    want_x = right;
                }
                if want_x < area.x {
                    want_x = area.x;
                }
                if want_y > bottom {
                    want_y = t - plan_h - 6.0;
                    reposition = true;
                }
                if want_y < area.y {
                    want_y = area.y;
                }
            }
        }
        if want_x != self.last_pos.map(|p| p.0).unwrap_or(f32::NAN)
            || want_y != self.last_pos.map(|p| p.1).unwrap_or(f32::NAN)
        {
            ui.set_window_position(want_x, want_y);
            self.last_pos = Some((want_x, want_y));
        }
        if (plan_w - self.last_size.map(|s| s.0).unwrap_or(-1.0)).abs() > 0.01
            || (plan_h - self.last_size.map(|s| s.1).unwrap_or(-1.0)).abs() > 0.01
        {
            ui.set_window_size(plan_w, plan_h);
            self.last_size = Some((plan_w, plan_h));
        }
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
        let canvas_w = plan_w.ceil().max(1.0);
        let canvas_h = plan_h.ceil().max(1.0);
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

fn draw_candidate(p: &mut Painter<'_>, plan: &LayoutPlan, snapshot: &Snapshot, hover_local: Option<usize>) {
    let style = &snapshot.style;
    let radius = style.round_corner.max(0) as f32;

    // 阴影：在内容四周铺一层半透明圆角，近似 C++ 的 D2D 阴影。
    if style.shadow_radius > 0 {
        let shadow = to_color(style.shadow_color);
        if shadow.a > 0.0 {
            let blur = style.shadow_radius as f32;
            p.rounded(
                Rect::new(
                    plan.content.x + style.shadow_offset_x as f32 - blur * 0.5,
                    plan.content.y + style.shadow_offset_y as f32 - blur * 0.5,
                    plan.content.w + blur,
                    plan.content.h + blur,
                ),
                radius + blur * 0.5,
                shadow,
            );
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
                radius + border,
                border_color,
            );
        }
    }
    p.rounded(rect_of(plan.content), radius, to_color(style.back_color));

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
        if fill.a > 0.0 {
            p.rounded(rect_of(item.rect), radius.max(2.0).min(item.rect.h / 2.0), fill);
        }
        if active {
            let border_color = to_color(style.hilited_candidate_border_color);
            if border_color.a > 0.0 {
                // 用一条紧贴高亮框的细线示意边框（Painter 没有描边矩形）。
                let r = rect_of(item.rect);
                p.line((r.x, r.y), (r.x + r.w, r.y), 1.0, border_color);
                p.line((r.x, r.y + r.h), (r.x + r.w, r.y + r.h), 1.0, border_color);
            }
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
    }

    if let Some(pages) = &plan.pages {
        let prev_color = to_color(style.prevpage_color);
        let next_color = to_color(style.nextpage_color);
        if pages.show_prev && prev_color.a > 0.0 {
            p.text(
                Font::ui(plan.fonts.preedit.max(8.0)),
                (pages.prev.x, pages.prev.y),
                "<",
                prev_color,
            );
        }
        if pages.show_next && next_color.a > 0.0 {
            p.text(
                Font::ui(plan.fonts.preedit.max(8.0)),
                (pages.next.x, pages.next.y),
                ">",
                next_color,
            );
        }
    }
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
