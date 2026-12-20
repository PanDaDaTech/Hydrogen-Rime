//! 设置窗口用到的系统操作：打开文件夹/网页、启动算法服务、调用旧版命令行
//! 桥接（librime 相关操作）、文件与文件夹选择框、本地时间戳。

use std::path::{Path, PathBuf};

/// 设置程序所在目录（安装后就是程序文件夹）。
pub fn install_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// 旧版 C++ `HRimeDeployer.exe`：部署与用户词典的读写仍依赖 librime，在 Rust
/// 侧接入 librime FFI 之前，这些动作转交给同目录（或仓库 `output/`）的旧版
/// 命令行执行。它和本程序 `hrime-deployer.exe` 文件名不同，可以并存。
pub fn legacy_cli() -> Option<PathBuf> {
    let sibling = install_dir().join("HRimeDeployer.exe");
    if sibling.is_file() && !is_same_file(&sibling) {
        return Some(sibling);
    }
    if let Ok(current) = std::env::current_exe() {
        for ancestor in current.ancestors().skip(1) {
            let candidate = ancestor.join("output").join("HRimeDeployer.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn is_same_file(path: &Path) -> bool {
    match (
        std::fs::canonicalize(path),
        std::env::current_exe().and_then(|exe| std::fs::canonicalize(exe)),
    ) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// 以命令行参数跑一次旧版 HRimeDeployer.exe，返回是否成功（退出码 0）。
pub fn run_legacy(args: &[&str]) -> Result<(), String> {
    let exe = legacy_cli().ok_or_else(|| {
        "找不到 HRimeDeployer.exe（部署与词典操作暂由旧版命令行代劳）".to_string()
    })?;
    let status = std::process::Command::new(&exe)
        .args(args)
        .status()
        .map_err(|err| format!("启动 {} 失败：{err}", exe.display()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("旧版命令行返回失败（退出码 {:?}）", status.code()))
    }
}

/// 启动算法服务：无参数是「已运行则先关再起」，`/q` 是退出。
pub fn launch_server(args: Option<&str>) -> Result<(), String> {
    let exe = install_dir().join("HRimeServer.exe");
    if !exe.is_file() {
        return Err("找不到 HRimeServer.exe".to_string());
    }
    let mut command = std::process::Command::new(&exe);
    if let Some(args) = args {
        command.arg(args);
    }
    command
        .spawn()
        .map(|_| ())
        .map_err(|err| err.to_string())
}

#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn active_window() -> windows_sys::Win32::Foundation::HWND {
    unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow() }
}

#[cfg(windows)]
fn buffer_to_path(buffer: &[u16]) -> Option<PathBuf> {
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    if len == 0 {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(&buffer[..len])))
}

/// 用系统默认程序打开网址/文件。
#[cfg(windows)]
pub fn open_target(target: &str) -> bool {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let op = wide("open");
    let file = wide(target);
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    (result as isize) > 32
}

#[cfg(not(windows))]
pub fn open_target(_target: &str) -> bool {
    false
}

/// 用资源管理器打开文件夹。
#[cfg(windows)]
pub fn explore_folder(path: &Path) -> bool {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let op = wide("explore");
    let file = wide(&path.to_string_lossy());
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    (result as isize) > 32
}

#[cfg(not(windows))]
pub fn explore_folder(_path: &Path) -> bool {
    false
}

/// 本地时间 `YYYYMMDD-HHMM`，与 C++ `BackupStamp` 一致。
#[cfg(windows)]
pub fn timestamp() -> String {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut st) };
    format!(
        "{:04}{:02}{:02}-{:02}{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute
    )
}

#[cfg(not(windows))]
pub fn timestamp() -> String {
    "00000000-0000".to_string()
}

/// 选一个已有文件（打开对话框），取消返回 None。
#[cfg(windows)]
pub fn pick_open_file(title: &str, filter_name: &str, filter_ext: &str) -> Option<PathBuf> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    let filter: Vec<u16> = format!(
        "{filter_name} (*.{filter_ext})\0*.{filter_ext}\0所有文件 (*.*)\0*.*\0\0"
    )
    .encode_utf16()
    .collect();
    let title_w = wide(title);
    let mut buffer = vec![0u16; 1024];
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = active_window();
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = buffer.as_mut_ptr();
    ofn.nMaxFile = buffer.len() as u32;
    ofn.lpstrTitle = title_w.as_ptr();
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST;
    if unsafe { GetOpenFileNameW(&mut ofn) } == 0 {
        return None;
    }
    buffer_to_path(&buffer)
}

#[cfg(not(windows))]
pub fn pick_open_file(_title: &str, _filter_name: &str, _filter_ext: &str) -> Option<PathBuf> {
    None
}

/// 选保存路径（另存为对话框），带默认文件名与扩展名。
#[cfg(windows)]
pub fn pick_save_file(
    title: &str,
    default_name: &str,
    filter_name: &str,
    filter_ext: &str,
) -> Option<PathBuf> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetSaveFileNameW, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    let filter: Vec<u16> = format!(
        "{filter_name} (*.{filter_ext})\0*.{filter_ext}\0所有文件 (*.*)\0*.*\0\0"
    )
    .encode_utf16()
    .collect();
    let title_w = wide(title);
    let ext_w = wide(filter_ext);
    let mut buffer = vec![0u16; 1024];
    for (slot, unit) in buffer.iter_mut().zip(default_name.encode_utf16()) {
        *slot = unit;
    }
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = active_window();
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = buffer.as_mut_ptr();
    ofn.nMaxFile = buffer.len() as u32;
    ofn.lpstrTitle = title_w.as_ptr();
    ofn.lpstrDefExt = ext_w.as_ptr();
    ofn.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST;
    if unsafe { GetSaveFileNameW(&mut ofn) } == 0 {
        return None;
    }
    buffer_to_path(&buffer)
}

#[cfg(not(windows))]
pub fn pick_save_file(
    _title: &str,
    _default_name: &str,
    _filter_name: &str,
    _filter_ext: &str,
) -> Option<PathBuf> {
    None
}

/// 选一个文件夹（用于整机备份的导出/还原），取消返回 None。
#[cfg(windows)]
pub fn pick_folder(title: &str) -> Option<PathBuf> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{
        BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW, SHBrowseForFolderW,
        SHGetPathFromIDListW,
    };
    let title_w = wide(title);
    let mut display = vec![0u16; 260];
    let mut path_buf = vec![0u16; 260];
    let browse = BROWSEINFOW {
        hwndOwner: active_window(),
        pidlRoot: std::ptr::null_mut(),
        pszDisplayName: display.as_mut_ptr(),
        lpszTitle: title_w.as_ptr(),
        ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
        lpfn: None,
        lParam: 0,
        iImage: 0,
    };
    unsafe {
        let pidl = SHBrowseForFolderW(&browse);
        if pidl.is_null() {
            return None;
        }
        let ok = SHGetPathFromIDListW(pidl, path_buf.as_mut_ptr());
        CoTaskMemFree(pidl as *const core::ffi::c_void);
        if ok == 0 {
            return None;
        }
    }
    buffer_to_path(&path_buf)
}

#[cfg(not(windows))]
pub fn pick_folder(_title: &str) -> Option<PathBuf> {
    None
}
