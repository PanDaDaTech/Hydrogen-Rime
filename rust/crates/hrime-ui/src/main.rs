//! 候选窗的 CPUI 演示程序：读当前用户的样式配置与配色，把一份示例上下文画成
//! 候选窗的样子，用来在接入 TSF 之前直观看排版和配色。
//!
//! 正式接入后，这个窗口会由 `hrime::UI` 的 C ABI 驱动（数据来自服务端回传的
//! `Context` / `UIStyle`），渲染层（`CandidateView` + 下面这块 CPUI 绘制）
//! 保持不变。

use cpui::{App, Color, Options, Ui};
use hrime_core::color::{self, SchemeColors};
use hrime_core::config::StyleConfig;
use hrime_core::paths;
use hrime_ipc::model::{
    CandidateInfo, Context, HoverType, LayoutType, Text, UIStyle,
};
use hrime_ui::view::{CandidateItem, CandidateView, Direction};

struct CandidateWindow {
    view: CandidateView,
    style: UIStyle,
    colors: SchemeColors,
}

impl CandidateWindow {
    fn load() -> Self {
        let user_dir = paths::user_data_dir();
        let custom = paths::custom_config_file(&user_dir);
        let base = paths::find_base_config();
        let cfg = StyleConfig::load(base.as_deref(), Some(custom.as_path()));

        let mut style = UIStyle::default();
        style.font_point = cfg.get_int("style/font_point").unwrap_or(14) as i32;
        style.show_comment = cfg.get_string("style/show_comment").as_deref() == Some("true");
        style.label_text_format = cfg
            .get_string("style/label_format")
            .unwrap_or_else(|| "%s.".to_string());
        style.hover_type = match cfg.get_string("style/hover_type").as_deref() {
            Some("semi_hilite") => HoverType::SEMI_HILITE,
            Some("hilite") => HoverType::HILITE,
            _ => HoverType::NONE,
        };
        style.round_corner = cfg
            .get_int("style/layout/corner_radius")
            .unwrap_or(10) as i32;
        style.shadow_radius = cfg.get_int("style/layout/shadow_radius").unwrap_or(8) as i32;
        style.layout_type = match cfg.get_string("style/layout/type").as_deref() {
            Some("horizontal") => LayoutType::LAYOUT_HORIZONTAL,
            Some("vertical_text") => LayoutType::LAYOUT_VERTICAL_TEXT,
            Some("vertical") => LayoutType::LAYOUT_VERTICAL,
            _ => {
                let horizontal = cfg.get_string("style/horizontal").as_deref() == Some("true");
                let vertical_text =
                    cfg.get_string("style/vertical_text").as_deref() == Some("true");
                if horizontal {
                    LayoutType::LAYOUT_HORIZONTAL
                } else if vertical_text {
                    LayoutType::LAYOUT_VERTICAL_TEXT
                } else {
                    LayoutType::LAYOUT_VERTICAL
                }
            }
        };

        let scheme = cfg.color_scheme();
        let colors = color::load_scheme_colors(&cfg, &scheme);
        let context = sample_context();
        let view = CandidateView::from_context(&context, &style);
        CandidateWindow {
            view,
            style,
            colors,
        }
    }
}

fn sample_context() -> Context {
    let candidates = ["主题", "主体", "注体", "祝题", "诸题"];
    let comments = ["zhǔ tí", "zhǔ tǐ", "zhù tǐ", "zhù tí", "zhū tí"];
    let format = "%s.";
    Context {
        preedit: Text::new("zhuti"),
        aux: Text::default(),
        cinfo: CandidateInfo {
            current_page: 1,
            total_pages: 3,
            highlighted: 0,
            is_last_page: false,
            candies: candidates.iter().map(|text| Text::new(*text)).collect(),
            comments: comments.iter().map(|text| Text::new(*text)).collect(),
            labels: (1..=candidates.len())
                .map(|index| Text::new(format.replace("%s", &index.to_string())))
                .collect(),
        },
    }
}

fn to_color(abgr: u32) -> Color {
    Color {
        r: ((abgr & 0xff) as f32) / 255.0,
        g: (((abgr >> 8) & 0xff) as f32) / 255.0,
        b: (((abgr >> 16) & 0xff) as f32) / 255.0,
        a: (((abgr >> 24) & 0xff) as f32) / 255.0,
    }
}

fn draw_item(ui: &mut Ui<'_>, item: &CandidateItem, point: f32, colors: SchemeColors) {
    let label_color = if item.highlighted {
        colors.hilited_label
    } else {
        colors.label
    };
    let text_color = if item.highlighted {
        colors.hilited_candidate_text
    } else {
        colors.candidate_text
    };
    let mut row = ui.row().gap(6).items_center().px(6).py(2).rounded(4);
    if item.highlighted {
        row = row.bg(to_color(colors.hilited_candidate_back));
    }
    row.children(|ui| {
        if !item.label.is_empty() {
            ui.text(&item.label)
                .text_color(to_color(label_color))
                .text_size(point);
        }
        ui.text(&item.text)
            .text_color(to_color(text_color))
            .text_size(point);
        if !item.comment.is_empty() {
            ui.text(&item.comment)
                .text_color(to_color(colors.comment))
                .text_size(point * 0.85);
        }
    });
}

impl App for CandidateWindow {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let colors = self.colors;
        let point = (self.style.font_point as f32 * 4.0 / 3.0).max(8.0);
        let radius = self.style.round_corner.max(0) as f32;
        let shadow = self.style.shadow_radius.max(0) as f32;
        let view = self.view.clone();

        let mut panel = ui
            .column()
            .w_fill()
            .p(10)
            .gap(6)
            .bg(to_color(colors.back))
            .rounded(radius);
        if shadow > 0.0 {
            panel = panel.shadow(shadow, (shadow * 0.5).max(1.0), to_color(colors.shadow));
        }
        if (colors.border >> 24) != 0 {
            panel = panel.border(1.0, to_color(colors.border));
        }
        panel.children(|ui| {
            if !view.preedit.is_empty() {
                ui.text(&view.preedit)
                    .text_color(to_color(colors.text))
                    .text_size(point);
            }
            if view.direction == Some(Direction::Horizontal) {
                ui.row().gap(8).items_center().children(|ui| {
                    for item in &view.items {
                        draw_item(ui, item, point, colors);
                    }
                });
            } else {
                ui.column().gap(4).children(|ui| {
                    for item in &view.items {
                        draw_item(ui, item, point, colors);
                    }
                });
            }
        });
    }
}

fn main() -> Result<(), cpui::Error> {
    cpui::run(
        Options::new("轻韵 HRime 候选窗")
            .size(480, 96)
            .resizable(false)
            .decorations(false)
            .always_on_top(true)
            .focused(false)
            .skip_taskbar(true),
        CandidateWindow::load(),
    )
}
