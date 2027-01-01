//! 轻韵 HRime 设置窗口（Rust + CPUI，视觉与组件对齐 PanDaPE-Maker）。

#![cfg_attr(not(test), windows_subsystem = "windows")]

mod chrome;
mod icons;
mod kit;
mod logging;
mod motion;
mod system;
mod theme;

use std::path::{Path, PathBuf};

use cpui::{App, Appearance, Color, Options, Style, Ui};
use hrime_core::backup;
use hrime_core::color::{self, SchemeColors};
use hrime_core::config::{ColorMode, ColorScheme, StyleConfig};
use hrime_core::schemas::{self, SchemaMode};
use hrime_core::style::{self, StyleKey, ValueKind};
use hrime_core::theme::tokens::{DEFAULT_HUE, RADIUS_LARGE, metrics};
use hrime_core::theme::ThemeMode;
use hrime_core::{custom_yaml, fonts, paths};

use kit::{BtnKind, BtnWidth};
use theme::Skin;

const WINDOW_W: f32 = 1000.0;
const WINDOW_H: f32 = 720.0;
const WINDOW_MIN_W: f32 = 860.0;
const WINDOW_MIN_H: f32 = 600.0;
const WINDOW_TITLE: &str = "轻韵 HRime 设置";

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
/// 「恢复默认」回到的磅数，与 `resource/hrime.yaml` 的 14 磅一致。
const RESET_FONT_POINT: i64 = 14;

/// 词语补全只写 `enable_word_completion`；`enable_completion` 是词组前缀补全，
/// 关掉会让五笔丢词组，不能跟「词语补全」绑在一起开关。
const WORD_COMPLETION_KEY: &str = "translator/enable_word_completion";
const USER_DICT_KEY: &str = "translator/enable_user_dict";
const SPELLING_HINTS_KEY: &str = "translator/spelling_hints";
/// 命令行默认英文覆盖的 shell 进程名（保留 `WindowsTerminal.exe` 原有拼写，
/// 避免旧 patch 行被当成另一项残留）。
const CMD_ASCII_KEYS: [&str; 5] = [
    "app_options/cmd.exe/ascii_mode",
    "app_options/conhost.exe/ascii_mode",
    "app_options/WindowsTerminal.exe/ascii_mode",
    "app_options/powershell.exe/ascii_mode",
    "app_options/pwsh.exe/ascii_mode",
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
}

const PAGES: [(Page, &str, &str, icons::Glyph); 7] = [
    (Page::Appearance, "外观", "明暗模式、配色方案与候选窗预览", icons::Glyph::Palette),
    (Page::Font, "字体", "候选字族、字号与显示效果", icons::Glyph::Type),
    (Page::Input, "输入", "输入方案、词语补全与编码行为", icons::Glyph::Keyboard),
    (Page::Candidate, "候选窗", "排列方式、悬停效果与候选文本", icons::Glyph::Contrast),
    (Page::Advanced, "高级", "候选尺寸、定位兼容与按程序设置", icons::Glyph::Gear),
    (Page::UserDict, "词典与备份", "用户词典维护与整机数据备份", icons::Glyph::Doc),
    (Page::Service, "服务与关于", "算法服务、目录位置与版本信息", icons::Glyph::Panel),
];

/// 样式页的一行：记住加载时的值和当前值，只有两者不同才写回。
struct StyleRow {
    key: &'static StyleKey,
    initial: String,
    value: String,
}

struct Deployer {
    page: Page,
    scroll_reset: bool,
    chrome_tries: u32,
    pending_minimize: bool,
    pending_close: bool,
    user_dir: PathBuf,
    custom_file: PathBuf,
    color_mode: ColorMode,
    initial_color_mode: ColorMode,
    /// 选中的浅色方案 id（深色模式下也记住，切回浅色 / 跟随系统时用）。
    scheme: String,
    initial_scheme: String,
    schemes: Vec<ColorScheme>,
    scheme_colors: Vec<(String, SchemeColors)>,
    preview_dark: bool,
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
    /// 样式键当前值，按 `style::STYLE_KEYS` 对齐。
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
    /// 按程序固定方案（app_schemas/<exe> -> 方案 id），exe 统一小写。
    app_schemas: Vec<(String, String)>,
    initial_app_schemas: Vec<(String, String)>,
    new_app_exe: String,
    new_app_schema: String,
    /// 等待确认的整机备份还原目录。
    pending_restore: Option<PathBuf>,
    /// 等待确认的用户词典快照文件。
    pending_dict_restore: Option<PathBuf>,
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
        let font_point = load_font_point(&cfg);
        let mut families = fonts::font_families();
        let font_family = pick_display_family(&faces[0], &families);
        if families.is_empty() {
            families.push(DEFAULT_FONT_FAMILY.to_string());
        }
        if !font_family.is_empty() && !families.iter().any(|item| item == &font_family) {
            families.insert(0, font_family.clone());
        }
        if !families.iter().any(|item| item == DEFAULT_FONT_FAMILY) {
            families.push(DEFAULT_FONT_FAMILY.to_string());
        }
        // 默认字族排最前方便选择，其余保持 GDI 枚举排序。
        if let Some(pos) = families.iter().position(|item| item == DEFAULT_FONT_FAMILY) {
            let default_fam = families.remove(pos);
            families.insert(0, default_fam);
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
            read_schema_option(&user_dir, schemas::PINYIN_SCHEMA, WORD_COMPLETION_KEY)
                .or_else(|| {
                    read_schema_option(&user_dir, schemas::WUBI_SCHEMA, WORD_COMPLETION_KEY)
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
        let preview_dark = color_mode == ColorMode::Dark;

        Self {
            page: Page::Appearance,
            scroll_reset: false,
            chrome_tries: 0,
            pending_minimize: false,
            pending_close: false,
            user_dir,
            custom_file,
            color_mode,
            initial_color_mode: color_mode,
            scheme: scheme.clone(),
            initial_scheme: scheme,
            schemes,
            scheme_colors,
            preview_dark,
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
            pending_dict_restore: None,
            dicts: Vec::new(),
            selected_dict: None,
            status: String::new(),
        }
    }

    fn is_dirty(&self) -> bool {
        self.color_mode != self.initial_color_mode
            || self.scheme != self.initial_scheme
            || self.corner_radius != self.initial_corner_radius
            || self.shadow_radius != self.initial_shadow_radius
            || self.font_family != self.initial_font_family
            || self.font_point != self.initial_font_point
            || self.schema_mode != self.initial_schema_mode
            || self.word_assoc != self.initial_word_assoc
            || self.user_dict != self.initial_user_dict
            || self.spelling_hints != self.initial_spelling_hints
            || self.cmd_ascii != self.initial_cmd_ascii
            || self.style_rows.iter().any(|row| row.value != row.initial)
            || sorted_pairs(&self.app_schemas) != sorted_pairs(&self.initial_app_schemas)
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

    /// 放弃未保存修改：从磁盘重新加载配置快照，保留当前所在页与提示。
    fn discard_changes(&mut self) {
        let page = self.page;
        *self = Deployer::load();
        self.page = page;
        self.chrome_tries = 60;
        self.reload_dicts();
        self.status = "已放弃未保存的更改".to_string();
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
                // 「已保存但方案没换」。保存后立即重新部署。
                match system::deploy() {
                    Ok(()) => self.status = "已保存并重新部署".to_string(),
                    Err(err) => {
                        self.status =
                            format!("已保存配置，自动部署失败（可到「服务与关于」手动重新部署）：{err}")
                    }
                }
            }
            Err(err) => self.status = format!("保存失败：{err}"),
        }
    }

    fn save_all(&self) -> Result<(), String> {
        self.save_custom()?;
        self.save_schema_files()?;
        Ok(())
    }

    /// 写 `hrime.custom.yaml`：只改本次动过的键，没动过的行原样保留。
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
        // 按程序固定方案：exe 键名忽略大小写清理/写入，兼容用户手写的大写 exe。
        for (exe, _) in &self.initial_app_schemas {
            if !self.app_schemas.iter().any(|(current, _)| current == exe) {
                let key = format!("app_schemas/{exe}");
                text = custom_yaml::remove_patch_key_ci(&text, &key);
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
                text = custom_yaml::set_patch_value_ci(&text, &key, schema);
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
        // 只在用户主动切换模式时重写 schema_list，保留用户手动调整过的方案顺序。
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
                set_schema_option(&self.user_dir, id, WORD_COMPLETION_KEY, value)?;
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
        self.preview_dark = match mode {
            ColorMode::Dark => true,
            ColorMode::Light => false,
            ColorMode::FollowSystem => self.preview_dark,
        };
    }

    fn style_value(&self, key: &str) -> String {
        self.style_rows
            .iter()
            .find(|row| row.key.key == key)
            .map(|row| row.value.clone())
            .unwrap_or_default()
    }

    fn preview_colors(&self) -> SchemeColors {
        let target = if self.preview_dark {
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

    // -----------------------------------------------------------------------
    // 外壳与公共控件
    // -----------------------------------------------------------------------

    fn title_bar<'a>(&mut self, ui: &mut Ui<'a>, skin: Skin) {
        ui.container(
            Style::row()
                .w_fill()
                .h(metrics::TITLEBAR_HEIGHT)
                .pl(20)
                .pr(8)
                .items_center()
                .gap(10),
        )
        .children(|ui| {
            ui.row()
                .w_fill()
                .h(metrics::TITLEBAR_HEIGHT)
                .items_center()
                .gap(10)
                .drag_window()
                .children(|ui| {
                    ui.container(
                        Style::row()
                            .size(28, 28)
                            .items_center()
                            .justify_center()
                            .bg(skin.primary())
                            .rounded(skin.radius(8.0)),
                    )
                    .children(|ui| {
                        kit::icon(ui, icons::Glyph::Keyboard, 17.0, skin.on_primary());
                    });
                    ui.text(WINDOW_TITLE).text_size(15).text_color(skin.t90());
                });

            if kit::chrome_button(ui, icons::Glyph::Minimize, false, skin) {
                self.pending_minimize = true;
            }
            if kit::chrome_button(ui, icons::Glyph::Close, true, skin) {
                self.pending_close = true;
            }
        });
    }

    fn page_header<'a>(&self, ui: &mut Ui<'a>, page: Page, skin: Skin) {
        let (_, title, subtitle, glyph) = PAGES
            .iter()
            .find(|(p, _, _, _)| *p == page)
            .copied()
            .unwrap_or(PAGES[0]);
        ui.container(
            Style::row()
                .w_fill()
                .h(kit::PAGE_HEADER_H)
                .items_center()
                .gap(14),
        )
        .children(|ui| {
            ui.container(
                Style::row()
                    .size(kit::HEADER_ICON_TILE, kit::HEADER_ICON_TILE)
                    .items_center()
                    .justify_center()
                    .bg(skin.regular())
                    .rounded(skin.radius(10.0)),
            )
            .children(|ui| {
                kit::icon(ui, glyph, 22.0, skin.primary());
            });
            ui.column().w_fill().gap(3).children(|ui| {
                ui.text(title)
                    .text_size(kit::HEADER_TITLE_SIZE)
                    .text_color(skin.title())
                    .w_fill()
                    .truncate();
                ui.text(subtitle)
                    .text_size(kit::HEADER_SUB_SIZE)
                    .text_color(skin.t50())
                    .w_fill()
                    .truncate();
            });
        });
    }

    fn footer_bar<'a>(&mut self, ui: &mut Ui<'a>, skin: Skin) {
        let dirty = self.is_dirty();
        let status = if !self.status.is_empty() {
            self.status.clone()
        } else if dirty {
            "有未保存的更改，保存后自动重新部署生效".to_string()
        } else {
            "配置已与磁盘文件同步".to_string()
        };
        let status_color = if dirty { skin.primary() } else { skin.t50() };

        ui.container(
            Style::row()
                .w_fill()
                .h(56)
                .px(16)
                .items_center()
                .gap(12)
                .bg(skin.card())
                .rounded(kit::card_radius(skin)),
        )
        .children(|ui| {
            ui.row().w_fill().items_center().gap(8).children(|ui| {
                if dirty {
                    ui.container(Style::row().size(8, 8).rounded(4).bg(skin.primary()))
                        .children(|_| {});
                }
                ui.text(status)
                    .text_size(12)
                    .text_color(status_color)
                    .w_fill()
                    .truncate();
            });
            ui.row().items_center().gap(10).children(|ui| {
                if kit::action(
                    ui,
                    "放弃更改",
                    None,
                    BtnKind::Regular,
                    BtnWidth::Fixed(kit::BAR_BUTTON_W),
                    dirty,
                    skin,
                ) {
                    self.discard_changes();
                }
                if kit::action(
                    ui,
                    "保存并生效",
                    None,
                    BtnKind::Primary,
                    BtnWidth::Fixed(kit::BAR_BUTTON_W),
                    dirty,
                    skin,
                ) {
                    self.save();
                }
            });
        });
    }

    /// 画一行样式设置（开关 / 分段 / 滑杆 / 文本框），标题与说明左对齐在文字列。
    fn style_row<'a>(&mut self, ui: &mut Ui<'a>, key: &str, skin: Skin) {
        let Some(idx) = self.style_rows.iter().position(|row| row.key.key == key) else {
            return;
        };
        let item: &'static StyleKey = self.style_rows[idx].key;
        let current = self.style_rows[idx].value.clone();
        match item.kind {
            ValueKind::Bool => {
                let on = current == "true";
                if kit::toggle_row(ui, None, item.label, item.hint, on, skin, item.key) {
                    self.style_rows[idx].value = if on { "false" } else { "true" }.to_string();
                }
            }
            ValueKind::Enum(choices) => {
                let opts: Vec<(usize, &str)> = choices
                    .iter()
                    .enumerate()
                    .map(|(i, c)| (i, c.label))
                    .collect();
                let sel = choices.iter().position(|c| c.value == current).unwrap_or(0);
                let mut chosen: Option<usize> = None;
                kit::setting_row(ui, None, item.label, item.hint, skin, |ui| {
                    chosen = kit::segmented(ui, &opts, sel, false, skin);
                });
                if let Some(i) = chosen {
                    if let Some(choice) = choices.get(i) {
                        self.style_rows[idx].value = choice.value.to_string();
                    }
                }
            }
            ValueKind::Int { min, max } => {
                let mut value = current.parse::<i64>().unwrap_or(min);
                slider_row(ui, item.label, item.hint, &mut value, min, max, "", 180.0, skin);
                self.style_rows[idx].value = value.to_string();
            }
            ValueKind::Text => {
                let mut value = current;
                kit::setting_row(ui, None, item.label, item.hint, skin, |ui| {
                    let _ = ui.text_input(&mut value).w(220).changed();
                });
                self.style_rows[idx].value = value;
            }
        }
    }

    // -----------------------------------------------------------------------
    // 各页面
    // -----------------------------------------------------------------------

    fn appearance_page<'a>(&mut self, ui: &mut Ui<'a>, skin: Skin) {
        ui.column().w_fill().gap(kit::GAP_SECTION).children(|ui| {
            kit::card(ui, skin)
                .children(|ui| {
                    kit::section(ui, "明暗与配色", skin);
                    kit::setting_row(ui, None, "明暗模式", "深色模式使用深色配色，跟随系统随 Windows 主题切换", skin, |ui| {
                        let options = [
                            (ColorMode::FollowSystem, "跟随系统"),
                            (ColorMode::Light, "浅色"),
                            (ColorMode::Dark, "深色"),
                        ];
                        if let Some(mode) = kit::segmented(ui, &options, self.color_mode, false, skin) {
                            self.set_color_mode(mode);
                        }
                    });

                    let light_schemes: Vec<&ColorScheme> = self
                        .schemes
                        .iter()
                        .filter(|s| s.id != DARK_SCHEME)
                        .collect();
                    if light_schemes.len() >= 2 {
                        let options: Vec<(String, String)> = light_schemes
                            .iter()
                            .map(|s| (s.id.clone(), s.name.clone()))
                            .collect();
                        let mut selected = self.scheme.clone();
                        kit::setting_row(ui, None, "浅色配色方案", "浅色模式下使用的配色方案", skin, |ui| {
                            let _ = ui.combobox(&mut selected, &options).w(280).changed();
                        });
                        if selected != self.scheme {
                            self.scheme = selected;
                        }
                    }
                    kit::divider(ui, skin);
                    kit::setting_row(ui, None, "圆角半径", "候选窗与候选项的背景圆角（像素）", skin, |ui| {
                        slider_value(ui, &mut self.corner_radius, 0, 30, " px", 180.0);
                    });
                    kit::setting_row(ui, None, "阴影半径", "候选窗外阴影扩散半径，0 表示不显示阴影", skin, |ui| {
                        slider_value(ui, &mut self.shadow_radius, 0, 30, " px", 180.0);
                    });
                });

            self.preview_card(ui, skin);
        });
    }

    fn preview_card<'a>(&mut self, ui: &mut Ui<'a>, skin: Skin) {
        kit::card(ui, skin).children(|ui| {
            ui.row().w_fill().items_center().gap(12).children(|ui| {
                ui.container(Style::row().w_fill().h(24).items_center().gap(10))
                    .children(|ui| {
                        ui.container(Style::row().size(4, 16).rounded(2).bg(skin.primary()))
                            .children(|_| {});
                        ui.text("候选窗预览").text_size(18).text_color(skin.title());
                    });
                let preview_opts = [(false, "浅色预览"), (true, "深色预览")];
                if let Some(v) = kit::segmented(ui, &preview_opts, self.preview_dark, false, skin) {
                    self.preview_dark = v;
                }
            });

            let colors = self.preview_colors();
            let layout = self.style_value("style/layout/type");
            let vertical = matches!(layout.as_str(), "vertical" | "vertical_text");
            let show_comment = self.style_value("style/show_comment") == "true";
            let label_format = self.style_value("style/label_format");
            let mark_text = self.style_value("style/mark_text");
            let inline = self.style_value("style/inline_preedit") == "true";
            let point = (self.font_point as f32 * 4.0 / 3.0).clamp(8.0, 40.0);
            let radius = self.corner_radius.clamp(0, 60) as f32;
            let shadow = self.shadow_radius.clamp(0, 60) as f32;
            let sample: [(&str, &str); 6] = [
                ("轻韵", "qīng yùn"),
                ("主题", "zhǔ tí"),
                ("输入法", "shū rù fǎ"),
                ("候选", "hòu xuǎn"),
                ("词库", "cí kù"),
                ("预览", "yù lǎn"),
            ];

            // 预览画布底色与设置页卡片拉开明度差，不用 1px 描边框住。
            ui.container(
                Style::column()
                    .w_fill()
                    .py(28)
                    .px(24)
                    .items_center()
                    .bg(skin.on_page(0.06))
                    .rounded(skin.radius(12.0)),
            )
            .children(|ui| {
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
                    if !inline {
                        ui.row().gap(2).items_center().children(|ui| {
                            ui.text("轻韵")
                                .text_color(to_color(colors.text))
                                .text_size(point);
                        });
                    }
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
                                    &mark_text,
                                    point,
                                    colors,
                                );
                            }
                        });
                    } else {
                        ui.row().gap(10).items_center().children(|ui| {
                            for (index, (candidate, comment)) in sample.iter().enumerate() {
                                let label = label_format.replace("%s", &(index + 1).to_string());
                                let comment = if show_comment { *comment } else { "" };
                                preview_item(
                                    ui,
                                    index == 0,
                                    &label,
                                    candidate,
                                    comment,
                                    &mark_text,
                                    point,
                                    colors,
                                );
                            }
                        });
                    }
                });
            });
            ui.text("预览随当前未保存的样式设置实时更新，点「保存并生效」后应用到输入法")
                .text_size(12)
                .text_color(skin.t50());
        });
    }

    fn font_page<'a>(&mut self, ui: &mut Ui<'a>, skin: Skin) {
        let options: Vec<(String, String)> = self
            .families
            .iter()
            .map(|family| (family.clone(), family.clone()))
            .collect();

        ui.column().w_fill().gap(kit::GAP_SECTION).children(|ui| {
            kit::card(ui, skin).children(|ui| {
                kit::section(ui, "字体与字号", skin);
                let mut family = self.font_family.clone();
                kit::setting_row(
                    ui,
                    None,
                    "字族",
                    "候选词、序号与注释统一使用的字体；候选窗其他文字保留回退字体",
                    skin,
                    |ui| {
                        let _ = ui
                            .combobox(&mut family, &options)
                            .w(280)
                            .placeholder("选择中文字体（可输入筛选）")
                            .changed();
                    },
                );
                if family != self.font_family {
                    self.font_family = family;
                }

                kit::setting_row(ui, None, "字号", "候选窗正文字号（磅），序号与注释同步调整", skin, |ui| {
                    slider_value(ui, &mut self.font_point, 8, 32, " 磅", 200.0);
                });

                kit::divider(ui, skin);
                kit::setting_row(
                    ui,
                    None,
                    "恢复默认字体",
                    "回到微软雅黑 14 磅，保存后生效",
                    skin,
                    |ui| {
                        if kit::action_inline(ui, "恢复默认", None, BtnKind::Regular, true, skin) {
                            self.font_family = DEFAULT_FONT_FAMILY.to_string();
                            self.font_point = RESET_FONT_POINT;
                            self.status.clear();
                        }
                    },
                );
            });

            kit::card(ui, skin).children(|ui| {
                kit::section(ui, "显示预览", skin);
                let sample_size = (self.font_point as f32 * 4.0 / 3.0).clamp(10.0, 48.0);
                ui.container(
                    Style::column()
                        .w_fill()
                        .p(20)
                        .gap(10)
                        .bg(skin.on_page(0.06))
                        .rounded(skin.radius(12.0)),
                )
                .children(|ui| {
                    ui.text("轻韵 HRime 输入法 · 中文排版预览")
                        .text_size(sample_size)
                        .text_color(skin.t90())
                        .w_fill();
                    ui.text("0123456789 ABC abc ，。；！？（）【】")
                        .text_size((sample_size * 0.85).max(10.0))
                        .text_color(skin.t60())
                        .w_fill();
                });
                ui.text(format!("当前字族：{} · {} 磅", self.font_family, self.font_point))
                    .text_size(12)
                    .text_color(skin.t50());
            });
        });
    }

    fn input_page<'a>(&mut self, ui: &mut Ui<'a>, skin: Skin) {
        ui.column().w_fill().gap(kit::GAP_SECTION).children(|ui| {
            kit::card(ui, skin).children(|ui| {
                kit::section(ui, "输入方案", skin);
                kit::setting_row(ui, None, "方案列表", "五笔混输内嵌拼音词库，可直接混打；不改你已有的手动排序", skin, |ui| {
                    let options = [
                        (SchemaMode::Pinyin, "拼音"),
                        (SchemaMode::Wubi, "五笔 86"),
                        (SchemaMode::Mixed, "五笔混输"),
                    ];
                    if let Some(mode) = kit::segmented(ui, &options, self.schema_mode, false, skin) {
                        self.schema_mode = mode;
                    }
                });
                kit::divider(ui, skin);
                if kit::toggle_row(
                    ui,
                    None,
                    "词语补全",
                    "输入码未输完时预测并补出整词（对应 enable_word_completion，不影响五笔词组补全）",
                    self.word_assoc,
                    skin,
                    "word-completion",
                ) {
                    self.word_assoc = !self.word_assoc;
                }
                kit::divider(ui, skin);
                if kit::toggle_row(
                    ui,
                    None,
                    "用户词频",
                    "记录选词频率并调整候选顺序；关闭后按词典默认顺序排列",
                    self.user_dict,
                    skin,
                    "user-dict",
                ) {
                    self.user_dict = !self.user_dict;
                }
            });

            kit::card(ui, skin).children(|ui| {
                kit::section(ui, "编码与标点", skin);
                self.style_row(ui, "style/inline_preedit", skin);
                kit::divider(ui, skin);
                self.style_row(ui, "style/preedit_type", skin);
                kit::divider(ui, skin);
                self.style_row(ui, "style/auto_pair", skin);
                kit::divider(ui, skin);
                self.style_row(ui, "style/display_tray_icon", skin);
            });
        });
    }

    fn candidate_page<'a>(&mut self, ui: &mut Ui<'a>, skin: Skin) {
        ui.column().w_fill().gap(kit::GAP_SECTION).children(|ui| {
            kit::card(ui, skin).children(|ui| {
                kit::section(ui, "排列与交互", skin);
                self.style_row(ui, "style/layout/type", skin);
                kit::divider(ui, skin);
                self.style_row(ui, "style/layout/align_type", skin);
                kit::divider(ui, skin);
                self.style_row(ui, "style/hover_type", skin);
                kit::divider(ui, skin);
                self.style_row(ui, "style/paging_on_scroll", skin);
            });

            kit::card(ui, skin).children(|ui| {
                kit::section(ui, "注释与文本", skin);
                self.style_row(ui, "style/show_comment", skin);
                kit::divider(ui, skin);
                let hints_desc = if self.style_value("style/show_comment") == "true" {
                    "拼音方案显示候选拼音提示的音节位数，0 表示不提示"
                } else {
                    "需开启上方「显示候选注释」才会显示（拼音方案有效，0 表示不提示）"
                };
                kit::setting_row(ui, None, "拼音提示位数", hints_desc, skin, |ui| {
                    slider_value(ui, &mut self.spelling_hints, 0, 8, "", 200.0);
                });
                kit::divider(ui, skin);
                self.style_row(ui, "style/label_format", skin);
                kit::divider(ui, skin);
                self.style_row(ui, "style/mark_text", skin);
                kit::divider(ui, skin);
                self.style_row(ui, "style/candidate_abbreviate_length", skin);
            });
        });
    }

    fn advanced_page<'a>(&mut self, ui: &mut Ui<'a>, skin: Skin) {
        ui.column().w_fill().gap(kit::GAP_SECTION).children(|ui| {
            kit::card(ui, skin).children(|ui| {
                kit::section(ui, "候选窗尺寸", skin);
                self.style_row(ui, "style/layout/min_width", skin);
                kit::divider(ui, skin);
                self.style_row(ui, "style/layout/max_width", skin);
                kit::divider(ui, skin);
                self.style_row(ui, "style/layout/min_height", skin);
                kit::divider(ui, skin);
                self.style_row(ui, "style/layout/max_height", skin);
            });

            kit::card(ui, skin).children(|ui| {
                kit::section(ui, "程序兼容", skin);
                self.style_row(ui, "style/enhanced_position", skin);
                kit::divider(ui, skin);
                if kit::toggle_row(
                    ui,
                    None,
                    "命令行默认英文",
                    "在 cmd、conhost、PowerShell（powershell/pwsh）和 Windows Terminal 中默认使用英文输入",
                    self.cmd_ascii,
                    skin,
                    "cmd-ascii",
                ) {
                    self.cmd_ascii = !self.cmd_ascii;
                }
            });

            kit::card(ui, skin).children(|ui| {
                kit::section(ui, "按程序固定方案", skin);
                ui.text("让指定程序打开时自动使用某个方案（填 exe 文件名，大小写均可），不改变全局默认方案")
                    .text_size(12)
                    .text_color(skin.t50())
                    .w_fill();

                if self.app_schemas.is_empty() {
                    ui.text("尚未添加按程序规则").text_size(13).text_color(skin.t50());
                }
                let mut remove_idx: Option<usize> = None;
                for i in 0..self.app_schemas.len() {
                    let exe = self.app_schemas[i].0.clone();
                    let mut schema = self.app_schemas[i].1.clone();
                    let options = app_schema_options(&schema);
                    ui.row().w_fill().items_center().gap(12).children(|ui| {
                        ui.text(exe).text_size(13).text_color(skin.t90()).w(180).truncate();
                        let _ = ui.combobox(&mut schema, &options).w(250).changed();
                        if kit::action_inline(ui, "移除", None, BtnKind::Plain, true, skin) {
                            remove_idx = Some(i);
                        }
                    });
                    if schema != self.app_schemas[i].1 {
                        self.app_schemas[i].1 = schema;
                    }
                }
                if let Some(i) = remove_idx {
                    if i < self.app_schemas.len() {
                        let removed = self.app_schemas.remove(i).0;
                        self.status = format!("已移除 {removed} 的规则，保存后生效");
                    }
                }

                kit::divider(ui, skin);
                let add_options = app_schema_options(&self.new_app_schema);
                ui.row().w_fill().items_center().gap(10).children(|ui| {
                    ui.text_input(&mut self.new_app_exe)
                        .w(180)
                        .placeholder("如 code.exe");
                    let mut schema = self.new_app_schema.clone();
                    let _ = ui.combobox(&mut schema, &add_options).w(240);
                    if schema != self.new_app_schema {
                        self.new_app_schema = schema;
                    }
                    if kit::action_inline(ui, "添加规则", None, BtnKind::Regular, true, skin) {
                        self.add_app_schema();
                    }
                });
            });
        });
    }

    fn add_app_schema(&mut self) {
        let mut exe = self.new_app_exe.trim().to_ascii_lowercase();
        if exe.is_empty() {
            self.status = "请先填写程序文件名（如 code.exe）".to_string();
            return;
        }
        if exe.chars().any(|c| {
            c.is_whitespace()
                || c.is_control()
                || matches!(c, '/' | '\\' | ':' | ',' | '<' | '>' | '*' | '?' | '"' | '|')
        }) {
            self.status = "程序名只能是单个文件名，不能包含路径、空格或标点分隔符".to_string();
            return;
        }
        // 不带扩展名时补 .exe：TSF 上报的是完整 exe 文件名，少写 .exe 永远匹配不上。
        if !exe.contains('.') {
            exe.push_str(".exe");
        }
        if self.new_app_schema.trim().is_empty() {
            self.status = "请先选择方案".to_string();
            return;
        }
        if let Some(entry) = self.app_schemas.iter_mut().find(|(item, _)| item == &exe) {
            entry.1 = self.new_app_schema.clone();
            self.status = format!("已更新 {exe} 的方案，保存后生效");
        } else {
            self.app_schemas
                .push((exe.clone(), self.new_app_schema.clone()));
            self.status = format!("已添加 {exe} 的规则，保存后生效");
        }
        self.new_app_exe.clear();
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
                self.chrome_tries = 60;
                self.reload_dicts();
                match system::deploy() {
                    Ok(()) => {
                        self.status = format!(
                            "已还原并重新部署（还原前数据备份在 {}）",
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
            self.status = "请先选择一部用户词典".to_string();
            return;
        };
        match system::dict_backup(&dict) {
            Ok(snapshot) => self.status = format!("已备份到 {}", snapshot.display()),
            Err(err) => self.status = format!("备份失败：{err}"),
        }
    }

    fn restore_dict_snapshot(&mut self, path: &Path) {
        match system::dict_restore(path) {
            Ok(()) => {
                self.status = format!("已从快照恢复：{}", path.display());
                self.pending_dict_restore = None;
            }
            Err(err) => self.status = format!("恢复失败：{err}"),
        }
    }

    fn export_selected_dict(&mut self, path: &Path) {
        let Some(dict) = self.selected_dict_name() else {
            self.status = "请先选择一部用户词典".to_string();
            return;
        };
        match system::dict_export(&dict, path) {
            Ok(count) => self.status = format!("已导出 {count} 条到 {}", path.display()),
            Err(err) => self.status = format!("导出失败：{err}"),
        }
    }

    fn import_selected_dict(&mut self, path: &Path) {
        let Some(dict) = self.selected_dict_name() else {
            self.status = "请先选择一部用户词典".to_string();
            return;
        };
        match system::dict_import(&dict, path) {
            Ok(count) => self.status = format!("已从 {} 导入 {count} 条", path.display()),
            Err(err) => self.status = format!("导入失败：{err}"),
        }
    }

    fn sync_user_data(&mut self) {
        match system::sync_user_data() {
            Ok(()) => self.status = "用户数据同步完成".to_string(),
            Err(err) => self.status = format!("同步失败：{err}"),
        }
    }

    fn user_dict_page<'a>(&mut self, ui: &mut Ui<'a>, skin: Skin) {
        let dicts = self.dicts.clone();
        ui.column().w_fill().gap(kit::GAP_SECTION).children(|ui| {
            kit::card(ui, skin).children(|ui| {
                kit::section(ui, "用户词典", skin);
                kit::setting_row(ui, None, "当前词典", "选择要备份、导入或导出的一部用户词典", skin, |ui| {
                    if dicts.is_empty() {
                        ui.text("暂无用户词典").text_size(13).text_color(skin.t50());
                    } else {
                        let options: Vec<(String, String)> = dicts
                            .iter()
                            .map(|d| (d.clone(), d.clone()))
                            .collect();
                        let mut current = self.selected_dict_name().unwrap_or_default();
                        if ui.combobox(&mut current, &options).w(280).changed() {
                            if let Some(pos) = self.dicts.iter().position(|d| d == &current) {
                                self.selected_dict = Some(pos);
                            }
                        }
                    }
                    if kit::action_inline(ui, "刷新", None, BtnKind::Regular, true, skin) {
                        self.reload_dicts();
                    }
                });
            });

            kit::card(ui, skin).children(|ui| {
                kit::section(ui, "单部词典维护", skin);
                kit::setting_row(
                    ui,
                    None,
                    "词典快照",
                    "在同步目录生成 <词典名>.userdb.txt 快照，或从快照文件恢复该词典",
                    skin,
                    |ui| {
                        if kit::action_inline(ui, "备份快照", None, BtnKind::Primary, true, skin) {
                            self.backup_selected_dict();
                        }
                        if kit::action_inline(ui, "从快照恢复…", None, BtnKind::Regular, true, skin) {
                            if self.selected_dict_name().is_none() {
                                self.status = "请先选择一部用户词典".to_string();
                            } else if let Some(path) = system::pick_open_file(
                                "选择要恢复的用户词典快照",
                                "文本文件",
                                "txt",
                            ) {
                                self.pending_dict_restore = Some(path);
                            }
                        }
                    },
                );
                if let Some(path) = self.pending_dict_restore.clone() {
                    kit::notice_strip(
                        ui,
                        &format!("确认用 {} 恢复所选词典？当前未保存的词频改动可能被覆盖。", path.display()),
                        skin,
                    );
                    ui.row().w_fill().justify_end().gap(10).items_center().children(|ui| {
                        if kit::action_inline(ui, "取消", None, BtnKind::Plain, true, skin) {
                            self.pending_dict_restore = None;
                        }
                        if kit::action_inline(ui, "确认恢复", None, BtnKind::Danger, true, skin) {
                            self.restore_dict_snapshot(&path);
                        }
                    });
                }

                kit::divider(ui, skin);
                kit::setting_row(
                    ui,
                    None,
                    "导入与导出文本",
                    "每行一条词条的纯文本文件，方便编辑或合并外部词表",
                    skin,
                    |ui| {
                        if kit::action_inline(ui, "导出文本…", None, BtnKind::Regular, true, skin) {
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
                                self.status = "请先选择一部用户词典".to_string();
                            }
                        }
                        if kit::action_inline(ui, "导入文本…", None, BtnKind::Regular, true, skin) {
                            if self.selected_dict_name().is_none() {
                                self.status = "请先选择一部用户词典".to_string();
                            } else if let Some(path) = system::pick_open_file(
                                "选择要导入的词典文本",
                                "文本文件",
                                "txt",
                            ) {
                                self.import_selected_dict(&path);
                            }
                        }
                    },
                );
            });

            kit::card(ui, skin).children(|ui| {
                kit::section(ui, "同步与整机备份", skin);
                kit::setting_row(
                    ui,
                    None,
                    "用户数据同步",
                    "将用户目录与同步目录中的词条和配置做双向合并",
                    skin,
                    |ui| {
                        if kit::action_inline(ui, "立即同步", None, BtnKind::Regular, true, skin) {
                            self.sync_user_data();
                        }
                    },
                );
                kit::divider(ui, skin);
                kit::setting_row(
                    ui,
                    None,
                    "整机用户数据备份",
                    "把全部用户词典、词频与方案设置复制到指定文件夹（不含 build 编译缓存），用于换机迁移",
                    skin,
                    |ui| {
                        if kit::action_inline(ui, "导出备份…", None, BtnKind::Regular, true, skin) {
                            if let Some(parent) = system::pick_folder("选择备份存放位置") {
                                self.export_backup_to(&parent);
                            }
                        }
                        if kit::action_inline(ui, "从备份还原…", None, BtnKind::Regular, true, skin) {
                            if let Some(dir) = system::pick_folder("选择要还原的备份文件夹") {
                                self.pending_restore = Some(dir);
                            }
                        }
                    },
                );
                if let Some(dir) = self.pending_restore.clone() {
                    kit::notice_strip(
                        ui,
                        &format!(
                            "还原会用 {} 覆盖当前用户词典、词频和方案设置；覆盖前自动保留一份 _before_restore_ 备份。",
                            dir.display()
                        ),
                        skin,
                    );
                    ui.row().w_fill().justify_end().gap(10).items_center().children(|ui| {
                        if kit::action_inline(ui, "取消", None, BtnKind::Plain, true, skin) {
                            self.pending_restore = None;
                        }
                        if kit::action_inline(ui, "确认还原并部署", None, BtnKind::Danger, true, skin) {
                            self.confirm_restore(&dir);
                        }
                    });
                }
            });
        });
    }

    fn service_page<'a>(&mut self, ui: &mut Ui<'a>, skin: Skin) {
        let install_dir = system::install_dir();
        let user_dir = self.user_dir.clone();
        let log_dir = paths::log_dir();
        ui.column().w_fill().gap(kit::GAP_SECTION).children(|ui| {
            kit::card(ui, skin).children(|ui| {
                kit::section(ui, "算法服务", skin);
                kit::setting_row(
                    ui,
                    None,
                    "重新部署",
                    "重新编译码表并重载配置；更换方案或词库后使用",
                    skin,
                    |ui| {
                        if kit::action_inline(ui, "重新部署", None, BtnKind::Primary, true, skin) {
                            match system::deploy() {
                                Ok(()) => self.status = "部署完成，输入法已按新配置工作".to_string(),
                                Err(err) => self.status = format!("部署失败：{err}"),
                            }
                        }
                    },
                );
                kit::divider(ui, skin);
                kit::setting_row(
                    ui,
                    None,
                    "重启算法服务",
                    "关闭并重新拉起算法服务进程；输入无响应或候选窗异常时使用",
                    skin,
                    |ui| {
                        if kit::action_inline(ui, "重启服务", None, BtnKind::Regular, true, skin) {
                            match system::launch_server(None) {
                                Ok(()) => self.status = "已请求重启算法服务".to_string(),
                                Err(err) => self.status = format!("无法启动算法服务：{err}"),
                            }
                        }
                    },
                );
                kit::divider(ui, skin);
                kit::setting_row(
                    ui,
                    None,
                    "退出算法服务",
                    "退出当前算法服务进程，下次输入时会自动重新拉起",
                    skin,
                    |ui| {
                        if kit::action_inline(ui, "退出服务", None, BtnKind::Plain, true, skin) {
                            match system::launch_server(Some("/q")) {
                                Ok(()) => {
                                    self.status = "已请求退出算法服务，下次输入时自动拉起".to_string()
                                }
                                Err(err) => self.status = format!("无法退出算法服务：{err}"),
                            }
                        }
                    },
                );
            });

            kit::card(ui, skin).children(|ui| {
                kit::section(ui, "目录位置", skin);
                folder_row(ui, "用户数据目录", "词典、方案与用户配置", &user_dir, skin);
                kit::divider(ui, skin);
                folder_row(ui, "程序安装目录", "输入法程序与共享数据文件", &install_dir, skin);
                kit::divider(ui, skin);
                folder_row(ui, "日志目录", "算法服务与界面日志输出位置", &log_dir, skin);
            });

            kit::card(ui, skin).children(|ui| {
                kit::section(ui, "关于轻韵 HRime", skin);
                let version = env!("CARGO_PKG_VERSION");
                let arch = if cfg!(target_arch = "aarch64") {
                    "ARM64"
                } else if cfg!(target_arch = "x86_64") {
                    "x64"
                } else {
                    "x86"
                };
                kit::setting_row(ui, None, "版本与架构", "", skin, |ui| {
                    ui.text(format!("v{version} · {arch}"))
                        .text_size(13)
                        .text_color(skin.t60());
                });
                kit::divider(ui, skin);
                kit::setting_row(ui, None, "开源许可", "本项目 GPL-3.0 · 引擎 librime（BSD-3-Clause）· 界面 CPUI（Apache-2.0）", skin, |ui| {
                    if kit::action_inline(ui, "项目主页", Some(icons::Glyph::External), BtnKind::Regular, true, skin) {
                        system::open_target("https://github.com/PanDaDaTech/Hydrogen-Rime");
                    }
                    if kit::action_inline(ui, "版本发布", None, BtnKind::Regular, true, skin) {
                        system::open_target("https://github.com/PanDaDaTech/Hydrogen-Rime/releases");
                    }
                });
            });
        });
    }
}

fn folder_row<'a>(ui: &mut Ui<'a>, title: &str, desc: &str, path: &Path, skin: Skin) {
    let path_str = path.display().to_string();
    let path_buf = path.to_path_buf();
    kit::setting_row(ui, None, title, desc, skin, |ui| {
        ui.text(path_str)
            .text_size(12)
            .text_color(skin.t50())
            .w(260)
            .truncate();
        if kit::action_inline(ui, "打开", Some(icons::Glyph::Folder), BtnKind::Regular, true, skin) {
            system::explore_folder(&path_buf);
        }
    });
}

/// 字族显示选择：默认 `font_face` 以 `Segoe UI Emoji` 字符范围段开头，
/// 直接取首段会把下拉框首项显示成 Emoji 字体。优先取回退链里第一个本机中文字体。
fn pick_display_family(face: &str, families: &[String]) -> String {
    for seg in face.split(',') {
        let fam = fonts::primary_family(seg);
        if !fam.is_empty() && families.iter().any(|f| f == &fam) {
            return fam;
        }
    }
    let primary = fonts::primary_family(face);
    if primary.is_empty() {
        DEFAULT_FONT_FAMILY.to_string()
    } else {
        primary
    }
}

fn sorted_pairs(pairs: &[(String, String)]) -> Vec<(String, String)> {
    let mut sorted = pairs.to_vec();
    sorted.sort();
    sorted
}

fn slider_value(
    ui: &mut Ui<'_>,
    value: &mut i64,
    min: i64,
    max: i64,
    suffix: &str,
    width: f32,
) {
    ui.slider(value, min..=max).step(1).w(width);
    ui.container(Style::row().w(56).items_center().justify_end()).children(|ui| {
        ui.text(format!("{value}{suffix}")).text_size(13);
    });
}

fn slider_row<'a>(
    ui: &mut Ui<'a>,
    title: &str,
    desc: &str,
    value: &mut i64,
    min: i64,
    max: i64,
    suffix: &str,
    width: f32,
    skin: Skin,
) {
    kit::setting_row(ui, None, title, desc, skin, |ui| {
        slider_value(ui, value, min, max, suffix, width);
    });
}

fn app_schema_options(current: &str) -> Vec<(String, String)> {
    let mut options = vec![
        (
            schemas::PINYIN_SCHEMA.to_string(),
            "拼音（白霜词库 rime_mint）".to_string(),
        ),
        (
            schemas::WUBI_SCHEMA.to_string(),
            "五笔 86（极点词库 wubi86_jidian）".to_string(),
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
    mark_text: &str,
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
    let mut item = ui.row().gap(6).items_center().px(8).py(3).rounded(4);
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
        if highlighted && !mark_text.is_empty() {
            ui.text(mark_text)
                .text_color(to_color(colors.hilited_mark))
                .text_size(point * 0.9);
        }
    });
}

/// 加载三条 face 配置：`font_face` 缺省用微软雅黑，label / comment 缺省跟随
/// `font_face`。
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
    cfg.get_int(FONT_POINT_KEYS[0]).unwrap_or(FALLBACK_FONT_POINT)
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
        kit::set_animations_enabled(true);
        if self.chrome_tries < 60 {
            self.chrome_tries += 1;
            let applied = chrome::adopt();
            if applied.window_found && applied.maximise_disabled {
                self.chrome_tries = 60;
            }
        }

        let mode = if ui.theme().is_dark() {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        let skin = Skin::new(mode, DEFAULT_HUE, 1.0);

        ui.container(Style::column().w_fill().h_fill().bg(skin.page()))
            .children(|ui| {
                self.title_bar(ui, skin);

                ui.container(
                    Style::row()
                        .w_fill()
                        .h_fill()
                        .px(kit::PAD_OUTER_X)
                        .pt(kit::PAGE_TOP_PAD)
                        .pb(metrics::BODY_PADDING)
                        .gap(kit::GAP_RAIL_CONTENT)
                        .items_stretch(),
                )
                .children(|ui| {
                    // 左侧导航卡（无边框白卡，靠底色差分层）
                    ui.container(
                        Style::column()
                            .w(metrics::SIDEBAR_WIDTH)
                            .h_fill()
                            .p(10)
                            .gap(4)
                            .bg(skin.card())
                            .rounded(skin.radius(RADIUS_LARGE)),
                    )
                    .children(|ui| {
                        for (value, label, _, glyph) in PAGES {
                            let chosen = self.page == value;
                            if kit::nav_item(ui, glyph, label, chosen, skin) && !chosen {
                                self.page = value;
                                self.scroll_reset = true;
                                self.pending_restore = None;
                                self.pending_dict_restore = None;
                                if value == Page::UserDict {
                                    self.reload_dicts();
                                }
                            }
                        }
                    });

                    // 右侧：页头 + 滚动内容 + 固定底栏
                    ui.container(Style::column().w_fill().h_fill().gap(kit::GAP_SECTION))
                        .children(|ui| {
                            self.page_header(ui, self.page, skin);
                            let reset_scroll = self.scroll_reset;
                            self.scroll_reset = false;
                            let (_, scroll_resp) = ui
                                .scroll()
                                .w_fill()
                                .h_fill()
                                .children_with_response(|ui| {
                                    ui.column()
                                        .w_fill()
                                        .gap(kit::GAP_SECTION)
                                        .pr(kit::SCROLLBAR_SLOT)
                                        .pb(4)
                                        .children(|ui| match self.page {
                                            Page::Appearance => self.appearance_page(ui, skin),
                                            Page::Font => self.font_page(ui, skin),
                                            Page::Input => self.input_page(ui, skin),
                                            Page::Candidate => self.candidate_page(ui, skin),
                                            Page::Advanced => self.advanced_page(ui, skin),
                                            Page::UserDict => self.user_dict_page(ui, skin),
                                            Page::Service => self.service_page(ui, skin),
                                        });
                                });
                            if reset_scroll {
                                ui.set_scroll_offset(&scroll_resp, 0.0);
                            }
                            self.footer_bar(ui, skin);
                        });
                });
            });

        // 最小化/关闭必须在当前 ui() 帧内执行，不能延迟到 App::update。
        if self.pending_minimize {
            self.pending_minimize = false;
            ui.minimize_window();
        }
        if self.pending_close {
            self.pending_close = false;
            ui.close_window();
        }
    }
}

/// 命令行帮助（`/?`、`/help`）。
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
            "用法：HRimeDeployer.exe [选项]\n             /? 或 /help\t- 显示本帮助\n             /deploy\t\t- 重新部署\n             /dict\t\t- 打开词典与备份页\n             /sync\t\t- 同步用户数据",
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

/// 失败提示框提供「是」按钮直接打开日志目录。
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

    let title: Vec<u16> = WINDOW_TITLE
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
    chrome::ensure_dpi_aware();
    let started = std::time::Instant::now();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let first = args.first().map(|arg| arg.to_ascii_lowercase());
    crate::log_line!("start args={:?}", args);

    // 帮助与 /sync 等命令行操作优先处理；部署/设置页启动前统一做用户目录准备。
    if args.len() == 1 && matches!(first.as_deref(), Some("/?") | Some("/help")) {
        show_help();
        return Ok(());
    }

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
            // 同步完由算法服务托盘弹通知；失败用消息框告知原因。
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

    // 设置页单实例：已开设置窗口时只激活前台窗口。
    #[cfg(windows)]
    match acquire_settings_instance() {
        SettingsInstance::Existing => {
            crate::log_line!("another settings window exists, focus it");
            focus_existing_settings();
            return Ok(());
        }
        SettingsInstance::Primary(handle) => {
            crate::log_line!("settings window is primary");
            std::mem::forget(handle);
        }
    }

    let loaded = std::time::Instant::now();
    let mut app = Deployer::load();
    app.page = page;
    if page == Page::UserDict {
        app.reload_dicts();
    }
    crate::log_line!(
        "settings loaded in {}ms, creating window (total {}ms)",
        loaded.elapsed().as_millis(),
        started.elapsed().as_millis()
    );

    let skin_light = Skin::new(ThemeMode::Light, DEFAULT_HUE, 1.0);
    let skin_dark = Skin::new(ThemeMode::Dark, DEFAULT_HUE, 1.0);
    let (width, height) = match chrome::work_area() {
        Some((aw, ah)) => (
            chrome::fit_to(WINDOW_W, WINDOW_MIN_W, aw),
            chrome::fit_to(WINDOW_H, WINDOW_MIN_H, ah),
        ),
        None => (WINDOW_W, WINDOW_H),
    };
    let mut options = Options::new(WINDOW_TITLE)
        .size(width, height)
        // 固定尺寸 + 自绘标题栏，避免分层透明窗口手动边缘缩放触发 Aero 边框。
        .resizable(false)
        .centered()
        .decorations(false)
        .transparent(true)
        .fonts(Skin::font_set())
        .themes(skin_light.cpui_theme(true), skin_dark.cpui_theme(true))
        .appearance(Appearance::System);
    if let Some(icon) = icons::brand_bitmap() {
        options = options.icon(icon);
    }
    cpui::run(options, app)
}

