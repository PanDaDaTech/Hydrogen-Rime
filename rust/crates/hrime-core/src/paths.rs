//! HRime 的数据目录约定，与 C++ 侧 `RimeWithHRime/HRimeUtility.cpp` 保持一致。

use std::path::{Path, PathBuf};

/// `%APPDATA%\HRime`：注册表没改过用户目录时的默认位置。
pub fn default_user_data_dir() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(appdata).join("HRime"))
}

/// 当前生效的用户目录：优先 `HKCU\Software\Rime\HRime` 的 `RimeUserDir`，
/// 没有就落到 `%APPDATA%\HRime`。
pub fn user_data_dir() -> PathBuf {
    if let Some(dir) = registry_user_dir() {
        return dir;
    }
    default_user_data_dir().unwrap_or_else(|| PathBuf::from("."))
}

#[cfg(windows)]
fn registry_user_dir() -> Option<PathBuf> {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Rime\\HRime")
        .ok()?;
    let value: String = key.get_value("RimeUserDir").ok()?;
    if value.is_empty() {
        None
    } else {
        Some(PathBuf::from(value))
    }
}

#[cfg(not(windows))]
fn registry_user_dir() -> Option<PathBuf> {
    None
}

/// 安装后的共享数据目录：可执行文件同级的 `data\`。
pub fn shared_data_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("data")))
        .unwrap_or_else(|| PathBuf::from("data"))
}

/// 找基础配置 `hrime.yaml`：先按安装布局找 exe 同级 `data\`，再兼容从仓库里
/// 直接 `cargo run` 的布局（`rust/target/release` 往上三层是仓库根）。
pub fn find_base_config() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("data").join("hrime.yaml"));
            if let Some(root) = dir.ancestors().nth(3) {
                candidates.push(root.join("resource").join("hrime.yaml"));
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("data").join("hrime.yaml"));
        candidates.push(cwd.join("resource").join("hrime.yaml"));
    }
    candidates.into_iter().find(|path| path.is_file())
}

/// 用户自定义样式文件。
pub fn custom_config_file(user_dir: &Path) -> PathBuf {
    user_dir.join("hrime.custom.yaml")
}

/// 用户数据的同步目录：rime 的 `get_user_data_sync_dir` 默认就是
/// `用户目录/sync`，词典快照（`<dict>.userdb.txt`）也放在这里。
pub fn sync_dir(user_dir: &Path) -> PathBuf {
    user_dir.join("sync")
}

/// 日志目录：`%TEMP%\rime.hrime`，与 C++ `HRimeLogPath` 一致。
pub fn log_dir() -> PathBuf {
    std::env::var_os("TEMP")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("rime.hrime")
}
