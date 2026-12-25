//! 服务端回给 TSF 的文本响应协议，对应 C++ `RimeWithHRimeHandler::_Respond`。
//!
//! 响应是一段 UTF-16 文本：先写 `action=commit,status,ctx,config,style` 头声明
//! 本次包含哪些段，再逐行写 `key=value`，最后一行单独一个 `.` 结束（TSF 侧
//! `ResponseParser` 的读法）。

/// 转义文本里的 `\`、换行、制表符，对应 C++ `escape_string`。
pub fn escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
    out
}

/// `escape` 的逆操作，对应 C++ `unescape_string`。
pub fn unescape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => break,
        }
    }
    out
}

/// 一行行的响应构造器。
#[derive(Default)]
pub struct Response {
    actions: Vec<&'static str>,
    body: String,
}

impl Response {
    pub fn new() -> Self {
        Self::default()
    }

    /// 记录一个 `action=` 段名；重复的不会再加。
    pub fn action(&mut self, name: &'static str) {
        if !self.actions.contains(&name) {
            self.actions.push(name);
        }
    }

    /// 追加一行 `key=value`（自动补换行）。
    pub fn line(&mut self, line: &str) {
        self.body.push_str(line);
        self.body.push('\n');
    }

    /// 追加一段不带换行的原文（`ctx.cand=` 这种压缩成一行的大段内容用）。
    pub fn push(&mut self, text: &str) {
        self.body.push_str(text);
    }

    /// 拼出最终响应文本：`action=...` 头 + 正文 + `.\n`。
    ///
    /// 正文为空时直接接终止行（与 C++ `_Respond` 一致，`action=noop\n.\n`），
    /// 不要多补一个空行。
    pub fn finish(self) -> String {
        let header = if self.actions.is_empty() {
            "action=noop\n".to_string()
        } else {
            format!("action={}\n", self.actions.join(","))
        };
        let mut out = String::with_capacity(header.len() + self.body.len() + 3);
        out.push_str(&header);
        out.push_str(&self.body);
        if !self.body.is_empty() && !self.body.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(".\n");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_round_trips() {
        let raw = "第一行\n第二行\t制表\\反斜杠";
        let escaped = escape(raw);
        assert_eq!(escaped, "第一行\\n第二行\\t制表\\\\反斜杠");
        assert_eq!(unescape(&escaped), raw);
        // 未知转义按 C++ 的规则去掉反斜杠。
        assert_eq!(unescape("\\a\\"), "a");
    }

    #[test]
    fn response_writes_action_header_and_terminator() {
        let mut r = Response::new();
        r.action("status");
        r.line("status.ascii_mode=0");
        r.action("config");
        r.line("config.inline_preedit=1");
        assert_eq!(
            r.finish(),
            "action=status,config\nstatus.ascii_mode=0\nconfig.inline_preedit=1\n.\n"
        );
    }

    #[test]
    fn empty_response_is_noop() {
        assert_eq!(Response::new().finish(), "action=noop\n.\n");
    }
}
