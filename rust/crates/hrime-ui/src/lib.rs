//! 轻韵 HRime 候选窗（Rust + CPUI 迁移版）。
//!
//! - `protocol.rs`：C++ 薄胶水交来的 `Context + Status + UIStyle` 二进制状态。
//! - `layout.rs`：纯布局计算（候选、预编辑、注释、分页、阴影/边框留白）。
//! - `window.rs`：CPUI 窗口线程、输入交互、绘制与超时隐藏。
//! - `view.rs`：候选视图模型（演示程序 `main.rs` 共用）。
//!
//! 对 C++ 侧导出 `hrime_ui_*` 的 C ABI，`HRimeUI/HRimeUI.cpp` 只负责把
//! `hrime::UI` 调用转发到这里。C++ 那边的 `UICallbackFunc` 由
//! [`window::CB_SELECT`] 等回调事件驱动。
//!
//! 还没做到的（旧 C++ 实现有、这里暂时简化）：竖排文字逐字旋转（按竖排处理）、
//! 自定义字体族（使用 CPUI 的界面字体）、全屏输入法布局、预览窗拖拽。

#![cfg(windows)]

pub mod layout;
pub mod protocol;
pub mod view;
pub mod window;

use std::ffi::c_void;

use crate::window::UiHandle;

type UiCallback = Option<extern "C" fn(*mut c_void, i32, i32)>;

/// 创建候选窗句柄（内部起 CPUI 线程）；`preview_mode` 非 0 表示设置页预览。
#[unsafe(no_mangle)]
pub extern "C" fn hrime_ui_create(_parent: *mut c_void, preview_mode: i32) -> *mut UiHandle {
    Box::into_raw(UiHandle::spawn(preview_mode != 0))
}

/// 销毁句柄；`full` 非 0 关闭窗口并回收线程，否则只隐藏窗口留着复用。
///
/// # Safety
/// `handle` 必须是 [`hrime_ui_create`] 返回且尚未销毁的指针。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hrime_ui_destroy(handle: *mut UiHandle, full: i32) {
    if handle.is_null() {
        return;
    }
    let mut boxed = unsafe { Box::from_raw(handle) };
    boxed.destroy(full != 0);
}

/// 注册鼠标交互回调（选词/悬停/翻页/滚轮）。
///
/// # Safety
/// `handle` 必须有效；`callback` 必须能在任意线程被调用（C++ 侧用
/// `PostMessage` 转回 TSF 线程）。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hrime_ui_set_callback(
    handle: *mut UiHandle,
    callback: UiCallback,
    userdata: *mut c_void,
) {
    let Some(handle) = (unsafe { handle.as_ref() }) else {
        return;
    };
    let func = callback
        .map(|func| func as *const () as usize)
        .unwrap_or(0);
    handle.shared.set_callback(func, userdata as usize);
}

/// 接收一份 `Context + Status + UIStyle` 状态并触发重绘。
///
/// # Safety
/// `data` 必须指向 `len` 个有效字节；`handle` 必须有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hrime_ui_update(handle: *mut UiHandle, data: *const u8, len: u32) {
    let Some(handle) = (unsafe { handle.as_ref() }) else {
        return;
    };
    if data.is_null() || len == 0 {
        return;
    }
    let bytes = unsafe { std::slice::from_raw_parts(data, len as usize) };
    let Some(snapshot) = protocol::decode(bytes) else {
        return;
    };
    handle.shared.lock().snapshot = Some(snapshot);
    handle.shared.wake();
}

/// 显示候选窗。
///
/// # Safety
/// `handle` 必须有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hrime_ui_show(handle: *mut UiHandle) {
    if let Some(handle) = unsafe { handle.as_ref() } {
        {
            let mut inner = handle.shared.lock();
            inner.visible = true;
            inner.deadline = None;
        }
        handle.shared.wake();
    }
}

/// 隐藏候选窗（不清除句柄，可再次显示）。
///
/// # Safety
/// `handle` 必须有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hrime_ui_hide(handle: *mut UiHandle) {
    if let Some(handle) = unsafe { handle.as_ref() } {
        {
            let mut inner = handle.shared.lock();
            inner.visible = false;
            inner.deadline = None;
        }
        handle.shared.wake();
    }
}

/// 显示并在 `millis` 毫秒后自动隐藏（对应 C++ `ShowWithTimeout`）。
///
/// # Safety
/// `handle` 必须有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hrime_ui_show_with_timeout(handle: *mut UiHandle, millis: u64) {
    if let Some(handle) = unsafe { handle.as_ref() } {
        {
            let mut inner = handle.shared.lock();
            inner.visible = true;
            inner.deadline =
                Some(std::time::Instant::now() + std::time::Duration::from_millis(millis));
        }
        handle.shared.wake();
    }
}

/// 是否正在自动隐藏倒计时。
///
/// # Safety
/// `handle` 必须有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hrime_ui_is_counting_down(handle: *mut UiHandle) -> i32 {
    match unsafe { handle.as_ref() } {
        Some(handle) => i32::from(handle.shared.lock().deadline.is_some()),
        None => 0,
    }
}

/// 当前是否处于显示状态。
///
/// # Safety
/// `handle` 必须有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hrime_ui_is_shown(handle: *mut UiHandle) -> i32 {
    match unsafe { handle.as_ref() } {
        Some(handle) => i32::from(handle.shared.lock().visible),
        None => 0,
    }
}

/// 请求重绘（对应 C++ `Refresh`）。
///
/// # Safety
/// `handle` 必须有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hrime_ui_refresh(handle: *mut UiHandle) {
    if let Some(handle) = unsafe { handle.as_ref() } {
        handle.shared.wake();
    }
}

/// 更新光标矩形（屏幕物理像素）。
///
/// # Safety
/// `handle` 必须有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hrime_ui_update_input_position(
    handle: *mut UiHandle,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) {
    if let Some(handle) = unsafe { handle.as_ref() } {
        handle.shared.lock().input_phys = Some([left, top, right, bottom]);
        handle.shared.wake();
    }
}

/// 设置预览窗锚点（宿主对话框里的矩形，屏幕物理像素）。
///
/// # Safety
/// `handle` 必须有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hrime_ui_set_preview_anchor(
    handle: *mut UiHandle,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) {
    if let Some(handle) = unsafe { handle.as_ref() } {
        {
            let mut inner = handle.shared.lock();
            inner.preview_anchor = Some([left, top, right, bottom]);
            inner.force_reposition = true;
        }
        handle.shared.wake();
    }
}

/// 重新把预览窗贴回锚点。
///
/// # Safety
/// `handle` 必须有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hrime_ui_reposition_preview(handle: *mut UiHandle) {
    if let Some(handle) = unsafe { handle.as_ref() } {
        handle.shared.lock().force_reposition = true;
        handle.shared.wake();
    }
}

/// 是否处于「光标下方放不下、翻到上方」的吸附状态。
///
/// # Safety
/// `handle` 必须有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hrime_ui_get_is_reposition(handle: *mut UiHandle) -> i32 {
    match unsafe { handle.as_ref() } {
        Some(handle) => i32::from(handle.shared.lock().reposition),
        None => 0,
    }
}

/// 切换预览模式。
///
/// # Safety
/// `handle` 必须有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hrime_ui_set_preview(handle: *mut UiHandle, preview_mode: i32) {
    if let Some(handle) = unsafe { handle.as_ref() } {
        {
            let mut inner = handle.shared.lock();
            inner.preview = preview_mode != 0;
        }
        handle.shared.wake();
    }
}

/// 窗口句柄：CPUI 窗口在独立线程里创建，这里不暴露原生 HWND（调用方只拿它
/// 做非空判断）。
///
/// # Safety
/// `handle` 必须有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hrime_ui_hwnd(_handle: *mut UiHandle) -> *mut c_void {
    std::ptr::null_mut()
}
