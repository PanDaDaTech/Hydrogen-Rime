//! C++ 薄胶水与 Rust 候选窗之间的二进制状态协议（`HRui` v1）。
//!
//! 每次 `_ui->Update(ctx, status)` 或样式变更时，C++ 侧把 `Context` +
//! `Status` + `UIStyle` 按这里约定的顺序写成小端二进制交给 `hrime_ui_update`。
//! 所有字符串都是 `u32` 个 UTF-16 码元 + 等长 `u16` 小端序列（C++ 侧就是
//! `std::wstring` 的原始字节）；布尔是 1 字节；整数是 `i32` 小端。
//!
//! C++ 侧的写出实现在 `HRimeUI/HRimeUI.cpp` 的 `WriteState`，两边字段顺序必须
//! 完全一致；[`encode`] 只用于测试往返与本文件内自检。

use hrime_ipc::model::{
    AntiAliasMode, CandidateInfo, Context, HoverType, IconType, LayoutAlignType, LayoutType,
    PreeditType, Status, Text, TextAttribute, TextAttributeType, TextRange, UIStyle,
};

/// `H R U I` 小端。
pub const MAGIC: u32 = 0x4955_5248;
pub const VERSION: u32 = 1;

/// 一次界面更新带过来的全部数据。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub context: Context,
    pub status: Status,
    pub style: UIStyle,
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(len)?;
        if end > self.data.len() {
            return None;
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Some(slice)
    }

    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    fn bool(&mut self) -> Option<bool> {
        Some(self.u8()? != 0)
    }

    fn u32(&mut self) -> Option<u32> {
        let bytes = self.take(4)?;
        Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn i32(&mut self) -> Option<i32> {
        self.u32().map(|value| value as i32)
    }

    fn wide(&mut self) -> Option<String> {
        let count = self.u32()? as usize;
        let bytes = self.take(count.checked_mul(2)?)?;
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        Some(String::from_utf16_lossy(&units))
    }

    fn text_range(&mut self) -> Option<TextRange> {
        Some(TextRange {
            start: self.i32()?,
            end: self.i32()?,
            cursor: self.i32()?,
        })
    }

    fn text_attribute(&mut self) -> Option<TextAttribute> {
        let range = self.text_range()?;
        let type_ = match self.i32()? {
            1 => TextAttributeType::Highlighted,
            _ => TextAttributeType::None,
        };
        Some(TextAttribute { range, type_ })
    }

    fn text(&mut self) -> Option<Text> {
        let str_ = self.wide()?;
        let count = self.u32()? as usize;
        let mut attributes = Vec::with_capacity(count.min(1024));
        for _ in 0..count {
            attributes.push(self.text_attribute()?);
        }
        Some(Text { str_, attributes })
    }

    fn texts(&mut self) -> Option<Vec<Text>> {
        let count = self.u32()? as usize;
        let mut list = Vec::with_capacity(count.min(1024));
        for _ in 0..count {
            list.push(self.text()?);
        }
        Some(list)
    }

    fn candidate_info(&mut self) -> Option<CandidateInfo> {
        Some(CandidateInfo {
            current_page: self.i32()?,
            total_pages: self.i32()?,
            highlighted: self.i32()?,
            is_last_page: self.bool()?,
            candies: self.texts()?,
            comments: self.texts()?,
            labels: self.texts()?,
        })
    }

    fn context(&mut self) -> Option<Context> {
        Some(Context {
            preedit: self.text()?,
            aux: self.text()?,
            cinfo: self.candidate_info()?,
        })
    }

    fn status(&mut self) -> Option<Status> {
        let schema_name = self.wide()?;
        let schema_id = self.wide()?;
        let ascii_mode = self.bool()?;
        let composing = self.bool()?;
        let disabled = self.bool()?;
        let full_shape = self.bool()?;
        let type_ = match self.i32()? {
            1 => IconType::FullShape,
            _ => IconType::Schema,
        };
        Some(Status {
            schema_name,
            schema_id,
            ascii_mode,
            composing,
            disabled,
            full_shape,
            type_,
        })
    }

    fn style(&mut self) -> Option<UIStyle> {
        // 顺序与 `hrime_ipc::model::UIStyle` 字段声明（也就是 C++ `UIStyle`
        // 结构体字段顺序）一致。
        let font_face = self.wide()?;
        let label_font_face = self.wide()?;
        let comment_font_face = self.wide()?;
        let font_point = self.i32()?;
        let label_font_point = self.i32()?;
        let comment_font_point = self.i32()?;
        let candidate_abbreviate_length = self.i32()?;

        let inline_preedit = self.bool()?;
        let auto_pair = self.bool()?;
        let show_comment = self.bool()?;
        let display_tray_icon = self.bool()?;
        let ascii_tip_follow_cursor = self.bool()?;
        let paging_on_scroll = self.bool()?;
        let enhanced_position = self.bool()?;
        let click_to_capture = self.bool()?;

        let hover_type = match self.i32()? {
            1 => HoverType::SEMI_HILITE,
            2 => HoverType::HILITE,
            _ => HoverType::NONE,
        };
        let antialias_mode = match self.i32()? {
            1 => AntiAliasMode::CLEARTYPE,
            2 => AntiAliasMode::GRAYSCALE,
            3 => AntiAliasMode::ALIASED,
            _ => AntiAliasMode::DEFAULT,
        };
        let preedit_type = match self.i32()? {
            1 => PreeditType::PREVIEW,
            2 => PreeditType::PREVIEW_ALL,
            _ => PreeditType::COMPOSITION,
        };

        let current_zhung_icon = self.wide()?;
        let current_ascii_icon = self.wide()?;
        let current_half_icon = self.wide()?;
        let current_full_icon = self.wide()?;
        let label_text_format = self.wide()?;
        let mark_text = self.wide()?;

        let layout_type = match self.i32()? {
            1 => LayoutType::LAYOUT_HORIZONTAL,
            2 => LayoutType::LAYOUT_VERTICAL_TEXT,
            3 => LayoutType::LAYOUT_VERTICAL_FULLSCREEN,
            4 => LayoutType::LAYOUT_HORIZONTAL_FULLSCREEN,
            5 => LayoutType::LAYOUT_VERTICAL_TEXT_FULLSCREEN,
            _ => LayoutType::LAYOUT_VERTICAL,
        };
        let align_type = match self.i32()? {
            1 => LayoutAlignType::ALIGN_CENTER,
            2 => LayoutAlignType::ALIGN_TOP,
            _ => LayoutAlignType::ALIGN_BOTTOM,
        };
        let vertical_text_left_to_right = self.bool()?;
        let vertical_text_with_wrap = self.bool()?;
        let vertical_right_to_left = self.bool()?;

        let min_width = self.i32()?;
        let max_width = self.i32()?;
        let min_height = self.i32()?;
        let max_height = self.i32()?;
        let border = self.i32()?;
        let margin_x = self.i32()?;
        let margin_y = self.i32()?;
        let spacing = self.i32()?;
        let candidate_spacing = self.i32()?;
        let hilite_spacing = self.i32()?;
        let hilite_padding_x = self.i32()?;
        let hilite_padding_y = self.i32()?;
        let round_corner = self.i32()?;
        let round_corner_ex = self.i32()?;
        let shadow_radius = self.i32()?;
        let shadow_offset_x = self.i32()?;
        let shadow_offset_y = self.i32()?;
        let vertical_auto_reverse = self.bool()?;

        let text_color = self.i32()?;
        let candidate_text_color = self.i32()?;
        let candidate_back_color = self.i32()?;
        let candidate_shadow_color = self.i32()?;
        let candidate_border_color = self.i32()?;
        let label_text_color = self.i32()?;
        let comment_text_color = self.i32()?;
        let back_color = self.i32()?;
        let shadow_color = self.i32()?;
        let border_color = self.i32()?;
        let hilited_text_color = self.i32()?;
        let hilited_back_color = self.i32()?;
        let hilited_shadow_color = self.i32()?;
        let hilited_candidate_text_color = self.i32()?;
        let hilited_candidate_back_color = self.i32()?;
        let hilited_candidate_shadow_color = self.i32()?;
        let hilited_candidate_border_color = self.i32()?;
        let hilited_label_text_color = self.i32()?;
        let hilited_comment_text_color = self.i32()?;
        let hilited_mark_color = self.i32()?;
        let prevpage_color = self.i32()?;
        let nextpage_color = self.i32()?;

        let client_caps = self.i32()?;
        let baseline = self.i32()?;
        let linespacing = self.i32()?;

        Some(UIStyle {
            font_face,
            label_font_face,
            comment_font_face,
            font_point,
            label_font_point,
            comment_font_point,
            candidate_abbreviate_length,
            inline_preedit,
            auto_pair,
            show_comment,
            display_tray_icon,
            ascii_tip_follow_cursor,
            paging_on_scroll,
            enhanced_position,
            click_to_capture,
            hover_type,
            antialias_mode,
            preedit_type,
            current_zhung_icon,
            current_ascii_icon,
            current_half_icon,
            current_full_icon,
            label_text_format,
            mark_text,
            layout_type,
            align_type,
            vertical_text_left_to_right,
            vertical_text_with_wrap,
            vertical_right_to_left,
            min_width,
            max_width,
            min_height,
            max_height,
            border,
            margin_x,
            margin_y,
            spacing,
            candidate_spacing,
            hilite_spacing,
            hilite_padding_x,
            hilite_padding_y,
            round_corner,
            round_corner_ex,
            shadow_radius,
            shadow_offset_x,
            shadow_offset_y,
            vertical_auto_reverse,
            text_color,
            candidate_text_color,
            candidate_back_color,
            candidate_shadow_color,
            candidate_border_color,
            label_text_color,
            comment_text_color,
            back_color,
            shadow_color,
            border_color,
            hilited_text_color,
            hilited_back_color,
            hilited_shadow_color,
            hilited_candidate_text_color,
            hilited_candidate_back_color,
            hilited_candidate_shadow_color,
            hilited_candidate_border_color,
            hilited_label_text_color,
            hilited_comment_text_color,
            hilited_mark_color,
            prevpage_color,
            nextpage_color,
            client_caps,
            baseline,
            linespacing,
        })
    }
}

/// 解码 C++ 侧交来的状态；长度不足或魔数/版本不对返回 `None`。
pub fn decode(data: &[u8]) -> Option<Snapshot> {
    let mut reader = Reader::new(data);
    if reader.u32()? != MAGIC || reader.u32()? != VERSION {
        return None;
    }
    let context = reader.context()?;
    let status = reader.status()?;
    let style = reader.style()?;
    Some(Snapshot {
        context,
        status,
        style,
    })
}

/// 测试用的编码端，按 [`decode`] 的读取顺序反向写出。
pub fn encode(snapshot: &Snapshot) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&MAGIC.to_le_bytes());
    out.extend_from_slice(&VERSION.to_le_bytes());

    fn bool(out: &mut Vec<u8>, value: bool) {
        out.push(if value { 1 } else { 0 });
    }
    fn i32(out: &mut Vec<u8>, value: i32) {
        out.extend_from_slice(&value.to_le_bytes());
    }
    fn u32(out: &mut Vec<u8>, value: u32) {
        out.extend_from_slice(&value.to_le_bytes());
    }
    fn wide(out: &mut Vec<u8>, text: &str) {
        let units: Vec<u16> = text.encode_utf16().collect();
        u32(out, units.len() as u32);
        for unit in units {
            out.extend_from_slice(&unit.to_le_bytes());
        }
    }
    fn text(out: &mut Vec<u8>, value: &Text) {
        wide(out, &value.str_);
        u32(out, value.attributes.len() as u32);
        for attr in &value.attributes {
            i32(out, attr.range.start);
            i32(out, attr.range.end);
            i32(out, attr.range.cursor);
            i32(out, attr.type_.as_i32());
        }
    }
    fn texts(out: &mut Vec<u8>, list: &[Text]) {
        u32(out, list.len() as u32);
        for item in list {
            text(out, item);
        }
    }

    let ctx = &snapshot.context;
    text(&mut out, &ctx.preedit);
    text(&mut out, &ctx.aux);
    i32(&mut out, ctx.cinfo.current_page);
    i32(&mut out, ctx.cinfo.total_pages);
    i32(&mut out, ctx.cinfo.highlighted);
    bool(&mut out, ctx.cinfo.is_last_page);
    texts(&mut out, &ctx.cinfo.candies);
    texts(&mut out, &ctx.cinfo.comments);
    texts(&mut out, &ctx.cinfo.labels);

    let st = &snapshot.status;
    wide(&mut out, &st.schema_name);
    wide(&mut out, &st.schema_id);
    bool(&mut out, st.ascii_mode);
    bool(&mut out, st.composing);
    bool(&mut out, st.disabled);
    bool(&mut out, st.full_shape);
    i32(
        &mut out,
        match st.type_ {
            IconType::FullShape => 1,
            _ => 0,
        },
    );

    let s = &snapshot.style;
    wide(&mut out, &s.font_face);
    wide(&mut out, &s.label_font_face);
    wide(&mut out, &s.comment_font_face);
    i32(&mut out, s.font_point);
    i32(&mut out, s.label_font_point);
    i32(&mut out, s.comment_font_point);
    i32(&mut out, s.candidate_abbreviate_length);
    bool(&mut out, s.inline_preedit);
    bool(&mut out, s.auto_pair);
    bool(&mut out, s.show_comment);
    bool(&mut out, s.display_tray_icon);
    bool(&mut out, s.ascii_tip_follow_cursor);
    bool(&mut out, s.paging_on_scroll);
    bool(&mut out, s.enhanced_position);
    bool(&mut out, s.click_to_capture);
    i32(&mut out, s.hover_type.as_i32());
    i32(&mut out, s.antialias_mode.as_i32());
    i32(&mut out, s.preedit_type.as_i32());
    wide(&mut out, &s.current_zhung_icon);
    wide(&mut out, &s.current_ascii_icon);
    wide(&mut out, &s.current_half_icon);
    wide(&mut out, &s.current_full_icon);
    wide(&mut out, &s.label_text_format);
    wide(&mut out, &s.mark_text);
    i32(&mut out, s.layout_type.as_i32());
    i32(&mut out, s.align_type.as_i32());
    bool(&mut out, s.vertical_text_left_to_right);
    bool(&mut out, s.vertical_text_with_wrap);
    bool(&mut out, s.vertical_right_to_left);
    i32(&mut out, s.min_width);
    i32(&mut out, s.max_width);
    i32(&mut out, s.min_height);
    i32(&mut out, s.max_height);
    i32(&mut out, s.border);
    i32(&mut out, s.margin_x);
    i32(&mut out, s.margin_y);
    i32(&mut out, s.spacing);
    i32(&mut out, s.candidate_spacing);
    i32(&mut out, s.hilite_spacing);
    i32(&mut out, s.hilite_padding_x);
    i32(&mut out, s.hilite_padding_y);
    i32(&mut out, s.round_corner);
    i32(&mut out, s.round_corner_ex);
    i32(&mut out, s.shadow_radius);
    i32(&mut out, s.shadow_offset_x);
    i32(&mut out, s.shadow_offset_y);
    bool(&mut out, s.vertical_auto_reverse);
    i32(&mut out, s.text_color);
    i32(&mut out, s.candidate_text_color);
    i32(&mut out, s.candidate_back_color);
    i32(&mut out, s.candidate_shadow_color);
    i32(&mut out, s.candidate_border_color);
    i32(&mut out, s.label_text_color);
    i32(&mut out, s.comment_text_color);
    i32(&mut out, s.back_color);
    i32(&mut out, s.shadow_color);
    i32(&mut out, s.border_color);
    i32(&mut out, s.hilited_text_color);
    i32(&mut out, s.hilited_back_color);
    i32(&mut out, s.hilited_shadow_color);
    i32(&mut out, s.hilited_candidate_text_color);
    i32(&mut out, s.hilited_candidate_back_color);
    i32(&mut out, s.hilited_candidate_shadow_color);
    i32(&mut out, s.hilited_candidate_border_color);
    i32(&mut out, s.hilited_label_text_color);
    i32(&mut out, s.hilited_comment_text_color);
    i32(&mut out, s.hilited_mark_color);
    i32(&mut out, s.prevpage_color);
    i32(&mut out, s.nextpage_color);
    i32(&mut out, s.client_caps);
    i32(&mut out, s.baseline);
    i32(&mut out, s.linespacing);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Snapshot {
        let mut style = UIStyle::default();
        style.font_face = "微软雅黑".to_string();
        style.font_point = 16;
        style.layout_type = LayoutType::LAYOUT_HORIZONTAL;
        style.align_type = LayoutAlignType::ALIGN_CENTER;
        style.hover_type = HoverType::HILITE;
        style.show_comment = true;
        style.back_color = 0xf9f9f9;
        style.hilited_candidate_back_color = 0x383838;
        style.round_corner = 10;
        style.shadow_radius = 8;
        style.shadow_offset_x = 4;
        style.shadow_offset_y = 4;
        style.prevpage_color = 0x7a7a7a;
        style.nextpage_color = 0x7a7a7a;
        Snapshot {
            context: Context {
                preedit: Text::new("zhuti"),
                aux: Text::new("辅助"),
                cinfo: CandidateInfo {
                    current_page: 1,
                    total_pages: 3,
                    highlighted: 1,
                    is_last_page: false,
                    candies: vec![Text::new("主题"), Text::new("主体")],
                    comments: vec![Text::new("zhǔ tí"), Text::new("zhǔ tǐ")],
                    labels: vec![Text::new("1"), Text::new("2")],
                },
            },
            status: Status {
                schema_name: "朙月拼音".to_string(),
                schema_id: "luna_pinyin".to_string(),
                ascii_mode: false,
                composing: true,
                disabled: false,
                full_shape: true,
                type_: IconType::FullShape,
            },
            style,
        }
    }

    #[test]
    fn round_trips_snapshot() {
        let snapshot = sample();
        let bytes = encode(&snapshot);
        assert_eq!(decode(&bytes), Some(snapshot));
    }

    #[test]
    fn rejects_bad_header_and_truncation() {
        let bytes = encode(&sample());
        let mut bad = bytes.clone();
        bad[0] ^= 0xff;
        assert_eq!(decode(&bad), None);
        let mut wrong_version = bytes.clone();
        wrong_version[4] = 2;
        assert_eq!(decode(&wrong_version), None);
        assert_eq!(decode(&bytes[..bytes.len() - 1]), None);
        assert_eq!(decode(&bytes[..3]), None);
    }

    #[test]
    fn handles_attributes_and_empty_strings() {
        let mut snapshot = sample();
        let mut preedit = Text::new("zhuti");
        preedit.attributes.push(TextAttribute {
            range: TextRange {
                start: 0,
                end: 5,
                cursor: -1,
            },
            type_: TextAttributeType::Highlighted,
        });
        snapshot.context.preedit = preedit;
        snapshot.context.cinfo.comments = vec![Text::default()];
        let bytes = encode(&snapshot);
        let decoded = decode(&bytes).unwrap();
        assert_eq!(decoded.context.preedit.attributes.len(), 1);
        assert_eq!(
            decoded.context.preedit.attributes[0].type_,
            TextAttributeType::Highlighted
        );
        assert_eq!(decoded.context.cinfo.comments[0].str_, "");
    }
}
