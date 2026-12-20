//! 轻韵 HRime 设置窗口（Rust + CPUI 迁移版）。
//!
//! 页面顺序沿用旧窗口；当前「外观」「字体」两页接上了真实配置（读 hrime.yaml +
//! hrime.custom.yaml，保存写回 patch 段），其余页仍是占位。

use std::path::PathBuf;

use cpui::{App, Options, Ui};
use hrime_core::config::{ColorMode, ColorScheme, StyleConfig};
use hrime_core::{custom_yaml, fonts, paths};

const KEY_COLOR_SCHEME: &str = "style/color_scheme";
const KEY_COLOR_SCHEME_DARK: &str = "style/color_scheme_dark";
const KEY_CORNER_RADIUS: &str = "style/layout/corner_radius";
const KEY_SHADOW_RADIUS: &str = "style/layout/shadow_radius";
const LIGHT_SCHEME: &str = "win11light";
const DARK_SCHEME: &str = "win11dark";

const FONT_FACE_KEYS: [&str; 3] = [
    "style/font_face",
    "style/label_font_face",
    "style/comment_font_face",
];
const FONT_POINT_KEYS: [&str; 3] = [
    "style/font_point",
    "style/label_font_point",
    "style/comment_font_point",
];
const DEFAULT_FONT_FAMILY: &str = "Microsoft YaHei";
/// 基础配置缺 `font_point` 时的兜底，与 `resource/hrime.yaml` 一致。
const FALLBACK_FONT_POINT: i64 = 14;
/// 「恢复默认」回到的磅数，与旧窗口一致。
const RESET_FONT_POINT: i64 = 12;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Appearance,
    Font,
    Input,
    Candidate,
    Advanced,
    UserDict,
    Service,
    About,
}

const PAGES: [(Page, &str, &str); 8] = [
    (Page::Appearance, "外观", "配色、候选窗与预览"),
    (Page::Font, "字体", "字体与字号，一套管全部"),
    (Page::Input, "输入", "方案与输入行为，设好一次就不用管"),
    (Page::Candidate, "候选窗", "排列方向与候选注释"),
    (Page::Advanced, "更多选项", "宽高上限、序号格式等冷门项"),
    (Page::UserDict, "用户词典", "备份、恢复、导入导出与同步"),
    (Page::Service, "算法服务", "部署、重启、退出与文件夹"),
    (Page::About, "关于", "版本、主页与组件许可"),
];

struct Deployer {
    page: Page,
    custom_file: PathBuf,
    color_mode: ColorMode,
    /// 选中的浅色方案 id（深色模式下也记住，切回浅色 / 跟随系统时用）。
    scheme: String,
    schemes: Vec<ColorScheme>,
    corner_radius: i64,
    shadow_radius: i64,
    /// 本机中文字体族（GDI 枚举），已确保当前字体在列。
    families: Vec<String>,
    /// 候选词 / 序号 / 注释统一用的首选字族。
    font_family: String,
    /// 三个字体键加载时的完整值，用来保留逗号后的回退链、判断是否改动。
    original_faces: [String; 3],
    original_points: [i64; 3],
    font_point: i64,
    status: String,
}

impl Deployer {
    fn load() -> Self {
        let user_dir = paths::user_data_dir();
        let custom_file = paths::custom_config_file(&user_dir);
        let base_file = paths::find_base_config();
        let cfg = StyleConfig::load(base_file.as_deref(), Some(custom_file.as_path()));

        let color_mode = cfg.color_mode();
        let scheme = match color_mode {
            ColorMode::Dark => LIGHT_SCHEME.to_string(),
            _ => cfg.color_scheme(),
        };
        let mut schemes = cfg.color_schemes();
        if schemes.is_empty() {
            schemes = vec![
                ColorScheme {
                    id: LIGHT_SCHEME.to_string(),
                    name: "默认（根据系统）".to_string(),
                },
                ColorScheme {
                    id: DARK_SCHEME.to_string(),
                    name: "Win11 深色".to_string(),
                },
            ];
        }

        let faces = load_font_faces(&cfg);
        let points = load_font_points(&cfg);
        let font_family = fonts::primary_family(&faces[0]);
        let mut families = fonts::font_families();
        if families.is_empty() {
            families.push(DEFAULT_FONT_FAMILY.to_string());
        }
        for face in &faces {
            let primary = fonts::primary_family(face);
            if !primary.is_empty() && !families.iter().any(|item| item == &primary) {
                families.insert(0, primary);
            }
        }

        Self {
            page: Page::Appearance,
            custom_file,
            color_mode,
            scheme,
            schemes,
            corner_radius: cfg.get_int(KEY_CORNER_RADIUS).unwrap_or(10),
            shadow_radius: cfg.get_int(KEY_SHADOW_RADIUS).unwrap_or(8),
            families,
            font_family,
            original_faces: faces,
            original_points: points,
            font_point: points[0],
            status: String::new(),
        }
    }

    /// 某个字体键在界面当前选择下的生效值：新首选字族 + 原有逗号后的回退链。
    fn effective_face(&self, target: usize) -> String {
        fonts::merge_family(&self.original_faces[target], &self.font_family)
    }

    /// 把当前界面状态写回 `hrime.custom.yaml`：只改 patch 段里对应的那几行。
    fn save(&mut self) {
        let mut text = std::fs::read_to_string(&self.custom_file).unwrap_or_default();
        // 用户手改出来的顶格键先修正回缩进，否则 rime 读不到 patch。
        if let Some(fixed) = custom_yaml::normalize_custom_yaml(&text) {
            text = fixed;
        }
        let (scheme, dark) = match self.color_mode {
            ColorMode::FollowSystem => (self.scheme.as_str(), Some(DARK_SCHEME)),
            ColorMode::Light => (self.scheme.as_str(), None),
            ColorMode::Dark => (DARK_SCHEME, None),
        };
        text = custom_yaml::set_patch_value(&text, KEY_COLOR_SCHEME, scheme);
        text = custom_yaml::set_or_remove_patch_value(&text, KEY_COLOR_SCHEME_DARK, dark);
        text = custom_yaml::set_patch_value(
            &text,
            KEY_CORNER_RADIUS,
            &self.corner_radius.to_string(),
        );
        text = custom_yaml::set_patch_value(
            &text,
            KEY_SHADOW_RADIUS,
            &self.shadow_radius.to_string(),
        );
        // 三个字体键一起换；没改过的键不留 patch，回到基础配置。
        for (i, key) in FONT_FACE_KEYS.iter().enumerate() {
            let face = self.effective_face(i);
            let value = if face == self.original_faces[i] {
                None
            } else {
                Some(yaml_single_quote(&face))
            };
            text = custom_yaml::set_or_remove_patch_value(&text, key, value.as_deref());
        }
        for (i, key) in FONT_POINT_KEYS.iter().enumerate() {
            let value = if self.font_point == self.original_points[i] {
                None
            } else {
                Some(self.font_point.to_string())
            };
            text = custom_yaml::set_or_remove_patch_value(&text, key, value.as_deref());
        }
        if let Some(parent) = self.custom_file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match std::fs::write(&self.custom_file, text) {
            Ok(()) => self.status = "已保存".to_string(),
            Err(err) => self.status = format!("保存失败：{err}"),
        }
    }

    fn set_color_mode(&mut self, mode: ColorMode) {
        self.color_mode = mode;
        if mode == ColorMode::FollowSystem && self.scheme == DARK_SCHEME {
            self.scheme = LIGHT_SCHEME.to_string();
        }
    }

    fn save_bar<'a>(&mut self, ui: &mut Ui<'a>) {
        ui.row().gap(8).items_center().children(|ui| {
            if ui.button("保存").primary().clicked() {
                self.save();
            }
            if !self.status.is_empty() {
                ui.text(self.status.clone()).muted();
            }
        });
    }

    fn appearance_page<'a>(&mut self, ui: &mut Ui<'a>) {
        let modes = [
            (ColorMode::FollowSystem, "跟随系统"),
            (ColorMode::Light, "浅色"),
            (ColorMode::Dark, "深色"),
        ];
        let schemes = self.schemes.clone();

        ui.column().w_fill().gap(12).children(|ui| {
            // 明暗模式
            ui.column()
                .w_fill()
                .p(16)
                .gap(8)
                .bordered()
                .rounded_md()
                .children(|ui| {
                    ui.heading("明暗模式");
                    ui.row().gap(8).items_center().children(|ui| {
                        for (mode, label) in modes {
                            let clicked = if self.color_mode == mode {
                                ui.button(label).primary().clicked()
                            } else {
                                ui.button(label).clicked()
                            };
                            if clicked {
                                self.set_color_mode(mode);
                            }
                        }
                    });
                    ui.text("跟随系统时，Windows 切到深色，候选窗和托盘图标一起跟着变")
                        .muted();
                });

            // 配色方案
            ui.column()
                .w_fill()
                .p(16)
                .gap(8)
                .bordered()
                .rounded_md()
                .children(|ui| {
                    ui.heading("配色方案");
                    for scheme in &schemes {
                        // 深色方案跟浅色配对、由「明暗模式」统一切换，不单独列。
                        if scheme.id == DARK_SCHEME {
                            continue;
                        }
                        let label = format!("{}  ({})", scheme.name, scheme.id);
                        let selected =
                            self.color_mode != ColorMode::Dark && self.scheme == scheme.id;
                        let clicked = if selected {
                            ui.button(label).primary().clicked()
                        } else {
                            ui.button(label).clicked()
                        };
                        if clicked {
                            self.scheme = scheme.id.clone();
                            if self.color_mode == ColorMode::Dark {
                                self.color_mode = ColorMode::Light;
                            }
                        }
                    }
                });

            // 候选窗
            ui.column()
                .w_fill()
                .p(16)
                .gap(8)
                .bordered()
                .rounded_md()
                .children(|ui| {
                    ui.heading("候选窗");
                    ui.row().gap(8).items_center().children(|ui| {
                        ui.text("圆角半径");
                        if ui.button("−").clicked() {
                            self.corner_radius = (self.corner_radius - 1).max(0);
                        }
                        ui.text(format!("{}", self.corner_radius));
                        if ui.button("+").clicked() {
                            self.corner_radius = (self.corner_radius + 1).min(30);
                        }
                    });
                    ui.row().gap(8).items_center().children(|ui| {
                        ui.text("阴影半径");
                        if ui.button("−").clicked() {
                            self.shadow_radius = (self.shadow_radius - 1).max(0);
                        }
                        ui.text(format!("{}", self.shadow_radius));
                        if ui.button("+").clicked() {
                            self.shadow_radius = (self.shadow_radius + 1).min(30);
                        }
                    });
                    ui.text("改完点保存，再重新部署一次才会作用到候选窗").muted();
                });

            self.save_bar(ui);
        });
    }

    fn font_page<'a>(&mut self, ui: &mut Ui<'a>) {
        let options: Vec<(String, String)> = self
            .families
            .iter()
            .map(|family| (family.clone(), family.clone()))
            .collect();

        ui.column().w_fill().gap(12).children(|ui| {
            ui.column()
                .w_fill()
                .p(16)
                .gap(8)
                .bordered()
                .rounded_md()
                .children(|ui| {
                    ui.heading("字体与字号");

                    ui.row().gap(8).items_center().children(|ui| {
                        ui.text("字体");
                        let mut family = self.font_family.clone();
                        let changed = ui
                            .combobox(&mut family, &options)
                            .w(320)
                            .placeholder("选择字体（可输入筛选）")
                            .changed();
                        if changed {
                            self.font_family = family;
                            self.status = "字体已选，点「保存」写入".to_string();
                        }
                    });
                    ui.text("候选词、序号、注释统一用这一套字体；列表只列中文字体，可直接输入筛选")
                        .muted();

                    ui.row().gap(8).items_center().children(|ui| {
                        ui.text("字号");
                        ui.slider(&mut self.font_point, 8..=32).step(1).w(240);
                        ui.text(format!("{} 磅", self.font_point));
                    });
                    ui.text("单位是磅，候选窗里所有文字统一用这个字号").muted();

                    ui.row().gap(8).items_center().children(|ui| {
                        if ui.button("恢复默认").clicked() {
                            self.font_family = DEFAULT_FONT_FAMILY.to_string();
                            self.font_point = RESET_FONT_POINT;
                            self.status =
                                "已恢复默认字体（微软雅黑 12 磅），点「保存」写入".to_string();
                        }
                        ui.text("回到微软雅黑 12 磅").muted();
                    });
                });

            self.save_bar(ui);
        });
    }
}

/// 加载三条 face 配置：`font_face` 缺省用微软雅黑，label / comment 缺省跟随
/// `font_face`（与 `UIStyleSettings` 一致）。
fn load_font_faces(cfg: &StyleConfig) -> [String; 3] {
    let first = cfg.get_string(FONT_FACE_KEYS[0]).unwrap_or_default();
    let first = if first.is_empty() {
        DEFAULT_FONT_FAMILY.to_string()
    } else {
        first
    };
    let mut faces = [first.clone(), first.clone(), first.clone()];
    faces[0] = first;
    for (i, face) in faces.iter_mut().enumerate().skip(1) {
        let value = cfg.get_string(FONT_FACE_KEYS[i]).unwrap_or_default();
        if !value.is_empty() {
            *face = value;
        }
    }
    faces
}

/// 三个字号：`label_font_point` / `comment_font_point` 缺省跟随 `font_point`。
fn load_font_points(cfg: &StyleConfig) -> [i64; 3] {
    let base = cfg
        .get_int(FONT_POINT_KEYS[0])
        .unwrap_or(FALLBACK_FONT_POINT);
    let mut points = [base; 3];
    for (i, point) in points.iter_mut().enumerate().skip(1) {
        if let Some(value) = cfg.get_int(FONT_POINT_KEYS[i]) {
            *point = value;
        }
    }
    points
}

/// patch 里的字体串用单引号包起来：带 `:` 和 `,` 的值裸写也能读，但引号更稳妥。
fn yaml_single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

impl App for Deployer {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let mut page = self.page;
        let (title, subtitle): (&str, &str) = PAGES
            .iter()
            .find(|(p, _, _)| *p == page)
            .map(|(_, title, subtitle)| (*title, *subtitle))
            .unwrap_or(("外观", ""));

        ui.row().h_fill().children(|ui| {
            ui.column()
                .w(208)
                .h_fill()
                .p(12)
                .gap(4)
                .bg_muted()
                .children(|ui| {
                    ui.heading("轻韵 HRime");
                    ui.spacer();
                    for (value, label, _) in PAGES {
                        ui.sidebar_item(&mut page, value, label);
                    }
                });

            ui.column()
                .w_fill()
                .h_fill()
                .p(24)
                .gap(10)
                .children(|ui| {
                    ui.heading(title);
                    ui.text(subtitle).muted();
                    ui.separator();
                    match page {
                        Page::Appearance => self.appearance_page(ui),
                        Page::Font => self.font_page(ui),
                        _ => {
                            ui.text("这一页还在迁移中，先看「外观」和「字体」。").muted();
                        }
                    }
                });
        });
        self.page = page;
    }
}

fn main() -> Result<(), cpui::Error> {
    cpui::run(
        Options::new("轻韵 HRime 设置")
            .size(960, 640)
            .min_size(780, 520),
        Deployer::load(),
    )
}
