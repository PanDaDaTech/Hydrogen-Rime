//! 日志诊断压缩包导出：纯 std 实现的 store-only ZIP（无第三方压缩依赖）。

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const MAX_LOG_FILES: usize = 12;
const MAX_TAIL_BYTES: u64 = 512 * 1024;

const fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut v = i as u32;
        let mut bit = 0;
        while bit < 8 {
            v = if v & 1 != 0 { 0xEDB8_8320 ^ (v >> 1) } else { v >> 1 };
            bit += 1;
        }
        table[i] = v;
        i += 1;
    }
    table
}

const CRC_TABLE: [u32; 256] = crc_table();

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for b in bytes {
        crc = CRC_TABLE[((crc ^ u32::from(*b)) & 0xff) as usize] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

fn push_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn build_zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    // DOS 1980-01-01 00:00:00，固定时间戳便于复现与测试。
    let (clock, date): (u16, u16) = (0, (1 << 5) | 1);
    let mut out = Vec::new();
    let mut dir = Vec::new();
    for (name, data) in entries {
        let name_bytes = name.as_bytes();
        let crc = crc32(data);
        let size = data.len() as u32;
        let offset = out.len() as u32;

        push_u32(&mut out, 0x0403_4b50);
        push_u16(&mut out, 20);
        push_u16(&mut out, 0x0800);
        push_u16(&mut out, 0);
        push_u16(&mut out, clock);
        push_u16(&mut out, date);
        push_u32(&mut out, crc);
        push_u32(&mut out, size);
        push_u32(&mut out, size);
        push_u16(&mut out, name_bytes.len() as u16);
        push_u16(&mut out, 0);
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);

        push_u32(&mut dir, 0x0201_4b50);
        push_u16(&mut dir, 20);
        push_u16(&mut dir, 20);
        push_u16(&mut dir, 0x0800);
        push_u16(&mut dir, 0);
        push_u16(&mut dir, clock);
        push_u16(&mut dir, date);
        push_u32(&mut dir, crc);
        push_u32(&mut dir, size);
        push_u32(&mut dir, size);
        push_u16(&mut dir, name_bytes.len() as u16);
        push_u16(&mut dir, 0);
        push_u16(&mut dir, 0);
        push_u16(&mut dir, 0);
        push_u16(&mut dir, 0);
        push_u32(&mut dir, 0);
        push_u32(&mut dir, offset);
        dir.extend_from_slice(name_bytes);
    }
    let dir_offset = out.len() as u32;
    let dir_size = dir.len() as u32;
    out.extend_from_slice(&dir);
    push_u32(&mut out, 0x0605_4b50);
    push_u16(&mut out, 0);
    push_u16(&mut out, 0);
    push_u16(&mut out, entries.len() as u16);
    push_u16(&mut out, entries.len() as u16);
    push_u32(&mut out, dir_size);
    push_u32(&mut out, dir_offset);
    push_u16(&mut out, 0);
    out
}

fn read_tail(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    let skip = len.saturating_sub(MAX_TAIL_BYTES);
    if skip > 0 {
        file.seek(SeekFrom::Start(skip))?;
    }
    let mut buf = Vec::new();
    file.read_to_end(&mut buf)?;
    Ok(buf)
}

/// 打包 `log_dir` 下最近改动的日志文件与说明文本到 `dest`，返回日志文件数。
pub fn export_logs(log_dir: &Path, dest: &Path, info_text: &str) -> Result<usize, String> {
    let mut paths = Vec::new();
    if let Ok(rd) = std::fs::read_dir(log_dir) {
        for entry in rd.flatten() {
            let path = entry.path();
            let ext_ok = path
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.eq_ignore_ascii_case("log") || s.eq_ignore_ascii_case("txt"))
                .unwrap_or(false);
            if path.is_file() && ext_ok {
                paths.push(path);
            }
        }
    }
    paths.sort_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
    paths.reverse();
    paths.truncate(MAX_LOG_FILES);

    let mut entries = vec![("HRime_说明.txt".to_string(), info_text.as_bytes().to_vec())];
    for path in &paths {
        if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
            if let Ok(data) = read_tail(path) {
                entries.push((name.to_string(), data));
            }
        }
    }
    let count = entries.len() - 1;
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(dest, build_zip(&entries)).map_err(|e| e.to_string())?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::{build_zip, crc32};

    #[test]
    fn crc32_known_vector_and_zip_layout() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        let zip = build_zip(&[("a.txt".to_string(), b"hello".to_vec())]);
        assert_eq!(&zip[0..4], b"PK\x03\x04");
        assert!(zip.windows(4).any(|w| w == b"PK\x05\x06"));
        assert!(zip.windows(5).any(|w| w == b"hello"));
    }
}
