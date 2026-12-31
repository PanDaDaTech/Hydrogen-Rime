//! 设置窗口。

#![cfg_attr(not(test), windows_subsystem = "windows")]

mod logging;
mod system;

use std::path::{Path, PathBuf};

use cpui::{App, Color, Options, Ui};
use hrime_core::backup;
use hrime_core::color::{self, SchemeColors};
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
    (Page::Advanced, "更多选项", "宽高上限、序号格式、按程序与备份"),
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
    scheme_colors: Vec<(String, SchemeColors)>,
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
    /// 按程序固定方案（app_schemas/<exe> -> 方案 id）。
    app_schemas: Vec<(String, String)>,
    initial_app_schemas: Vec<(String, String)>,
    new_app_exe: String,
    new_app_schema: String,
    /// 等待确认的还原操作（选中备份文件夹后先在页面上确认）。
    pending_restore: Option<PathBuf>,
    /// 用户词典（`*.userdb` 目录名），切到词典页时重新扫描。
    dicts: Vec<String>,
    selected_dict: Option<usize>,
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
        let scheme_colors: Vec<(String, SchemeColors)> = schemes
            .iter()
            .map(|item| (item.id.clone(), color::load_scheme_colors(&cfg, &item.id)))
            .collect();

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

        let word_assoc =
            read_schema_option(&user_dir, schemas::PINYIN_SCHEMA, WORD_COMPLETION_KEYS[0])
                .or_else(|| {
                    read_schema_option(&user_dir, schemas::WUBI_SCHEMA, WORD_COMPLETION_KEYS[0])
                })
                .map(|value| value != "false")
                .unwrap_or(true);
        let user_dict = read_schema_option(&user_dir, schemas::PINYIN_SCHEMA, USER_DICT_KEY)
            .map(|value| value != "false")
            .unwrap_or(true);
        let spelling_hints =
            read_schema_option(&user_dir, schemas::PINYIN_SCHEMA, SPELLING_HINTS_KEY)
                .and_then(|value| value.trim().parse::<i64>().ok())
                .unwrap_or(8)
                .clamp(0, 8);
        let cmd_ascii = cfg
            .get_string(CMD_ASCII_KEYS[0])
            .is_some_and(|value| value == "true");

        let corner_radius = cfg.get_int(KEY_CORNER_RADIUS).unwrap_or(10);
        let shadow_radius = cfg.get_int(KEY_SHADOW_RADIUS).unwrap_or(8);
        let app_schemas = cfg.app_schemas();

        Self {
            page: Page::Appearance,
            user_dir,
            custom_file,
            color_mode,
            initial_color_mode: color_mode,
            scheme: scheme.clone(),
            initial_scheme: scheme,
            schemes,
            scheme_colors,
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
            app_schemas: app_schemas.clone(),
            initial_app_schemas: app_schemas,
            new_app_exe: String::new(),
            new_app_schema: schemas::PINYIN_SCHEMA.to_string(),
            pending_restore: None,
            dicts: Vec::new(),
            selected_dict: None,
            status: String::new(),
        }
    }

    /// 某个字体键在界面当前选择下的生效值：新首选字族 + 原有逗号后的回退链。
    fn effective_face(&self, target: usize) -> String {
        fonts::merge_family(&self.original_faces[target], &self.font_family)
    }

    fn save(&mut self) {
        match self.save_all() {
            Ok(()) => {
                // 文件已落盘，先同步快照，避免部署失败后再点保存漏写文件。
                self.mark_saved();
                // 光写 *.custom.yaml 不重编 build/ 也不重载服务端引擎，用户会看到
                // “显示已保存但方案没换”。与 C++ 旧设置页一致，保存后立即重新部署
                // （服务端维护结束后 initialize 重载引擎并清空旧会话）。
                match system::deploy() {
                    Ok(()) => self.status = "已保存并重新部署生效".to_string(),
                    Err(err) => {
                        self.status =
                            format!("已保存配置，但自动部署失败（请到「算法服务」手动重新部署）：{err}")
                    }
                }
            }
            Err(err) => self.status = format!("保存失败：{err}"),
        }
    }

    fn mark_saved(&mut self) {
        self.initial_color_mode = self.color_mode;
        self.initial_scheme = self.scheme.clone();
        self.initial_corner_radius = self.corner_radius;
        self.initial_shadow_radius = self.shadow_radius;
        self.initial_font_family = self.font_family.clone();
        self.initial_font_point = self.font_point;
        for row in &mut self.style_rows {
            row.initial = row.value.clone();
        }
        self.initial_schema_mode = self.schema_mode;
        self.initial_word_assoc = self.word_assoc;
        self.initial_user_dict = self.user_dict;
        self.initial_spelling_hints = self.spelling_hints;
        self.initial_cmd_ascii = self.cmd_ascii;
        self.initial_app_schemas = self.app_schemas.clone();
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
        // 按程序固定方案：删掉的键移除，新增或改过的键写入。
        for (exe, _) in &self.initial_app_schemas {
            if !self.app_schemas.iter().any(|(current, _)| current == exe) {
                let key = format!("app_schemas/{exe}");
                text = custom_yaml::remove_patch_key(&text, &key);
                dirty = true;
            }
        }
        for (exe, schema) in &self.app_schemas {
            let initial = self
                .initial_app_schemas
                .iter()
                .find(|(current, _)| current == exe)
                .map(|(_, value)| value.as_str());
            if initial != Some(schema.as_str()) {
                let key = format!("app_schemas/{exe}");
                text = custom_yaml::set_patch_value(&text, &key, schema);
                dirty = true;
            }
        }

        if dirty {
            write_file(&self.custom_file, &text).map_err(|err| err.to_string())?;
        }
        Ok(())
    }

    /// 方案选择（`default.custom.yaml`）与各方案自己的 `*.custom.yaml` 开关。
    fn save_schema_files(&self) -> Result<(), String> {
        let default_file = self.user_dir.join("default.custom.yaml");
        // 只在用户主动切换模式时重写 schema_list；没切就一个字不动。
        // 以前只要处于 Mixed 就会在校验顺序不符时改回五笔在前，把用户手动
        // 换好的默认拼音方案/自定义顺序在保存其它设置时悄悄冲掉。
        if self.schema_mode != self.initial_schema_mode {
            let text = std::fs::read_to_string(&default_file).unwrap_or_default();
            let current = schemas::read_schema_list(&text);
            let next = self.schema_mode.plan_ids(&current);
            if current != next {
                let new_text = schemas::write_schema_list(&text, &next);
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

    fn style_value(&self, key: &str) -> String {
        self.style_rows
            .iter()
            .find(|row| row.key.key == key)
            .map(|row| row.value.clone())
            .unwrap_or_default()
    }

    fn preview_colors(&self) -> SchemeColors {
        let target = if self.color_mode == ColorMode::Dark {
            DARK_SCHEME
        } else {
            self.scheme.as_str()
        };
        self.scheme_colors
            .iter()
            .find(|(id, _)| id == target)
            .map(|(_, colors)| *colors)
            .unwrap_or_default()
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

    fn status_line<'a>(&self, ui: &mut Ui<'a>) {
        if !self.status.is_empty() {
            ui.text(self.status.clone()).muted();
        }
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

            self.preview_card(ui);
            self.save_bar(ui);
        });
    }

    fn preview_card<'a>(&self, ui: &mut Ui<'a>) {
        let colors = self.preview_colors();
        let layout = self.style_value("style/layout/type");
        let vertical = matches!(layout.as_str(), "vertical" | "vertical_text");
        let show_comment = self.style_value("style/show_comment") == "true";
        let label_format = self.style_value("style/label_format");
        let point = (self.font_point as f32 * 4.0 / 3.0).max(8.0);
        let radius = self.corner_radius.max(0) as f32;
        let shadow = self.shadow_radius.max(0) as f32;
        let sample: [(&str, &str); 5] = [
            ("主题", "zhǔ tí"),
            ("主", "zhǔ"),
            ("提", "tí"),
            ("体", "tǐ"),
            ("题", "tí"),
        ];

        ui.column()
            .w_fill()
            .p(16)
            .gap(10)
            .bordered()
            .rounded_md()
            .children(|ui| {
                ui.heading("候选窗预览");
                ui.text("按当前配色、圆角、阴影、字号和排列方向实时预览；保存并重新部署后作用到候选窗")
                    .muted()
                    .text_sm();

                let mut window = ui
                    .column()
                    .self_start()
                    .p(10)
                    .gap(6)
                    .bg(to_color(colors.back))
                    .rounded(radius);
                if shadow > 0.0 {
                    window = window.shadow(
                        shadow,
                        (shadow * 0.5).max(1.0),
                        to_color(colors.shadow),
                    );
                }
                if (colors.border >> 24) != 0 {
                    window = window.border(1, to_color(colors.border));
                }
                window.children(|ui| {
                    ui.row().gap(2).items_center().children(|ui| {
                        ui.text("轻韵")
                            .text_color(to_color(colors.text))
                            .text_size(point);
                        ui.text("zhu ti")
                            .text_color(to_color(colors.hilited_text))
                            .text_size(point);
                    });
                    if vertical {
                        ui.column().gap(4).children(|ui| {
                            for (index, (candidate, comment)) in sample.iter().enumerate() {
                                let label = label_format.replace("%s", &(index + 1).to_string());
                                let comment = if show_comment { *comment } else { "" };
                                preview_item(
                                    ui,
                                    index == 0,
                                    &label,
                                    candidate,
                                    comment,
                                    point,
                                    colors,
                                );
                            }
                        });
                    } else {
                        ui.row().gap(12).items_center().children(|ui| {
                            for (index, (candidate, comment)) in sample.iter().enumerate() {
                                let label = label_format.replace("%s", &(index + 1).to_string());
                                let comment = if show_comment { *comment } else { "" };
                                preview_item(
                                    ui,
                                    index == 0,
                                    &label,
                                    candidate,
                                    comment,
                                    point,
                                    colors,
                                );
                            }
                        });
                    }
                });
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
                            group.item(SchemaMode::Mixed, "五笔混输");
                        });
                        if changed {
                            self.status = "方案已选，点「保存」写入".to_string();
                        }
                    });
                    ui.text("五笔混输内嵌白霜拼音词库，五笔码与拼音不用加前缀直接混打；已有混输列表时保留你的方案顺序").muted();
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
                });

            // 按程序固定方案
            ui.column()
                .w_fill()
                .p(16)
                .gap(8)
                .bordered()
                .rounded_md()
                .children(|ui| {
                    ui.heading("按程序固定方案");
                    ui.text("让某个程序总是用某个方案（exe 名写小写），只影响它自己，不改全局方案")
                        .muted()
                        .text_sm();
                    let count = self.app_schemas.len();
                    let mut remove_idx: Option<usize> = None;
                    for i in 0..count {
                        let exe = self.app_schemas[i].0.clone();
                        let current = self.app_schemas[i].1.clone();
                        let options = app_schema_options(&current);
                        ui.row().gap(8).items_center().children(|ui| {
                            ui.text(exe.clone());
                            let mut schema = self.app_schemas[i].1.clone();
                            let changed = ui.combobox(&mut schema, &options).w(260).changed();
                            if changed {
                                self.app_schemas[i].1 = schema;
                            }
                            if ui.button("删除").clicked() {
                                remove_idx = Some(i);
                            }
                        });
                    }
                    if let Some(i) = remove_idx {
                        if i < self.app_schemas.len() {
                            self.app_schemas.remove(i);
                            self.status = "已删除，点「保存」写入".to_string();
                        }
                    }
                    let add_options = app_schema_options(&self.new_app_schema);
                    ui.row().gap(8).items_center().children(|ui| {
                        ui.text_input(&mut self.new_app_exe)
                            .w(200)
                            .placeholder("程序名，如 code.exe");
                        let mut schema = self.new_app_schema.clone();
                        let changed = ui.combobox(&mut schema, &add_options).w(260).changed();
                        if changed {
                            self.new_app_schema = schema;
                        }
                        if ui.button("添加").clicked() {
                            self.add_app_schema();
                        }
                    });
                });

            // 备份与还原
            ui.column()
                .w_fill()
                .p(16)
                .gap(8)
                .bordered()
                .rounded_md()
                .children(|ui| {
                    ui.heading("备份与还原");
                    ui.text("把用户词典、词频、各方案设置整体复制到指定文件夹，换机器时搬过去；build 缓存不抄")
                        .muted()
                        .text_sm();
                    ui.row().gap(8).items_center().children(|ui| {
                        if ui.button("导出备份…").clicked() {
                            if let Some(parent) = system::pick_folder("选择备份放在哪个文件夹") {
                                self.export_backup_to(&parent);
                            }
                        }
                        if ui.button("从备份还原…").clicked() {
                            if let Some(dir) = system::pick_folder("选择要还原的备份文件夹") {
                                self.pending_restore = Some(dir);
                            }
                        }
                    });
                    let pending = self.pending_restore.clone();
                    if let Some(dir) = pending {
                        ui.text(format!(
                            "还原会用 {} 里的内容覆盖当前用户词典、词频和各方案设置；覆盖前会在用户目录留一份 _before_restore_ 备份。",
                            dir.display()
                        ))
                        .muted()
                        .text_sm();
                        ui.row().gap(8).items_center().children(|ui| {
                            if ui.button("确认还原").danger().clicked() {
                                self.confirm_restore(&dir);
                            }
                            if ui.button("取消").clicked() {
                                self.pending_restore = None;
                            }
                        });
                    }
                });

            self.save_bar(ui);
        });
    }

    fn add_app_schema(&mut self) {
        let exe = self.new_app_exe.trim().to_lowercase();
        if exe.is_empty() {
            self.status = "先填程序名（exe 文件名）".to_string();
            return;
        }
        if self.new_app_schema.trim().is_empty() {
            self.status = "先选一个方案".to_string();
            return;
        }
        if exe.contains('/') || exe.contains(',') {
            self.status = "程序名里不能有 / 或 ,".to_string();
            return;
        }
        if let Some(entry) = self.app_schemas.iter_mut().find(|(item, _)| item == &exe) {
            entry.1 = self.new_app_schema.clone();
        } else {
            self.app_schemas
                .push((exe.clone(), self.new_app_schema.clone()));
        }
        self.new_app_exe.clear();
        self.status = format!("已添加 {exe}，点「保存」写入");
    }

    fn export_backup_to(&mut self, parent: &Path) {
        let stamp = system::timestamp();
        match backup::export_backup(&self.user_dir, parent, &stamp) {
            Ok(target) => {
                system::explore_folder(&target);
                self.status = format!("已备份到 {}", target.display());
            }
            Err(err) => self.status = format!("备份失败：{err}"),
        }
    }

    fn confirm_restore(&mut self, dir: &Path) {
        let stamp = system::timestamp();
        match backup::restore_backup(dir, &self.user_dir, &stamp) {
            Ok((safety, _count)) => {
                let page = self.page;
                *self = Deployer::load();
                self.page = page;
                self.reload_dicts();
                match system::deploy() {
                    Ok(()) => {
                        self.status = format!(
                            "已还原并重新部署（还原前数据留在 {}）",
                            safety.display()
                        )
                    }
                    Err(err) => self.status = format!("已还原，但重新部署失败：{err}"),
                }
            }
            Err(err) => self.status = format!("还原失败：{err}"),
        }
    }

    fn reload_dicts(&mut self) {
        let mut dicts = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&self.user_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if let Some(stem) = name.strip_suffix(".userdb") {
                    if !stem.is_empty() && entry.path().is_dir() {
                        dicts.push(stem.to_string());
                    }
                }
            }
        }
        dicts.sort();
        self.dicts = dicts;
        match self.selected_dict {
            Some(index) if index < self.dicts.len() => {}
            _ => {
                self.selected_dict = if self.dicts.is_empty() { None } else { Some(0) };
            }
        }
    }

    fn selected_dict_name(&self) -> Option<String> {
        self.selected_dict
            .and_then(|index| self.dicts.get(index).cloned())
    }

    fn backup_selected_dict(&mut self) {
        let Some(dict) = self.selected_dict_name() else {
            self.status = "先在上面选一部用户词典".to_string();
            return;
        };
        match system::dict_backup(&dict) {
            Ok(snapshot) => self.status = format!("已备份到 {}", snapshot.display()),
            Err(err) => self.status = format!("备份失败：{err}"),
        }
    }

    fn restore_dict_snapshot(&mut self, path: &Path) {
        match system::dict_restore(path) {
            Ok(()) => self.status = format!("已恢复：{}", path.display()),
            Err(err) => self.status = format!("恢复失败：{err}"),
        }
    }

    fn export_selected_dict(&mut self, path: &Path) {
        let Some(dict) = self.selected_dict_name() else {
            self.status = "先在上面选一部用户词典".to_string();
            return;
        };
        match system::dict_export(&dict, path) {
            Ok(count) => self.status = format!("已导出 {count} 条到 {}", path.display()),
            Err(err) => self.status = format!("导出失败：{err}"),
        }
    }

    fn import_selected_dict(&mut self, path: &Path) {
        let Some(dict) = self.selected_dict_name() else {
            self.status = "先在上面选一部用户词典".to_string();
            return;
        };
        match system::dict_import(&dict, path) {
            Ok(count) => self.status = format!("已从 {} 导入 {count} 条", path.display()),
            Err(err) => self.status = format!("导入失败：{err}"),
        }
    }

    fn sync_user_data(&mut self) {
        match system::sync_user_data() {
            Ok(()) => self.status = "同步完成".to_string(),
            Err(err) => self.status = format!("同步失败：{err}"),
        }
    }

    fn user_dict_page<'a>(&mut self, ui: &mut Ui<'a>) {
        let dicts = self.dicts.clone();
        let selected = self.selected_dict;
        ui.column().w_fill().gap(12).children(|ui| {
            ui.column()
                .w_fill()
                .p(16)
                .gap(8)
                .bordered()
                .rounded_md()
                .children(|ui| {
                    ui.heading("用户词典");
                    ui.row().gap(8).items_center().children(|ui| {
                        if ui.button("刷新").clicked() {
                            self.reload_dicts();
                        }
                        if dicts.is_empty() {
                            ui.text("还没有用户词典").muted();
                        } else {
                            ui.text("选一部词典再操作").muted().text_sm();
                        }
                    });
                    if dicts.is_empty() {
                        ui.text("打过几个字并上屏之后，这里就会出现对应的词典")
                            .muted()
                            .text_sm();
                    }
                    for (index, name) in dicts.iter().enumerate() {
                        let clicked = if selected == Some(index) {
                            ui.button(name).primary().clicked()
                        } else {
                            ui.button(name).clicked()
                        };
                        if clicked {
                            self.selected_dict = Some(index);
                        }
                    }
                });

            ui.column()
                .w_fill()
                .p(16)
                .gap(8)
                .bordered()
                .rounded_md()
                .children(|ui| {
                    ui.heading("备份与恢复");
                    ui.row().gap(8).items_center().children(|ui| {
                        if ui.button("备份当前词典").clicked() {
                            self.backup_selected_dict();
                        }
                        if ui.button("从快照恢复…").clicked() {
                            if let Some(path) = system::pick_open_file(
                                "选择要恢复的用户词典快照",
                                "文本文件",
                                "txt",
                            ) {
                                self.restore_dict_snapshot(&path);
                            }
                        }
                    });
                    ui.text("备份会在同步目录生成一份 <词典名>.userdb.txt 快照").muted().text_sm();

                    ui.row().gap(8).items_center().children(|ui| {
                        if ui.button("导出为文本…").clicked() {
                            if let Some(dict) = self.selected_dict_name() {
                                if let Some(path) = system::pick_save_file(
                                    "导出用户词典",
                                    &format!("{dict}.txt"),
                                    "文本文件",
                                    "txt",
                                ) {
                                    self.export_selected_dict(&path);
                                }
                            } else {
                                self.status = "先在上面选一部用户词典".to_string();
                            }
                        }
                        if ui.button("从文本导入…").clicked() {
                            if self.selected_dict_name().is_none() {
                                self.status = "先在上面选一部用户词典".to_string();
                            } else if let Some(path) = system::pick_open_file(
                                "选择要导入的词典文本",
                                "文本文件",
                                "txt",
                            ) {
                                self.import_selected_dict(&path);
                            }
                        }
                    });
                    ui.text("一行一条，方便编辑或把外部词表并进当前词典").muted().text_sm();
                });

            ui.column()
                .w_fill()
                .p(16)
                .gap(8)
                .bordered()
                .rounded_md()
                .children(|ui| {
                    ui.heading("用户数据同步");
                    ui.row().gap(8).items_center().children(|ui| {
                        if ui.button("立即同步").clicked() {
                            self.sync_user_data();
                        }
                        ui.text("与同步目录双向合并词条与配置").muted().text_sm();
                    });
                });

            self.status_line(ui);
        });
    }

    fn service_page<'a>(&mut self, ui: &mut Ui<'a>) {
        let install_dir = system::install_dir();
        ui.column().w_fill().gap(12).children(|ui| {
            ui.column()
                .w_fill()
                .p(16)
                .gap(8)
                .bordered()
                .rounded_md()
                .children(|ui| {
                    ui.heading("部署与算法服务");
                    ui.row().gap(8).items_center().children(|ui| {
                        if ui.button("重新部署").primary().clicked() {
                            match system::deploy() {
                                Ok(()) => {
                                    self.status = "部署完成，输入法已按新配置工作".to_string()
                                }
                                Err(err) => self.status = format!("部署失败：{err}"),
                            }
                        }
                        if ui.button("重启算法服务").clicked() {
                            match system::launch_server(None) {
                                Ok(()) => self.status = "已请求重启算法服务".to_string(),
                                Err(err) => self.status = format!("无法启动算法服务：{err}"),
                            }
                        }
                        if ui.button("退出算法服务").clicked() {
                            match system::launch_server(Some("/q")) {
                                Ok(()) => {
                                    self.status =
                                        "已请求退出算法服务，下次输入时自动拉起".to_string()
                                }
                                Err(err) => self.status = format!("无法退出算法服务：{err}"),
                            }
                        }
                    });
                    ui.text("改过方案或码表之后重新部署一次；输入没反应、候选窗不出来时重启算法服务")
                        .muted()
                        .text_sm();
                });

            ui.column()
                .w_fill()
                .p(16)
                .gap(8)
                .bordered()
                .rounded_md()
                .children(|ui| {
                    ui.heading("文件夹");
                    ui.row().gap(8).items_center().children(|ui| {
                        if ui.button("用户文件夹").clicked() {
                            system::explore_folder(&self.user_dir);
                        }
                        ui.text("词典、方案与自定义配置都在这里").muted().text_sm();
                    });
                    ui.row().gap(8).items_center().children(|ui| {
                        if ui.button("程序文件夹").clicked() {
                            system::explore_folder(&install_dir);
                        }
                        ui.text("安装目录").muted().text_sm();
                    });
                    ui.row().gap(8).items_center().children(|ui| {
                        if ui.button("日志文件夹").clicked() {
                            system::explore_folder(&paths::log_dir());
                        }
                        ui.text("出问题时看这里").muted().text_sm();
                    });
                });

            self.status_line(ui);
        });
    }

    fn about_page<'a>(&self, ui: &mut Ui<'a>) {
        let version = env!("CARGO_PKG_VERSION");
        let arch = if cfg!(target_arch = "aarch64") {
            "ARM64"
        } else if cfg!(target_arch = "x86_64") {
            "x64"
        } else {
            "x86"
        };
        ui.column().w_fill().gap(12).children(|ui| {
            ui.column()
                .w_fill()
                .p(16)
                .gap(8)
                .bordered()
                .rounded_md()
                .children(|ui| {
                    ui.heading("轻韵 HRime");
                    ui.row().gap(12).items_center().children(|ui| {
                        ui.text("版本");
                        ui.text(version).muted();
                    });
                    ui.row().gap(12).items_center().children(|ui| {
                        ui.text("运行架构");
                        ui.text(arch).muted();
                    });
                    ui.row().gap(8).items_center().children(|ui| {
                        if ui.button("项目主页").clicked() {
                            system::open_target("https://github.com/PanDaDaTech/Hydrogen-Rime");
                        }
                        if ui.button("版本发布").clicked() {
                            system::open_target(
                                "https://github.com/PanDaDaTech/Hydrogen-Rime/releases",
                            );
                        }
                    });
                    ui.text("项目主页：github.com/PanDaDaTech/Hydrogen-Rime；版本发布页可下载历史版本与更新说明")
                        .muted()
                        .text_sm();
                });

            ui.column()
                .w_fill()
                .p(16)
                .gap(8)
                .bordered()
                .rounded_md()
                .children(|ui| {
                    ui.heading("组件与许可");
                    ui.row().gap(12).items_center().children(|ui| {
                        ui.text("输入引擎");
                        ui.text("librime（BSD-3-Clause）").muted();
                    });
                    ui.row().gap(12).items_center().children(|ui| {
                        ui.text("界面基础");
                        ui.text("Rust / CPUI（Apache-2.0）").muted();
                    });
                    ui.row().gap(12).items_center().children(|ui| {
                        ui.text("本项目");
                        ui.text("GPL-3.0").muted();
                    });
                });
        });
    }
}

fn app_schema_options(current: &str) -> Vec<(String, String)> {
    let mut options = vec![
        (
            schemas::PINYIN_SCHEMA.to_string(),
            "拼音 · 白霜词库 (rime_mint)".to_string(),
        ),
        (
            schemas::WUBI_SCHEMA.to_string(),
            "五笔 86 · 极点词库 (wubi86_jidian)".to_string(),
        ),
    ];
    if !current.is_empty() && !options.iter().any(|(value, _)| value == current) {
        options.push((current.to_string(), current.to_string()));
    }
    options
}

fn to_color(abgr: u32) -> Color {
    Color {
        r: ((abgr & 0xff) as f32) / 255.0,
        g: (((abgr >> 8) & 0xff) as f32) / 255.0,
        b: (((abgr >> 16) & 0xff) as f32) / 255.0,
        a: (((abgr >> 24) & 0xff) as f32) / 255.0,
    }
}

fn preview_item<'a>(
    ui: &mut Ui<'a>,
    highlighted: bool,
    label: &str,
    candidate: &str,
    comment: &str,
    point: f32,
    colors: SchemeColors,
) {
    let label_color = if highlighted {
        colors.hilited_label
    } else {
        colors.label
    };
    let text_color = if highlighted {
        colors.hilited_candidate_text
    } else {
        colors.candidate_text
    };
    let mut item = ui.row().gap(6).items_center().px(6).py(2).rounded(4);
    if highlighted {
        item = item.bg(to_color(colors.hilited_candidate_back));
    }
    item.children(|ui| {
        if !label.is_empty() {
            ui.text(label)
                .text_color(to_color(label_color))
                .text_size(point);
        }
        ui.text(candidate)
            .text_color(to_color(text_color))
            .text_size(point);
        if !comment.is_empty() {
            ui.text(comment)
                .text_color(to_color(colors.comment))
                .text_size(point * 0.85);
        }
    });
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
fn set_schema_option(
    user_dir: &Path,
    schema_id: &str,
    key: &str,
    value: &str,
) -> Result<(), String> {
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
        // 根容器要铺满窗口，否则右侧列按内容宽度收窄；左栏从顶部开始排完
        // 8 个导航项（不放 spacer，避免小窗口下底部几项被挤出可见区域），
        // 右侧内容放进纵向滚动容器，窗口矮时「保存」与底部卡片也能滚到。
        ui.row().w_fill().h_fill().children(|ui| {
            ui.column()
                .w(208)
                .h_fill()
                .p(12)
                .gap(4)
                .bg_muted()
                .children(|ui| {
                    ui.heading("轻韵 HRime");
                    for (value, label, _) in PAGES {
                        ui.sidebar_item(&mut page, value, label);
                    }
                });

            ui.scroll()
                .w_fill()
                .h_fill()
                .p(24)
                .gap(10)
                .children(|ui| {
                    let (title, subtitle): (&str, &str) = PAGES
                        .iter()
                        .find(|(p, _, _)| *p == page)
                        .map(|(_, title, subtitle)| (*title, *subtitle))
                        .unwrap_or(("外观", ""));
                    ui.heading(title);
                    ui.text(subtitle).muted();
                    ui.separator();
                    if page != self.page {
                        self.page = page;
                        if page == Page::UserDict {
                            self.reload_dicts();
                        }
                    }
                    match page {
                        Page::Appearance => self.appearance_page(ui),
                        Page::Font => self.font_page(ui),
                        Page::Input => self.input_page(ui),
                        Page::Candidate => self.candidate_page(ui),
                        Page::Advanced => self.advanced_page(ui),
                        Page::UserDict => self.user_dict_page(ui),
                        Page::Service => self.service_page(ui),
                        Page::About => self.about_page(ui),
                    }
                });
        });
        self.page = page;
    }
}

/// 命令行帮助（`/?`、`/help`），文案对应 C++ `HRimeDeployer.cpp`。
fn show_help() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            MB_ICONINFORMATION, MB_OK, MessageBoxW,
        };
        let wide = |text: &str| -> Vec<u16> {
            text.encode_utf16().chain(std::iter::once(0)).collect()
        };
        let message = wide(
            "用法：HRimeDeployer.exe [选项]\n             /? 或 /help\t- 显示本帮助\n             /deploy\t\t- 重新部署（更新工作区）\n             /dict\t\t- 管理用户词典\n             /sync\t\t- 同步用户数据\n             /install\t\t- 安装后首次部署",
        );
        let caption = wide("HRime 部署工具");
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                message.as_ptr(),
                caption.as_ptr(),
                MB_ICONINFORMATION | MB_OK,
            );
        }
    }
}

/// 失败提示框提供「是」按钮直接打开日志目录（Fluxdown 风格）。
fn show_error_with_logs(title: &str, text: &str) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            IDYES, MB_ICONERROR, MB_YESNO, MessageBoxW,
        };
        let wide = |value: &str| -> Vec<u16> {
            value.encode_utf16().chain(std::iter::once(0)).collect()
        };
        let body = format!("{text}\n\n是否打开日志目录查看详情？");
        let message = wide(&body);
        let caption = wide(title);
        let choice = unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                message.as_ptr(),
                caption.as_ptr(),
                MB_ICONERROR | MB_YESNO,
            )
        };
        if choice == IDYES {
            system::explore_folder(&paths::log_dir());
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (title, text);
    }
}

/// 设置窗口单实例：同一用户只保留一个设置页，再次打开时把已有窗口带到前台。
#[cfg(windows)]
enum SettingsInstance {
    Primary(isize),
    Existing,
}

#[cfg(windows)]
fn acquire_settings_instance() -> SettingsInstance {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;

    let name: Vec<u16> = "HRimeDeployerSettingsMutex"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if handle.is_null() {
        return SettingsInstance::Primary(0);
    }
    let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if already_exists {
        unsafe {
            CloseHandle(handle);
        }
        SettingsInstance::Existing
    } else {
        SettingsInstance::Primary(handle as isize)
    }
}

/// 找到已经打开的设置窗口并激活到前台（最小化先还原）。第一次右键可能刚
/// 拉起第一个实例、窗口还没建好，最多等 3 秒；找不到就安静退出，不弹提示框。
#[cfg(windows)]
fn focus_existing_settings() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, FindWindowW, IsIconic, SetForegroundWindow, SetWindowPos, ShowWindow,
        HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_RESTORE, SW_SHOW,
    };

    let title: Vec<u16> = "轻韵 HRime 设置"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    for _ in 0..30 {
        let hwnd = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
        if !hwnd.is_null() {
            unsafe {
                if IsIconic(hwnd) != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                } else {
                    ShowWindow(hwnd, SW_SHOW);
                }
                SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                );
                SetWindowPos(
                    hwnd,
                    HWND_NOTOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                );
                BringWindowToTop(hwnd);
                SetForegroundWindow(hwnd);
            }
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

fn main() -> Result<(), cpui::Error> {
    let started = std::time::Instant::now();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let first = args.first().map(|arg| arg.to_ascii_lowercase());
    crate::log_line!("start args={:?}", args);

    // 安装器 / 托盘 / 快捷方式都按 C++ 版本的命令行约定调用；帮助与版本信息
    // 不需要加载 librime，先处理。
    if args.len() == 1 && matches!(first.as_deref(), Some("/?") | Some("/help")) {
        show_help();
        return Ok(());
    }

    // 与 C++ `Configurator` 构造函数一致：迁移旧配置、按安装器选择落首次部署
    // 配置、补齐自带 Win11 主题。
    let user_dir = paths::user_data_dir();
    let _ = std::fs::create_dir_all(&user_dir);
    hrime_core::bootstrap::prepare_user_dir(&user_dir);
    crate::log_line!("user dir ready in {}ms", started.elapsed().as_millis());

    let mut page = Page::Appearance;
    match first.as_deref() {
        Some("/deploy") if args.len() == 1 => {
            let code = match system::deploy() {
                Ok(()) => {
                    crate::log_line!("deploy ok");
                    0
                }
                Err(err) => {
                    crate::log_line!("deploy failed: {}", err);
                    show_error_with_logs("HRime 重新部署", &format!("重新部署失败：{err}"));
                    1
                }
            };
            std::process::exit(code);
        }
        Some("/sync") if args.len() == 1 => {
            // 同步完只弹一条 Windows 通知（由算法服务的托盘气泡弹出），不再弹
            // 完成提示框；失败仍用消息框告知原因。服务没在运行时静默结束。
            match system::sync_user_data() {
                Ok(()) => {
                    let notified = hrime_ipc::Client::connect()
                        .is_some_and(|client| client.notify_sync_done());
                    crate::log_line!("sync ok, notified={}", notified);
                }
                Err(err) => {
                    crate::log_line!("sync failed: {}", err);
                    show_error_with_logs("HRime 同步", &format!("同步失败：{err}"));
                }
            }
            return Ok(());
        }
        Some("/dict") if args.len() == 1 => {
            page = Page::UserDict;
        }
        _ => {}
    }

    // 设置页单实例：已经开着一个设置窗口（含 /dict 打开的）时，第二次点击只把
    // 它激活到前台，不再多开窗口，也不弹「禁止多开」的提示框。
    #[cfg(windows)]
    match acquire_settings_instance() {
        SettingsInstance::Existing => {
            crate::log_line!("another settings window exists, focus it");
            focus_existing_settings();
            return Ok(());
        }
        SettingsInstance::Primary(handle) => {
            crate::log_line!("settings window is primary");
            // 进程存续期间保持互斥量句柄，退出时由系统释放。
            std::mem::forget(handle);
        }
    }

    let loaded = std::time::Instant::now();
    let mut app = Deployer::load();
    app.page = page;
    crate::log_line!(
        "settings loaded in {}ms, creating window (total {}ms)",
        loaded.elapsed().as_millis(),
        started.elapsed().as_millis()
    );
    cpui::run(
        Options::new("轻韵 HRime 设置")
            .size(960, 640)
            .min_size(780, 520),
        app,
    )
}
