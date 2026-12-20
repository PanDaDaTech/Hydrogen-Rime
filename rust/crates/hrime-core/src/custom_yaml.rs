//! `hrime.custom.yaml` 的行级修补。
//!
//! 用户的 `hrime.custom.yaml` 是他自己用记事本 / 旧版本改出来的：可能有 BOM、
//! CRLF、注释、缩进习惯。整份 YAML 解析再重写会把这些全冲掉，所以这里跟 C++ 侧
//! `Configurator.cpp` 的 `NormalizeCustomYaml` 一样只做行级修正：
//!
//! 有的编辑器或旧版本会把 `patch:` 下面的路径键写成顶格、行尾写成裸 CR。那样
//! rime 读到的 patch 是空节点，整份自定义（配色、字号、按程序设置）一条都不
//! 生效，而界面照样显示「已保存」。这里只把 `patch:` 之后、还是顶格、且带路径
//! 分隔符的键缩进两格，其它行原样保留。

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

    let mut out = String::new();
    for line in out_lines {
        out.push_str(&line);
        out.push_str("\r\n");
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::normalize_custom_yaml;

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
        // 顶格但不是路径键的行不能被缩进。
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
}
