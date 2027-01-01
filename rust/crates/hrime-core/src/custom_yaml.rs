//! `hrime.custom.yaml` 的行级读写。

/// 与 `Configurator.cpp:NormalizeCustomYaml` 行为一致。
///
/// 只做修正，不负责写盘；返回 `Some(修正后的全文)` 表示有改动。
/// 换行符沿用原实现的处理方式：只要有改动，统一重排成 CRLF。
pub fn normalize_custom_yaml(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut lines: Vec<&str> = Vec::new();
    let mut i = 0usize;
    while i <= text.len() {
        match text[i..].find(['\r', '\n']) {
            None => {
                lines.push(&text[i..]);
                break;
            }
            Some(offset) => {
                let end = i + offset;
                lines.push(&text[i..end]);
                let is_crlf =
                    bytes[end] == b'\r' && end + 1 < bytes.len() && bytes[end + 1] == b'\n';
                i = if is_crlf { end + 2 } else { end + 1 };
            }
        }
    }

    let mut changed = false;
    let mut in_patch = false;
    let mut out_lines: Vec<String> = Vec::with_capacity(lines.len());
    for line in lines {
        if line == "patch:" {
            in_patch = true;
            out_lines.push(line.to_string());
            continue;
        }
        if !in_patch
            || line.is_empty()
            || line.starts_with(' ')
            || line.starts_with('\t')
            || line.starts_with('#')
        {
            out_lines.push(line.to_string());
            continue;
        }
        // 只碰路径式键（style/... app_options/... app_schemas/...），
        // 用户写的其它顶层结构不动。
        if !line.contains('/') {
            out_lines.push(line.to_string());
            continue;
        }
        out_lines.push(format!("  {line}"));
        changed = true;
    }
    if !changed {
        return None;
    }

    Some(join_crlf(out_lines))
}

/// 在 `patch:` 段里写一个标量键（`style/layout/corner_radius: 16`）：
/// 已有就改那一行，没有就插到 patch 段末尾；文件里没有 `patch:` 段就补一个。
///
/// 只有被改的那一行会变，其它行（注释、缩进、顺序）原样保留，换行统一成 CRLF。
pub fn set_patch_value(text: &str, key: &str, value: &str) -> String {
    let mut lines: Vec<String> = split_lines(text)
        .iter()
        .map(|line| (*line).to_string())
        .collect();
    let new_line = format!("  {key}: {value}");
    match patch_section(&lines) {
        Some((start, end)) => match find_key_line(&lines, start, end, key) {
            Some(idx) => lines[idx] = new_line,
            None => lines.insert(end, new_line),
        },
        None => {
            if lines.last().is_some_and(|line| !line.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push("patch:".to_string());
            lines.push(new_line);
        }
    }
    join_crlf(lines)
}

/// 删掉 `patch:` 段里的某个键；本来就没有就原样返回。
pub fn remove_patch_key(text: &str, key: &str) -> String {
    let mut lines: Vec<String> = split_lines(text)
        .iter()
        .map(|line| (*line).to_string())
        .collect();
    let Some((start, end)) = patch_section(&lines) else {
        return text.to_string();
    };
    let Some(idx) = find_key_line(&lines, start, end, key) else {
        return text.to_string();
    };
    lines.remove(idx);
    join_crlf(lines)
}

fn find_key_line_ci(lines: &[String], start: usize, end: usize, key: &str) -> Option<usize> {
    for (idx, line) in lines.iter().enumerate().take(end).skip(start + 1) {
        let trimmed = line.trim_start();
        if trimmed.len() > key.len()
            && trimmed.is_char_boundary(key.len())
            && trimmed[..key.len()].eq_ignore_ascii_case(key)
            && trimmed.as_bytes()[key.len()] == b':'
        {
            return Some(idx);
        }
    }
    None
}

/// 键名忽略大小写写入（用于 `app_schemas/<exe>`，exe 名本身统一小写）。
pub fn set_patch_value_ci(text: &str, key: &str, value: &str) -> String {
    let mut lines: Vec<String> = split_lines(text)
        .iter()
        .map(|line| (*line).to_string())
        .collect();
    let new_line = format!("  {key}: {value}");
    match patch_section(&lines) {
        Some((start, end)) => match find_key_line_ci(&lines, start, end, key) {
            Some(idx) => lines[idx] = new_line,
            None => lines.insert(end, new_line),
        },
        None => {
            if lines.last().is_some_and(|line| !line.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push("patch:".to_string());
            lines.push(new_line);
        }
    }
    join_crlf(lines)
}

/// 键名忽略大小写删除（清理用户手写的 `app_schemas/DEVENV.exe` 等大小写混合键）。
pub fn remove_patch_key_ci(text: &str, key: &str) -> String {
    let mut text = text.to_string();
    loop {
        let lines: Vec<String> = split_lines(&text).iter().map(|s| s.to_string()).collect();
        let Some((start, end)) = patch_section(&lines) else {
            break;
        };
        let Some(idx) = find_key_line_ci(&lines, start, end, key) else {
            break;
        };
        let mut next = lines;
        next.remove(idx);
        text = join_crlf(next);
    }
    text
}

/// 单个 YAML 标量写成单引号字符串：字体串（带 `:` 和 `,`）、格式串（`%s`）等
/// 都走这里，里面的 `'` 按 YAML 规则写成两个 `'`。
pub fn quote_scalar(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// `Some(value)` 写键，`None` 删键。供「跟随系统要补 dark，浅 / 深要删 dark」用。
pub fn set_or_remove_patch_value(text: &str, key: &str, value: Option<&str>) -> String {
    match value {
        Some(value) => set_patch_value(text, key, value),
        None => remove_patch_key(text, key),
    }
}

pub(crate) fn split_lines(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let start = i;
        while i < bytes.len() && bytes[i] != b'\r' && bytes[i] != b'\n' {
            i += 1;
        }
        lines.push(&text[start..i]);
        if i < bytes.len() {
            if bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i += 2;
            } else {
                i += 1;
            }
        }
    }
    lines
}

pub(crate) fn is_top_level(line: &str) -> bool {
    !line.is_empty() && !line.starts_with(' ') && !line.starts_with('\t')
}

/// `patch:` 段的起止下标：`start` 是 `patch:` 那一行，`end` 是下一个顶格行
/// （或文件末尾）。
pub(crate) fn patch_section(lines: &[String]) -> Option<(usize, usize)> {
    let start = lines
        .iter()
        .position(|line| is_top_level(line) && line.trim_end() == "patch:")?;
    let end = lines
        .iter()
        .enumerate()
        .skip(start + 1)
        .find(|(_, line)| is_top_level(line))
        .map(|(idx, _)| idx)
        .unwrap_or(lines.len());
    Some((start, end))
}

fn find_key_line(lines: &[String], start: usize, end: usize, key: &str) -> Option<usize> {
    for (idx, line) in lines.iter().enumerate().take(end).skip(start + 1) {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix(key) {
            if rest.starts_with(':') {
                return Some(idx);
            }
        }
    }
    None
}

pub(crate) fn join_crlf(lines: Vec<String>) -> String {
    let mut out = String::new();
    for line in lines {
        out.push_str(&line);
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{
        normalize_custom_yaml, remove_patch_key, set_or_remove_patch_value, set_patch_value,
    };

    #[test]
    fn indents_bare_path_keys_after_patch() {
        let input = "patch:\r\nstyle/color_scheme: win11light\r\nstyle/font_point: 14\r\n";
        let fixed = normalize_custom_yaml(input).expect("should change");
        assert_eq!(
            fixed,
            "patch:\r\n  style/color_scheme: win11light\r\n  style/font_point: 14\r\n\r\n"
        );
    }

    #[test]
    fn already_indented_is_untouched() {
        let input = "patch:\n  style/color_scheme: win11light\n";
        assert!(normalize_custom_yaml(input).is_none());
    }

    #[test]
    fn leaves_lines_before_patch_alone() {
        let input = "# comment\r\nother/key: 1\r\npatch:\r\nstyle/font_point: 14\r\n";
        let fixed = normalize_custom_yaml(input).expect("should change");
        assert!(fixed.starts_with("# comment\r\nother/key: 1\r\npatch:\r\n  style/font_point: 14"));
        assert!(!fixed.contains("  other/key"));
    }

    #[test]
    fn handles_bare_cr_and_tabs_and_comments() {
        let input = "patch:\rstyle/a: 1\r\tignored/indent: 1\r# c/x: 1\rplain: 1\r";
        let fixed = normalize_custom_yaml(input).expect("should change");
        assert_eq!(
            fixed,
            "patch:\r\n  style/a: 1\r\n\tignored/indent: 1\r\n# c/x: 1\r\nplain: 1\r\n\r\n"
        );
    }

    #[test]
    fn set_creates_patch_section_when_missing() {
        assert_eq!(
            set_patch_value("", "style/layout/corner_radius", "16"),
            "patch:\r\n  style/layout/corner_radius: 16\r\n"
        );
        assert_eq!(
            set_patch_value("# note\nother: 1\n", "style/color_scheme", "win11dark"),
            "# note\r\nother: 1\r\n\r\npatch:\r\n  style/color_scheme: win11dark\r\n"
        );
    }

    #[test]
    fn set_replaces_existing_line_and_keeps_the_rest() {
        let input = "# mine\r\npatch:\r\n  style/color_scheme: win11light\r\n  # keep me\r\n  app_schemas/cmd.exe: rime_mint\r\nother:\r\n  x: 1\r\n";
        let out = set_patch_value(input, "style/color_scheme", "custom");
        assert_eq!(
            out,
            "# mine\r\npatch:\r\n  style/color_scheme: custom\r\n  # keep me\r\n  app_schemas/cmd.exe: rime_mint\r\nother:\r\n  x: 1\r\n"
        );
    }

    #[test]
    fn set_does_not_confuse_prefix_keys() {
        let input = "patch:\r\n  style/color_scheme_dark: win11dark\r\n";
        let out = set_patch_value(input, "style/color_scheme", "custom");
        assert_eq!(
            out,
            "patch:\r\n  style/color_scheme_dark: win11dark\r\n  style/color_scheme: custom\r\n"
        );
    }

    #[test]
    fn set_appends_before_next_top_level_section() {
        let input = "patch:\r\n  style/a: 1\r\nother:\r\n  x: 1\r\n";
        let out = set_patch_value(input, "style/b", "2");
        assert_eq!(out, "patch:\r\n  style/a: 1\r\n  style/b: 2\r\nother:\r\n  x: 1\r\n");
    }

    #[test]
    fn remove_key_only_touches_that_line() {
        let input = "patch:\r\n  style/color_scheme_dark: win11dark\r\n  style/a: 1\r\n";
        let out = remove_patch_key(input, "style/color_scheme_dark");
        assert_eq!(out, "patch:\r\n  style/a: 1\r\n");
        // 没有这个键时原样返回
        assert_eq!(remove_patch_key(out.as_str(), "style/color_scheme_dark"), out);
        // 没有 patch 段也不动
        let no_patch = "other:\r\n  x: 1\r\n";
        assert_eq!(remove_patch_key(no_patch, "style/a"), no_patch);
    }

    #[test]
    fn set_or_remove_switches_between_write_and_delete() {
        let base = "patch:\r\n  style/color_scheme: win11light\r\n";
        let with_dark = set_or_remove_patch_value(base, "style/color_scheme_dark", Some("win11dark"));
        assert_eq!(
            with_dark,
            "patch:\r\n  style/color_scheme: win11light\r\n  style/color_scheme_dark: win11dark\r\n"
        );
        let without_dark = set_or_remove_patch_value(&with_dark, "style/color_scheme_dark", None);
        assert_eq!(without_dark, base);
    }
}

#[cfg(test)]
mod ci_patch_tests {
    use super::{remove_patch_key_ci, set_patch_value_ci};

    #[test]
    fn ci_patch_replaces_and_removes_mixed_case_exe_keys() {
        let text = "patch:\r\n  app_schemas/DEVENV.exe: wubi86_jidian\r\n  app_schemas/code.exe: rime_mint\r\n";
        let replaced = set_patch_value_ci(text, "app_schemas/devenv.exe", "rime_mint");
        assert_eq!(
            replaced,
            "patch:\r\n  app_schemas/devenv.exe: rime_mint\r\n  app_schemas/code.exe: rime_mint\r\n"
        );
        let removed = remove_patch_key_ci(&replaced, "app_schemas/DEVENV.EXE");
        assert!(!removed.to_ascii_lowercase().contains("devenv.exe"));
        assert!(removed.contains("app_schemas/code.exe"));
    }
}
