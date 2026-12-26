//! 给 HRimeServer.exe 嵌入轻韵品牌图标与版本资源：任务栏、通知头部的应用名
//! 取自版本资源的 FileDescription，图标取自这里嵌入的 `hrime.ico`。

fn version_u64(v: &str) -> u64 {
    let mut parts = v.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
    let major = parts.next().unwrap_or(0) & 0xffff;
    let minor = parts.next().unwrap_or(0) & 0xffff;
    let patch = parts.next().unwrap_or(0) & 0xffff;
    (major << 48) | (minor << 32) | (patch << 16)
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../../resource/hrime.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let icon = manifest.join("../../../resource/hrime.ico");
    let icon = icon.canonicalize().unwrap_or(icon);

    let mut res = winresource::WindowsResource::new();
    res.set_icon(icon.to_string_lossy().replace('\\', "/").as_str());
    res.set_language(0x0804);
    res.set("ProductName", "轻韵");
    res.set("FileDescription", "轻韵");
    res.set("CompanyName", "PanDaDaTech");
    res.set("LegalCopyright", "Copyleft RIME Developers");
    res.set("OriginalFilename", "HRimeServer.exe");
    res.set("InternalName", "HRimeServer");
    let version = version_u64(env!("CARGO_PKG_VERSION"));
    res.set_version_info(winresource::VersionInfo::FILEVERSION, version);
    res.set_version_info(winresource::VersionInfo::PRODUCTVERSION, version);
    if let Err(err) = res.compile() {
        panic!("编译 HRimeServer 资源失败：{err}");
    }
}
