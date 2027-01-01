//! rime 配色值的解析与配色回退，行为对齐 `include/HRimeStyleColor.h` 与

/// 把配置里的颜色文本解析成 ABGR。`format` 是方案里的 `color_format`：
/// `"abgr"`（默认）/ `"argb"` / `"rgba"`。
pub fn parse_color(text: &str, format: &str) -> Option<u32> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let (digits, hexadecimal) = if let Some(rest) = text.strip_prefix('#') {
        (rest, true)
    } else if let Some(rest) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        (rest, true)
    } else {
        (text, false)
    };
    if digits.is_empty() {
        return None;
    }

    let mut value: u32;
    if hexadecimal {
        if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let expanded: String = match digits.len() {
            3 | 4 => digits.chars().flat_map(|c| [c, c]).collect(),
            6 | 8 => digits.to_string(),
            _ => return None,
        };
        value = u32::from_str_radix(&expanded, 16).ok()?;
        if expanded.len() == 6 {
            // 短写不带 alpha：abgr/argb 补成不透明，rgba 把 alpha 放最低字节。
            if format == "rgba" {
                value = (value << 8) | 0xff;
            } else {
                value |= 0xff00_0000;
            }
        }
    } else {
        if !digits.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        value = digits.parse::<u32>().ok()?;
    }

    let abgr = match format {
        "argb" => {
            (value & 0xff00_0000)
                | ((value & 0xff) << 16)
                | (value & 0xff00)
                | ((value >> 16) & 0xff)
        }
        "rgba" => {
            ((value & 0xff) << 24)
                | ((value & 0xff00_0000) >> 24)
                | ((value & 0x00ff_0000) >> 8)
                | ((value & 0x0000_ff00) << 8)
        }
        _ => value,
    };
    Some(abgr)
}

/// 前景色叠在背景色上，返回 ABGR。与 C++ `blend_colors` 同算法。
pub fn blend_colors(fg: u32, bg: u32) -> u32 {
    let fa = ((fg >> 24) & 0xff) as f32 / 255.0;
    let ba = ((bg >> 24) & 0xff) as f32 / 255.0;
    let ra = fa + (1.0 - fa) * ba;
    if ra <= 1e-6 {
        return bg;
    }
    let mix = |fc: u32, bc: u32| -> u32 {
        let value = ((fc as f32) * fa + (bc as f32) * ba * (1.0 - fa)) / ra;
        value.round().clamp(0.0, 255.0) as u32
    };
    let r = mix(fg & 0xff, bg & 0xff);
    let g = mix((fg >> 8) & 0xff, (bg >> 8) & 0xff);
    let b = mix((fg >> 16) & 0xff, (bg >> 16) & 0xff);
    let a = (ra * 255.0).round().clamp(0.0, 255.0) as u32;
    (a << 24) | (b << 16) | (g << 8) | r
}

/// 候选窗预览用到的一组颜色（全部 ABGR）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SchemeColors {
    pub back: u32,
    pub shadow: u32,
    pub text: u32,
    pub candidate_text: u32,
    pub candidate_back: u32,
    pub candidate_shadow: u32,
    pub candidate_border: u32,
    pub border: u32,
    pub hilited_text: u32,
    pub hilited_back: u32,
    pub hilited_shadow: u32,
    pub hilited_candidate_text: u32,
    pub hilited_candidate_back: u32,
    pub hilited_candidate_shadow: u32,
    pub hilited_candidate_border: u32,
    pub label: u32,
    pub hilited_label: u32,
    pub comment: u32,
    pub hilited_comment: u32,
    pub hilited_mark: u32,
    pub prevpage: u32,
    pub nextpage: u32,
}

impl Default for SchemeColors {
    fn default() -> Self {
        Self {
            back: 0xffff_ffff,
            shadow: 0,
            text: 0xff00_0000,
            candidate_text: 0xff00_0000,
            candidate_back: 0,
            candidate_shadow: 0,
            candidate_border: 0,
            border: 0xff00_0000,
            hilited_text: 0xff00_0000,
            hilited_back: 0xffff_ffff,
            hilited_shadow: 0,
            hilited_candidate_text: 0xff00_0000,
            hilited_candidate_back: 0xffff_ffff,
            hilited_candidate_shadow: 0,
            hilited_candidate_border: 0,
            label: 0xff00_0000,
            hilited_label: 0xff00_0000,
            comment: 0xff00_0000,
            hilited_comment: 0xff00_0000,
            hilited_mark: 0xff00_0000,
            prevpage: 0,
            nextpage: 0,
        }
    }
}

/// 按 `RimeWithHRime.cpp` 里的顺序读一个配色方案，缺的键走回退链。
pub fn load_scheme_colors(cfg: &crate::config::StyleConfig, scheme: &str) -> SchemeColors {
    load_scheme_colors_with(scheme, &|key| cfg.get_hex_text(key))
}

/// 同 [`load_scheme_colors`]，但取值来源由 `get` 提供（schema 配置里的
/// `preset_color_schemes/<scheme>/<key>` 也用这套回退链）。
pub fn load_scheme_colors_with<F>(scheme: &str, get: &F) -> SchemeColors
where
    F: Fn(&str) -> Option<String> + ?Sized,
{
    // 旧配置里引用的 `win11light`/`win11dark`/`default`/`panda` 归一到 `hrime`/`hrime_dark`；
    // 若用户自己定义了同名 `win11light` 配色（新表里没有 canonical 同名项时）则尊重原前缀。
    let canonical = crate::config::canonical_scheme_id(scheme);
    let canonical_prefix = format!("preset_color_schemes/{canonical}");
    let raw_prefix = format!("preset_color_schemes/{scheme}");
    let prefix = if canonical != scheme
        && get(&format!("{canonical_prefix}/name")).is_none()
        && get(&format!("{canonical_prefix}/back_color")).is_none()
    {
        raw_prefix
    } else {
        canonical_prefix
    };
    let format = get(&format!("{prefix}/color_format")).unwrap_or_else(|| "abgr".to_string());
    let raw = |key: &str| -> Option<u32> {
        let text = get(&format!("{prefix}/{key}"))?;
        parse_color(&text, &format)
    };

    let back = raw("back_color").unwrap_or(0xffff_ffff);
    let shadow = raw("shadow_color").unwrap_or(0);
    let text = raw("text_color").unwrap_or(0xff00_0000);
    let candidate_text = raw("candidate_text_color").unwrap_or(text);
    let candidate_back = raw("candidate_back_color").unwrap_or(0);
    let border = raw("border_color").unwrap_or(text);
    let hilited_text = raw("hilited_text_color").unwrap_or(text);
    let hilited_back = raw("hilited_back_color").unwrap_or(back);
    let hilited_candidate_text =
        raw("hilited_candidate_text_color").unwrap_or(hilited_text);
    let hilited_candidate_back =
        raw("hilited_candidate_back_color").unwrap_or(hilited_back);
    let label = raw("label_color")
        .unwrap_or_else(|| blend_colors(candidate_text, candidate_back));
    let hilited_label = raw("hilited_label_color")
        .unwrap_or_else(|| blend_colors(hilited_candidate_text, hilited_candidate_back));
    let comment = raw("comment_text_color").unwrap_or(label);
    let hilited_comment = raw("hilited_comment_text_color").unwrap_or(hilited_label);
    let hilited_mark = raw("hilited_mark_color").unwrap_or(0);

    SchemeColors {
        back,
        shadow,
        text,
        candidate_text,
        candidate_back,
        candidate_shadow: raw("candidate_shadow_color").unwrap_or(0),
        candidate_border: raw("candidate_border_color").unwrap_or(0),
        border,
        hilited_text,
        hilited_back,
        hilited_shadow: raw("hilited_shadow_color").unwrap_or(0),
        hilited_candidate_text,
        hilited_candidate_back,
        hilited_candidate_shadow: raw("hilited_candidate_shadow_color").unwrap_or(0),
        hilited_candidate_border: raw("hilited_candidate_border_color").unwrap_or(0),
        label,
        hilited_label,
        comment,
        hilited_comment,
        hilited_mark,
        prevpage: raw("prevpage_color").unwrap_or(0),
        nextpage: raw("nextpage_color").unwrap_or(0),
    }
}

#[cfg(test)]
mod tests {
    use super::{blend_colors, load_scheme_colors_with, parse_color};

    #[test]
    fn parses_abgr_hex_forms() {
        // ABGR：0x00ff0000 = B=ff -> 蓝
        assert_eq!(parse_color("0xff0000", "abgr"), Some(0xffff_0000));
        assert_eq!(parse_color("#ff0000", "abgr"), Some(0xffff_0000));
        assert_eq!(parse_color("0x191919", "abgr"), Some(0xff19_1919));
        assert_eq!(parse_color("0x009e5a00", "abgr"), Some(0x009e_5a00));
        // 3 位 / 4 位缩写
        assert_eq!(parse_color("#abc", "abgr"), Some(0xffaa_bbcc));
        assert_eq!(parse_color("#8abc", "abgr"), Some(0x88aa_bbcc));
    }

    #[test]
    fn converts_argb_and_rgba_to_abgr() {
        // ARGB #ff0000 (补 FF alpha) = ARGB 0xffff0000 -> ABGR 0xff0000ff
        assert_eq!(parse_color("#ff0000", "argb"), Some(0xff00_00ff));
        // RGBA #ff0000 = RGBA ff0000ff -> ABGR 0xff0000ff
        assert_eq!(parse_color("#ff0000", "rgba"), Some(0xff00_00ff));
    }

    #[test]
    fn decimal_and_invalid_inputs() {
        assert_eq!(parse_color("16777215", "abgr"), Some(0x00ff_ffff));
        assert_eq!(parse_color("", "abgr"), None);
        assert_eq!(parse_color("xyz", "abgr"), None);
        assert_eq!(parse_color("#12", "abgr"), None);
        assert_eq!(parse_color("0xzzzzzz", "abgr"), None);
    }

    #[test]
    fn blends_alpha_like_cpp() {
        // 全透明前景等于背景
        assert_eq!(blend_colors(0x00ff_0000, 0x8011_2233), 0x8011_2233);
        // 不透明前景就是前景
        assert_eq!(blend_colors(0xffaa_bbcc, 0x8011_2233), 0xffaa_bbcc);
        // 半透明黑色叠白色 -> 中灰、不透明
        let mixed = blend_colors(0x8000_0000, 0xffff_ffff);
        assert_eq!(mixed >> 24, 0xff);
        let r = mixed & 0xff;
        assert!((0x7f..=0x81).contains(&r));
    }

    #[test]
    fn scheme_fallbacks_cover_every_key() {
        let get = |key: &str| -> Option<String> {
            match key {
                "preset_color_schemes/x/back_color" => Some("0x101010".to_string()),
                "preset_color_schemes/x/text_color" => Some("0xeeeeee".to_string()),
                "preset_color_schemes/x/hilited_mark_color" => Some("0xc06700".to_string()),
                _ => None,
            }
        };
        let colors = load_scheme_colors_with("x", &get);
        assert_eq!(colors.back, 0xff10_1010);
        assert_eq!(colors.text, 0xffee_eeee);
        assert_eq!(colors.border, colors.text);
        assert_eq!(colors.candidate_text, colors.text);
        assert_eq!(colors.hilited_back, colors.back);
        assert_eq!(colors.hilited_candidate_text, colors.hilited_text);
        assert_eq!(colors.hilited_candidate_back, colors.hilited_back);
        assert_eq!(colors.comment, colors.label);
        assert_eq!(colors.hilited_comment, colors.hilited_label);
        assert_eq!(colors.hilited_mark, 0xffc0_6700);
        assert_eq!(colors.candidate_shadow, 0);
        assert_eq!(colors.prevpage, 0);
        assert_eq!(colors.nextpage, 0);
    }

    #[test]
    fn legacy_scheme_name_resolves_canonical_colors() {
        let get = |key: &str| -> Option<String> {
            match key {
                "preset_color_schemes/hrime/back_color" => Some("0x101010".to_string()),
                "preset_color_schemes/hrime/name" => Some("HRime".to_string()),
                _ => None,
            }
        };
        assert_eq!(load_scheme_colors_with("win11light", &get).back, 0xff10_1010);
        assert_eq!(load_scheme_colors_with("default", &get).back, 0xff10_1010);
        assert_eq!(load_scheme_colors_with("panda", &get).back, 0xff10_1010);
        let custom = |key: &str| -> Option<String> {
            match key {
                "preset_color_schemes/win11light/back_color" => Some("0x202020".to_string()),
                "preset_color_schemes/win11light/name" => Some("Custom Win11".to_string()),
                _ => None,
            }
        };
        assert_eq!(load_scheme_colors_with("win11light", &custom).back, 0xff20_2020);
    }
}
