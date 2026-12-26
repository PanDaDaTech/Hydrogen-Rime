//! 从用户配置（`hrime.yaml` + `hrime.custom.yaml`）与 schema 配置生成本地
//! `UIStyle`，行为对齐 C++ `LoadHRimeUIStyle` 与 `_LoadSchemaSpecificSettings`。
//!
//! - [`load_style`]：基础样式（`initialize = true`），等价于 C++ 服务启动时对
//!   `hrime` 配置调 `LoadHRimeUIStyle`。
//! - [`apply_schema_style`]：在某方案（schema）上叠一层覆盖，等价于 C++
//!   `_LoadSchemaSpecificSettings`：先 `schema_open` 拿到该方案配置，再在基础
//!   样式上只改 schema 里写了的键，最后按 schema 指定的配色 / 图标替换。
//!
//! 两根路径共用 [`load_style_from`]，其中「hilite_padding 撑开 spacing /
//! candidate_spacing / margin」这套派生规则也跟 C++ 一致，不再只是把 YAML
//! 里的数原样搬进结构体。

use std::path::Path;

use hrime_core::color::{self, SchemeColors};
use hrime_core::config::StyleConfig;
use hrime_core::paths;
use hrime_ipc::model::{
    AntiAliasMode, HoverType, LayoutAlignType, LayoutType, PreeditType, UIStyle,
};
use hrime_rime::SchemaConfig;

/// 样式配置的数据来源：`StyleConfig`（hrime 配置）与 librime 的 `SchemaConfig`
/// 都实现它，读取语义分别对应 C++ 的 `config_get_*`。
pub trait StyleSource {
    fn text(&self, key: &str) -> Option<String>;
    fn number(&self, key: &str) -> Option<i32>;
    fn flag(&self, key: &str) -> Option<bool>;
}

impl StyleSource for StyleConfig {
    fn text(&self, key: &str) -> Option<String> {
        self.get_string(key)
    }

    fn number(&self, key: &str) -> Option<i32> {
        self.get_int(key).map(|value| value as i32)
    }

    fn flag(&self, key: &str) -> Option<bool> {
        match self.get_string(key).as_deref() {
            Some("true") => Some(true),
            Some("false") => Some(false),
            _ => None,
        }
    }
}

impl StyleSource for SchemaConfig {
    fn text(&self, key: &str) -> Option<String> {
        SchemaConfig::string(self, key)
    }

    fn number(&self, key: &str) -> Option<i32> {
        SchemaConfig::int(self, key)
    }

    fn flag(&self, key: &str) -> Option<bool> {
        SchemaConfig::boolean(self, key)
    }
}

/// 应用是否处于深色模式（`AppsUseLightTheme == 0`）；配色「跟随系统」看这个。
pub fn is_user_dark_mode() -> bool {
    personalize_dword("AppsUseLightTheme").is_some_and(|value| value == 0)
}

/// 任务栏 / 系统 UI 是否深色（`SystemUsesLightTheme == 0`）。
///
/// 托盘与语言栏图标画在任务栏上，颜色要跟任务栏走而不是跟应用主题走：
/// Win10 默认主题下应用是浅色、任务栏却是深色，拿 `AppsUseLightTheme` 选
/// 图标会把深色图标画在深色任务栏上，几乎看不见。
pub fn is_taskbar_dark_mode() -> bool {
    personalize_dword("SystemUsesLightTheme").is_some_and(|value| value == 0)
}

fn personalize_dword(name: &str) -> Option<u32> {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize")
        .ok()
        .and_then(|key| key.get_value::<u32, _>(name).ok())
}

/// 读当前生效的配置（基础配置 + 用户 patch）。
pub fn load_config() -> StyleConfig {
    let user_dir = paths::user_data_dir();
    let custom = paths::custom_config_file(&user_dir);
    let base = paths::find_base_config();
    StyleConfig::load(base.as_deref(), Some(custom.as_path()))
}

/// 当前应该用的配色方案 id：深色模式优先 `style/color_scheme_dark`。
pub fn current_scheme(cfg: &StyleConfig, dark: bool) -> String {
    if dark {
        let dark_scheme = cfg.dark_color_scheme();
        if !dark_scheme.is_empty() {
            return dark_scheme;
        }
    }
    cfg.color_scheme()
}

/// 去掉逗号、冒号以及首尾两侧的空白（C++ 的 `rmspace`）。
fn rmspace(text: &str) -> String {
    let mut out = String::new();
    let mut pending_space = false;
    for ch in text.chars() {
        if ch == ',' || ch == ':' {
            while out.ends_with(' ') {
                out.pop();
            }
            out.push(ch);
            pending_space = false;
        } else if ch.is_whitespace() {
            pending_space = true;
        } else {
            // 分隔符（或开头）后面的空白跟着一起吞掉。
            let after_separator = out.is_empty() || out.ends_with(',') || out.ends_with(':');
            if pending_space && !after_separator {
                out.push(' ');
            }
            pending_space = false;
            out.push(ch);
        }
    }
    out
}

fn set_text(source: &dyn StyleSource, key: &str, target: &mut String) {
    if let Some(value) = source.text(key) {
        *target = value;
    }
}

fn set_abs(source: &dyn StyleSource, key: &str, target: &mut i32) {
    if let Some(value) = source.number(key) {
        *target = value.abs();
    }
}

fn set_flag(source: &dyn StyleSource, key: &str, target: &mut bool) {
    if let Some(value) = source.flag(key) {
        *target = value;
    }
}

fn parse_opt<T: Copy>(
    source: &dyn StyleSource,
    key: &str,
    current: T,
    table: &[(&str, T)],
) -> T {
    if let Some(text) = source.text(key) {
        if let Some((_, value)) = table.iter().find(|(name, _)| *name == text.as_str()) {
            return *value;
        }
    }
    current
}

/// 从 `source` 读样式。`initialize = true` 时 `base` 传 `UIStyle::default()`，
/// 缺键落在默认值上；`false` 时以 `base` 为底，只改 `source` 里写了的键。
pub fn load_style_from(source: &dyn StyleSource, base: &UIStyle, initialize: bool) -> UIStyle {
    let mut style = base.clone();

    // 字体名：标签 / 注释没写时跟正文字体一致。
    if let Some(value) = source.text("style/font_face") {
        style.font_face = rmspace(&value);
    }
    match source.text("style/label_font_face") {
        Some(value) => style.label_font_face = rmspace(&value),
        None if initialize => style.label_font_face = style.font_face.clone(),
        None => {}
    }
    match source.text("style/comment_font_face") {
        Some(value) => style.comment_font_face = rmspace(&value),
        None if initialize => style.comment_font_face = style.font_face.clone(),
        None => {}
    }
    if style.label_font_face.is_empty() {
        style.label_font_face = style.font_face.clone();
    }
    if style.comment_font_face.is_empty() {
        style.comment_font_face = style.font_face.clone();
    }

    // 字号
    if let Some(value) = source.number("style/font_point") {
        style.font_point = value;
    }
    if style.font_point <= 0 {
        style.font_point = 12;
    }
    if let Some(value) = source
        .number("style/label_font_point")
        .or_else(|| source.number("style/font_point"))
    {
        style.label_font_point = value;
    }
    style.label_font_point = style.label_font_point.abs();
    if let Some(value) = source
        .number("style/comment_font_point")
        .or_else(|| source.number("style/font_point"))
    {
        style.comment_font_point = value;
    }
    style.comment_font_point = style.comment_font_point.abs();
    set_abs(source, "style/candidate_abbreviate_length", &mut style.candidate_abbreviate_length);

    // 开关
    set_flag(source, "style/inline_preedit", &mut style.inline_preedit);
    set_flag(source, "style/auto_pair", &mut style.auto_pair);
    set_flag(source, "style/show_comment", &mut style.show_comment);
    set_flag(source, "style/vertical_auto_reverse", &mut style.vertical_auto_reverse);

    // 枚举项：写错或没写都保持当前值。
    style.preedit_type = parse_opt(
        source,
        "style/preedit_type",
        style.preedit_type,
        &[
            ("composition", PreeditType::COMPOSITION),
            ("preview", PreeditType::PREVIEW),
            ("preview_all", PreeditType::PREVIEW_ALL),
        ],
    );
    style.antialias_mode = parse_opt(
        source,
        "style/antialias_mode",
        style.antialias_mode,
        &[
            ("cleartype", AntiAliasMode::CLEARTYPE),
            ("grayscale", AntiAliasMode::GRAYSCALE),
            ("aliased", AntiAliasMode::ALIASED),
            ("default", AntiAliasMode::DEFAULT),
        ],
    );
    style.hover_type = parse_opt(
        source,
        "style/hover_type",
        style.hover_type,
        &[
            ("none", HoverType::NONE),
            ("semi_hilite", HoverType::SEMI_HILITE),
            ("hilite", HoverType::HILITE),
        ],
    );
    style.align_type = parse_opt(
        source,
        "style/layout/align_type",
        style.align_type,
        &[
            ("top", LayoutAlignType::ALIGN_TOP),
            ("center", LayoutAlignType::ALIGN_CENTER),
            ("bottom", LayoutAlignType::ALIGN_BOTTOM),
        ],
    );

    set_flag(source, "style/display_tray_icon", &mut style.display_tray_icon);
    set_flag(source, "style/ascii_tip_follow_cursor", &mut style.ascii_tip_follow_cursor);
    set_flag(source, "style/paging_on_scroll", &mut style.paging_on_scroll);
    set_flag(source, "style/click_to_capture", &mut style.click_to_capture);

    // 布局方向：horizontal → 布局类型；fullscreen / vertical_text /
    // text_orientation 再在其上叠加。
    if let Some(value) = source.flag("style/horizontal") {
        style.layout_type = if value {
            LayoutType::LAYOUT_HORIZONTAL
        } else {
            LayoutType::LAYOUT_VERTICAL
        };
    }
    let fullscreen = source.flag("style/fullscreen").unwrap_or(false);
    let vertical_text = source.flag("style/vertical_text").unwrap_or(false);
    if vertical_text {
        style.layout_type = if fullscreen {
            LayoutType::LAYOUT_VERTICAL_TEXT_FULLSCREEN
        } else {
            LayoutType::LAYOUT_VERTICAL_TEXT
        };
    } else if fullscreen {
        style.layout_type = if style.layout_type == LayoutType::LAYOUT_HORIZONTAL {
            LayoutType::LAYOUT_HORIZONTAL_FULLSCREEN
        } else {
            LayoutType::LAYOUT_VERTICAL_FULLSCREEN
        };
    }
    style.vertical_text_left_to_right = source
        .flag("style/vertical_text_left_to_right")
        .unwrap_or(false);
    style.vertical_text_with_wrap = source
        .flag("style/vertical_text_with_wrap")
        .unwrap_or(false);
    set_flag(source, "style/vertical_right_to_left", &mut style.vertical_right_to_left);
    let vertical_orientation = matches!(
        source.text("style/text_orientation").as_deref(),
        Some("vertical")
    );
    if vertical_orientation {
        style.layout_type = if fullscreen {
            LayoutType::LAYOUT_VERTICAL_TEXT_FULLSCREEN
        } else {
            LayoutType::LAYOUT_VERTICAL_TEXT
        };
    }

    set_text(source, "style/label_format", &mut style.label_text_format);
    set_text(source, "style/mark_text", &mut style.mark_text);

    // 尺寸与间距：除了边距与阴影偏移，其余都取绝对值（允许在 YAML 里写负数）。
    set_abs(source, "style/layout/baseline", &mut style.baseline);
    set_abs(source, "style/layout/linespacing", &mut style.linespacing);
    set_abs(source, "style/layout/min_width", &mut style.min_width);
    set_abs(source, "style/layout/max_width", &mut style.max_width);
    set_abs(source, "style/layout/min_height", &mut style.min_height);
    set_abs(source, "style/layout/max_height", &mut style.max_height);

    style.layout_type = parse_opt(
        source,
        "style/layout/type",
        style.layout_type,
        &[
            ("vertical", LayoutType::LAYOUT_VERTICAL),
            ("horizontal", LayoutType::LAYOUT_HORIZONTAL),
            ("vertical_text", LayoutType::LAYOUT_VERTICAL_TEXT),
            ("vertical+fullscreen", LayoutType::LAYOUT_VERTICAL_FULLSCREEN),
            ("horizontal+fullscreen", LayoutType::LAYOUT_HORIZONTAL_FULLSCREEN),
            (
                "vertical_text+fullscreen",
                LayoutType::LAYOUT_VERTICAL_TEXT_FULLSCREEN,
            ),
        ],
    );
    // 竖排文字 + 全屏的组合不受 layout/type 影响。
    if fullscreen && (vertical_text || vertical_orientation) {
        style.layout_type = LayoutType::LAYOUT_VERTICAL_TEXT_FULLSCREEN;
    }
    // 全屏横向 / 纵向时不需要限宽，内联预编辑也关掉。
    if matches!(
        style.layout_type,
        LayoutType::LAYOUT_HORIZONTAL_FULLSCREEN | LayoutType::LAYOUT_VERTICAL_FULLSCREEN
    ) {
        style.max_width = 0;
        style.inline_preedit = false;
    }

    if let Some(value) = source
        .number("style/layout/border")
        .or_else(|| source.number("style/layout/border_width"))
    {
        style.border = value.abs();
    }
    if let Some(value) = source.number("style/layout/margin_x") {
        style.margin_x = value;
    }
    if let Some(value) = source.number("style/layout/margin_y") {
        style.margin_y = value;
    }
    set_abs(source, "style/layout/spacing", &mut style.spacing);
    set_abs(source, "style/layout/candidate_spacing", &mut style.candidate_spacing);
    set_abs(source, "style/layout/hilite_spacing", &mut style.hilite_spacing);
    if let Some(value) = source
        .number("style/layout/hilite_padding_x")
        .or_else(|| source.number("style/layout/hilite_padding"))
    {
        style.hilite_padding_x = value.abs();
    }
    if let Some(value) = source
        .number("style/layout/hilite_padding_y")
        .or_else(|| source.number("style/layout/hilite_padding"))
    {
        style.hilite_padding_y = value.abs();
    }
    set_abs(source, "style/layout/shadow_radius", &mut style.shadow_radius);
    if let Some(value) = source.number("style/layout/shadow_offset_x") {
        style.shadow_offset_x = value;
    }
    if let Some(value) = source.number("style/layout/shadow_offset_y") {
        style.shadow_offset_y = value;
    }
    // 高亮圆角：hilited_corner_radius 优先，round_corner 是别名；外框圆角
    // round_corner_ex 读 corner_radius，没写时同样退回 round_corner。
    if let Some(value) = source
        .number("style/layout/hilited_corner_radius")
        .or_else(|| source.number("style/layout/round_corner"))
    {
        style.round_corner = value.abs();
    }
    if let Some(value) = source
        .number("style/layout/corner_radius")
        .or_else(|| source.number("style/layout/round_corner"))
    {
        style.round_corner_ex = value.abs();
    }

    // 派生规则：高亮内边距太大时由间距来兜底，否则选中块会顶到相邻候选。
    if style.layout_type != LayoutType::LAYOUT_VERTICAL_TEXT {
        style.spacing = style.spacing.max(style.hilite_padding_y * 2);
        if matches!(
            style.layout_type,
            LayoutType::LAYOUT_VERTICAL_FULLSCREEN | LayoutType::LAYOUT_VERTICAL
        ) {
            style.candidate_spacing = style.candidate_spacing.max(style.hilite_padding_y * 2);
        } else {
            style.candidate_spacing = style.candidate_spacing.max(style.hilite_padding_x * 2);
        }
        if !style.inline_preedit {
            style.hilite_spacing = style.hilite_spacing.max(style.hilite_padding_x);
        }
    } else {
        style.spacing = style.spacing.max(style.hilite_padding_x * 2);
        style.candidate_spacing = style.candidate_spacing.max(style.hilite_padding_x * 2);
        if style.vertical_text_with_wrap {
            style.candidate_spacing = style.candidate_spacing.max(style.hilite_padding_y * 2);
        }
        if !style.inline_preedit {
            style.hilite_spacing = style.hilite_spacing.max(style.hilite_padding_y);
        }
    }
    if style.layout_type == LayoutType::LAYOUT_VERTICAL_TEXT_FULLSCREEN {
        style.max_height = 0;
    }
    // 边距不能小于高亮内边距，符号（正负）保留。
    let scale = if style.margin_x < 0 { -1 } else { 1 };
    style.margin_x = scale * style.hilite_padding_x.max(style.margin_x.abs());
    let scale = if style.margin_y < 0 { -1 } else { 1 };
    style.margin_y = scale * style.hilite_padding_y.max(style.margin_y.abs());

    set_flag(source, "style/enhanced_position", &mut style.enhanced_position);

    style
}

fn apply_colors(style: &mut UIStyle, colors: &SchemeColors) {
    style.back_color = colors.back as i32;
    style.shadow_color = colors.shadow as i32;
    style.prevpage_color = colors.prevpage as i32;
    style.nextpage_color = colors.nextpage as i32;
    style.text_color = colors.text as i32;
    style.candidate_text_color = colors.candidate_text as i32;
    style.candidate_back_color = colors.candidate_back as i32;
    style.candidate_shadow_color = colors.candidate_shadow as i32;
    style.candidate_border_color = colors.candidate_border as i32;
    style.border_color = colors.border as i32;
    style.hilited_text_color = colors.hilited_text as i32;
    style.hilited_back_color = colors.hilited_back as i32;
    style.hilited_shadow_color = colors.hilited_shadow as i32;
    style.hilited_candidate_text_color = colors.hilited_candidate_text as i32;
    style.hilited_candidate_back_color = colors.hilited_candidate_back as i32;
    style.hilited_candidate_shadow_color = colors.hilited_candidate_shadow as i32;
    style.hilited_candidate_border_color = colors.hilited_candidate_border as i32;
    style.label_text_color = colors.label as i32;
    style.comment_text_color = colors.comment as i32;
    style.hilited_label_text_color = colors.hilited_label as i32;
    style.hilited_comment_text_color = colors.hilited_comment as i32;
    style.hilited_mark_color = colors.hilited_mark as i32;
}

/// 由 hrime 配置生成完整的基础 `UIStyle`（对应 C++ 启动时的 `LoadHRimeUIStyle`
/// + `_UpdateUIStyleColor`）。
pub fn load_style(cfg: &StyleConfig, dark: bool) -> UIStyle {
    let mut style = load_style_from(cfg, &UIStyle::default(), true);
    if cfg.get_string("style/color_scheme").is_some() {
        let scheme = current_scheme(cfg, dark);
        let colors = color::load_scheme_colors(cfg, &scheme);
        apply_colors(&mut style, &colors);
    }
    style
}

/// schema 配置里是否定义了某个配色（对应 C++ 在 schema 配置上
/// `config_begin_map("preset_color_schemes/<name>")` 能否成功）。
fn schema_has_scheme(schema: &dyn StyleSource, scheme: &str) -> bool {
    let prefix = format!("preset_color_schemes/{scheme}");
    ["name", "back_color", "text_color", "label_color", "color_format"]
        .iter()
        .any(|key| schema.text(&format!("{prefix}/{key}")).is_some())
}

/// schema 指定了配色（深色模式看 `color_scheme_dark`）时换色：配色定义在
/// schema 里就用 schema 的，否则回到 hrime 配置里的同名配色。
fn apply_schema_colors(
    style: &mut UIStyle,
    schema: &dyn StyleSource,
    hrime: &StyleConfig,
    dark: bool,
) {
    let key = if dark {
        "style/color_scheme_dark"
    } else {
        "style/color_scheme"
    };
    let Some(scheme) = schema.text(key) else {
        return;
    };
    if scheme.is_empty() {
        return;
    }
    let colors = if schema_has_scheme(schema, &scheme) {
        color::load_scheme_colors_with(&scheme, &|path: &str| schema.text(path))
    } else {
        color::load_scheme_colors(hrime, &scheme)
    };
    apply_colors(style, &colors);
}

/// 方案图标：相对路径，先找用户目录再找共享目录，都没有就留空。
fn find_schema_icon(schema: &SchemaConfig, keys: &[&str]) -> String {
    let Some(raw) = keys.iter().find_map(|key| schema.text(key)) else {
        return String::new();
    };
    let relative = Path::new(&raw);
    for dir in [paths::user_data_dir(), paths::shared_data_dir()] {
        let candidate = dir.join(relative);
        if candidate.is_file() {
            return candidate.to_string_lossy().into_owned();
        }
    }
    String::new()
}

fn load_schema_icons(style: &mut UIStyle, schema: &SchemaConfig) {
    style.current_zhung_icon = find_schema_icon(schema, &["schema/icon", "schema/zhung_icon"]);
    style.current_ascii_icon = find_schema_icon(schema, &["schema/ascii_icon"]);
    style.current_full_icon = find_schema_icon(schema, &["schema/full_icon"]);
    style.current_half_icon = find_schema_icon(schema, &["schema/half_icon"]);
}

/// 在基础样式上叠加 schema 级覆盖（对应 C++ `_LoadSchemaSpecificSettings`）：
/// 样式键只覆盖 schema 写了的，配色与图标整体替换成 schema 的。
pub fn apply_schema_style(
    base: &UIStyle,
    schema: &SchemaConfig,
    hrime: &StyleConfig,
    dark: bool,
) -> UIStyle {
    let mut style = load_style_from(schema, base, false);
    apply_schema_colors(&mut style, schema, hrime, dark);
    load_schema_icons(&mut style, schema);
    style
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn config_from(tag: &str, text: &str) -> StyleConfig {
        let dir = std::env::temp_dir().join("hrime-server-style-test").join(tag);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("hrime.yaml");
        std::fs::write(&path, text).unwrap();
        StyleConfig::load(Some(path.as_path()), None)
    }

    /// 内存里的配置源，模拟 schema 配置。
    struct MapSource(HashMap<String, String>);

    impl MapSource {
        fn new(pairs: &[(&str, &str)]) -> Self {
            let mut map = HashMap::new();
            for (key, value) in pairs {
                map.insert((*key).to_string(), (*value).to_string());
            }
            MapSource(map)
        }
    }

    impl StyleSource for MapSource {
        fn text(&self, key: &str) -> Option<String> {
            self.0.get(key).cloned()
        }

        fn number(&self, key: &str) -> Option<i32> {
            self.0.get(key)?.parse().ok()
        }

        fn flag(&self, key: &str) -> Option<bool> {
            match self.0.get(key)?.as_str() {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            }
        }
    }

    #[test]
    fn reads_layout_and_scheme() {
        let cfg = config_from(
            "base",
            "style:
  color_scheme: light
  font_face: 'Microsoft YaHei, SimSun'
  font_point: 14
  inline_preedit: true
  horizontal: true
  layout:
    align_type: center
    margin_x: 16
    spacing: 10
    corner_radius: 10
preset_color_schemes:
  light:
    back_color: 0xffffff
    text_color: 0x000000
",
        );
        let style = load_style(&cfg, false);
        assert_eq!(style.font_face, "Microsoft YaHei,SimSun");
        assert_eq!(style.label_font_face, "Microsoft YaHei,SimSun");
        assert_eq!(style.font_point, 14);
        assert_eq!(style.label_font_point, 14);
        assert!(style.inline_preedit);
        assert_eq!(style.layout_type, LayoutType::LAYOUT_HORIZONTAL);
        assert_eq!(style.align_type, LayoutAlignType::ALIGN_CENTER);
        assert_eq!(style.margin_x, 16);
        assert_eq!(style.spacing, 10);
        // corner_radius 写的是外框圆角（round_corner_ex）；高亮圆角没写。
        assert_eq!(style.round_corner_ex, 10);
        assert_eq!(style.round_corner, 0);
        assert_eq!(style.back_color as u32, 0xffff_ffff);
        assert_eq!(style.label_text_format, "%s.");
    }

    #[test]
    fn derived_padding_and_margin_follow_cpp() {
        let cfg = config_from(
            "derived",
            "style:
  inline_preedit: false
  layout:
    type: vertical
    hilite_padding_x: 6
    hilite_padding_y: 4
    spacing: 2
    candidate_spacing: 1
    hilite_spacing: 0
    margin_x: -3
    margin_y: 0
",
        );
        let style = load_style(&cfg, false);
        assert_eq!(style.layout_type, LayoutType::LAYOUT_VERTICAL);
        assert_eq!(style.spacing, 8);
        assert_eq!(style.candidate_spacing, 8);
        assert_eq!(style.hilite_spacing, 6);
        assert_eq!(style.margin_x, -6);
        assert_eq!(style.margin_y, 4);
    }

    #[test]
    fn schema_override_only_touches_present_keys() {
        let cfg = config_from(
            "schema-base",
            "style:
  color_scheme: light
  font_face: 'Noto Sans CJK SC'
  font_point: 18
  inline_preedit: true
  horizontal: true
  layout:
    spacing: 10
    corner_radius: 12
preset_color_schemes:
  light:
    back_color: 0xffffff
    text_color: 0x112233
",
        );
        let base = load_style(&cfg, false);
        let schema = MapSource::new(&[("style/layout/spacing", "20")]);
        let style = load_style_from(&schema, &base, false);
        assert_eq!(style.spacing, 20);
        // schema 没写的都还留着基础样式的值。
        assert_eq!(style.font_face, "Noto Sans CJK SC");
        assert_eq!(style.font_point, 18);
        assert!(style.inline_preedit);
        assert_eq!(style.layout_type, LayoutType::LAYOUT_HORIZONTAL);
        assert_eq!(style.round_corner_ex, 12);
        assert_eq!(style.back_color as u32, 0xffff_ffff);
        // ABGR：0x112233 是 B=11 G=22 R=33，补上不透明 alpha。
        assert_eq!(style.text_color as u32, 0xff11_2233);
    }

    #[test]
    fn fullscreen_vertical_text_and_margins() {
        let cfg = config_from(
            "fullscreen",
            "style:
  fullscreen: true
  vertical_text: true
  layout:
    spacing: 2
    max_height: 300
    hilite_padding_x: 5
    hilite_padding_y: 5
    margin_y: -9
    hilite_padding:
      ignored: true
",
        );
        let style = load_style(&cfg, false);
        assert_eq!(
            style.layout_type,
            LayoutType::LAYOUT_VERTICAL_TEXT_FULLSCREEN
        );
        assert_eq!(style.max_height, 0);
        // 竖排文字：spacing 按 hilite_padding_x 撑开，不按 y。
        assert_eq!(style.spacing, 10);
        assert_eq!(style.margin_y, -9);
    }

    #[test]
    fn rmspace_trims_around_separators() {
        assert_eq!(rmspace("  Arial ,  Microsoft YaHei :  "), "Arial,Microsoft YaHei:");
        assert_eq!(rmspace("Segoe UI"), "Segoe UI");
        assert_eq!(rmspace(" , A , B , "), ",A,B,");
    }
}
