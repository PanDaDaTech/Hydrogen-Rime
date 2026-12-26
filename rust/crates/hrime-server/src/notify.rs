//! 部署进度提示：改用 Windows 系统通知（托盘气泡，Win10/11 进通知中心），
//! 不再像 C++ `_ShowMessage` 那样把「正在部署 Rime / 数据同步完成 / 有错误」
//! 塞进候选窗的辅助字符串里。
//!
//! librime 的部署通知来自 `rime_api->notify` 的 `deploy` 类型（值
//! `start` / `success` / `failure`），回调可能跑在部署线程上，所以这里只做
//! 文案映射再转发给托盘线程弹气泡，不碰处理器状态，避免与管道线程死锁。
//! 通知头部的应用名和图标来自 exe 的版本资源 / 品牌图标（轻韵）；失败那条
//! 自带动作：点一下直接打开 `%TEMP%\rime.hrime` 日志目录。

use core::ffi::{c_char, c_void};
use std::ffi::CStr;
use std::sync::OnceLock;

use hrime_rime::ffi::RimeSessionId;
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;

use crate::tray::{NotifyAction, TrayNotifier};

static TRAY: OnceLock<TrayNotifier> = OnceLock::new();

/// 记下托盘通知器，之后的部署通知都经它弹出。
pub fn install(tray: &TrayNotifier) {
    let _ = TRAY.set(tray.clone());
}

fn chinese_ui() -> bool {
    let language = unsafe { GetUserDefaultUILanguage() };
    (language & 0x3ff) == 0x04
}

/// 用户数据同步完成（部署程序 `/sync` 通过 IPC 让服务端弹的系统通知）：
/// 标题（加粗）+ 正文。
pub fn sync_done_text() -> (&'static str, &'static str) {
    if chinese_ui() {
        ("数据同步完成", "轻韵用户词库与配置已同步")
    } else {
        ("User data synced", "HRime dictionaries and settings are synced")
    }
}

/// 文案沿用 C++ `_ShowMessage` 的 `deploy` 分支；失败一条改成提示点击打开
/// 日志目录（点击动作见 [`NotifyAction::OpenLogDir`]）。
fn deploy_text(value: &str) -> Option<(&'static str, &'static str, NotifyAction)> {
    match value {
        "start" => Some((
            if chinese_ui() {
                "正在部署 Rime"
            } else {
                "Deploying RIME"
            },
            if chinese_ui() {
                "轻韵正在更新配置与词库"
            } else {
                "HRime is updating its settings and dictionaries"
            },
            NotifyAction::None,
        )),
        "success" => Some((
            if chinese_ui() {
                "部署完成"
            } else {
                "Deployed"
            },
            if chinese_ui() {
                "Rime 配置与词库已更新"
            } else {
                "RIME settings and dictionaries are updated"
            },
            NotifyAction::None,
        )),
        "failure" => Some((
            if chinese_ui() {
                "部署出错"
            } else {
                "Deploy failed"
            },
            if chinese_ui() {
                "点击打开日志目录 %TEMP%\\rime.hrime"
            } else {
                "Click to open logs %TEMP%\\rime.hrime"
            },
            NotifyAction::OpenLogDir,
        )),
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
    let Some((title, body, action)) = deploy_text(&value) else {
        return;
    };
    if let Some(tray) = TRAY.get() {
        tray.notify_message(title, body, action);
    }
}

#[cfg(test)]
mod tests {
    use super::deploy_text;
    use crate::tray::NotifyAction;

    #[test]
    fn maps_deploy_values_to_messages() {
        let (title, body, action) = deploy_text("start").unwrap();
        assert!(!title.is_empty() && !body.is_empty());
        assert_eq!(action, NotifyAction::None);
        assert_eq!(deploy_text("success").unwrap().2, NotifyAction::None);
        let (title, body, action) = deploy_text("failure").unwrap();
        assert!(!title.is_empty());
        assert!(body.contains("rime.hrime"));
        assert_eq!(action, NotifyAction::OpenLogDir);
        assert!(deploy_text("unknown").is_none());
    }
}
