//! 候选窗布局计算。

use hrime_ipc::model::{LayoutAlignType, LayoutType, UIStyle};
use hrime_ipc::model::Context;

/// 与 `include/HRimeUI.h` 的 `INLINE_PREEDIT_CAPABLE` 一致。
pub const INLINE_PREEDIT_CAPABLE: i32 = 1;

/// 与 C++ `StandardLayout::IsInlinePreedit()` 一致：开关、客户端能力与非全屏
/// 布局三者同时满足才算内联预编辑。
pub fn is_inline_preedit(style: &UIStyle) -> bool {
    style.inline_preedit
        && (style.client_caps & INLINE_PREEDIT_CAPABLE) != 0
        && !matches!(
            style.layout_type,
            LayoutType::LAYOUT_HORIZONTAL_FULLSCREEN
                | LayoutType::LAYOUT_VERTICAL_FULLSCREEN
                | LayoutType::LAYOUT_VERTICAL_TEXT_FULLSCREEN
        )
}

/// 与 `view::CandidateView` 一致的排列方向。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Horizontal,
    Vertical,
    VerticalText,
}

impl Direction {
    pub fn from_layout(layout_type: LayoutType) -> Self {
        match layout_type {
            LayoutType::LAYOUT_HORIZONTAL | LayoutType::LAYOUT_HORIZONTAL_FULLSCREEN => {
                Direction::Horizontal
            }
            LayoutType::LAYOUT_VERTICAL_TEXT | LayoutType::LAYOUT_VERTICAL_TEXT_FULLSCREEN => {
                Direction::VerticalText
            }
            _ => Direction::Vertical,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            x,
            y,
            w: w.max(0.0),
            h: h.max(0.0),
        }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }

    pub fn inflate(&self, dx: f32, dy: f32) -> Self {
        Self::new(self.x - dx, self.y - dy, self.w + dx * 2.0, self.h + dy * 2.0)
    }

    pub fn offset(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
    }
}

/// 一个候选项在窗口里的位置与要画的文字。
#[derive(Clone, Debug, Default)]
pub struct ItemLayout {
    pub label: RectF,
    pub text: RectF,
    pub comment: RectF,
    /// 高亮底框 / 点击命中区域（已含 `hilite_padding`）。
    pub rect: RectF,
    pub label_str: String,
    pub text_str: String,
    pub comment_str: String,
    pub highlighted: bool,
}

#[derive(Clone, Debug, Default)]
pub struct PageLayout {
    pub prev: RectF,
    pub next: RectF,
    pub show_prev: bool,
    pub show_next: bool,
}

/// 高亮候选的标记：`mark_text` 非空时画文字，否则按 C++ `_CalcMarkMetrics`
/// 用 `|` 的行高推出小竖条的宽高。
#[derive(Clone, Debug, Default)]
pub struct MarkLayout {
    pub width: f32,
    pub height: f32,
    /// `Some` 表示画文字，`None` 表示画圆角竖条。
    pub text: Option<String>,
}

/// 字号（逻辑像素），绘制文字时用。
#[derive(Clone, Copy, Debug, Default)]
pub struct FontSizes {
    pub preedit: f32,
    pub label: f32,
    pub comment: f32,
}

/// 一帧的完整布局结果。
#[derive(Clone, Debug, Default)]
pub struct LayoutPlan {
    pub window_w: f32,
    pub window_h: f32,
    /// 背景（含圆角边框）所占矩形，已经加过阴影/边框偏移。
    pub content: RectF,
    pub preedit: Option<(RectF, String)>,
    pub aux: Option<(RectF, String)>,
    pub items: Vec<ItemLayout>,
    pub pages: Option<PageLayout>,
    pub mark: Option<MarkLayout>,
    pub direction: Direction,
    pub fonts: FontSizes,
}

impl Default for Direction {
    fn default() -> Self {
        Direction::Vertical
    }
}

/// 字号的磅到逻辑像素换算（96 DPI）。
pub fn point_to_px(point: i32) -> f32 {
    if point <= 0 {
        0.0
    } else {
        point as f32 * 4.0 / 3.0
    }
}

/// 单行文字高度估算：CPUI 的 `Painter::text` 不返回高度，用字号乘行高系数。
pub fn line_height(px: f32, linespacing: i32) -> f32 {
    if px <= 0.0 {
        return 0.0;
    }
    let ratio = if linespacing > 0 {
        1.0 + linespacing as f32 / 100.0
    } else {
        1.32
    };
    px * ratio
}

/// 按 `label_text_format` 套序号（`%s` 替换成原始 label）；格式里没有 `%s`
/// 或者 label 为空时原样返回。对应 C++ `FormatCandidateLabel`。
pub fn format_label(raw: &str, format: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }
    if format.contains("%s") {
        format.replace("%s", raw)
    } else if format.is_empty() {
        raw.to_string()
    } else {
        format.to_string()
    }
}

struct Metrics {
    label_w: f32,
    text_w: f32,
    comment_w: f32,
    label_h: f32,
    text_h: f32,
    comment_h: f32,
    label: String,
    text: String,
    comment: String,
    highlighted: bool,
}

impl Metrics {
    fn item_w(&self, spacing: f32) -> f32 {
        let mut w = 0.0;
        if self.label_w > 0.0 {
            w += self.label_w;
        }
        if self.label_w > 0.0 || self.text_w > 0.0 {
            w += spacing;
        }
        w += self.text_w;
        if self.comment_w > 0.0 {
            w += spacing + self.comment_w;
        }
        w
    }

    fn item_h(&self) -> f32 {
        self.label_h.max(self.text_h).max(self.comment_h)
    }
}

fn align_offset(align: LayoutAlignType, row_h: f32, item_h: f32) -> f32 {
    match align {
        LayoutAlignType::ALIGN_TOP => 0.0,
        LayoutAlignType::ALIGN_CENTER => ((row_h - item_h) / 2.0).max(0.0),
        _ => (row_h - item_h).max(0.0),
    }
}

/// 计算布局。`measure(size, text)` 返回该字号下一行文字的宽度。
pub fn compute(
    context: &Context,
    style: &UIStyle,
    measure: &dyn Fn(f32, &str) -> f32,
) -> LayoutPlan {
    let mx = (style.margin_x.abs() as f32).max(style.hilite_padding_x.max(0) as f32);
    let my = (style.margin_y.abs() as f32).max(style.hilite_padding_y.max(0) as f32);
    let pad_x = style.hilite_padding_x.max(0) as f32;
    let pad_y = style.hilite_padding_y.max(0) as f32;
    let spacing = style.spacing.max(0) as f32;
    let cand_spacing = style.candidate_spacing.max(0) as f32;
    let hilite_spacing = style.hilite_spacing.max(0) as f32;

    let mut offset_x = 0.0;
    let mut offset_y = 0.0;
    if style.shadow_radius > 0 {
        let radius = style.shadow_radius as f32;
        offset_x = style.shadow_offset_x.abs() as f32 + radius * 2.0;
        offset_y = style.shadow_offset_y.abs() as f32 + radius * 2.0;
        if style.shadow_offset_x != 0 || style.shadow_offset_y != 0 {
            offset_x -= radius / 2.0;
            offset_y -= radius / 2.0;
        }
    }
    let border = style.border.max(0) as f32;
    offset_x += border * 2.0;
    offset_y += border * 2.0;

    let fonts = FontSizes {
        preedit: point_to_px(style.font_point),
        label: point_to_px(style.label_font_point),
        comment: point_to_px(style.comment_font_point),
    };

    let cinfo = &context.cinfo;
    let count = cinfo.candies.len().min(100);
    let highlighted = if cinfo.highlighted >= 0 && (cinfo.highlighted as usize) < count {
        cinfo.highlighted as usize
    } else {
        0
    };

    // 高亮标记（对应 C++ StandardLayout::_CalcMarkMetrics）：颜色透明或没有
    // 候选时不画也不占位；`mark_text` 非空时用它的实测宽度 + hilite_spacing，
    // 否则按 `|` 的排版高度 / 7（至少 6）得到竖条宽度。
    let mark = if (style.hilited_mark_color as u32) & 0xff00_0000 != 0 && count > 0 {
        if !style.mark_text.is_empty() {
            let width = measure(fonts.preedit, &style.mark_text);
            let height = line_height(fonts.preedit, style.linespacing);
            Some(MarkLayout {
                width,
                height,
                text: Some(style.mark_text.clone()),
            })
        } else {
            let height = line_height(fonts.preedit, style.linespacing);
            let width = (height / 7.0).floor().max(6.0);
            Some(MarkLayout {
                width,
                height,
                text: None,
            })
        }
    } else {
        None
    };
    let mark_gap = match &mark {
        Some(mark) if mark.text.is_some() => mark.width + hilite_spacing,
        Some(mark) => mark.width,
        None => 0.0,
    };

    let mut metrics = Vec::with_capacity(count);
    for index in 0..count {
        let raw_label = cinfo
            .labels
            .get(index)
            .map(|text| text.str_.as_str())
            .unwrap_or("");
        let label = if fonts.label > 0.0 {
            format_label(raw_label, &style.label_text_format)
        } else {
            String::new()
        };
        let text = cinfo
            .candies
            .get(index)
            .map(|item| item.str_.clone())
            .unwrap_or_default();
        let comment = if style.show_comment && fonts.comment > 0.0 {
            cinfo
                .comments
                .get(index)
                .map(|item| item.str_.clone())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let label_w = if label.is_empty() {
            0.0
        } else {
            measure(fonts.label, &label)
        };
        let text_w = if text.is_empty() { 0.0 } else { measure(fonts.preedit, &text) };
        let comment_w = if comment.is_empty() {
            0.0
        } else {
            measure(fonts.comment, &comment)
        };
        metrics.push(Metrics {
            label_w,
            text_w,
            comment_w,
            label_h: if label.is_empty() { 0.0 } else { line_height(fonts.label, style.linespacing) },
            text_h: if text.is_empty() { 0.0 } else { line_height(fonts.preedit, style.linespacing) },
            comment_h: if comment.is_empty() {
                0.0
            } else {
                line_height(fonts.comment, style.linespacing)
            },
            label,
            text,
            comment,
            highlighted: index == highlighted,
        });
    }

    let inline_preedit = is_inline_preedit(style);
    let preedit_shown = !inline_preedit && !context.preedit.str_.is_empty();
    let aux_shown = !context.aux.str_.is_empty();
    let preedit_h = line_height(fonts.preedit, style.linespacing);
    let preedit_w = if preedit_shown {
        measure(fonts.preedit, &context.preedit.str_)
    } else {
        0.0
    };
    let aux_w = if aux_shown {
        measure(fonts.preedit, &context.aux.str_)
    } else {
        0.0
    };

    let direction = Direction::from_layout(style.layout_type);
    let mut content_w = 0.0f32;
    let mut content_h = 0.0f32;
    let mut preedit_rect = None;
    let mut aux_rect = None;
    let mut items = Vec::with_capacity(count);

    if direction == Direction::Horizontal {
        let mut y = 0.0;
        let mut header_w: f32 = 0.0;
        if preedit_shown {
            if content_h > 0.0 {
                y += spacing;
            }
            preedit_rect = Some(RectF::new(0.0, y, preedit_w, preedit_h));
            header_w = header_w.max(preedit_w);
            y += preedit_h;
        }
        if aux_shown {
            if y > 0.0 {
                y += spacing;
            }
            aux_rect = Some(RectF::new(0.0, y, aux_w, preedit_h));
            header_w = header_w.max(aux_w);
            y += preedit_h;
        }
        if count > 0 {
            if y > 0.0 {
                y += spacing;
            }
            let available = if style.max_width > 0 {
                (style.max_width as f32 - mx * 2.0).max(0.0)
            } else {
                f32::INFINITY
            };
            let mut index = 0;
            let mut rows: Vec<Vec<usize>> = Vec::new();
            while index < count {
                let mut row = Vec::new();
                let mut x = 0.0;
                while index < count {
                    let mark_extra = if metrics[index].highlighted {
                        mark_gap
                    } else {
                        0.0
                    };
                    let w = metrics[index].item_w(hilite_spacing) + mark_extra;
                    let extra = if row.is_empty() { w } else { cand_spacing + w };
                    if !row.is_empty() && x + extra > available {
                        break;
                    }
                    row.push(index);
                    x += extra;
                    index += 1;
                }
                rows.push(row);
            }
            for (row_index, row) in rows.iter().enumerate() {
                if row_index > 0 {
                    y += cand_spacing;
                }
                let row_h = row
                    .iter()
                    .map(|&i| metrics[i].item_h())
                    .fold(0.0f32, f32::max);
                let mut x = 0.0;
                for (pos, &i) in row.iter().enumerate() {
                    if pos > 0 {
                        x += cand_spacing;
                    }
                    let m = &metrics[i];
                    let item_h = m.item_h();
                    let item_top = y + align_offset(style.align_type, row_h, item_h);
                    let gap = if m.highlighted { mark_gap } else { 0.0 };
                    // 高亮候选左侧留出标记位，标记含在高亮块里（C++ base_offset）。
                    let mut cursor = x + gap;
                    let mut label_rect = RectF::default();
                    if !m.label.is_empty() {
                        let ly = item_top + align_offset(style.align_type, item_h, m.label_h);
                        label_rect = RectF::new(
                            cursor,
                            ly,
                            m.label_w,
                            line_height(fonts.label, style.linespacing),
                        );
                        cursor += m.label_w;
                    }
                    if !m.label.is_empty() || !m.text.is_empty() {
                        cursor += hilite_spacing;
                    }
                    let ty = item_top + align_offset(style.align_type, item_h, m.text_h);
                    let text_rect = RectF::new(cursor, ty, m.text_w, m.text_h);
                    cursor += m.text_w;
                    let mut comment_rect = RectF::default();
                    if !m.comment.is_empty() {
                        cursor += hilite_spacing;
                        let cy = item_top + align_offset(style.align_type, item_h, m.comment_h);
                        comment_rect = RectF::new(
                            cursor,
                            cy,
                            m.comment_w,
                            line_height(fonts.comment, style.linespacing),
                        );
                        cursor += m.comment_w;
                    }
                    let base = RectF::new(
                        x,
                        item_top,
                        (cursor - x).max(0.0),
                        item_h,
                    );
                    items.push(ItemLayout {
                        rect: base.inflate(pad_x, pad_y),
                        label: label_rect,
                        text: text_rect,
                        comment: comment_rect,
                        label_str: m.label.clone(),
                        text_str: m.text.clone(),
                        comment_str: m.comment.clone(),
                        highlighted: m.highlighted,
                    });
                    x += m.item_w(hilite_spacing) + gap;
                }
                content_w = content_w.max(x);
                y += row_h;
            }
        }
        content_h = y;
        content_w = content_w.max(header_w);
        if count > 0 {
            if style.min_width > 0 {
                content_w = content_w.max(style.min_width as f32);
            }
            if style.min_height > 0 {
                content_h = content_h.max(style.min_height as f32);
            }
        }
    } else {
        // 竖排（含竖排文字；竖排文字先按竖排折中，单字旋转未实现）。
        let mut y = 0.0;
        let mut header_w: f32 = 0.0;
        if preedit_shown {
            preedit_rect = Some(RectF::new(0.0, y, preedit_w, preedit_h));
            header_w = header_w.max(preedit_w);
            y += preedit_h + spacing;
        }
        if aux_shown {
            aux_rect = Some(RectF::new(0.0, y, aux_w, preedit_h));
            header_w = header_w.max(aux_w);
            y += preedit_h + spacing;
        }
        // 注释列左缘：所有候选项里「序号 + 词 + hilite_spacing」的最大值；整列
        // 左移一个标记宽度，给高亮块左侧的标记留位（C++ VerticalLayout 的
        // base_offset）。
        let mut comment_col = mark_gap;
        for m in &metrics {
            let mut end = mark_gap;
            if !m.label.is_empty() {
                end += m.label_w + hilite_spacing;
            }
            if m.text_w > 0.0 {
                end += m.text_w + hilite_spacing;
            }
            comment_col = comment_col.max(end);
        }
        for (i, m) in metrics.iter().enumerate() {
            if i > 0 {
                y += cand_spacing;
            }
            let row_top = y;
            let row_h = m.item_h();
            let mut x = mark_gap;
            let mut label_rect = RectF::default();
            if !m.label.is_empty() {
                let ly = row_top + align_offset(style.align_type, row_h, m.label_h);
                label_rect = RectF::new(x, ly, m.label_w, line_height(fonts.label, style.linespacing));
                x += m.label_w + hilite_spacing;
            }
            let ty = row_top + align_offset(style.align_type, row_h, m.text_h);
            let text_rect = RectF::new(x, ty, m.text_w, m.text_h);
            let text_right = x + m.text_w;
            let mut comment_rect = RectF::default();
            let mut item_right = text_right;
            if !m.comment.is_empty() {
                let cy = row_top + align_offset(style.align_type, row_h, m.comment_h);
                comment_rect = RectF::new(
                    comment_col,
                    cy,
                    m.comment_w,
                    line_height(fonts.comment, style.linespacing),
                );
                item_right = item_right.max(comment_col + m.comment_w);
            }
            // 高亮块从内容左缘（含标记位）一直铺到该行内容右缘。
            let base = RectF::new(0.0, row_top, item_right.max(0.0), row_h);
            items.push(ItemLayout {
                rect: base.inflate(pad_x, pad_y),
                label: label_rect,
                text: text_rect,
                comment: comment_rect,
                label_str: m.label.clone(),
                text_str: m.text.clone(),
                comment_str: m.comment.clone(),
                highlighted: m.highlighted,
            });
            content_w = content_w.max(item_right);
            y += row_h;
        }
        content_h = y;
        content_w = content_w.max(header_w);
        if count > 0 {
            if style.min_width > 0 {
                content_w = content_w.max(style.min_width as f32);
            }
            if style.min_height > 0 {
                content_h = content_h.max(style.min_height as f32);
            }
            for item in items.iter_mut() {
                let left = -pad_x;
                let right = content_w + pad_x;
                item.rect = RectF::new(
                    left,
                    item.rect.y,
                    (right - left).max(item.rect.w),
                    item.rect.h,
                );
            }
        }
    }

    // 分页指示符：与 C++ `_CalcPageIndicator` 一致，非内联预编辑且有候选就画，
    // `total_pages` 服务端给 0，不能拿它当分页显示条件。
    let mut pages = None;
    if !inline_preedit && count > 0 {
        let page_h = line_height(fonts.preedit, style.linespacing);
        let prev_w = measure(fonts.preedit, "<");
        let next_w = measure(fonts.preedit, ">");
        let total_w = prev_w + hilite_spacing + next_w;
        content_w = content_w.max(total_w);
        let x = content_w - total_w;
        let y = 0.0;
        pages = Some(PageLayout {
            prev: RectF::new(x, y, prev_w, page_h),
            next: RectF::new(x + prev_w + hilite_spacing, y, next_w, page_h),
            show_prev: cinfo.current_page > 0,
            show_next: !cinfo.is_last_page,
        });
    }

    // 平移到内容区（加上阴影/边框留白），再把候选窗尺寸定下来。
    let shift = |rect: &mut RectF| rect.offset(offset_x + mx, offset_y + my);
    if let Some(rect) = preedit_rect.as_mut() {
        shift(rect);
    }
    if let Some(rect) = aux_rect.as_mut() {
        shift(rect);
    }
    for item in items.iter_mut() {
        shift(&mut item.rect);
        if item.label.w > 0.0 {
            shift(&mut item.label);
        }
        if item.text.w > 0.0 {
            shift(&mut item.text);
        }
        if item.comment.w > 0.0 {
            shift(&mut item.comment);
        }
    }
    if let Some(pages) = pages.as_mut() {
        shift(&mut pages.prev);
        shift(&mut pages.next);
    }

    let window_w = (content_w + mx * 2.0 + offset_x * 2.0).max(1.0);
    let window_h = (content_h + my * 2.0 + offset_y * 2.0).max(1.0);
    // 背景（含边距留白）从 offset 起铺满整个可见卡片：C++ `_contentRect` 是
    // `_contentSize` 四周各内缩 `offsetX/y`，候选/预编辑则再内缩
    // `real_margin_x/y`，所以卡片四周要有 margin 留白，不能贴着第一项。
    let content = RectF::new(
        offset_x,
        offset_y,
        content_w.max(0.0) + mx * 2.0,
        content_h.max(0.0) + my * 2.0,
    );

    LayoutPlan {
        window_w,
        window_h,
        content,
        preedit: preedit_rect.map(|rect| (rect, context.preedit.str_.clone())),
        aux: aux_rect.map(|rect| (rect, context.aux.str_.clone())),
        items,
        pages,
        mark,
        direction,
        fonts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hrime_ipc::model::{CandidateInfo, Text};

    fn ctx() -> Context {
        Context {
            preedit: Text::new("zhuti"),
            aux: Text::default(),
            cinfo: CandidateInfo {
                current_page: 0,
                total_pages: 2,
                highlighted: 0,
                is_last_page: false,
                candies: vec![Text::new("主题"), Text::new("主体")],
                comments: vec![Text::new("zhǔ tí"), Text::new("zhǔ tǐ")],
                labels: vec![Text::new("1"), Text::new("2")],
            },
        }
    }

    fn style_horizontal() -> UIStyle {
        let mut style = UIStyle::default();
        style.layout_type = LayoutType::LAYOUT_HORIZONTAL;
        style.align_type = LayoutAlignType::ALIGN_CENTER;
        style.font_point = 18;
        style.label_font_point = 14;
        style.comment_font_point = 12;
        style.label_text_format = "%s.".to_string();
        style.inline_preedit = false;
        style.show_comment = true;
        style.margin_x = 16;
        style.margin_y = 8;
        style.hilite_padding_x = 8;
        style.hilite_padding_y = 2;
        style.spacing = 10;
        style.candidate_spacing = 22;
        style.hilite_spacing = 6;
        style.border = 2;
        style.shadow_radius = 0;
        style
    }

    // 每个字按字号 0.9 宽估算，方便断言。
    fn fake_measure(size: f32, text: &str) -> f32 {
        text.chars().count() as f32 * size * 0.9
    }

    #[test]
    fn formats_labels_like_cpp() {
        assert_eq!(format_label("1", "%s."), "1.");
        assert_eq!(format_label("1", "%s"), "1");
        assert_eq!(format_label("", "%s."), "");
        assert_eq!(format_label("a", ""), "a");
    }

    #[test]
    fn horizontal_layout_places_items_and_pages() {
        let style = style_horizontal();
        let plan = compute(&ctx(), &style, &fake_measure);
        assert_eq!(plan.direction, Direction::Horizontal);
        assert_eq!(plan.items.len(), 2);
        assert_eq!(plan.items[0].label_str, "1.");
        assert_eq!(plan.items[0].text_str, "主题");
        assert_eq!(plan.items[0].comment_str, "zhǔ tí");
        assert!(plan.items[0].highlighted);
        assert!(!plan.items[1].highlighted);
        // 第一个候选在左边，第二个在右边。
        assert!(plan.items[1].text.x > plan.items[0].text.x);
        // 高亮框包含序号、候选与注释，并向外扩了 hilite_padding。
        let item = &plan.items[0];
        assert!(item.rect.x <= item.label.x);
        assert!(item.rect.right() >= item.comment.right());
        assert!(item.rect.h > item.text.h);
        // 分页指示符在第一行右侧，且首末页可用性正确。
        let pages = plan.pages.as_ref().expect("total_pages > 1 要画分页");
        assert!(!pages.show_prev);
        assert!(pages.show_next);
        assert!(pages.next.x > pages.prev.x);
        // 窗口尺寸包含预编辑行与候选行。
        assert!(plan.window_h > plan.items[0].text.h * 2.0);
        assert!(plan.window_w >= plan.items[1].comment.right());
    }

    #[test]
    fn vertical_layout_stacks_and_aligns_comments() {
        let mut style = style_horizontal();
        style.layout_type = LayoutType::LAYOUT_VERTICAL;
        let plan = compute(&ctx(), &style, &fake_measure);
        assert_eq!(plan.direction, Direction::Vertical);
        // 第二个候选在第一个下面。
        assert!(plan.items[1].rect.y > plan.items[0].rect.y);
        // 注释对齐到同一列。
        assert_eq!(plan.items[0].comment.x, plan.items[1].comment.x);
        // 高亮框横跨内容宽度。
        assert_eq!(plan.items[0].rect.w, plan.items[1].rect.w);
    }

    #[test]
    fn inline_preedit_hides_preedit_and_pages() {
        let mut style = style_horizontal();
        style.inline_preedit = true;
        style.client_caps |= INLINE_PREEDIT_CAPABLE;
        let plan = compute(&ctx(), &style, &fake_measure);
        assert!(plan.preedit.is_none());
        assert!(plan.pages.is_none());
        // 没画预编辑行，窗口应比显示预编辑时矮。
        let with_preedit = compute(&ctx(), &style_horizontal(), &fake_measure);
        assert!(plan.window_h < with_preedit.window_h);
        // 客户端不支持内联或全屏布局时退回非内联。
        let mut no_cap = style.clone();
        no_cap.client_caps = 0;
        assert!(!is_inline_preedit(&no_cap));
        assert!(compute(&ctx(), &no_cap, &fake_measure).preedit.is_some());
        let mut fullscreen = style;
        fullscreen.layout_type = LayoutType::LAYOUT_HORIZONTAL_FULLSCREEN;
        assert!(!is_inline_preedit(&fullscreen));
    }

    #[test]
    fn shadow_offsets_grow_window_and_shift_content() {
        let mut style = style_horizontal();
        style.shadow_radius = 8;
        style.shadow_offset_x = 4;
        style.shadow_offset_y = 4;
        let plan = compute(&ctx(), &style, &fake_measure);
        // offset = 4 + 16 - 4 = 16，再加 border * 2 = 4。
        assert!(plan.content.x >= 20.0);
        assert!(plan.content.y >= 20.0);
        let no_shadow = compute(&ctx(), &style_horizontal(), &fake_measure);
        assert!(plan.window_w > no_shadow.window_w);
        assert!(plan.window_h > no_shadow.window_h);
    }

    #[test]
    fn horizontal_highlight_only_covers_its_own_item() {
        // 高亮块只包住当前候选（C++ 每个 candidate rect 单独计算），不能铺满
        // 整个内容宽度，否则整条候选栏都会被高亮底色盖住。
        let style = style_horizontal();
        let plan = compute(&ctx(), &style, &fake_measure);
        let first = &plan.items[0];
        let second = &plan.items[1];
        assert!(first.rect.w < plan.content.w * 0.8);
        assert!(second.rect.w < plan.content.w * 0.8);
        assert!(first.rect.right() <= second.label.x + 1.0);
    }

    #[test]
    fn mark_gap_offsets_highlighted_candidate() {
        let plain = compute(&ctx(), &style_horizontal(), &fake_measure);
        let mut style = style_horizontal();
        style.hilited_mark_color = 0xff33_6699u32 as i32;
        let marked = compute(&ctx(), &style, &fake_measure);
        // 高亮的是第 0 项：它的文字右移一个标记位，整体宽度同步变大。
        assert!(marked.items[0].text.x > plain.items[0].text.x + 5.0);
        assert!(marked.window_w > plain.window_w);
        assert!(
            marked
                .mark
                .as_ref()
                .is_some_and(|mark| mark.text.is_none() && mark.width >= 6.0)
        );
        // 透明标记色不占位。
        let mut transparent = style;
        transparent.hilited_mark_color = 0x0033_6699;
        let clear = compute(&ctx(), &transparent, &fake_measure);
        assert!(clear.mark.is_none());
        assert_eq!(clear.window_w, plain.window_w);
    }

    #[test]
    fn abbreviations_are_applied_by_caller() {
        // 这里只确认布局不会因为超长候选而丢掉项（缩略本身在 C++ UI::Update 里做）。
        let mut ctx = ctx();
        ctx.cinfo.candies[0] = Text::new("一个非常非常长的候选词");
        let plan = compute(&ctx, &style_horizontal(), &fake_measure);
        assert_eq!(plan.items.len(), 2);
        assert!(plan.items[0].text.w > plan.items[1].text.w);
    }
}
