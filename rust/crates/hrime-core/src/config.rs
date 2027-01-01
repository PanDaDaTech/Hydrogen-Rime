//! 生效样式配置：读 `hrime.yaml` 基础配置，再把用户 `hrime.custom.yaml`

use std::path::Path;

use yaml_rust2::yaml::Hash;
use yaml_rust2::{Yaml, YamlLoader};

/// 明暗模式，和 `UIStyleSettings::ColorMode` 一致：
/// 用 `color_scheme` + `color_scheme_dark` 两个已有关键字表达，不新增配置项。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ColorMode {
    FollowSystem,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColorScheme {
    pub id: String,
    pub name: String,
}

/// 合并后的配置树（只读；写盘走 [`crate::custom_yaml`] 的行级修补）。
#[derive(Clone, Debug)]
pub struct StyleConfig {
    root: Yaml,
}

impl StyleConfig {
    /// 基础配置 / 用户配置任一文件缺失都按空处理，不报错。
    pub fn load(base_file: Option<&Path>, custom_file: Option<&Path>) -> Self {
        let mut root = base_file
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| parse_first_document(&text))
            .unwrap_or_else(empty_document);
        if let Some(text) = custom_file.and_then(|path| std::fs::read_to_string(path).ok()) {
            apply_custom(&mut root, &text);
        }
        Self { root }
    }

    /// 从空配置起步（测试或找不到基础配置时用）。
    pub fn empty() -> Self {
        Self {
            root: empty_document(),
        }
    }

    pub(crate) fn get(&self, path: &str) -> Option<&Yaml> {
        let mut node = &self.root;
        for part in path.split('/') {
            let map = node.as_hash()?;
            node = map.get(&Yaml::String(part.to_string()))?;
        }
        Some(node)
    }

    pub fn get_string(&self, path: &str) -> Option<String> {
        match self.get(path)? {
            Yaml::String(text) => Some(text.clone()),
            Yaml::Integer(value) => Some(value.to_string()),
            Yaml::Boolean(value) => Some(value.to_string()),
            _ => None,
        }
    }

    /// 读配色这类十六进制字段的文本。YAML 会把 `0xRRGGBB` 解析成整数，
    /// 直接 `get_string` 只剩十进制文本，`ParseColorValue` 会当成十进制、
    /// 丢掉 6 位写法隐含的不透明 alpha；这里把整数还原成 `0x...` 形式，
    /// 与 librime 把标量按原文当字符串给的语义保持一致。
    pub fn get_hex_text(&self, path: &str) -> Option<String> {
        match self.get(path)? {
            Yaml::Integer(value) => Some(format!("0x{:x}", value)),
            Yaml::String(text) => Some(text.clone()),
            Yaml::Boolean(value) => Some(value.to_string()),
            _ => None,
        }
    }

    pub fn get_int(&self, path: &str) -> Option<i64> {
        match self.get(path)? {
            Yaml::Integer(value) => Some(*value),
            Yaml::String(text) => text.trim().parse().ok(),
            _ => None,
        }
    }

    /// `preset_color_schemes` 里的配色，顺序与基础配置一致；缺 `name` 的跳过。
    pub fn color_schemes(&self) -> Vec<ColorScheme> {
        let Some(map) = self.get("preset_color_schemes").and_then(Yaml::as_hash) else {
            return Vec::new();
        };
        let mut schemes = Vec::new();
        for (key, value) in map {
            let Some(id) = key.as_str() else { continue };
            let Some(name) = value["name"].as_str() else {
                continue;
            };
            schemes.push(ColorScheme {
                id: id.to_string(),
                name: name.to_string(),
            });
        }
        schemes
    }

    pub fn color_scheme(&self) -> String {
        let raw = self
            .get_string("style/color_scheme")
            .unwrap_or_else(|| DEFAULT_LIGHT_SCHEME.to_string());
        canonical_scheme_id(&raw).to_string()
    }

    pub fn dark_color_scheme(&self) -> String {
        self.get_string("style/color_scheme_dark")
            .map(|raw| canonical_scheme_id(&raw).to_string())
            .unwrap_or_default()
    }

    /// `app_options/<exe>/<option>` 布尔项：返回（小写 exe 名、option、值）。
    pub fn app_options(&self) -> Vec<(String, String, bool)> {
        let Some(map) = self.get("app_options").and_then(Yaml::as_hash) else {
            return Vec::new();
        };
        let mut list = Vec::new();
        for (app, options) in map {
            let Some(app_name) = app.as_str() else { continue };
            let Some(options) = options.as_hash() else {
                continue;
            };
            for (option, value) in options {
                let (Some(option), Yaml::Boolean(value)) = (option.as_str(), value) else {
                    continue;
                };
                list.push((app_name.to_ascii_lowercase(), option.to_string(), *value));
            }
        }
        list.sort();
        list
    }

    /// 有 `color_scheme_dark` 就是「跟随系统」，否则按 `color_scheme`
    /// 是否为深色方案判深 / 浅。
    pub fn color_mode(&self) -> ColorMode {
        if !self.dark_color_scheme().is_empty() {
            return ColorMode::FollowSystem;
        }
        let scheme = self.color_scheme();
        if scheme == DEFAULT_DARK_SCHEME || scheme.ends_with("_dark") {
            ColorMode::Dark
        } else {
            ColorMode::Light
        }
    }
}

pub const DEFAULT_LIGHT_SCHEME: &str = "hrime";
pub const DEFAULT_DARK_SCHEME: &str = "hrime_dark";

/// 旧版默认配色 id（Win11 主题的 `win11light`/`win11dark`/`default`/`default_dark`
/// 与轻韵测试期的 `panda`/`panda_dark`）统一归一到 HRime 主题，
/// 已写在用户 `hrime.custom.yaml` 里的旧引用平滑过渡为默认 HRime 主题。
pub fn canonical_scheme_id(id: &str) -> &str {
    match id {
        "win11light" | "default" | "panda" => DEFAULT_LIGHT_SCHEME,
        "win11dark" | "default_dark" | "panda_dark" => DEFAULT_DARK_SCHEME,
        other => other,
    }
}

fn empty_document() -> Yaml {
    Yaml::Hash(Hash::new())
}

/// 把 8 位十六进制颜色（如 `0x009e5a00`）先变成带引号的字符串再交给 YAML
/// 解析：否则 yaml-rust 会把它当整数，前导零被吃掉，`0x009e5a00` 变成
/// `0x9e5a00`，后续按 6 位颜色补成不透明，透明的边框就被画成实心蓝边。
fn quote_long_hex_numbers(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len() + 16);
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'0'
            && i + 10 <= bytes.len()
            && (bytes[i + 1] == b'x' || bytes[i + 1] == b'X')
            && bytes[i + 2..i + 10]
                .iter()
                .all(|byte| byte.is_ascii_hexdigit())
            && (i + 10 == bytes.len()
                || (!bytes[i + 10].is_ascii_hexdigit()
                    && bytes[i + 10] != b'\''
                    && bytes[i + 10] != b'"'))
            && (i == 0
                || (!(bytes[i - 1].is_ascii_alphanumeric()
                    || bytes[i - 1] == b'_'
                    || bytes[i - 1] == b'\''
                    || bytes[i - 1] == b'"')))
        {
            out.push('"');
            out.push_str(&text[i..i + 10]);
            out.push('"');
            i += 10;
            continue;
        }
        let Some(ch) = text[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

pub(crate) fn parse_first_document(text: &str) -> Option<Yaml> {
    let stem = text.strip_prefix('\u{feff}').unwrap_or(text);
    let stem = quote_long_hex_numbers(stem);
    let docs = YamlLoader::load_from_str(&stem).ok()?;
    docs.into_iter().next()
}

fn apply_custom(root: &mut Yaml, text: &str) {
    let Some(doc) = parse_first_document(text) else {
        return;
    };
    let patch = doc["patch"].clone();
    let Some(map) = patch.as_hash() else {
        return;
    };
    for (key, value) in map {
        let Some(path) = key.as_str() else { continue };
        let parts: Vec<&str> = path.split('/').collect();
        set_path(root, &parts, value.clone());
    }
}

fn set_path(node: &mut Yaml, parts: &[&str], value: Yaml) {
    let Some((head, rest)) = parts.split_first() else {
        *node = value;
        return;
    };
    if !matches!(node, Yaml::Hash(_)) {
        *node = empty_document();
    }
    let Yaml::Hash(map) = node else { return };
    let key = Yaml::String((*head).to_string());
    if rest.is_empty() {
        map.insert(key, value);
        return;
    }
    if !map.contains_key(&key) {
        map.insert(key.clone(), empty_document());
    }
    if let Some(child) = map.get_mut(&key) {
        set_path(child, rest, value);
    }
}

#[cfg(test)]
mod tests {
    use super::{ColorMode, StyleConfig};

    const BASE: &str = r#"
style:
  color_scheme: hrime
  color_scheme_dark: hrime_dark
  layout:
    corner_radius: 10
    shadow_radius: 8
preset_color_schemes:
  hrime:
    name: "HRime"
  hrime_dark:
    name: "HRime Dark"
  custom:
    name: "自定义"
"#;

    fn load(tag: &str, base: &str, custom: Option<&str>) -> StyleConfig {
        let dir = std::env::temp_dir().join("hrime-core-config-test").join(tag);
        std::fs::create_dir_all(&dir).unwrap();
        let base_path = dir.join("base.yaml");
        std::fs::write(&base_path, base).unwrap();
        let custom_path = dir.join("custom.yaml");
        let custom_arg = match custom {
            Some(text) => {
                std::fs::write(&custom_path, text).unwrap();
                Some(custom_path.as_path())
            }
            None => None,
        };
        StyleConfig::load(Some(base_path.as_path()), custom_arg)
    }

    #[test]
    fn reads_base_values() {
        let cfg = load("base", BASE, None);
        assert_eq!(cfg.color_scheme(), "hrime");
        assert_eq!(cfg.dark_color_scheme(), "hrime_dark");
        assert_eq!(cfg.color_mode(), ColorMode::FollowSystem);
        assert_eq!(cfg.get_int("style/layout/corner_radius"), Some(10));
        assert_eq!(cfg.get_int("style/layout/shadow_radius"), Some(8));
        let schemes = cfg.color_schemes();
        assert_eq!(schemes.len(), 3);
        assert_eq!(schemes[0].id, "hrime");
        assert_eq!(schemes[0].name, "HRime");
    }

    #[test]
    fn legacy_win11_and_panda_ids_map_to_hrime_theme_and_dark_mode() {
        let custom = "patch:\n  style/color_scheme: win11dark\n  style/color_scheme_dark: win11dark\n";
        let cfg = load("legacy", BASE, Some(custom));
        assert_eq!(cfg.color_scheme(), "hrime_dark");
        assert_eq!(cfg.dark_color_scheme(), "hrime_dark");
        assert_eq!(cfg.color_mode(), ColorMode::FollowSystem);

        let legacy_light = "patch:\n  style/color_scheme: default\n  style/color_scheme_dark: panda_dark\n";
        let cfg_light = load("legacy-light", BASE, Some(legacy_light));
        assert_eq!(cfg_light.color_scheme(), "hrime");
        assert_eq!(cfg_light.dark_color_scheme(), "hrime_dark");

        let panda_light = "patch:\n  style/color_scheme: panda\n  style/color_scheme_dark: default\n";
        let cfg_panda = load("legacy-panda", BASE, Some(panda_light));
        assert_eq!(cfg_panda.color_scheme(), "hrime");
        assert_eq!(cfg_panda.dark_color_scheme(), "hrime");

        let custom_dark = "patch:\n  style/color_scheme: win11dark\n  style/color_scheme_dark: null\n";
        let cfg = load("legacy-dark", BASE, Some(custom_dark));
        assert_eq!(cfg.color_mode(), ColorMode::Dark);
        let custom_hrime_dark = "patch:\n  style/color_scheme: hrime_dark\n  style/color_scheme_dark: null\n";
        let cfg = load("hrime-dark", BASE, Some(custom_hrime_dark));
        assert_eq!(cfg.color_mode(), ColorMode::Dark);
    }

    #[test]
    fn patch_overrides_base() {
        let custom = "patch:\n  style/color_scheme: custom\n  style/color_scheme_dark: null\n  style/layout/corner_radius: 16\n";
        let cfg = load("patch", BASE, Some(custom));
        assert_eq!(cfg.color_scheme(), "custom");
        assert_eq!(cfg.dark_color_scheme(), "");
        assert_eq!(cfg.color_mode(), ColorMode::Light);
        assert_eq!(cfg.get_int("style/layout/corner_radius"), Some(16));
        assert_eq!(cfg.get_int("style/layout/shadow_radius"), Some(8));
    }

    #[test]
    fn missing_base_falls_back_to_defaults() {
        let cfg = StyleConfig::empty();
        assert_eq!(cfg.color_scheme(), "hrime");
        assert_eq!(cfg.color_mode(), ColorMode::Light);
        assert!(cfg.color_schemes().is_empty());
        assert_eq!(cfg.get_int("style/layout/corner_radius"), None);
    }

    #[test]
    fn hex_text_restores_integer_colors() {
        let cfg = load(
            "hex",
            "preset_color_schemes:\n  light:\n    back_color: 0xffffff\n    shadow_color: '0x20000000'\n",
            None,
        );
        assert_eq!(
            cfg.get_hex_text("preset_color_schemes/light/back_color")
                .as_deref(),
            Some("0xffffff")
        );
        assert_eq!(
            cfg.get_hex_text("preset_color_schemes/light/shadow_color")
                .as_deref(),
            Some("0x20000000")
        );
        assert_eq!(cfg.get_hex_text("preset_color_schemes/light/missing"), None);
    }

    #[test]
    fn hex_text_keeps_leading_zero_alpha() {
        let cfg = load(
            "hex-alpha",
            "preset_color_schemes:\n  light:\n    border_color: 0x009e5a00\n    back_color: 0xf9f9f9\n",
            None,
        );
        assert_eq!(
            cfg.get_hex_text("preset_color_schemes/light/border_color")
                .as_deref(),
            Some("0x009e5a00")
        );
        assert_eq!(
            cfg.get_hex_text("preset_color_schemes/light/back_color")
                .as_deref(),
            Some("0xf9f9f9")
        );
    }
}
