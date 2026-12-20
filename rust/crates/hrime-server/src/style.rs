//! 从用户配置（`hrime.yaml` + `hrime.custom.yaml`）生成本地 `UIStyle`。
//!
//! 对应 C++ `RimeWithHRime.cpp` 里的 `LoadHRimeUIStyle` / `_UpdateUIStyleColor`
//! 里设置程序和服务端都要用的那部分：字体、布局参数、配色。配色走
//! `hrime_core::color::load_scheme_colors` 的回退链；schema 级覆盖暂未迁移。

use hrime_core::color;
use hrime_core::config::StyleConfig;
use hrime_core::paths;
use hrime_ipc::model::{
    AntiAliasMode, HoverType, LayoutAlignType, LayoutType, PreeditType, UIStyle,
};

/// 系统是否处于深色模式（`AppsUseLightTheme == 0`）。
pub fn is_user_dark_mode() -> bool {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize")
        .ok()
        .and_then(|key| key.get_value::<u32, _>("AppsUseLightTheme").ok())
        .map(|value| value == 0)
        .unwrap_or(false)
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

/// 配置里的布尔值，`get_string` 会把 YAML 布尔转成 "true"/"false"。
fn get_bool(cfg: &StyleConfig, key: &str, default: bool) -> bool {
    match cfg.get_string(key).as_deref() {
        Some("true") => true,
        Some("false") => false,
        _ => default,
    }
}

fn get_int(cfg: &StyleConfig, key: &str, default: i32) -> i32 {
    cfg.get_int(key).map(|value| value as i32).unwrap_or(default)
}

fn get_abs(cfg: &StyleConfig, key: &str, default: i32) -> i32 {
    get_int(cfg, key, default).abs()
}

/// 由配置生成完整 `UIStyle`，字段默认值与 C++ `UIStyle()` 一致。
pub fn load_style(cfg: &StyleConfig, dark: bool) -> UIStyle {
    let mut style = UIStyle::default();

    style.font_face = cfg.get_string("style/font_face").unwrap_or_default();
    style.label_font_face = cfg.get_string("style/label_font_face").unwrap_or_default();
    style.comment_font_face = cfg.get_string("style/comment_font_face").unwrap_or_default();
    style.font_point = get_int(cfg, "style/font_point", style.font_point);
    style.label_font_point = get_int(cfg, "style/label_font_point", style.font_point);
    style.comment_font_point = get_int(cfg, "style/comment_font_point", style.font_point);
    style.candidate_abbreviate_length =
        get_int(cfg, "style/candidate_abbreviate_length", 0);

    style.inline_preedit = get_bool(cfg, "style/inline_preedit", false);
    style.auto_pair = get_bool(cfg, "style/auto_pair", false);
    style.show_comment = get_bool(cfg, "style/show_comment", false);
    style.display_tray_icon = get_bool(cfg, "style/display_tray_icon", false);
    style.ascii_tip_follow_cursor = get_bool(cfg, "style/ascii_tip_follow_cursor", false);
    style.paging_on_scroll = get_bool(cfg, "style/paging_on_scroll", false);
    style.enhanced_position = get_bool(cfg, "style/enhanced_position", false);
    style.click_to_capture = get_bool(cfg, "style/click_to_capture", false);
    style.vertical_auto_reverse = get_bool(cfg, "style/vertical_auto_reverse", false);
    style.vertical_text_left_to_right =
        get_bool(cfg, "style/vertical_text_left_to_right", false);
    style.vertical_text_with_wrap = get_bool(cfg, "style/vertical_text_with_wrap", false);
    style.vertical_right_to_left = get_bool(cfg, "style/vertical_right_to_left", false);

    style.preedit_type = match cfg.get_string("style/preedit_type").as_deref() {
        Some("preview") => PreeditType::PREVIEW,
        Some("preview_all") => PreeditType::PREVIEW_ALL,
        _ => PreeditType::COMPOSITION,
    };
    style.antialias_mode = match cfg.get_string("style/antialias_mode").as_deref() {
        Some("cleartype") => AntiAliasMode::CLEARTYPE,
        Some("grayscale") => AntiAliasMode::GRAYSCALE,
        Some("aliased") => AntiAliasMode::ALIASED,
        _ => AntiAliasMode::DEFAULT,
    };
    style.hover_type = match cfg.get_string("style/hover_type").as_deref() {
        Some("semi_hilite") => HoverType::SEMI_HILITE,
        Some("hilite") => HoverType::HILITE,
        _ => HoverType::NONE,
    };
    style.align_type = match cfg.get_string("style/layout/align_type").as_deref() {
        Some("center") => LayoutAlignType::ALIGN_CENTER,
        Some("top") => LayoutAlignType::ALIGN_TOP,
        _ => LayoutAlignType::ALIGN_BOTTOM,
    };

    style.label_text_format = cfg
        .get_string("style/label_format")
        .unwrap_or_else(|| "%s.".to_string());
    style.mark_text = cfg.get_string("style/mark_text").unwrap_or_default();

    // 布局方向：优先看 style/layout/type，否则按 horizontal / vertical_text /
    // fullscreen 三个布尔组合，与 C++ LoadHRimeUIStyle 的规则一致。
    let layout_name = cfg.get_string("style/layout/type");
    style.layout_type = match layout_name.as_deref() {
        Some("horizontal") => LayoutType::LAYOUT_HORIZONTAL,
        Some("vertical_text") => LayoutType::LAYOUT_VERTICAL_TEXT,
        Some("vertical") => LayoutType::LAYOUT_VERTICAL,
        _ => {
            let horizontal = get_bool(cfg, "style/horizontal", false);
            let vertical_text = get_bool(cfg, "style/vertical_text", false);
            let fullscreen = get_bool(cfg, "style/fullscreen", false);
            match (horizontal, vertical_text, fullscreen) {
                (true, _, true) => LayoutType::LAYOUT_HORIZONTAL_FULLSCREEN,
                (_, true, true) => LayoutType::LAYOUT_VERTICAL_TEXT_FULLSCREEN,
                (_, _, true) => LayoutType::LAYOUT_VERTICAL_FULLSCREEN,
                (true, _, false) => LayoutType::LAYOUT_HORIZONTAL,
                (_, true, false) => LayoutType::LAYOUT_VERTICAL_TEXT,
                _ => LayoutType::LAYOUT_VERTICAL,
            }
        }
    };

    style.min_width = get_abs(cfg, "style/layout/min_width", 0);
    style.max_width = get_abs(cfg, "style/layout/max_width", 0);
    style.min_height = get_abs(cfg, "style/layout/min_height", 0);
    style.max_height = get_abs(cfg, "style/layout/max_height", 0);
    style.border = get_abs(cfg, "style/layout/border", 0);
    style.margin_x = get_int(cfg, "style/layout/margin_x", 0);
    style.margin_y = get_int(cfg, "style/layout/margin_y", 0);
    style.spacing = get_abs(cfg, "style/layout/spacing", 0);
    style.candidate_spacing = get_abs(cfg, "style/layout/candidate_spacing", 0);
    style.hilite_spacing = get_abs(cfg, "style/layout/hilite_spacing", 0);
    style.hilite_padding_x = get_abs(cfg, "style/layout/hilite_padding_x", 0);
    style.hilite_padding_y = get_abs(cfg, "style/layout/hilite_padding_y", 0);
    style.shadow_radius = get_abs(cfg, "style/layout/shadow_radius", 0);
    style.shadow_offset_x = get_int(cfg, "style/layout/shadow_offset_x", 0);
    style.shadow_offset_y = get_int(cfg, "style/layout/shadow_offset_y", 0);
    style.round_corner = get_abs(cfg, "style/layout/corner_radius", 0);
    style.round_corner_ex = style.round_corner;
    style.baseline = get_abs(cfg, "style/layout/baseline", 0);
    style.linespacing = get_abs(cfg, "style/layout/linespacing", 0);

    // 配色：缺键走与 C++ 相同的回退链。
    let scheme = current_scheme(cfg, dark);
    let colors = color::load_scheme_colors(cfg, &scheme);
    style.back_color = colors.back as i32;
    style.shadow_color = colors.shadow as i32;
    style.text_color = colors.text as i32;
    style.candidate_text_color = colors.candidate_text as i32;
    style.candidate_back_color = colors.candidate_back as i32;
    style.candidate_shadow_color = colors.shadow as i32;
    style.candidate_border_color = colors.border as i32;
    style.label_text_color = colors.label as i32;
    style.comment_text_color = colors.comment as i32;
    style.border_color = colors.border as i32;
    style.hilited_text_color = colors.hilited_text as i32;
    style.hilited_back_color = colors.hilited_back as i32;
    style.hilited_shadow_color = colors.shadow as i32;
    style.hilited_candidate_text_color = colors.hilited_candidate_text as i32;
    style.hilited_candidate_back_color = colors.hilited_candidate_back as i32;
    style.hilited_candidate_shadow_color = colors.shadow as i32;
    style.hilited_candidate_border_color = colors.border as i32;
    style.hilited_label_text_color = colors.hilited_label as i32;
    style.hilited_comment_text_color = colors.comment as i32;
    style.hilited_mark_color = colors.hilited_mark as i32;

    style
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config_from(text: &str) -> StyleConfig {
        let dir = std::env::temp_dir().join("hrime-server-style-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("hrime.yaml");
        std::fs::write(&path, text).unwrap();
        StyleConfig::load(Some(path.as_path()), None)
    }

    #[test]
    fn reads_layout_and_scheme() {
        let cfg = config_from(
            "style:
  font_face: 'Microsoft YaHei'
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
        assert_eq!(style.font_face, "Microsoft YaHei");
        assert_eq!(style.font_point, 14);
        assert_eq!(style.label_font_point, 14);
        assert!(style.inline_preedit);
        assert_eq!(style.layout_type, LayoutType::LAYOUT_HORIZONTAL);
        assert_eq!(style.align_type, LayoutAlignType::ALIGN_CENTER);
        assert_eq!(style.margin_x, 16);
        assert_eq!(style.spacing, 10);
        assert_eq!(style.round_corner, 10);
        assert_eq!(style.back_color as u32, 0xffff_ffff);
        assert_eq!(style.label_text_format, "%s.");
    }
}
