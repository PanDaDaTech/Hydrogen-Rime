//! 候选窗样式配置键表（除配色方案外的常用样式项）。
//!
//! 这里只列界面真正提供、且渲染层确实消费的键。`style/click_to_capture` 与
//! `style/ascii_tip_follow_cursor` 只在旧版 IPC 结构体里序列化，没有任何渲染
//! 或行为代码读取，已从设置页移除；wire 结构体字段保持不变以兼容协议。

use crate::config::StyleConfig;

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
    pub kind: ValueKind,
    /// 基础配置里缺这个键时用的显示值。
    pub default: &'static str,
}

const LAYOUT_TYPES: &[Choice] = &[
    Choice {
        value: "vertical",
        label: "竖排",
    },
    Choice {
        value: "horizontal",
        label: "横排",
    },
    Choice {
        value: "vertical_text",
        label: "文字竖排",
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
        label: "首选预览",
    },
    Choice {
        value: "preview_all",
        label: "全部预览",
    },
];

const HOVER_TYPES: &[Choice] = &[
    Choice {
        value: "none",
        label: "无",
    },
    Choice {
        value: "semi_hilite",
        label: "浅高亮",
    },
    Choice {
        value: "hilite",
        label: "高亮",
    },
];

pub const STYLE_KEYS: &[StyleKey] = &[
    StyleKey {
        key: "style/layout/type",
        label: "排列方向",
        hint: "横排横向排列候选，竖排每行一个候选，文字竖排把候选文字逐字竖排",
        kind: ValueKind::Enum(LAYOUT_TYPES),
        default: "horizontal",
    },
    StyleKey {
        key: "style/layout/align_type",
        label: "行内对齐",
        hint: "同一行里序号、候选文字与注释的纵向对齐位置",
        kind: ValueKind::Enum(ALIGN_TYPES),
        default: "center",
    },
    StyleKey {
        key: "style/preedit_type",
        label: "编码显示方式",
        hint: "编码显示原始输入码；首选预览把首选候选写进预编辑；全部预览在预编辑行列出候选",
        kind: ValueKind::Enum(PREEDIT_TYPES),
        default: "composition",
    },
    StyleKey {
        key: "style/hover_type",
        label: "悬停效果",
        hint: "鼠标移到候选上时的背景高亮方式",
        kind: ValueKind::Enum(HOVER_TYPES),
        default: "none",
    },
    StyleKey {
        key: "style/inline_preedit",
        label: "内联编码",
        hint: "开启后编码直接嵌在文档光标处，候选窗不再单独显示编码行",
        kind: ValueKind::Bool,
        default: "true",
    },
    StyleKey {
        key: "style/auto_pair",
        label: "标点配对",
        hint: "输入左括号等成对标点时自动补右半，再打右半直接跳过",
        kind: ValueKind::Bool,
        default: "true",
    },
    StyleKey {
        key: "style/show_comment",
        label: "显示候选注释",
        hint: "在候选词旁显示拼音提示等注释文字",
        kind: ValueKind::Bool,
        default: "false",
    },
    StyleKey {
        key: "style/display_tray_icon",
        label: "显示托盘图标",
        hint: "在任务栏通知区域显示输入法图标",
        kind: ValueKind::Bool,
        default: "false",
    },
    StyleKey {
        key: "style/paging_on_scroll",
        label: "滚轮翻页",
        hint: "开启后鼠标悬在候选窗上滚动滚轮翻页；关闭则移动高亮候选",
        kind: ValueKind::Bool,
        default: "false",
    },
    StyleKey {
        key: "style/enhanced_position",
        label: "增强定位",
        hint: "向应用程序查询更精确的输入光标范围；个别程序定位异常时可尝试关闭",
        kind: ValueKind::Bool,
        default: "false",
    },
    StyleKey {
        key: "style/candidate_abbreviate_length",
        label: "候选缩写长度",
        hint: "候选长度超过该值时截断中段、保留首尾并以省略号连接，0 表示不缩写",
        kind: ValueKind::Int { min: 0, max: 20 },
        default: "0",
    },
    StyleKey {
        key: "style/label_format",
        label: "序号格式",
        hint: "%s 代表序号本身，例如 %s. 或 [%s]",
        kind: ValueKind::Text,
        default: "%s",
    },
    StyleKey {
        key: "style/mark_text",
        label: "标记文本",
        hint: "显示在当前高亮候选旁的标记文字，留空则不显示",
        kind: ValueKind::Text,
        default: "",
    },
    StyleKey {
        key: "style/layout/min_width",
        label: "最小宽度",
        hint: "候选内容的最小宽度（像素），0 表示按内容自适应",
        kind: ValueKind::Int { min: 0, max: 600 },
        default: "10",
    },
    StyleKey {
        key: "style/layout/max_width",
        label: "最大宽度",
        hint: "候选内容的最大宽度（像素），超出部分换行，0 表示不限制",
        kind: ValueKind::Int { min: 0, max: 600 },
        default: "0",
    },
    StyleKey {
        key: "style/layout/min_height",
        label: "最小高度",
        hint: "候选内容的最小高度（像素），0 表示按内容自适应",
        kind: ValueKind::Int { min: 0, max: 600 },
        default: "0",
    },
    StyleKey {
        key: "style/layout/max_height",
        label: "最大高度",
        hint: "候选内容的最大高度（像素），0 表示不限制",
        kind: ValueKind::Int { min: 0, max: 600 },
        default: "0",
    },
];

pub fn find(key: &str) -> Option<&'static StyleKey> {
    STYLE_KEYS.iter().find(|item| item.key == key)
}

/// 读生效配置里某个键的显示值：
/// - 布尔：只有明确写 `true` / `false` 才算，否则回默认；
/// - 枚举：不认识的值回默认（避免把 `horizontal: true` 这种旧写法误判）；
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
    use super::{STYLE_KEYS, ValueKind, find, read_display};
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
    fn table_matches_expected_keys() {
        assert_eq!(STYLE_KEYS.len(), 17);
        assert!(find("style/auto_pair").is_some());
        assert!(find("style/show_comment").is_some());
        assert!(find("style/layout/max_width").is_some());
        assert!(find("style/color_scheme").is_none());
        assert!(find("style/click_to_capture").is_none());
        assert!(find("style/ascii_tip_follow_cursor").is_none());
    }

    #[test]
    fn reads_values_with_defaults_and_clamping() {
        let cfg = load("read", BASE);
        assert_eq!(
            read_display(&cfg, find("style/auto_pair").unwrap()),
            "true"
        );
        assert_eq!(
            read_display(&cfg, find("style/inline_preedit").unwrap()),
            "false"
        );
        assert_eq!(
            read_display(&cfg, find("style/preedit_type").unwrap()),
            "preview"
        );
        assert_eq!(
            read_display(&cfg, find("style/hover_type").unwrap()),
            "none"
        );
        assert_eq!(
            read_display(&cfg, find("style/candidate_abbreviate_length").unwrap()),
            "20"
        );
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
