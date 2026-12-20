//! 轻韵 HRime 设置窗口（Rust + CPUI 迁移版）。
//!
//! 页面顺序沿用旧窗口；「外观」「字体」「输入」「候选窗」「更多选项」五页已接上
//! 真实配置读写，其余页仍是占位。保存时只写本次改动过的键。

use std::path::{Path, PathBuf};

use cpui::{App, Options, Ui};
use hrime_core::config::{ColorMode, ColorScheme, StyleConfig};
use hrime_core::schemas::{self, SchemaMode};
use hrime_core::style::{self, StyleKey, ValueKind};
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

const WORD_COMPLETION_KEYS: [&str; 2] = [
    "translator/enable_word_completion",
    "translator/enable_completion",
];
const USER_DICT_KEY: &str = "translator/enable_user_dict";
const SPELLING_HINTS_KEY: &str = "translator/spelling_hints";
const CMD_ASCII_KEYS: [&str; 3] = [
    "app_options/cmd.exe/ascii_mode",
    "app_options/conhost.exe/ascii_mode",
    "app_options/WindowsTerminal.exe/ascii_mode",
];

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

/// 样式页的一行：记住加载时的值和当前值，只有两者不同才写回。
struct StyleRow {
    key: &'static StyleKey,
    initial: String,
    value: String,
}

struct Deployer {
    page: Page,
    user_dir: PathBuf,
    custom_file: PathBuf,
    color_mode: ColorMode,
    initial_color_mode: ColorMode,
    /// 选中的浅色方案 id（深色模式下也记住，切回浅色 / 跟随系统时用）。
    scheme: String,
    initial_scheme: String,
    schemes: Vec<ColorScheme>,
    corner_radius: i64,
    initial_corner_radius: i64,
    shadow_radius: i64,
    initial_shadow_radius: i64,
    /// 本机中文字体族（GDI 枚举），已确保当前字体在列。
    families: Vec<String>,
    /// 候选词 / 序号 / 注释统一用的首选字族。
    font_family: String,
    initial_font_family: String,
    /// 三个字体键加载时的完整值，用来保留逗号后的回退链。
    original_faces: [String; 3],
    font_point: i64,
    initial_font_point: i64,
    /// `HRimeStyleKeys.h` 里除配色外全部键的当前值，按 [style::STYLE_KEYS] 对齐。
    style_rows: Vec<StyleRow>,
    schema_mode: SchemaMode,
    initial_schema_mode: SchemaMode,
    word_assoc: bool,
    initial_word_assoc: bool,
    user_dict: bool,
    initial_user_dict: bool,
    spelling_hints: i64,
    initial_spelling_hints: i64,
    cmd_ascii: bool,
    initial_cmd_ascii: bool,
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
        let font_family = fonts::primary_family(&faces[0]);
        let font_point = load_font_point(&cfg);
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

        let style_rows: Vec<StyleRow> = style::STYLE_KEYS
            .iter()
            .map(|key| {
                let value = style::read_display(&cfg, key);
                StyleRow {
                    key,
                    initial: value.clone(),
                    value,
                }
            })
            .collect();

        let default_custom = std::fs::read_to_string(user_dir.join("default.custom.yaml"))
            .unwrap_or_default();
        let schema_mode = SchemaMode::from_ids(&schemas::read_schema_list(&default_custom));

        let word_assoc = read_schema_option(&user_dir, schemas::PINYIN_SCHEMA, WORD_COMPLETION_KEYS[0])
            .or_else(|| {
                read_schema_option(&user_dir, schemas::WUBI_SCHEMA, WORD_COMPLETION_KEYS[0])
            })
            .map(|value| value != "false")
            .unwrap_or(true);
        let user_dict = read_schema_option(&user_dir, schemas::PINYIN_SCHEMA, USER_DICT_KEY)
            .map(|value| value != "false")
            .unwrap_or(true);
        let spelling_hints = read_schema_option(
            &user_dir,
            schemas::PINYIN_SCHEMA,
            SPELLING_HINTS_KEY,
        )
        .and_then(|value| value.trim().parse::<i64>().ok())
        .unwrap_or(8)
        .clamp(0, 8);
        let cmd_ascii = cfg
            .get_string(CMD_ASCII_KEYS[0])
            .is_some_and(|value| value == "true");

        let corner_radius = cfg.get_int(KEY_CORNER_RADIUS).unwrap_or(10);
        let shadow_radius = cfg.get_int(KEY_SHADOW_RADIUS).unwrap_or(8);

        Self {
            page: Page::Appearance,
            user_dir,
            custom_file,
            color_mode,
            initial_color_mode: color_mode,
            scheme: scheme.clone(),
            initial_scheme: scheme,
            schemes,
            corner_radius,
            initial_corner_radius: corner_radius,
            shadow_radius,
            initial_shadow_radius: shadow_radius,
            families,
            font_family: font_family.clone(),
            initial_font_family: font_family,
            original_faces: faces,
            font_point,
            initial_font_point: font_point,
            style_rows,
            schema_mode,
            initial_schema_mode: schema_mode,
            word_assoc,
            initial_word_assoc: word_assoc,
            user_dict,
            initial_user_dict: user_dict,
            spelling_hints,
            initial_spelling_hints: spelling_hints,
            cmd_ascii,
            initial_cmd_ascii: cmd_ascii,
            status: String::new(),
        }
    }

    /// 某个字体键在界面当前选择下的生效值：新首选字族 + 原有逗号后的回退链。
    fn effective_face(&self, target: usize) -> String {
        fonts::merge_family(&self.original_faces[target], &self.font_family)
    }

    fn save(&mut self) {
        let result = self.save_all();
        match result {
            Ok(()) => self.status = "已保存".to_string(),
            Err(err) => self.status = format!("保存失败：{err}"),
        }
    }

    fn save_all(&mut self) -> Result<(), String> {
        self.save_custom()?;
        self.save_schema_files()?;
        Ok(())
    }

    /// 写 `hrime.custom.yaml`：只改本次动过的键，没动过的一个字节都不碰。
    fn save_custom(&self) -> Result<(), String> {
        let original = std::fs::read_to_string(&self.custom_file).unwrap_or_default();
        let mut text = original.clone();
        // 用户手改出来的顶格键先修正回缩进，否则 rime 读不到 patch。
        if let Some(fixed) = custom_yaml::normalize_custom_yaml(&text) {
            text = fixed;
        }
        let mut dirty = text != original;

        if self.color_mode != self.initial_color_mode || self.scheme != self.initial_scheme {
            let (scheme, dark) = match self.color_mode {
                ColorMode::FollowSystem => (self.scheme.as_str(), Some(DARK_SCHEME)),
                ColorMode::Light => (self.scheme.as_str(), None),
                ColorMode::Dark => (DARK_SCHEME, None),
            };
            text = custom_yaml::set_patch_value(&text, KEY_COLOR_SCHEME, scheme);
            text = custom_yaml::set_or_remove_patch_value(&text, KEY_COLOR_SCHEME_DARK, dark);
            dirty = true;
        }
        if self.corner_radius != self.initial_corner_radius {
            text = custom_yaml::set_patch_value(
                &text,
                KEY_CORNER_RADIUS,
                &self.corner_radius.to_string(),
            );
            dirty = true;
        }
        if self.shadow_radius != self.initial_shadow_radius {
            text = custom_yaml::set_patch_value(
                &text,
                KEY_SHADOW_RADIUS,
                &self.shadow_radius.to_string(),
            );
            dirty = true;
        }
        // 字体：三个键一起换（字体串单引号写入）；没改过就不碰。
        if self.font_family != self.initial_font_family {
            for (i, key) in FONT_FACE_KEYS.iter().enumerate() {
                let face = self.effective_face(i);
                text = custom_yaml::set_patch_value(&text, key, &custom_yaml::quote_scalar(&face));
            }
            dirty = true;
        }
        if self.font_point != self.initial_font_point {
            for key in FONT_POINT_KEYS {
                text = custom_yaml::set_patch_value(&text, key, &self.font_point.to_string());
            }
            dirty = true;
        }
        // 样式键：改过的写进 patch；文本类（序号格式等）加引号防解析出错。
        for row in &self.style_rows {
            if row.value == row.initial {
                continue;
            }
            let value = match row.key.kind {
                ValueKind::Text => custom_yaml::quote_scalar(&row.value),
                _ => row.value.clone(),
            };
            text = custom_yaml::set_patch_value(&text, row.key.key, &value);
            dirty = true;
        }
        if self.cmd_ascii != self.initial_cmd_ascii {
            let value = bool_text(self.cmd_ascii);
            for key in CMD_ASCII_KEYS {
                text = custom_yaml::set_patch_value(&text, key, value);
            }
            dirty = true;
        }

        if dirty {
            write_file(&self.custom_file, &text).map_err(|err| err.to_string())?;
        }
        Ok(())
    }

    /// 方案选择（`default.custom.yaml`）与各方案自己的 `*.custom.yaml` 开关。
    fn save_schema_files(&self) -> Result<(), String> {
        let default_file = self.user_dir.join("default.custom.yaml");
        let desired: Vec<String> = self
            .schema_mode
            .ids()
            .iter()
            .map(|id| (*id).to_string())
            .collect();
        // 混输还要求五笔排在前面；旧窗口发现顺序反了会在保存时顺手纠正。
        if self.schema_mode != self.initial_schema_mode || self.schema_mode == SchemaMode::Mixed {
            let text = std::fs::read_to_string(&default_file).unwrap_or_default();
            let current = schemas::read_schema_list(&text);
            if self.schema_mode != self.initial_schema_mode || current != desired {
                let new_text = schemas::write_schema_list(&text, self.schema_mode.ids());
                write_file(&default_file, &new_text).map_err(|err| err.to_string())?;
            }
        }

        if self.word_assoc != self.initial_word_assoc {
            let value = bool_text(self.word_assoc);
            for id in [schemas::PINYIN_SCHEMA, schemas::WUBI_SCHEMA] {
                for key in WORD_COMPLETION_KEYS {
                    set_schema_option(&self.user_dir, id, key, value)?;
                }
            }
        }
        if self.user_dict != self.initial_user_dict {
            let value = bool_text(self.user_dict);
            for id in [schemas::PINYIN_SCHEMA, schemas::WUBI_SCHEMA] {
                set_schema_option(&self.user_dir, id, USER_DICT_KEY, value)?;
            }
        }
        if self.spelling_hints != self.initial_spelling_hints {
            let value = self.spelling_hints.to_string();
            set_schema_option(
                &self.user_dir,
                schemas::PINYIN_SCHEMA,
                SPELLING_HINTS_KEY,
                &value,
            )?;
        }
        Ok(())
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

    /// 画一行样式设置（开关 / 分段 / 滑杆 / 文本框），下面接说明。
    fn style_row<'a>(&mut self, ui: &mut Ui<'a>, key: &str) {
        let Some(idx) = self.style_rows.iter().position(|row| row.key.key == key) else {
            return;
        };
        let item = self.style_rows[idx].key;
        ui.row().gap(12).items_center().children(|ui| {
            ui.text(item.label);
            let row = &mut self.style_rows[idx];
            match item.kind {
                ValueKind::Bool => {
                    let mut on = row.value == "true";
                    if ui.switch(&mut on, "").changed() {
                        row.value = if on {
                            "true".to_string()
                        } else {
                            "false".to_string()
                        };
                    }
                }
                ValueKind::Enum(choices) => {
                    let mut current = row.value.clone();
                    let changed = ui.segmented(&mut current).children(|group| {
                        for choice in choices {
                            group.item(choice.value.to_string(), choice.label);
                        }
                    });
                    if changed {
                        row.value = current;
                    }
                }
                ValueKind::Int { min, max } => {
                    let mut value = row.value.parse::<i64>().unwrap_or(min);
                    if ui.slider(&mut value, min..=max).step(1).w(220).changed() {
                        row.value = value.to_string();
                    }
                    ui.text(format!("{value}"));
                }
                ValueKind::Text => {
                    let mut value = row.value.clone();
                    if ui.text_input(&mut value).w(240).changed() {
                        row.value = value;
                    }
                }
            }
        });
        if !item.hint.is_empty() {
            ui.text(item.hint).muted().text_sm();
        }
    }

    fn input_page<'a>(&mut self, ui: &mut Ui<'a>) {
        ui.column().w_fill().gap(12).children(|ui| {
            // 输入方案
            ui.column()
                .w_fill()
                .p(16)
                .gap(8)
                .bordered()
                .rounded_md()
                .children(|ui| {
                    ui.heading("输入方案");
                    ui.row().gap(12).items_center().children(|ui| {
                        ui.text("方案");
                        let changed = ui.segmented(&mut self.schema_mode).children(|group| {
                            group.item(SchemaMode::Pinyin, "拼音");
                            group.item(SchemaMode::Wubi, "五笔 86");
                            group.item(SchemaMode::Mixed, "混输");
                        });
                        if changed {
                            self.status = "方案已选，点「保存」写入".to_string();
                        }
                    });
                    ui.text("混输时五笔为主方案，拼音走反查，两种编码都能直接打").muted();
                    ui.row().gap(12).items_center().children(|ui| {
                        ui.text("临时切换");
                        ui.text("Ctrl + `").muted();
                    });
                    ui.text("方案菜单的快捷键，只影响当前这一次").muted().text_sm();
                });

            // 输入行为
            ui.column()
                .w_fill()
                .p(16)
                .gap(8)
                .bordered()
                .rounded_md()
                .children(|ui| {
                    ui.heading("输入行为");
                    switch_row(
                        ui,
                        "词语联想",
                        &mut self.word_assoc,
                        "打一个词能带出整句，关掉只出单字",
                    );
                    self.style_row(ui, "style/auto_pair");
                    self.style_row(ui, "style/preedit_type");
                    self.style_row(ui, "style/inline_preedit");
                    self.style_row(ui, "style/hover_type");
                    self.style_row(ui, "style/click_to_capture");
                    self.style_row(ui, "style/paging_on_scroll");
                });

            // 托盘与光标
            ui.column()
                .w_fill()
                .p(16)
                .gap(8)
                .bordered()
                .rounded_md()
                .children(|ui| {
                    ui.heading("托盘与光标");
                    self.style_row(ui, "style/display_tray_icon");
                    self.style_row(ui, "style/ascii_tip_follow_cursor");
                });

            // 词频与学习
            ui.column()
                .w_fill()
                .p(16)
                .gap(8)
                .bordered()
                .rounded_md()
                .children(|ui| {
                    ui.heading("词频与学习");
                    switch_row(
                        ui,
                        "用户词频",
                        &mut self.user_dict,
                        "记录你选过的词，下次把它往前排；关掉后只按词典顺序",
                    );
                });

            self.save_bar(ui);
        });
    }

    fn candidate_page<'a>(&mut self, ui: &mut Ui<'a>) {
        ui.column().w_fill().gap(12).children(|ui| {
            ui.column()
                .w_fill()
                .p(16)
                .gap(8)
                .bordered()
                .rounded_md()
                .children(|ui| {
                    ui.heading("排列");
                    self.style_row(ui, "style/layout/type");
                    self.style_row(ui, "style/layout/align_type");
                });

            ui.column()
                .w_fill()
                .p(16)
                .gap(8)
                .bordered()
                .rounded_md()
                .children(|ui| {
                    ui.heading("候选注释");
                    self.style_row(ui, "style/show_comment");
                    ui.row().gap(12).items_center().children(|ui| {
                        ui.text("拼音提示位数");
                        ui.slider(&mut self.spelling_hints, 0..=8).step(1).w(220);
                        ui.text(format!("{}", self.spelling_hints));
                    });
                    ui.text("只对拼音方案有效：显示几个音节的提示，0 表示不显示")
                        .muted()
                        .text_sm();
                });

            self.save_bar(ui);
        });
    }

    fn advanced_page<'a>(&mut self, ui: &mut Ui<'a>) {
        ui.column().w_fill().gap(12).children(|ui| {
            ui.column()
                .w_fill()
                .p(16)
                .gap(8)
                .bordered()
                .rounded_md()
                .children(|ui| {
                    ui.heading("尺寸");
                    self.style_row(ui, "style/layout/min_width");
                    self.style_row(ui, "style/layout/max_width");
                    self.style_row(ui, "style/layout/min_height");
                    self.style_row(ui, "style/layout/max_height");
                });

            ui.column()
                .w_fill()
                .p(16)
                .gap(8)
                .bordered()
                .rounded_md()
                .children(|ui| {
                    ui.heading("其它");
                    self.style_row(ui, "style/enhanced_position");
                    self.style_row(ui, "style/candidate_abbreviate_length");
                    self.style_row(ui, "style/label_format");
                    self.style_row(ui, "style/mark_text");
                });

            ui.column()
                .w_fill()
                .p(16)
                .gap(8)
                .bordered()
                .rounded_md()
                .children(|ui| {
                    ui.heading("按程序");
                    switch_row(
                        ui,
                        "命令行默认英文",
                        &mut self.cmd_ascii,
                        "cmd、PowerShell、Windows Terminal 里默认进英文，免得敲命令时被输入法吃掉",
                    );
                    ui.text("按程序固定方案（app_schemas）的编辑界面仍在迁移中").muted();
                });

            self.save_bar(ui);
        });
    }
}

/// 一行开关加说明。做成自由函数，调用处才能同时借用 `ui` 和 `self` 里的字段。
fn switch_row<'a>(ui: &mut Ui<'a>, label: &str, on: &mut bool, hint: &str) {
    ui.row().gap(12).items_center().children(|ui| {
        ui.text(label);
        ui.switch(on, "");
    });
    if !hint.is_empty() {
        ui.text(hint).muted().text_sm();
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

/// 字号：`label_font_point` / `comment_font_point` 缺省跟随 `font_point`。
fn load_font_point(cfg: &StyleConfig) -> i64 {
    cfg.get_int(FONT_POINT_KEYS[0])
        .unwrap_or(FALLBACK_FONT_POINT)
}

fn bool_text(value: bool) -> &'static str {
    if value {
        "true"
    } else {
        "false"
    }
}

fn schema_file(user_dir: &Path, schema_id: &str) -> PathBuf {
    user_dir.join(format!("{schema_id}.custom.yaml"))
}

/// 读某个方案 `*.custom.yaml` 里 patch 的一个键。
fn read_schema_option(user_dir: &Path, schema_id: &str, key: &str) -> Option<String> {
    let path = schema_file(user_dir, schema_id);
    StyleConfig::load(None, Some(path.as_path())).get_string(key)
}

/// 行级写某个方案 `*.custom.yaml` 里 patch 的一个键。
fn set_schema_option(user_dir: &Path, schema_id: &str, key: &str, value: &str) -> Result<(), String> {
    let path = schema_file(user_dir, schema_id);
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let text = custom_yaml::set_patch_value(&text, key, value);
    write_file(&path, &text).map_err(|err| err.to_string())
}

fn write_file(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, text)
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
                        Page::Input => self.input_page(ui),
                        Page::Candidate => self.candidate_page(ui),
                        Page::Advanced => self.advanced_page(ui),
                        _ => {
                            ui.text("这一页还在迁移中，先看前五页。").muted();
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
