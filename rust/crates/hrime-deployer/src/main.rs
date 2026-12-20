//! 轻韵 HRime 设置窗口（Rust + CPUI 迁移版）。
//!
//! 页面顺序沿用旧窗口；当前「外观」页已经接上真实配置（读 hrime.yaml +
//! hrime.custom.yaml，保存写回 patch 段），其余页仍是占位。

use std::path::PathBuf;

use cpui::{App, Options, Ui};
use hrime_core::config::{ColorMode, ColorScheme, StyleConfig};
use hrime_core::custom_yaml;
use hrime_core::paths;

const KEY_COLOR_SCHEME: &str = "style/color_scheme";
const KEY_COLOR_SCHEME_DARK: &str = "style/color_scheme_dark";
const KEY_CORNER_RADIUS: &str = "style/layout/corner_radius";
const KEY_SHADOW_RADIUS: &str = "style/layout/shadow_radius";
const LIGHT_SCHEME: &str = "win11light";
const DARK_SCHEME: &str = "win11dark";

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
        Self {
            page: Page::Appearance,
            custom_file,
            color_mode,
            scheme,
            schemes,
            corner_radius: cfg.get_int(KEY_CORNER_RADIUS).unwrap_or(10),
            shadow_radius: cfg.get_int(KEY_SHADOW_RADIUS).unwrap_or(8),
            status: String::new(),
        }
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
        text =
            custom_yaml::set_or_remove_patch_value(&text, KEY_COLOR_SCHEME_DARK, dark);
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

    fn appearance_page<'a>(&mut self, ui: &mut Ui<'a>) {
        let modes = [
            (ColorMode::FollowSystem, "跟随系统"),
            (ColorMode::Light, "浅色"),
            (ColorMode::Dark, "深色"),
        ];
        let schemes = self.schemes.clone();

        ui.column()
            .w_fill()
            .gap(12)
            .children(|ui| {
                // 明暗模式
                ui.column()
                    .w_fill()
                    .p(16)
                    .gap(8)
                    .bordered()
                    .rounded_md()
                    .children(|ui| {
                        ui.heading("明暗模式");
                        ui.row()
                            .gap(8)
                            .items_center()
                            .children(|ui| {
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
                        ui.row()
                            .gap(8)
                            .items_center()
                            .children(|ui| {
                                ui.text("圆角半径");
                                if ui.button("−").clicked() {
                                    self.corner_radius = (self.corner_radius - 1).max(0);
                                }
                                ui.text(format!("{}", self.corner_radius));
                                if ui.button("+").clicked() {
                                    self.corner_radius = (self.corner_radius + 1).min(30);
                                }
                            });
                        ui.row()
                            .gap(8)
                            .items_center()
                            .children(|ui| {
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

                // 底部操作
                ui.row()
                    .gap(8)
                    .items_center()
                    .children(|ui| {
                        if ui.button("保存").primary().clicked() {
                            self.save();
                        }
                        if !self.status.is_empty() {
                            ui.text(self.status.clone()).muted();
                        }
                    });
            });
    }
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
                        _ => {
                            ui.text("这一页还在迁移中，先看「外观」。").muted();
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
