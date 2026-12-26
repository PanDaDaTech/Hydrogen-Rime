//! 轻量诊断日志：追加写 `%TEMP%\hrime_deployer.log`（命令行启动、单实例转发、
//! 设置窗口创建），安装后「右键打开设置没反应」时用来看部署器有没有被拉起。
//!
//! 文件句柄进程内常开复用，打开设置页时不再每行 open/close（实时防护下后者
//! 本身就能拖慢启动）。

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

const MAX_LOG_BYTES: u64 = 1024 * 1024;

static LOG_FILE: OnceLock<Option<Mutex<File>>> = OnceLock::new();

fn open_log() -> Option<Mutex<File>> {
    let temp = std::env::var_os("TEMP").or_else(|| std::env::var_os("TMP"))?;
    let path = PathBuf::from(temp).join("hrime_deployer.log");
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > MAX_LOG_BYTES {
            let _ = fs::rename(&path, path.with_extension("old.log"));
        }
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .ok()
        .map(Mutex::new)
}

fn timestamp() -> String {
    let mut st = SYSTEMTIME {
        wYear: 0,
        wMonth: 0,
        wDayOfWeek: 0,
        wDay: 0,
        wHour: 0,
        wMinute: 0,
        wSecond: 0,
        wMilliseconds: 0,
    };
    unsafe { GetLocalTime(&mut st) };
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        st.wHour, st.wMinute, st.wSecond, st.wMilliseconds
    )
}

pub fn write(args: std::fmt::Arguments<'_>) {
    let Some(file) = LOG_FILE.get_or_init(open_log).as_ref() else {
        return;
    };
    let Ok(mut file) = file.lock() else {
        return;
    };
    let _ = writeln!(
        &mut *file,
        "[{}] [{}] {}",
        timestamp(),
        std::process::id(),
        args
    );
}

#[macro_export]
macro_rules! log_line {
    ($($arg:tt)*) => {
        $crate::logging::write(format_args!($($arg)*))
    };
}
