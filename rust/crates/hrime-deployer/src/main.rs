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
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use cpui::{App, AppControl, Appearance, Color, Options, Style, Ui, Waker};
use hrime_core::backup;
use hrime_core::color::{self, SchemeColors};
use hrime_core::config::{
    ColorMode, ColorScheme, DEFAULT_DARK_SCHEME, DEFAULT_LIGHT_SCHEME, StyleConfig,
};
use hrime_core::schemas::{self, SchemaMode};
use hrime_core::style::{self, StyleKey, ValueKind};
use hrime_core::theme::ThemeMode;
use hrime_core::theme::tokens::{DEFAULT_HUE, RADIUS_LARGE, metrics};
use hrime_core::{custom_yaml, paths};

use kit::BtnKind;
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
const LIGHT_SCHEME: &str = DEFAULT_LIGHT_SCHEME;
const DARK_SCHEME: &str = DEFAULT_DARK_SCHEME;

const FONT_POINT_KEYS: [&str; 3] = [
    "style/font_point",
    "style/label_font_point",
    "style/comment_font_point",
];
/// 基础配置缺 `font_point` 时的兜底，与 `resource/hrime.yaml` 一致。
const FALLBACK_FONT_POINT: i64 = 14;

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
    Input,
    Candidate,
    Advanced,
    UserDict,
    About,
}

const PAGES: [(Page, &str, &str, icons::Glyph); 6] = [
    (Page::Appearance, "外观", "明暗模式、配色方案与字号预览", icons::Glyph::Palette),
    (Page::Input, "输入", "输入方案、词语补全与编码行为", icons::Glyph::Keyboard),
    (Page::Candidate, "候选窗", "排列方式与候选文本", icons::Glyph::Contrast),
    (Page::Advanced, "高级", "定位兼容与命令行输入行为", icons::Glyph::Gear),
    (Page::UserDict, "词典与备份", "用户词典维护与整机数据备份", icons::Glyph::Doc),
    (Page::About, "关于", "目录位置、版本信息与开源许可", icons::Glyph::Panel),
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
    closed_flushed: bool,
    user_dir: PathBuf,
    custom_file: PathBuf,
    color_mode: ColorMode,
    initial_color_mode: ColorMode,
    /// 浅色方案 id（浅色 / 跟随系统时使用）。
    scheme: String,
    initial_scheme: String,
    /// 深色方案 id（深色 / 跟随系统时使用）。
    dark_scheme: String,
    initial_dark_scheme: String,
    schemes: Vec<ColorScheme>,
    scheme_colors: Vec<(String, SchemeColors)>,
    preview_dark: bool,
    corner_radius: i64,
    initial_corner_radius: i64,
    shadow_radius: i64,
    initial_shadow_radius: i64,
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
    /// 等待确认的整机备份还原目录。
    pending_restore: Option<PathBuf>,
    /// 等待确认的用户词典快照文件。
    pending_dict_restore: Option<PathBuf>,
    /// 用户词典（`*.userdb` 目录名），切到词典页时重新扫描。
    dicts: Vec<String>,
    selected_dict: Option<usize>,
    status: String,
    // ---- 即改即生效状态 ----
    /// 防抖到点时间；期间继续输入会顺延。
    apply_at: Option<Instant>,
    /// 防抖代号：每次重排或取消自增，sleeper 醒来发现代号变了就不唤醒。
    apply_gen: Arc<AtomicU64>,
    last_fingerprint: String,
    /// 已落盘但尚未完成定向编译的 `(文件名, version_key)`。
    pending_targets: Vec<(String, String)>,
    /// 正在后台跑的定向编译结果通道。
    schema_rx: Option<Receiver<Result<(), String>>>,
    style_reload_pending: bool,
    waker: Option<Waker>,
    apply_failed: bool,
}

impl Deployer {
    fn load() -> Self {
        let user_dir = paths::user_data_dir();
        let custom_file = paths::custom_config_file(&user_dir);
        let base_file = paths::find_base_config();
        let cfg = StyleConfig::load(base_file.as_deref(), Some(custom_file.as_path()));

        let color_mode = cfg.color_mode();
        let raw_scheme = cfg.color_scheme();
        let raw_dark = cfg.dark_color_scheme();
        let mut schemes = cfg.color_schemes();
        if schemes.is_empty() {
            schemes = vec![
                ColorScheme {
                    id: LIGHT_SCHEME.to_string(),
                    name: "Default".to_string(),
                },
                ColorScheme {
                    id: DARK_SCHEME.to_string(),
                    name: "Default Dark".to_string(),
                },
                ColorScheme {
                    id: "panda".to_string(),
                    name: "轻韵".to_string(),
                },
                ColorScheme {
                    id: "panda_dark".to_string(),
                    name: "轻韵 Dark".to_string(),
                },
            ];
        }
        let scheme_colors: Vec<(String, SchemeColors)> = schemes
            .iter()
            .map(|item| (item.id.clone(), color::load_scheme_colors(&cfg, &item.id)))
            .collect();
        let is_dark_id = |id: &str| {
            scheme_colors
                .iter()
                .find(|(sid, _)| sid == id)
                .map(|(_, c)| scheme_luma(c.back) < 0.5)
                .unwrap_or_else(|| id == DARK_SCHEME || id.ends_with("_dark"))
        };

        let dark_scheme = if !raw_dark.is_empty() {
            raw_dark
        } else if color_mode == ColorMode::Dark {
            raw_scheme.clone()
        } else {
            DARK_SCHEME.to_string()
        };
        let scheme = if color_mode == ColorMode::Dark || is_dark_id(&raw_scheme) {
            schemes
                .iter()
                .map(|s| s.id.clone())
                .find(|id| !is_dark_id(id) && *id != dark_scheme)
                .unwrap_or_else(|| LIGHT_SCHEME.to_string())
        } else {
            raw_scheme
        };

        let font_point = load_font_point(&cfg);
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

        let default_custom =
            std::fs::read_to_string(user_dir.join("default.custom.yaml")).unwrap_or_default();
        let schema_mode = SchemaMode::from_ids(&schemas::read_schema_list(&default_custom));

        let word_assoc = read_schema_option(&user_dir, schemas::PINYIN_SCHEMA, WORD_COMPLETION_KEY)
            .or_else(|| {
                read_schema_option(&user_dir, schemas::WUBI_SCHEMA, WORD_COMPLETION_KEY)
            })
            .map(|value| value != "false")
            .unwrap_or(true);
        let user_dict = read_schema_option(&user_dir, schemas::PINYIN_SCHEMA, USER_DICT_KEY)
            .map(|value| value != "false")
            .unwrap_or(true);
        let spelling_hints = read_schema_option(&user_dir, schemas::PINYIN_SCHEMA, SPELLING_HINTS_KEY)
            .and_then(|value| value.trim().parse::<i64>().ok())
            .unwrap_or(8)
            .clamp(0, 8);
        let cmd_ascii = cfg
            .get_string(CMD_ASCII_KEYS[0])
            .is_some_and(|value| value == "true");

        let corner_radius = cfg.get_int(KEY_CORNER_RADIUS).unwrap_or(10);
        let shadow_radius = cfg.get_int(KEY_SHADOW_RADIUS).unwrap_or(8);
        let preview_dark = color_mode == ColorMode::Dark;

        let mut app = Self {
            page: Page::Appearance,
            scroll_reset: false,
            chrome_tries: 0,
            pending_minimize: false,
            pending_close: false,
            closed_flushed: false,
            user_dir,
            custom_file,
            color_mode,
            initial_color_mode: color_mode,
            scheme: scheme.clone(),
            initial_scheme: scheme,
            dark_scheme: dark_scheme.clone(),
            initial_dark_scheme: dark_scheme,
            schemes,
            scheme_colors,
            preview_dark,
            corner_radius,
            initial_corner_radius: corner_radius,
            shadow_radius,
            initial_shadow_radius: shadow_radius,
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
            pending_restore: None,
            pending_dict_restore: None,
            dicts: Vec::new(),
            selected_dict: None,
            status: "即改即生效 · 修改会自动保存并应用到输入法".to_string(),
            apply_at: None,
            apply_gen: Arc::new(AtomicU64::new(0)),
            last_fingerprint: String::new(),
            pending_targets: Vec::new(),
            schema_rx: None,
            style_reload_pending: false,
            waker: None,
            apply_failed: false,
        };
        app.last_fingerprint = app.draft_fingerprint();
        app
    }

    fn is_dirty(&self) -> bool {
        self.color_mode != self.initial_color_mode
            || self.scheme != self.initial_scheme
            || self.dark_scheme != self.initial_dark_scheme
            || self.corner_radius != self.initial_corner_radius
            || self.shadow_radius != self.initial_shadow_radius
            || self.font_point != self.initial_font_point
            || self.schema_mode != self.initial_schema_mode
            || self.word_assoc != self.initial_word_assoc
            || self.user_dict != self.initial_user_dict
            || self.spelling_hints != self.initial_spelling_hints
            || self.cmd_ascii != self.initial_cmd_ascii
            || self.style_rows.iter().any(|row| row.value != row.initial)
    }

    fn mark_saved(&mut self) {
        self.initial_color_mode = self.color_mode;
        self.initial_scheme = self.scheme.clone();
        self.initial_dark_scheme = self.dark_scheme.clone();
        self.initial_corner_radius = self.corner_radius;
        self.initial_shadow_radius = self.shadow_radius;
        self.initial_font_point = self.font_point;
        for row in &mut self.style_rows {
            row.initial = row.value.clone();
        }
        self.initial_schema_mode = self.schema_mode;
        self.initial_word_assoc = self.word_assoc;
        self.initial_user_dict = self.user_dict;
        self.initial_spelling_hints = self.spelling_hints;
        self.initial_cmd_ascii = self.cmd_ascii;
    }

    /// 当前草稿指纹：变了说明用户又改了东西，需要（重新）排防抖。
    fn draft_fingerprint(&self) -> String {
        let mut out = format!(
            "{:?}|{}|{}|{}|{}|{}|{:?}|{}|{}|{}|{}",
            self.color_mode,
            self.scheme,
            self.dark_scheme,
            self.corner_radius,
            self.shadow_radius,
            self.font_point,
            self.schema_mode,
            self.word_assoc,
            self.user_dict,
            self.spelling_hints,
            self.cmd_ascii,
        );
        for row in &self.style_rows {
            out.push('|');
            out.push_str(&row.value);
        }
        out
    }

    /// 本次未落盘改动里，涉及哪些方案 / 默认配置的合并 YAML 需要定向重编。
    fn schema_targets(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        let mut add = |file: &str, key: &str| {
            if !out.iter().any(|(existing, _)| existing == file) {
                out.push((file.to_string(), key.to_string()));
            }
        };
        if self.schema_mode != self.initial_schema_mode {
            add("default.yaml", "config_version");
        }
        if self.word_assoc != self.initial_word_assoc || self.user_dict != self.initial_user_dict {
            add(
                &format!("{}.schema.yaml", schemas::PINYIN_SCHEMA),
                "schema/version",
            );
            add(
                &format!("{}.schema.yaml", schemas::WUBI_SCHEMA),
                "schema/version",
            );
        }
        if self.spelling_hints != self.initial_spelling_hints {
            add(
                &format!("{}.schema.yaml", schemas::PINYIN_SCHEMA),
                "schema/version",
            );
        }
        out
    }

    fn merge_pending_targets(&mut self, targets: Vec<(String, String)>) {
        for (file, key) in targets {
            if !self.pending_targets.iter().any(|(existing, _)| *existing == file) {
                self.pending_targets.push((file, key));
            }
        }
    }

    fn schedule_sleeper(&mut self) {
        self.apply_at = Some(Instant::now() + Duration::from_millis(400));
        let ticket = self.apply_gen.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
        let gen_ref = Arc::clone(&self.apply_gen);
        let waker = self.waker.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(430));
            if gen_ref.load(Ordering::SeqCst) == ticket {
                if let Some(waker) = waker {
                    waker.wake();
                }
            }
        });
    }

    fn kick_schema_worker(&mut self) {
        if self.schema_rx.is_some() || self.pending_targets.is_empty() {
            return;
        }
        let targets = std::mem::take(&mut self.pending_targets);
        let (tx, rx) = channel();
        self.schema_rx = Some(rx);
        let waker = self.waker.clone();
        std::thread::spawn(move || {
            let res = system::apply_schema_custom(targets);
            let _ = tx.send(res);
            if let Some(waker) = waker {
                waker.wake();
            }
        });
        if !self.apply_failed {
            self.status = "正在应用方案与输入设置…".to_string();
        }
    }

    fn push_style_reload(&mut self) {
        if !self.style_reload_pending {
            return;
        }
        self.style_reload_pending = false;
        let delivered = hrime_ipc::Client::connect()
            .is_some_and(|client| client.reload_style());
        if !self.apply_failed && self.pending_targets.is_empty() && self.schema_rx.is_none() {
            self.status = if delivered {
                "更改已自动保存并生效".to_string()
            } else {
                "更改已自动保存（后台就绪或下次输入时自动加载）".to_string()
            };
        }
    }

    /// 即改即生效状态机（在 `App::update` 与每帧 `ui` 末尾调用）。
    fn process_auto_apply(&mut self) {
        // 1. 收取后台定向编译结果。
        let recv = self.schema_rx.as_ref().map(|rx| rx.try_recv());
        if let Some(res) = recv {
            self.schema_rx = None;
            match res {
                Ok(Ok(())) => {
                    if !self.pending_targets.is_empty() {
                        self.kick_schema_worker();
                    } else if self.apply_at.is_none() && !self.apply_failed {
                        self.status = if hrime_ipc::Client::connect().is_some() {
                            "更改已自动保存并生效".to_string()
                        } else {
                            "更改已自动保存（后台就绪后自动加载）".to_string()
                        };
                    }
                }
                Ok(Err(err)) => {
                    self.pending_targets.clear();
                    self.apply_failed = true;
                    self.status = format!("配置已保存，但自动应用失败：{err}");
                }
                Err(TryRecvError::Disconnected) => {
                    self.pending_targets.clear();
                    self.apply_failed = true;
                    self.status = "配置已保存，但应用线程意外退出".to_string();
                }
                Err(TryRecvError::Empty) => {}
            }
        }

        // 2. 草稿指纹变化 -> 排防抖；用户手动改回原值 -> 取消防抖。
        let fp = self.draft_fingerprint();
        if fp != self.last_fingerprint {
            self.last_fingerprint = fp;
            if self.is_dirty() {
                self.apply_failed = false;
                self.status = "正在准备应用更改…".to_string();
                self.schedule_sleeper();
            } else {
                self.apply_at = None;
                self.apply_gen.fetch_add(1, Ordering::SeqCst);
                if self.schema_rx.is_none() && self.pending_targets.is_empty() {
                    self.status = "更改已自动保存并生效".to_string();
                }
            }
        }

        // 3. 防抖到点：落盘 + 立即热重载样式，方案项进定向编译队列。
        if self.apply_at.is_some_and(|at| Instant::now() >= at) {
            self.apply_at = None;
            if self.is_dirty() {
                let targets = self.schema_targets();
                match self.save_all() {
                    Ok(()) => {
                        self.mark_saved();
                        self.merge_pending_targets(targets);
                        self.style_reload_pending = true;
                        self.push_style_reload();
                    }
                    Err(err) => {
                        self.apply_failed = true;
                        self.status = format!("自动保存失败：{err}");
                    }
                }
            }
        }

        // 4. 启动 / 续跑定向编译 worker。
        self.kick_schema_worker();
    }

    /// 关窗前兜底：把防抖里尚未落盘的更改立刻写盘、热重载样式，并等未完成的
    /// 定向编译跑完（或同步补跑），避免进程退出把后台编译线程杀掉。
    fn flush_before_close(&mut self) {
        if self.closed_flushed {
            return;
        }
        self.closed_flushed = true;
        self.apply_at = None;
        self.apply_gen.fetch_add(1, Ordering::SeqCst);

        if self.is_dirty() {
            let targets = self.schema_targets();
            if self.save_all().is_ok() {
                self.mark_saved();
                self.merge_pending_targets(targets);
                let _ = hrime_ipc::Client::connect()
                    .is_some_and(|client| client.reload_style());
            }
        }

        if let Some(rx) = self.schema_rx.take() {
            match rx.recv_timeout(Duration::from_secs(20)) {
                Ok(Err(_)) | Err(_) => {
                    self.pending_targets.clear();
                }
                Ok(Ok(())) => {}
            }
        }
        if !self.pending_targets.is_empty() {
            let remaining = std::mem::take(&mut self.pending_targets);
            let _ = system::apply_schema_custom(remaining);
        }
    }

    fn save_all(&self) -> Result<(), String> {
        self.save_custom()?;
        self.save_schema_files()?;
        Ok(())
    }

    /// 写 `hrime.custom.yaml`：只改本次动过的键，没动过的行原样保留。
    /// 字族固定走基础配置的微软雅黑，不再写 `font_face`。
    fn save_custom(&self) -> Result<(), String> {
        let original = std::fs::read_to_string(&self.custom_file).unwrap_or_default();
        let mut text = original.clone();
        // 用户手改出来的顶格键先修正回缩进，否则 rime 读不到 patch。
        if let Some(fixed) = custom_yaml::normalize_custom_yaml(&text) {
            text = fixed;
        }
        let mut dirty = text != original;

        if self.color_mode != self.initial_color_mode
            || self.scheme != self.initial_scheme
            || self.dark_scheme != self.initial_dark_scheme
        {
            let (scheme, dark) = match self.color_mode {
                ColorMode::FollowSystem => {
                    (self.scheme.as_str(), Some(self.dark_scheme.as_str()))
                }
                ColorMode::Light => (self.scheme.as_str(), None),
                ColorMode::Dark => (self.dark_scheme.as_str(), None),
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

    fn scheme_is_dark(&self, id: &str) -> bool {
        self.scheme_colors
            .iter()
            .find(|(sid, _)| sid == id)
            .map(|(_, c)| scheme_luma(c.back) < 0.5)
            .unwrap_or_else(|| id == DARK_SCHEME || id.ends_with("_dark"))
    }

    fn first_light_scheme(&self) -> String {
        self.schemes
            .iter()
            .map(|s| s.id.clone())
            .find(|id| !self.scheme_is_dark(id))
            .unwrap_or_else(|| LIGHT_SCHEME.to_string())
    }

    fn set_color_mode(&mut self, mode: ColorMode) {
        self.color_mode = mode;
        if mode != ColorMode::Dark && self.scheme_is_dark(&self.scheme) {
            self.scheme = self.first_light_scheme();
        }
        if mode != ColorMode::Light && !self.scheme_is_dark(&self.dark_scheme) {
            self.dark_scheme = DARK_SCHEME.to_string();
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
            self.dark_scheme.as_str()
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
        let busy = self.apply_at.is_some()
            || self.schema_rx.is_some()
            || !self.pending_targets.is_empty();
        let dot_color = if self.apply_failed {
            skin.caution()
        } else if busy {
            skin.primary()
        } else {
            skin.success()
        };
        let status = if self.status.is_empty() {
            "即改即生效 · 修改会自动保存并应用到输入法".to_string()
        } else {
            self.status.clone()
        };

        ui.container(
            Style::row()
                .w_fill()
                .h(52)
                .px(16)
                .items_center()
                .gap(10)
                .bg(skin.card())
                .rounded(kit::card_radius(skin)),
        )
        .children(|ui| {
            ui.container(Style::row().size(8, 8).rounded(4).bg(dot_color))
                .children(|_| {});
            ui.text(status)
                .text_size(12)
                .text_color(skin.t50())
                .w_fill()
                .truncate();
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
                    kit::setting_row(ui, None, "明暗模式", "跟随系统会在浅色与深色配色之间自动切换", skin, |ui| {
                        let options = [
                            (ColorMode::FollowSystem, "跟随系统"),
                            (ColorMode::Light, "浅色"),
                            (ColorMode::Dark, "深色"),
                        ];
                        if let Some(mode) = kit::segmented(ui, &options, self.color_mode, false, skin) {
                            self.set_color_mode(mode);
                        }
                    });

                    let show_light = self.color_mode != ColorMode::Dark;
                    let show_dark = self.color_mode != ColorMode::Light;
                    if show_light {
                        let mut options: Vec<(String, String)> = self
                            .schemes
                            .iter()
                            .filter(|s| !self.scheme_is_dark(&s.id))
                            .map(|s| (s.id.clone(), s.name.clone()))
                            .collect();
                        if !options.iter().any(|(id, _)| id == &self.scheme) {
                            options.push((self.scheme.clone(), self.scheme.clone()));
                        }
                        if !options.is_empty() {
                            kit::divider(ui, skin);
                            let mut selected = self.scheme.clone();
                            kit::setting_row(ui, None, "浅色配色", "浅色模式下使用的配色方案", skin, |ui| {
                                let _ = ui.combobox(&mut selected, &options).w(280).changed();
                            });
                            if selected != self.scheme {
                                self.scheme = selected;
                            }
                        }
                    }
                    if show_dark {
                        let mut options: Vec<(String, String)> = self
                            .schemes
                            .iter()
                            .filter(|s| self.scheme_is_dark(&s.id))
                            .map(|s| (s.id.clone(), s.name.clone()))
                            .collect();
                        if !options.iter().any(|(id, _)| id == &self.dark_scheme) {
                            options.push((self.dark_scheme.clone(), self.dark_scheme.clone()));
                        }
                        if !options.is_empty() {
                            kit::divider(ui, skin);
                            let mut selected = self.dark_scheme.clone();
                            kit::setting_row(ui, None, "深色配色", "深色模式下使用的配色方案", skin, |ui| {
                                let _ = ui.combobox(&mut selected, &options).w(280).changed();
                            });
                            if selected != self.dark_scheme {
                                self.dark_scheme = selected;
                            }
                        }
                    }

                    kit::divider(ui, skin);
                    kit::setting_row(ui, None, "字号", "候选窗正文字号（磅），字体固定使用微软雅黑", skin, |ui| {
                        slider_value(ui, &mut self.font_point, 8, 32, " 磅", 180.0);
                    });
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
            ui.text("预览随当前样式实时更新，所有修改自动保存并应用到输入法")
                .text_size(12)
                .text_color(skin.t50());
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
        });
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
                let waker = self.waker.clone();
                *self = Deployer::load();
                self.waker = waker;
                self.page = page;
                self.chrome_tries = 60;
                self.reload_dicts();
                match system::deploy() {
                    Ok(()) => {
                        self.status = format!(
                            "已还原并自动生效（还原前数据备份在 {}）",
                            safety.display()
                        )
                    }
                    Err(err) => self.status = format!("已还原，但自动重载失败：{err}"),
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
                        if kit::action_inline(ui, "确认还原", None, BtnKind::Danger, true, skin) {
                            self.confirm_restore(&dir);
                        }
                    });
                }
            });
        });
    }

    fn about_page<'a>(&mut self, ui: &mut Ui<'a>, skin: Skin) {
        let install_dir = system::install_dir();
        let user_dir = self.user_dir.clone();
        let log_dir = paths::log_dir();
        ui.column().w_fill().gap(kit::GAP_SECTION).children(|ui| {
            kit::card(ui, skin).children(|ui| {
                kit::section(ui, "目录位置", skin);
                folder_row(ui, "用户数据目录", "词典、方案与用户配置", &user_dir, skin);
                kit::divider(ui, skin);
                folder_row(ui, "程序安装目录", "输入法程序与共享数据文件", &install_dir, skin);
                kit::divider(ui, skin);
                folder_row(ui, "日志目录", "输入后台与界面日志输出位置", &log_dir, skin);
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

fn scheme_luma(abgr: u32) -> f32 {
    let r = (abgr & 0xff) as f32;
    let g = ((abgr >> 8) & 0xff) as f32;
    let b = ((abgr >> 16) & 0xff) as f32;
    (0.299 * r + 0.587 * g + 0.114 * b) / 255.0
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
    fn update(&mut self, app: &mut AppControl<'_>) {
        self.waker = Some(app.waker());
        if app.windows().is_empty() {
            app.quit();
            return;
        }
        self.process_auto_apply();
    }

    fn close_requested(&mut self, _window: cpui::Window) -> bool {
        self.flush_before_close();
        true
    }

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

                    // 右侧：页头 + 滚动内容 + 固定状态栏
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
                                            Page::Input => self.input_page(ui, skin),
                                            Page::Candidate => self.candidate_page(ui, skin),
                                            Page::Advanced => self.advanced_page(ui, skin),
                                            Page::UserDict => self.user_dict_page(ui, skin),
                                            Page::About => self.about_page(ui, skin),
                                        });
                                });
                            if reset_scroll {
                                ui.set_scroll_offset(&scroll_resp, 0.0);
                            }
                            self.footer_bar(ui, skin);
                        });
                });
            });

        self.process_auto_apply();
        if self.apply_at.is_some() || self.schema_rx.is_some() {
            ui.request_repaint_after(Duration::from_millis(500));
        }

        // 最小化/关闭必须在当前 ui() 帧内执行，不能延迟到 App::update。
        if self.pending_minimize {
            self.pending_minimize = false;
            ui.minimize_window();
        }
        if self.pending_close {
            self.pending_close = false;
            self.flush_before_close();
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
        let caption = wide("轻韵 HRime 设置");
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
                    show_error_with_logs("HRime 配置更新", &format!("重新部署失败：{err}"));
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

