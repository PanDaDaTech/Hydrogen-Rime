//! 样式配置键表：对应 C++ 的 `include/HRimeStyleKeys.h` 里除配色方案外的键。
//!
//! 外观页单独管配色、圆角、阴影、字体；这里的键按「输入 / 候选窗 / 更多选项」
//! 三页分组展示。值统一用字符串表示，方便与 patch 里的文本直接对照。

use crate::config::StyleConfig;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StylePage {
    Input,
    Candidate,
    Advanced,
}

#[derive(Clone, Copy)]
pub struct Choice {
    pub value: &'static str,
    pub label: &'static str,
}

#[derive(Clone, Copy)]
pub enum ValueKind {
    Bool,
    Enum(&'static [Choice]),
    Int { min: i64, max: i64 },
    Text,
}

pub struct StyleKey {
    pub key: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    pub page: StylePage,
    pub kind: ValueKind,
    /// 基础配置里缺这个键时用的显示值。
    pub default: &'static str,
}

const LAYOUT_TYPES: &[Choice] = &[
    Choice {
        value: "vertical",
        label: "竖直",
    },
    Choice {
        value: "horizontal",
        label: "水平",
    },
    Choice {
        value: "vertical_text",
        label: "竖排",
    },
];

const ALIGN_TYPES: &[Choice] = &[
    Choice {
        value: "top",
        label: "顶部",
    },
    Choice {
        value: "center",
        label: "居中",
    },
    Choice {
        value: "bottom",
        label: "底部",
    },
];

const PREEDIT_TYPES: &[Choice] = &[
    Choice {
        value: "composition",
        label: "编码",
    },
    Choice {
        value: "preview",
        label: "预览",
    },
    Choice {
        value: "preview_all",
        label: "预览全部",
    },
];

const HOVER_TYPES: &[Choice] = &[
    Choice {
        value: "none",
        label: "无",
    },
    Choice {
        value: "semi_hilite",
        label: "半高亮",
    },
    Choice {
        value: "hilite",
        label: "高亮",
    },
];

/// 顺序与 `HRimeStyleKeys.h` 一致（去掉配色方案两项）。
pub const STYLE_KEYS: &[StyleKey] = &[
    StyleKey {
        key: "style/layout/type",
        label: "布局方向",
        hint: "候选的排列方向",
        page: StylePage::Candidate,
        kind: ValueKind::Enum(LAYOUT_TYPES),
        default: "horizontal",
    },
    StyleKey {
        key: "style/layout/align_type",
        label: "对齐方式",
        hint: "候选窗相对光标的对齐位置",
        page: StylePage::Candidate,
        kind: ValueKind::Enum(ALIGN_TYPES),
        default: "center",
    },
    StyleKey {
        key: "style/preedit_type",
        label: "编码显示方式",
        hint: "编码怎么显示：只显示编码，或直接预览转换结果",
        page: StylePage::Input,
        kind: ValueKind::Enum(PREEDIT_TYPES),
        default: "composition",
    },
    StyleKey {
        key: "style/hover_type",
        label: "悬停效果",
        hint: "鼠标停在候选上时的效果",
        page: StylePage::Input,
        kind: ValueKind::Enum(HOVER_TYPES),
        default: "none",
    },
    StyleKey {
        key: "style/inline_preedit",
        label: "内联编码",
        hint: "编码直接显示在光标处，不再单开一行",
        page: StylePage::Input,
        kind: ValueKind::Bool,
        default: "true",
    },
    StyleKey {
        key: "style/auto_pair",
        label: "标点配对",
        hint: "打「（」自动补「）」，光标停在中间；再打「）」直接跳过",
        page: StylePage::Input,
        kind: ValueKind::Bool,
        default: "true",
    },
    StyleKey {
        key: "style/show_comment",
        label: "显示候选注释",
        hint: "在候选词后面显示注释（如拼音提示）",
        page: StylePage::Candidate,
        kind: ValueKind::Bool,
        default: "false",
    },
    StyleKey {
        key: "style/display_tray_icon",
        label: "显示托盘图标",
        hint: "在任务栏通知区域显示 HRime 图标",
        page: StylePage::Input,
        kind: ValueKind::Bool,
        default: "false",
    },
    StyleKey {
        key: "style/ascii_tip_follow_cursor",
        label: "英文提示跟随光标",
        hint: "英文状态提示跟着光标位置走",
        page: StylePage::Input,
        kind: ValueKind::Bool,
        default: "false",
    },
    StyleKey {
        key: "style/paging_on_scroll",
        label: "滚轮翻页",
        hint: "鼠标滚轮在候选窗上直接翻页",
        page: StylePage::Input,
        kind: ValueKind::Bool,
        default: "false",
    },
    StyleKey {
        key: "style/click_to_capture",
        label: "点击截屏",
        hint: "",
        page: StylePage::Input,
        kind: ValueKind::Bool,
        default: "false",
    },
    StyleKey {
        key: "style/enhanced_position",
        label: "增强定位",
        hint: "",
        page: StylePage::Advanced,
        kind: ValueKind::Bool,
        default: "false",
    },
    StyleKey {
        key: "style/candidate_abbreviate_length",
        label: "候选缩写长度",
        hint: "候选超过指定长度时缩写显示，0 表示不缩写",
        page: StylePage::Advanced,
        kind: ValueKind::Int { min: 0, max: 20 },
        default: "0",
    },
    StyleKey {
        key: "style/label_format",
        label: "序号格式",
        hint: "序号模板，%s 代表序号本身",
        page: StylePage::Advanced,
        kind: ValueKind::Text,
        default: "%s",
    },
    StyleKey {
        key: "style/mark_text",
        label: "标记文本",
        hint: "标记候选用的符号，留空表示不标记",
        page: StylePage::Advanced,
        kind: ValueKind::Text,
        default: "",
    },
    StyleKey {
        key: "style/layout/min_width",
        label: "最小宽度",
        hint: "",
        page: StylePage::Advanced,
        kind: ValueKind::Int { min: 0, max: 600 },
        default: "10",
    },
    StyleKey {
        key: "style/layout/max_width",
        label: "最大宽度",
        hint: "0 表示不限制",
        page: StylePage::Advanced,
        kind: ValueKind::Int { min: 0, max: 600 },
        default: "0",
    },
    StyleKey {
        key: "style/layout/min_height",
        label: "最小高度",
        hint: "",
        page: StylePage::Advanced,
        kind: ValueKind::Int { min: 0, max: 600 },
        default: "0",
    },
    StyleKey {
        key: "style/layout/max_height",
        label: "最大高度",
        hint: "0 表示不限制",
        page: StylePage::Advanced,
        kind: ValueKind::Int { min: 0, max: 600 },
        default: "0",
    },
];

pub fn find(key: &str) -> Option<&'static StyleKey> {
    STYLE_KEYS.iter().find(|item| item.key == key)
}

/// 读生效配置里某个键的显示值：
/// - 布尔：只有明确写 `true` / `false` 才算，否则回默认；
/// - 枚举：不认识的值回默认（与旧窗口 `LoadRowValue` 找不到就落到第 0 项不同，
///   这里显式按表里的默认值兜底，避免把 `horizontal: true` 这种旧写法误判）；
/// - 整数：解析后夹到控件范围内；
/// - 文本：配置里有这个键就原样显示（允许空串），没有才用默认。
pub fn read_display(cfg: &StyleConfig, item: &StyleKey) -> String {
    let raw = cfg.get_string(item.key);
    match item.kind {
        ValueKind::Bool => match raw.as_deref() {
            Some("true") => "true".to_string(),
            Some("false") => "false".to_string(),
            _ => item.default.to_string(),
        },
        ValueKind::Enum(choices) => match raw.as_deref() {
            Some(value) if choices.iter().any(|choice| choice.value == value) => {
                value.to_string()
            }
            _ => item.default.to_string(),
        },
        ValueKind::Int { min, max } => {
            let value = raw
                .as_deref()
                .and_then(|text| text.trim().parse::<i64>().ok())
                .or_else(|| item.default.parse::<i64>().ok())
                .unwrap_or(min);
            value.clamp(min, max).to_string()
        }
        ValueKind::Text => raw.unwrap_or_else(|| item.default.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::{STYLE_KEYS, StylePage, ValueKind, find, read_display};
    use crate::config::StyleConfig;

    const BASE: &str = r#"
style:
  inline_preedit: false
  preedit_type: preview
  hover_type: bogus
  candidate_abbreviate_length: 99
  label_format: "[%s]"
  mark_text: ""
  layout:
    type: vertical_text
    min_width: 20
"#;

    fn load(tag: &str, text: &str) -> StyleConfig {
        let dir = std::env::temp_dir()
            .join("hrime-core-style-test")
            .join(tag);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("base.yaml");
        std::fs::write(&path, text).unwrap();
        StyleConfig::load(Some(path.as_path()), None)
    }

    #[test]
    fn table_matches_expected_pages() {
        assert_eq!(STYLE_KEYS.len(), 19);
        assert_eq!(find("style/auto_pair").unwrap().page, StylePage::Input);
        assert_eq!(find("style/show_comment").unwrap().page, StylePage::Candidate);
        assert_eq!(find("style/layout/max_width").unwrap().page, StylePage::Advanced);
        assert!(find("style/color_scheme").is_none());
    }

    #[test]
    fn reads_values_with_defaults_and_clamping() {
        let cfg = load("read", BASE);
        let auto_pair = find("style/auto_pair").unwrap();
        assert_eq!(read_display(&cfg, auto_pair), "true"); // 缺省用默认
        assert_eq!(
            read_display(&cfg, find("style/inline_preedit").unwrap()),
            "false"
        );
        assert_eq!(
            read_display(&cfg, find("style/preedit_type").unwrap()),
            "preview"
        );
        // 不认识的枚举值回默认
        assert_eq!(
            read_display(&cfg, find("style/hover_type").unwrap()),
            "none"
        );
        // 超范围夹到上限
        assert_eq!(
            read_display(&cfg, find("style/candidate_abbreviate_length").unwrap()),
            "20"
        );
        // 文本保留原样（包括空串）
        assert_eq!(
            read_display(&cfg, find("style/label_format").unwrap()),
            "[%s]"
        );
        assert_eq!(read_display(&cfg, find("style/mark_text").unwrap()), "");
        assert_eq!(
            read_display(&cfg, find("style/layout/type").unwrap()),
            "vertical_text"
        );
        assert_eq!(
            read_display(&cfg, find("style/layout/min_width").unwrap()),
            "20"
        );
        assert_eq!(
            read_display(&cfg, find("style/layout/max_height").unwrap()),
            "0"
        );
    }

    #[test]
    fn default_kinds_line_up() {
        for key in STYLE_KEYS {
            if let ValueKind::Int { min, max } = key.kind {
                let value: i64 = key.default.parse().expect("int default");
                assert!((min..=max).contains(&value), "{} default out of range", key.key);
            }
        }
    }
}
