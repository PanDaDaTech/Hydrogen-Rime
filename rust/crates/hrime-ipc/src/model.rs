//! 与 C++ `include/HRimeIPCData.h` 对齐的运行时数据模型。
//!
//! `CandidateInfo` 与 `UIStyle` 会用 Boost 文本归档发回 TSF（见 `archive.rs`），
//! 字段名与声明顺序和 C++ 结构体一致，方便对照；字符串在 Rust 侧用 UTF-8 的
//! `String`，归档时按 UTF-16 code unit 计数和输出（C++ 是 `std::wstring`）。

/// 文本高亮属性类型，值对应 C++ `TextAttributeType`。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(i32)]
pub enum TextAttributeType {
    #[default]
    None = 0,
    Highlighted = 1,
}

impl TextAttributeType {
    pub fn as_i32(self) -> i32 {
        self as i32
    }
}

/// 对应 `TextRange`：`cursor` 缺省 -1。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TextRange {
    pub start: i32,
    pub end: i32,
    pub cursor: i32,
}

impl Default for TextRange {
    fn default() -> Self {
        Self {
            start: 0,
            end: 0,
            cursor: -1,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TextAttribute {
    pub range: TextRange,
    pub type_: TextAttributeType,
}

impl Default for TextAttribute {
    fn default() -> Self {
        Self {
            range: TextRange::default(),
            type_: TextAttributeType::None,
        }
    }
}

/// 一段带高亮属性的文本（预编辑、候选词、注释、序号都用它）。
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Text {
    pub str_: String,
    pub attributes: Vec<TextAttribute>,
}

impl Text {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            str_: text.into(),
            attributes: Vec::new(),
        }
    }
}

/// 当前页候选：与 `CandidateInfo` 字段顺序一致。
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct CandidateInfo {
    pub current_page: i32,
    pub total_pages: i32,
    pub highlighted: i32,
    pub is_last_page: bool,
    pub candies: Vec<Text>,
    pub comments: Vec<Text>,
    pub labels: Vec<Text>,
}

/// 候选窗要显示的全部内容。
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Context {
    pub preedit: Text,
    pub aux: Text,
    pub cinfo: CandidateInfo,
}

/// 图标类型（提示里用），值对应 C++ `IconType`。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(i32)]
pub enum IconType {
    #[default]
    Schema = 0,
    FullShape = 1,
}

/// 输入方案与开关状态，对应 `Status`。
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Status {
    pub schema_name: String,
    pub schema_id: String,
    pub ascii_mode: bool,
    pub composing: bool,
    pub disabled: bool,
    pub full_shape: bool,
    pub type_: IconType,
}

macro_rules! enum_u32 {
    ($name:ident { $($variant:ident = $value:expr),* $(,)? }, default = $default:ident) => {
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        #[repr(i32)]
        pub enum $name {
            $($variant = $value,)*
        }

        impl Default for $name {
            fn default() -> Self {
                Self::$default
            }
        }

        impl $name {
            pub fn as_i32(self) -> i32 {
                self as i32
            }
        }
    };
}

enum_u32!(HoverType { NONE = 0, SEMI_HILITE = 1, HILITE = 2 }, default = NONE);
enum_u32!(
    AntiAliasMode { DEFAULT = 0, CLEARTYPE = 1, GRAYSCALE = 2, ALIASED = 3 },
    default = DEFAULT
);
enum_u32!(
    PreeditType { COMPOSITION = 0, PREVIEW = 1, PREVIEW_ALL = 2 },
    default = COMPOSITION
);
enum_u32!(
    LayoutType {
        LAYOUT_VERTICAL = 0,
        LAYOUT_HORIZONTAL = 1,
        LAYOUT_VERTICAL_TEXT = 2,
        LAYOUT_VERTICAL_FULLSCREEN = 3,
        LAYOUT_HORIZONTAL_FULLSCREEN = 4,
        LAYOUT_VERTICAL_TEXT_FULLSCREEN = 5,
    },
    default = LAYOUT_VERTICAL
);
enum_u32!(
    LayoutAlignType { ALIGN_BOTTOM = 0, ALIGN_CENTER = 1, ALIGN_TOP = 2 },
    default = ALIGN_BOTTOM
);

/// 运行期界面样式，对应 `UIStyle`。
///
/// 枚举字段的默认值与 C++ 构造函数一致（`HoverType::NONE`、
/// `AntiAliasMode::DEFAULT`、`PreeditType::COMPOSITION`、
/// `LayoutType::LAYOUT_VERTICAL`、`LayoutAlignType::ALIGN_BOTTOM`）。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct UIStyle {
    pub font_face: String,
    pub label_font_face: String,
    pub comment_font_face: String,
    pub font_point: i32,
    pub label_font_point: i32,
    pub comment_font_point: i32,
    pub candidate_abbreviate_length: i32,

    pub inline_preedit: bool,
    pub auto_pair: bool,
    pub show_comment: bool,
    pub display_tray_icon: bool,
    pub ascii_tip_follow_cursor: bool,
    pub paging_on_scroll: bool,
    pub enhanced_position: bool,
    pub click_to_capture: bool,
    pub hover_type: HoverType,
    pub antialias_mode: AntiAliasMode,
    pub preedit_type: PreeditType,

    pub current_zhung_icon: String,
    pub current_ascii_icon: String,
    pub current_half_icon: String,
    pub current_full_icon: String,
    pub label_text_format: String,
    pub mark_text: String,

    pub layout_type: LayoutType,
    pub align_type: LayoutAlignType,
    pub vertical_text_left_to_right: bool,
    pub vertical_text_with_wrap: bool,
    pub vertical_right_to_left: bool,

    pub min_width: i32,
    pub max_width: i32,
    pub min_height: i32,
    pub max_height: i32,
    pub border: i32,
    pub margin_x: i32,
    pub margin_y: i32,
    pub spacing: i32,
    pub candidate_spacing: i32,
    pub hilite_spacing: i32,
    pub hilite_padding_x: i32,
    pub hilite_padding_y: i32,
    pub round_corner: i32,
    pub round_corner_ex: i32,
    pub shadow_radius: i32,
    pub shadow_offset_x: i32,
    pub shadow_offset_y: i32,
    pub vertical_auto_reverse: bool,

    pub text_color: i32,
    pub candidate_text_color: i32,
    pub candidate_back_color: i32,
    pub candidate_shadow_color: i32,
    pub candidate_border_color: i32,
    pub label_text_color: i32,
    pub comment_text_color: i32,
    pub back_color: i32,
    pub shadow_color: i32,
    pub border_color: i32,
    pub hilited_text_color: i32,
    pub hilited_back_color: i32,
    pub hilited_shadow_color: i32,
    pub hilited_candidate_text_color: i32,
    pub hilited_candidate_back_color: i32,
    pub hilited_candidate_shadow_color: i32,
    pub hilited_candidate_border_color: i32,
    pub hilited_label_text_color: i32,
    pub hilited_comment_text_color: i32,
    pub hilited_mark_color: i32,
    pub prevpage_color: i32,
    pub nextpage_color: i32,

    pub client_caps: i32,
    pub baseline: i32,
    pub linespacing: i32,
}

impl Default for UIStyle {
    fn default() -> Self {
        Self {
            font_face: String::new(),
            label_font_face: String::new(),
            comment_font_face: String::new(),
            font_point: 0,
            label_font_point: 0,
            comment_font_point: 0,
            candidate_abbreviate_length: 0,
            inline_preedit: false,
            auto_pair: false,
            show_comment: false,
            display_tray_icon: false,
            ascii_tip_follow_cursor: false,
            paging_on_scroll: false,
            enhanced_position: false,
            click_to_capture: false,
            hover_type: HoverType::NONE,
            antialias_mode: AntiAliasMode::DEFAULT,
            preedit_type: PreeditType::COMPOSITION,
            current_zhung_icon: String::new(),
            current_ascii_icon: String::new(),
            current_half_icon: String::new(),
            current_full_icon: String::new(),
            label_text_format: "%s.".to_string(),
            mark_text: String::new(),
            layout_type: LayoutType::LAYOUT_VERTICAL,
            align_type: LayoutAlignType::ALIGN_BOTTOM,
            vertical_text_left_to_right: false,
            vertical_text_with_wrap: false,
            vertical_right_to_left: false,
            min_width: 0,
            max_width: 0,
            min_height: 0,
            max_height: 0,
            border: 0,
            margin_x: 0,
            margin_y: 0,
            spacing: 0,
            candidate_spacing: 0,
            hilite_spacing: 0,
            hilite_padding_x: 0,
            hilite_padding_y: 0,
            round_corner: 0,
            round_corner_ex: 0,
            shadow_radius: 0,
            shadow_offset_x: 0,
            shadow_offset_y: 0,
            vertical_auto_reverse: false,
            text_color: 0,
            candidate_text_color: 0,
            candidate_back_color: 0,
            candidate_shadow_color: 0,
            candidate_border_color: 0,
            label_text_color: 0,
            comment_text_color: 0,
            back_color: 0,
            shadow_color: 0,
            border_color: 0,
            hilited_text_color: 0,
            hilited_back_color: 0,
            hilited_shadow_color: 0,
            hilited_candidate_text_color: 0,
            hilited_candidate_back_color: 0,
            hilited_candidate_shadow_color: 0,
            hilited_candidate_border_color: 0,
            hilited_label_text_color: 0,
            hilited_comment_text_color: 0,
            hilited_mark_color: 0,
            prevpage_color: 0,
            nextpage_color: 0,
            client_caps: 0,
            baseline: 0,
            linespacing: 0,
        }
    }
}
