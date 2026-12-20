//! 字体族枚举与字体串处理。
//!
//! C++ 侧用 GDI 的 `EnumFontFamiliesExW` 只列中文字体（`GB2312_CHARSET`），
//! 这里保持一致：`@` 开头的竖排变体不列。

/// 枚举本机中文字体族，按名称排序去重；非 Windows 或拿不到 DC 时返回空。
#[cfg(windows)]
pub fn font_families() -> Vec<String> {
    use windows_sys::Win32::Foundation::LPARAM;
    use windows_sys::Win32::Graphics::Gdi::{
        DEFAULT_PITCH, EnumFontFamiliesExW, FF_DONTCARE, GB2312_CHARSET, GetDC, LOGFONTW,
        ReleaseDC, TEXTMETRICW,
    };

    unsafe extern "system" fn collect(
        lf: *const LOGFONTW,
        _: *const TEXTMETRICW,
        _: u32,
        lparam: LPARAM,
    ) -> i32 {
        if lf.is_null() || lparam == 0 {
            return 1;
        }
        let out = unsafe { &mut *(lparam as *mut Vec<String>) };
        let face = unsafe { &(*lf).lfFaceName };
        let len = face.iter().position(|&c| c == 0).unwrap_or(face.len());
        let name = String::from_utf16_lossy(&face[..len]);
        if !name.is_empty() && !name.starts_with('@') {
            out.push(name);
        }
        1
    }

    let mut families: Vec<String> = Vec::new();
    // SAFETY: hdc 来自 GetDC，非空才用并配对 ReleaseDC；回调只在本调用期间
    // 访问栈上的 families。
    unsafe {
        let hdc = GetDC(std::ptr::null_mut());
        if !hdc.is_null() {
            let mut filter: LOGFONTW = std::mem::zeroed();
            filter.lfCharSet = GB2312_CHARSET;
            filter.lfPitchAndFamily = DEFAULT_PITCH | FF_DONTCARE;
            EnumFontFamiliesExW(
                hdc,
                &filter,
                Some(collect),
                (&mut families as *mut Vec<String>) as LPARAM,
                0,
            );
            ReleaseDC(std::ptr::null_mut(), hdc);
        }
    }
    families.sort();
    families.dedup();
    families
}

#[cfg(not(windows))]
pub fn font_families() -> Vec<String> {
    Vec::new()
}

/// 字体串的首选字族：`"Segoe UI Emoji:23:23, Microsoft YaHei"` 取 `Segoe UI Emoji`；
/// 首段可能带 `:style:weight` 后缀，先按 `:` 截断。与 C++ `PrimaryFamily` 一致。
pub fn primary_family(face: &str) -> String {
    let head = face.split(',').next().unwrap_or("");
    let head = head.split(':').next().unwrap_or("");
    head.trim().to_string()
}

/// 把首选字族换成 `family`，保留逗号后面的补充字体 / 字符范围段
/// （如 `font_face` 默认值里的 emoji 回退链）。与 C++ `SetCurrentFontFace` 一致。
pub fn merge_family(face: &str, family: &str) -> String {
    match face.find(',') {
        Some(idx) => format!("{family}{}", &face[idx..]),
        None => family.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::{merge_family, primary_family};

    #[test]
    fn primary_family_strips_ranges_and_style_suffix() {
        assert_eq!(primary_family("Microsoft YaHei"), "Microsoft YaHei");
        assert_eq!(
            primary_family("Segoe UI Emoji:23:23, Segoe UI, Microsoft YaHei"),
            "Segoe UI Emoji"
        );
        assert_eq!(primary_family("Segoe UI:bold, Fallback"), "Segoe UI");
        assert_eq!(primary_family(""), "");
    }

    #[test]
    fn merge_family_keeps_tail_after_comma() {
        assert_eq!(merge_family("Microsoft YaHei", "DengXian"), "DengXian");
        assert_eq!(
            merge_family("Segoe UI Emoji:23:23, Segoe UI, Microsoft YaHei", "DengXian"),
            "DengXian, Segoe UI, Microsoft YaHei"
        );
    }
}
