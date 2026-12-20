//! 候选窗视图模型：把 `hrime_ipc::model::Context` 与 `UIStyle` 整理成渲染层
//! 需要的候选项，字段含义与 C++ `Layout` / `HRimePanel` 消费的数据一致。

use hrime_ipc::model::{Context, LayoutType, UIStyle};

/// 一个候选在界面上要显示的内容。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CandidateItem {
    pub label: String,
    pub text: String,
    /// 注释；`style.show_comment` 关闭时为空串（与 C++ `_GetCandidateInfo` 一致）。
    pub comment: String,
    pub highlighted: bool,
}

/// 候选排列方向，由 `UIStyle::layout_type` 决定。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Horizontal,
    Vertical,
    VerticalText,
}

impl Direction {
    pub fn from_style(style: &UIStyle) -> Self {
        match style.layout_type {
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

/// 候选窗一帧要画的全部内容。
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct CandidateView {
    pub preedit: String,
    pub aux: String,
    pub direction: Option<Direction>,
    pub items: Vec<CandidateItem>,
    pub current_page: i32,
    pub total_pages: i32,
    pub is_last_page: bool,
}

impl CandidateView {
    /// 由一次 `Context` 与当前样式生成视图。
    ///
    /// 候选数上限沿用 C++ `MAX_CANDIDATES_COUNT`（100）；`highlighted` 越界时
    /// 按 C++ `Layout` 的规则落到第 0 个。
    pub fn from_context(ctx: &Context, style: &UIStyle) -> Self {
        let cinfo = &ctx.cinfo;
        let count = cinfo.candies.len().min(100);
        let highlighted = if cinfo.highlighted >= 0 && (cinfo.highlighted as usize) < count {
            cinfo.highlighted as usize
        } else {
            0
        };
        let mut items = Vec::with_capacity(count);
        for index in 0..count {
            let text = cinfo
                .candies
                .get(index)
                .map(|text| text.str_.clone())
                .unwrap_or_default();
            let label = cinfo
                .labels
                .get(index)
                .map(|text| text.str_.clone())
                .unwrap_or_default();
            let comment = if style.show_comment {
                cinfo
                    .comments
                    .get(index)
                    .map(|text| text.str_.clone())
                    .unwrap_or_default()
            } else {
                String::new()
            };
            items.push(CandidateItem {
                label,
                text,
                comment,
                highlighted: index == highlighted,
            });
        }
        CandidateView {
            preedit: ctx.preedit.str_.clone(),
            aux: ctx.aux.str_.clone(),
            direction: if items.is_empty() {
                None
            } else {
                Some(Direction::from_style(style))
            },
            items,
            current_page: cinfo.current_page,
            total_pages: cinfo.total_pages,
            is_last_page: cinfo.is_last_page,
        }
    }

    /// 没有任何可显示内容（预编辑、提示、候选都为空）。
    pub fn is_empty(&self) -> bool {
        self.preedit.is_empty() && self.aux.is_empty() && self.items.is_empty()
    }

    /// 当前高亮的候选下标。
    pub fn highlighted_index(&self) -> Option<usize> {
        self.items.iter().position(|item| item.highlighted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hrime_ipc::model::{CandidateInfo, Text};

    fn sample_context() -> Context {
        Context {
            preedit: Text::new("zhuti"),
            aux: Text::default(),
            cinfo: CandidateInfo {
                current_page: 1,
                total_pages: 3,
                highlighted: 1,
                is_last_page: false,
                candies: vec![Text::new("主题"), Text::new("主体")],
                comments: vec![Text::new("zhǔ tí"), Text::new("zhǔ tǐ")],
                labels: vec![Text::new("1."), Text::new("2.")],
            },
        }
    }

    #[test]
    fn builds_items_and_highlight() {
        let mut style = UIStyle::default();
        style.layout_type = LayoutType::LAYOUT_HORIZONTAL;
        let view = CandidateView::from_context(&sample_context(), &style);
        assert_eq!(view.preedit, "zhuti");
        assert_eq!(view.direction, Some(Direction::Horizontal));
        assert_eq!(view.items.len(), 2);
        assert_eq!(view.highlighted_index(), Some(1));
        assert_eq!(view.items[1].label, "2.");
        assert_eq!(view.items[1].text, "主体");
        // 默认不显示注释。
        assert!(view.items[0].comment.is_empty());
        assert_eq!(view.current_page, 1);
        assert!(!view.is_last_page);
    }

    #[test]
    fn comments_only_when_enabled() {
        let mut style = UIStyle::default();
        style.show_comment = true;
        style.layout_type = LayoutType::LAYOUT_VERTICAL_TEXT;
        let view = CandidateView::from_context(&sample_context(), &style);
        assert_eq!(view.direction, Some(Direction::VerticalText));
        assert_eq!(view.items[0].comment, "zhǔ tí");
    }

    #[test]
    fn empty_context_is_empty_and_highlight_falls_back() {
        let style = UIStyle::default();
        let empty = CandidateView::from_context(&Context::default(), &style);
        assert!(empty.is_empty());
        assert_eq!(empty.direction, None);

        let mut ctx = sample_context();
        ctx.cinfo.highlighted = 9;
        let view = CandidateView::from_context(&ctx, &style);
        assert_eq!(view.highlighted_index(), Some(0));
    }
}
