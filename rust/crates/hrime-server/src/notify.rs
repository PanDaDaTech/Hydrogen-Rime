//! 部署进度提示：改用 Windows 系统通知（托盘气泡，Win10/11 进通知中心），
//! 不再像 C++ `_ShowMessage` 那样把「正在部署 Rime / 数据同步完成 / 有错误」
//! 塞进候选窗的辅助字符串里。
//!
//! librime 的部署通知来自 `rime_api->notify` 的 `deploy` 类型（值
//! `start` / `success` / `failure`），回调可能跑在部署线程上，所以这里只做
//! 文案映射再转发给托盘线程弹气泡，不碰处理器状态，避免与管道线程死锁。

use core::ffi::{c_char, c_void};
use std::ffi::CStr;
use std::sync::OnceLock;

use hrime_rime::ffi::RimeSessionId;
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;

use crate::tray::TrayNotifier;

static TRAY: OnceLock<TrayNotifier> = OnceLock::new();

/// 记下托盘通知器，之后的部署通知都经它弹出。
pub fn install(tray: &TrayNotifier) {
    let _ = TRAY.set(tray.clone());
}

fn chinese_ui() -> bool {
    let language = unsafe { GetUserDefaultUILanguage() };
    (language & 0x3ff) == 0x04
}

/// 与 C++ `_ShowMessage` 的 `deploy` 分支文案一致。
fn deploy_text(value: &str) -> Option<&'static str> {
    match value {
        "start" => Some(if chinese_ui() {
            "正在部署 Rime"
        } else {
            "Deploying RIME"
        }),
        "success" => Some(if chinese_ui() {
            "数据同步完成"
        } else {
            "Deployed"
        }),
        "failure" => Some(if chinese_ui() {
            "有错误，请查看日志 %TEMP%\\rime.hrime\\rime.hrime.*.INFO"
        } else {
            "There is an error, please check the logs %TEMP%\\rime.hrime\\rime.hrime.*.INFO"
        }),
        _ => None,
    }
}

/// 注册给 `Rime::set_notification_handler` 的回调。`deploy` 之外的类型
/// （`schema` 方案名、`option` 开关提示）原本显示在候选窗里，候选窗尚未迁移，
/// 这里先忽略。
pub unsafe extern "C" fn on_rime_notify(
    _context: *mut c_void,
    _session: RimeSessionId,
    message_type: *const c_char,
    message_value: *const c_char,
) {
    if message_type.is_null() || message_value.is_null() {
        return;
    }
    let kind = unsafe { CStr::from_ptr(message_type) }.to_string_lossy();
    if kind != "deploy" {
        return;
    }
    let value = unsafe { CStr::from_ptr(message_value) }.to_string_lossy();
    let Some(text) = deploy_text(&value) else {
        return;
    };
    if let Some(tray) = TRAY.get() {
        tray.notify_message(text);
    }
}

#[cfg(test)]
mod tests {
    use super::deploy_text;

    #[test]
    fn maps_deploy_values_to_messages() {
        assert!(deploy_text("start").is_some());
        assert!(deploy_text("success").is_some());
        let failure = deploy_text("failure").unwrap();
        assert!(failure.contains("rime.hrime"));
        assert!(deploy_text("unknown").is_none());
    }
}
