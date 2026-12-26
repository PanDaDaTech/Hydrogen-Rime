//! Boost 文本归档（`boost::archive::text_woarchive`）的最小输出端。
//!
//! 服务端给 TSF 回传的 `ctx.cand=`（`CandidateInfo`）和 `style=`（`UIStyle`）
//! 是 Boost 序列化文本，TSF 侧用 `boost::archive::text_wiarchive` 读。归档格式
//! 按 Boost 1.84（`BOOST_ARCHIVE_VERSION() == 20`）推出：
//!
//! - 头：`22 serialization::archive 20`（签名的长度 + 空格 + 签名 + 版本）
//! - 值类型对象第一次出现时带类信息：`0 0` = 不跟踪（tracking 0）+ 类版本 0；
//!   文本归档不写出可选 class id，所以只剩这两个数字
//! - `std::wstring`：先写 UTF-16 code unit 个数，一个空格，再原样写宽字符
//! - 集合（`std::vector<T>`）本身是类类型：每种元素类型的 vector 第一次出现时
//!   写 `0 0` 类信息，再写元素个数、item_version（恒为 0）、各元素
//! - `bool` 写成 `0` / `1`，枚举按底层整数写
//!
//! 所有 token 之间用一个空格分隔，与 `text_woarchive` 的 `newtoken()` 一致。
//! C++ 读入端用 `std::wistream >>` 和固定长度 `read` 解析，空白数量宽容，
//! 但字符串前的分隔符必须恰好是一个空格。

use crate::model::{CandidateInfo, Text, UIStyle};

const HEADER: &str = "22 serialization::archive 20";

struct Writer {
    out: String,
}

impl Writer {
    fn new() -> Self {
        Self {
            out: HEADER.to_string(),
        }
    }

    /// 追加一个以空格分隔的 token。
    fn token(&mut self, text: &str) {
        self.out.push(' ');
        self.out.push_str(text);
    }

    fn int(&mut self, value: i32) {
        self.token(&value.to_string());
    }

    fn size(&mut self, value: usize) {
        self.token(&value.to_string());
    }

    fn bool(&mut self, value: bool) {
        self.token(if value { "1" } else { "0" });
    }

    /// `std::wstring`：长度（UTF-16 码元数）+ 一个空格 + 宽字符本体。
    fn wide_str(&mut self, text: &str) {
        self.size(text.encode_utf16().count());
        self.out.push(' ');
        self.out.push_str(text);
    }

    fn finish(self) -> String {
        self.out
    }
}

/// 归档里每个类第一次出现时要写的 `0 0`（tracking = 0，类版本 = 0）。
///
/// `std::vector<T>` 本身也是类类型：每种元素类型的 vector 第一次被序列化时
/// 同样要写它的类信息（在元素个数与 `item_version` 之前，空集合也照写）。
#[derive(Default)]
struct Seen {
    text_vector: bool,
    text: bool,
    attribute_vector: bool,
    attribute: bool,
    range: bool,
}

fn write_texts(out: &mut Writer, list: &[Text], seen: &mut Seen) {
    // std::vector<Text> 的类信息（tracking 0、版本 0），只在该类型首次出现时写。
    if !seen.text_vector {
        out.int(0);
        out.int(0);
        seen.text_vector = true;
    }
    out.size(list.len());
    out.int(0);
    for item in list {
        if !seen.text {
            out.int(0);
            out.int(0);
            seen.text = true;
        }
        out.wide_str(&item.str_);
        // std::vector<TextAttribute>：同样先写一次类信息，再写元素数与版本。
        if !seen.attribute_vector {
            out.int(0);
            out.int(0);
            seen.attribute_vector = true;
        }
        out.size(item.attributes.len());
        out.int(0);
        for attr in &item.attributes {
            if !seen.attribute {
                out.int(0);
                out.int(0);
                seen.attribute = true;
            }
            if !seen.range {
                out.int(0);
                out.int(0);
                seen.range = true;
            }
            out.int(attr.range.start);
            out.int(attr.range.end);
            out.int(attr.range.cursor);
            out.int(attr.type_.as_i32());
        }
    }
}

/// 按 `HRimeIPCData.h` 里 `serialize(Archive&, CandidateInfo&)` 的字段顺序归档。
pub fn candidate_info(info: &CandidateInfo) -> String {
    let mut out = Writer::new();
    // CandidateInfo 第一次出现：tracking 0、类版本 0。
    out.int(0);
    out.int(0);
    out.int(info.current_page);
    out.int(info.total_pages);
    out.int(info.highlighted);
    out.bool(info.is_last_page);
    let mut seen = Seen::default();
    write_texts(&mut out, &info.candies, &mut seen);
    write_texts(&mut out, &info.comments, &mut seen);
    write_texts(&mut out, &info.labels, &mut seen);
    out.finish()
}

/// 按 `HRimeIPCData.h` 里 `serialize(Archive&, UIStyle&)` 的字段顺序归档。
pub fn ui_style(style: &UIStyle) -> String {
    let mut out = Writer::new();
    // UIStyle 第一次出现：tracking 0、类版本 0。
    out.int(0);
    out.int(0);
    out.wide_str(&style.font_face);
    out.wide_str(&style.label_font_face);
    out.wide_str(&style.comment_font_face);
    out.int(style.hover_type.as_i32());
    out.int(style.font_point);
    out.int(style.label_font_point);
    out.int(style.comment_font_point);
    out.int(style.candidate_abbreviate_length);
    out.bool(style.inline_preedit);
    out.bool(style.auto_pair);
    out.bool(style.show_comment);
    out.int(style.align_type.as_i32());
    out.int(style.antialias_mode.as_i32());
    out.wide_str(&style.mark_text);
    out.int(style.preedit_type.as_i32());
    out.bool(style.display_tray_icon);
    out.bool(style.ascii_tip_follow_cursor);
    out.wide_str(&style.current_zhung_icon);
    out.wide_str(&style.current_ascii_icon);
    out.wide_str(&style.current_half_icon);
    out.wide_str(&style.current_full_icon);
    out.bool(style.enhanced_position);
    out.bool(style.click_to_capture);
    out.wide_str(&style.label_text_format);

    out.int(style.layout_type.as_i32());
    out.bool(style.vertical_text_left_to_right);
    out.bool(style.vertical_text_with_wrap);
    out.bool(style.vertical_right_to_left);
    out.bool(style.paging_on_scroll);
    out.int(style.min_width);
    out.int(style.max_width);
    out.int(style.min_height);
    out.int(style.max_height);
    out.int(style.border);
    out.int(style.margin_x);
    out.int(style.margin_y);
    out.int(style.spacing);
    out.int(style.candidate_spacing);
    out.int(style.hilite_spacing);
    out.int(style.hilite_padding_x);
    out.int(style.hilite_padding_y);
    out.int(style.round_corner);
    out.int(style.round_corner_ex);
    out.int(style.shadow_radius);
    out.int(style.shadow_offset_x);
    out.int(style.shadow_offset_y);
    out.bool(style.vertical_auto_reverse);

    out.int(style.text_color);
    out.int(style.candidate_text_color);
    out.int(style.candidate_back_color);
    out.int(style.candidate_shadow_color);
    out.int(style.candidate_border_color);
    out.int(style.label_text_color);
    out.int(style.comment_text_color);
    out.int(style.back_color);
    out.int(style.shadow_color);
    out.int(style.border_color);
    out.int(style.hilited_text_color);
    out.int(style.hilited_back_color);
    out.int(style.hilited_shadow_color);
    out.int(style.hilited_candidate_text_color);
    out.int(style.hilited_candidate_back_color);
    out.int(style.hilited_candidate_shadow_color);
    out.int(style.hilited_candidate_border_color);
    out.int(style.hilited_label_text_color);
    out.int(style.hilited_comment_text_color);
    out.int(style.hilited_mark_color);
    out.int(style.prevpage_color);
    out.int(style.nextpage_color);

    out.int(style.client_caps);
    out.int(style.baseline);
    out.int(style.linespacing);
    out.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{TextAttribute, TextAttributeType, TextRange};

    #[test]
    fn candidate_info_matches_boost_text_tokens() {
        let info = CandidateInfo {
            current_page: 0,
            total_pages: 1,
            highlighted: 0,
            is_last_page: true,
            candies: vec![Text::new("你")],
            comments: vec![Text::default()],
            labels: vec![Text::new("1")],
        };
        let text = candidate_info(&info);
        // 用 Boost 1.84 的 text_woarchive 实测对照过的输出（类信息包括
        // std::vector<Text> 与 std::vector<TextAttribute> 各一次 `0 0`）。
        assert_eq!(
            text,
            "22 serialization::archive 20 0 0 0 1 0 1 0 0 1 0 0 0 1 你 0 0 0 0 1 0 0  0 0 1 0 1 1 0 0"
        );
        let tokens: Vec<&str> = text.split_whitespace().collect();
        assert_eq!(tokens[0..3], ["22", "serialization::archive", "20"]);
        // CandidateInfo 类信息 + currentPage totalPages highlighted is_last_page
        assert_eq!(tokens[3..9], ["0", "0", "0", "1", "0", "1"]);
        // std::vector<Text> 类信息 + 候选数 1 + item_version
        assert_eq!(tokens[9..13], ["0", "0", "1", "0"]);
        // Text 类信息 + 字符串长度 1 + 内容
        assert_eq!(tokens[13..17], ["0", "0", "1", "你"]);
        // std::vector<TextAttribute> 类信息 + 空集合（个数 0、版本 0）
        assert_eq!(tokens[17..21], ["0", "0", "0", "0"]);
        // 注释集合（空串）：个数 1、item_version 0，第二个 Text 不再写类信息。
        assert_eq!(tokens[21..24], ["1", "0", "0"]);
    }

    #[test]
    fn text_attributes_emit_nested_class_preambles_once() {
        let attr = TextAttribute {
            range: TextRange {
                start: 0,
                end: 1,
                cursor: 2,
            },
            type_: TextAttributeType::Highlighted,
        };
        let mut cand = Text::new("a");
        cand.attributes.push(attr);
        let info = CandidateInfo {
            candies: vec![cand, Text::new("b")],
            comments: vec![],
            labels: vec![],
            ..CandidateInfo::default()
        };
        let text = candidate_info(&info);
        let tokens: Vec<&str> = text.split_whitespace().collect();
        // 类信息每个类型只在第一次出现时写：CandidateInfo、std::vector<Text>、
        // Text、std::vector<TextAttribute>、TextAttribute、TextRange 各一组 `0 0`；
        // 第二个 Text 与空集合不再写类信息。
        assert_eq!(
            text,
            "22 serialization::archive 20 0 0 0 0 0 0 0 0 2 0 0 0 1 a 0 0 1 0 0 0 0 0 0 1 2 1 1 b 0 0 0 0 0 0"
        );
        assert_eq!(tokens.len(), 37);
        // std::vector<Text> 类信息 + 两个候选
        assert_eq!(tokens[9..13], ["0", "0", "2", "0"]);
        // 第一个 Text 的类信息与内容 "a"
        assert_eq!(tokens[13..17], ["0", "0", "1", "a"]);
        // std::vector<TextAttribute> 类信息 + 个数 1、版本 0
        assert_eq!(tokens[17..21], ["0", "0", "1", "0"]);
        // TextAttribute 类信息 + 内嵌 TextRange 类信息 + 字段
        assert_eq!(tokens[21..29], ["0", "0", "0", "0", "0", "1", "2", "1"]);
        // 第二个 Text（无类信息）"b" 与空 attributes。
        assert_eq!(tokens[29..33], ["1", "b", "0", "0"]);
        // comments / labels 空集合。
        assert_eq!(tokens[33..37], ["0", "0", "0", "0"]);
    }

    #[test]
    fn ui_style_tokens_follow_serialize_order() {
        let text = ui_style(&UIStyle::default());
        let tokens: Vec<&str> = text.split_whitespace().collect();
        // 头 3 个 token + 类信息 2 个 + 72 个字段：其中 9 个 wstring（8 个空串
        // 各 1 个长度 token，label_text_format "%s." 是长度 + 内容 2 个 token），
        // 其余 63 个标量各 1 个 token。
        assert_eq!(tokens.len(), 3 + 2 + 63 + 8 * 1 + 2);
        assert_eq!(tokens[3..5], ["0", "0"]);
        // label_text_format 是第 24 个字段：tokens[28] 是长度 "3"，tokens[29] 是 "%s."。
        assert_eq!(tokens[28], "3");
        assert_eq!(tokens[29], "%s.");
        // layout_type（第 25 个字段，默认竖直 = 0）在 tokens[30]。
        assert_eq!(tokens[30], "0");
        // align_type（第 12 个字段，默认底部 = 0）在 tokens[16]。
        assert_eq!(tokens[16], "0");
        assert_eq!(tokens[17], "0"); // antialias_mode default
        // back_color（第 55 个字段）在 tokens[60]，默认 0。
        assert_eq!(tokens[60], "0");
    }

    #[test]
    fn ui_style_writes_values() {
        let mut style = UIStyle::default();
        style.font_face = "微软雅黑".to_string();
        style.font_point = 14;
        style.inline_preedit = true;
        style.layout_type = crate::model::LayoutType::LAYOUT_HORIZONTAL;
        style.back_color = 0xff2c2c2c_u32 as i32;
        let text = ui_style(&style);
        let tokens: Vec<&str> = text.split_whitespace().collect();
        assert_eq!(&tokens[0..3], ["22", "serialization::archive", "20"]);
        assert_eq!(&tokens[3..5], ["0", "0"]);
        // font_face 非空多出一个内容 token，之后的下标整体 +1。
        assert_eq!(&tokens[5..7], ["4", "微软雅黑"]);
        assert_eq!(tokens[10], "14"); // font_point
        assert_eq!(tokens[14], "1"); // inline_preedit
        // layout_type（第 25 个字段）现在位于 tokens[31]。
        assert_eq!(tokens[31], "1");
        // back_color（第 55 个字段）位于 tokens[61]。
        assert_eq!(tokens[61], format!("{}", 0xff2c2c2c_u32 as i32));
    }
}
