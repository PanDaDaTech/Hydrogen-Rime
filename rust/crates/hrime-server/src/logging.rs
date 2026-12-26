//! 轻量诊断日志：追加写 `%TEMP%\hrime_server.log`。
//!
//! 安装后「要注销才能用」这类问题只能在用户机器上复现，日志要能回答三个
//! 问题：服务有没有起来、起来时是不是提权的、TSF 来的请求有没有被处理。
//! 只写单文件，启动时超过 1MB 就轮转成 `hrime_server.old.log`。
//!
//! 文件句柄在进程内只打开一次、常驻复用：以前每写一行都 open/append/close，
//! 在开了实时防护的机器上会把每条按键请求都拖慢几毫秒到几十毫秒；常开句柄
//! 后写一行只是一次小的 File::write。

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
    let path = PathBuf::from(temp).join("hrime_server.log");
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

/// 写一行日志；任何 I/O 失败都静默忽略，诊断不能影响服务本身。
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
