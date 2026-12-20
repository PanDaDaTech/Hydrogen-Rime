//! 输入方案（`schema_list`）的读写：对应 `default.custom.yaml` 里
//! `patch: schema_list:` 这一块。
//!
//! 旧窗口走 librime levers 的 switcher_settings 接口读写；Rust 这边不依赖
//! librime，直接按行改 YAML：只替换 `schema_list` 块，文件里别的键、注释原样保留。

use crate::config::parse_first_document;
use crate::custom_yaml::{join_crlf, patch_section, split_lines};

pub const PINYIN_SCHEMA: &str = "rime_mint";
pub const WUBI_SCHEMA: &str = "wubi86_jidian";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SchemaMode {
    Pinyin,
    Wubi,
    Mixed,
}

impl SchemaMode {
    /// 与旧窗口 `GetSchemaMode` 一致：两个都在是混输，有五笔是五笔，其余算拼音。
    pub fn from_ids(ids: &[String]) -> Self {
        let pinyin = ids.iter().any(|id| id == PINYIN_SCHEMA);
        let wubi = ids.iter().any(|id| id == WUBI_SCHEMA);
        if pinyin && wubi {
            SchemaMode::Mixed
        } else if wubi {
            SchemaMode::Wubi
        } else {
            SchemaMode::Pinyin
        }
    }

    /// 写进 `schema_list` 的顺序：混输必须五笔在前，rime 拿第一项当默认方案，
    /// 拼音是挂在五笔方案里反查的（与 `SetSchemaMode` 注释一致）。
    pub fn ids(self) -> &'static [&'static str] {
        match self {
            SchemaMode::Pinyin => &[PINYIN_SCHEMA],
            SchemaMode::Wubi => &[WUBI_SCHEMA],
            SchemaMode::Mixed => &[WUBI_SCHEMA, PINYIN_SCHEMA],
        }
    }
}

/// 从 `default.custom.yaml` 文本里读 `schema_list`（`patch:` 下优先，也兼容顶格写法）。
pub fn read_schema_list(text: &str) -> Vec<String> {
    let Some(doc) = parse_first_document(text) else {
        return Vec::new();
    };
    let list = doc["patch"]["schema_list"]
        .as_vec()
        .or_else(|| doc["schema_list"].as_vec());
    let Some(list) = list else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|item| item["schema"].as_str())
        .map(|id| id.to_string())
        .collect()
}

/// 只替换 `patch:` 段里的 `schema_list` 块（连同它下面的列表项）；没有就插到
/// `patch:` 段末尾；连 `patch:` 都没有就在文件末尾补一个。换行统一成 CRLF。
pub fn write_schema_list(text: &str, ids: &[&str]) -> String {
    let mut lines: Vec<String> = split_lines(text)
        .iter()
        .map(|line| (*line).to_string())
        .collect();
    let block = schema_block(ids);

    match patch_section(&lines) {
        Some((start, end)) => {
            let found = (start + 1..end)
                .find(|&idx| lines[idx].trim_start().starts_with("schema_list:"));
            if let Some(idx) = found {
                let block_end = schema_list_end(&lines, idx, end);
                lines.splice(idx..block_end, block);
            } else {
                let mut at = end;
                while at > start + 1 && lines[at - 1].trim().is_empty() {
                    at -= 1;
                }
                lines.splice(at..at, block);
            }
        }
        None => {
            if lines.last().is_some_and(|line| !line.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push("patch:".to_string());
            lines.extend(block);
        }
    }
    join_crlf(lines)
}

fn schema_block(ids: &[&str]) -> Vec<String> {
    let mut block = vec!["  schema_list:".to_string()];
    for id in ids {
        block.push(format!("    - schema: {id}"));
    }
    block
}

/// `schema_list:` 那一行往下、属于这个块的最后一行之后的下标：缩进比它深
/// 的行都算；空行只有当后面还跟着更深缩进的行时才算进来。
fn schema_list_end(lines: &[String], idx: usize, end: usize) -> usize {
    let base_indent = indent_width(&lines[idx]);
    let mut at = idx + 1;
    while at < end {
        let line = &lines[at];
        if line.trim().is_empty() {
            let more_indented_after = (at + 1..end)
                .find(|&next| !lines[next].trim().is_empty())
                .is_some_and(|next| indent_width(&lines[next]) > base_indent);
            if more_indented_after {
                at += 1;
                continue;
            }
            break;
        }
        if indent_width(line) > base_indent {
            at += 1;
        } else {
            break;
        }
    }
    at
}

fn indent_width(line: &str) -> usize {
    line.chars().take_while(|c| *c == ' ' || *c == '\t').count()
}

#[cfg(test)]
mod tests {
    use super::{SchemaMode, read_schema_list, write_schema_list};

    fn ids(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn mode_maps_both_directions() {
        assert_eq!(
            SchemaMode::from_ids(&ids(&["rime_mint"])),
            SchemaMode::Pinyin
        );
        assert_eq!(
            SchemaMode::from_ids(&ids(&["wubi86_jidian"])),
            SchemaMode::Wubi
        );
        assert_eq!(
            SchemaMode::from_ids(&ids(&["rime_mint", "wubi86_jidian"])),
            SchemaMode::Mixed
        );
        assert_eq!(SchemaMode::from_ids(&[]), SchemaMode::Pinyin);
        // 混输写出来五笔在前
        assert_eq!(
            SchemaMode::Mixed.ids(),
            &["wubi86_jidian", "rime_mint"]
        );
    }

    #[test]
    fn reads_installed_default_custom() {
        let text = "# Rime default settings\n\npatch:\n  schema_list:\n    - schema: wubi86_jidian\n    - schema: rime_mint\n";
        assert_eq!(
            read_schema_list(text),
            ids(&["wubi86_jidian", "rime_mint"])
        );
        assert!(read_schema_list("").is_empty());
        assert!(read_schema_list("patch:\n  other/key: 1\n").is_empty());
    }

    #[test]
    fn replaces_existing_list_and_keeps_other_keys() {
        let input = "patch:\r\n  schema_list:\r\n    - schema: rime_mint\r\n    - schema: wubi86_jidian\r\n  style/color_scheme: custom\r\nother:\r\n  x: 1\r\n";
        let out = write_schema_list(input, &["rime_mint"]);
        assert_eq!(
            out,
            "patch:\r\n  schema_list:\r\n    - schema: rime_mint\r\n  style/color_scheme: custom\r\nother:\r\n  x: 1\r\n"
        );
        assert_eq!(read_schema_list(&out), ids(&["rime_mint"]));
    }

    #[test]
    fn inserts_into_patch_when_missing() {
        let input = "patch:\r\n  style/color_scheme: custom\r\n\r\nother:\r\n  x: 1\r\n";
        let out = write_schema_list(input, &["wubi86_jidian", "rime_mint"]);
        assert_eq!(
            out,
            "patch:\r\n  style/color_scheme: custom\r\n  schema_list:\r\n    - schema: wubi86_jidian\r\n    - schema: rime_mint\r\n\r\nother:\r\n  x: 1\r\n"
        );
        assert_eq!(
            read_schema_list(&out),
            ids(&["wubi86_jidian", "rime_mint"])
        );
    }

    #[test]
    fn creates_patch_when_file_has_none() {
        let out = write_schema_list("# note\n", &["rime_mint"]);
        assert_eq!(
            out,
            "# note\r\n\r\npatch:\r\n  schema_list:\r\n    - schema: rime_mint\r\n"
        );
        assert_eq!(read_schema_list(&out), ids(&["rime_mint"]));
    }

    #[test]
    fn keeps_comments_inside_patch_but_replaces_list_block() {
        let input = "patch:\n  # keep me\n  schema_list:\n    - schema: rime_mint\n  app_schemas/cmd.exe: rime_mint\n";
        let out = write_schema_list(input, &["wubi86_jidian"]);
        assert_eq!(
            out,
            "patch:\r\n  # keep me\r\n  schema_list:\r\n    - schema: wubi86_jidian\r\n  app_schemas/cmd.exe: rime_mint\r\n"
        );
    }
}
