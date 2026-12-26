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

/// 候选窗诊断日志（追加写 `%TEMP%\hrime_ui.log`，与 C++ 胶水同一份文件）。
/// 只记创建、owner 变化、首次显示和位置来源，量很小；Explorer 搜索栏这类
/// 宿主里窗口不显示时能直接看出是 owner 还是坐标问题。
pub(crate) fn log_ui(message: &str) {
    use std::io::Write;
    let Some(temp) = std::env::var_os("TEMP").or_else(|| std::env::var_os("TMP")) else {
        return;
    };
    let path = std::path::PathBuf::from(temp).join("hrime_ui.log");
    let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    else {
        return;
    };
    let _ = writeln!(file, "[rust:{}] {}", std::process::id(), message);
}

/// 创建候选窗句柄（内部起 CPUI 线程）；`preview_mode` 非 0 表示设置页预览；
/// `parent` 是宿主活动窗口，作为候选窗 owner 以保持与宿主同进退。
#[unsafe(no_mangle)]
pub extern "C" fn hrime_ui_create(parent: *mut c_void, preview_mode: i32) -> *mut UiHandle {
    log_ui(&format!(
        "create owner=0x{:x} preview={}",
        parent as usize, preview_mode
    ));
    Box::into_raw(UiHandle::spawn(preview_mode != 0, parent as isize))
}

/// 更新候选窗 owner（每次组合开始时 C++ 胶水把当前活动窗口传进来，对旧
/// `HRimePanel::Create(parent, ...)` 每次按新宿主重建窗口的效果）。
///
/// # Safety
/// `handle` 必须有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hrime_ui_set_owner(handle: *mut UiHandle, owner: *mut c_void) {
    if let Some(ui) = unsafe { handle.as_ref() } {
        let previous = ui
            .shared
            .owner
            .swap(owner as isize, std::sync::atomic::Ordering::SeqCst);
        if previous != owner as isize {
            // 换了宿主窗口就把上一个窗口的光标矩形作废：新宿主（比如 Explorer
            // 搜索框）还没给出几何时，宁可按新 owner 兜底定位，也不要留在旧
            // 程序的光标位置。
            ui.shared.lock().input_phys = None;
            log_ui(&format!("set_owner 0x{:x} -> 0x{:x}", previous as usize, owner as usize));
        }
        ui.shared.wake();
    }
}

/// 销毁句柄；`full` 非 0 关闭窗口并回收线程，否则只隐藏窗口留着复用。
///
/// `full == 0` 必须保留 `handle`：C++ 胶水在 `UI::Destroy(false)` 时不清空
/// `handle_`，下一次 `Create`/`Update`/`Show` 还会传回同一个指针；如果这里
/// 把 `Box` 释放掉就会变成悬空指针（提交候选后 Edge 崩溃、窗口每次重建）。
///
/// # Safety
/// `handle` 必须是 [`hrime_ui_create`] 返回且尚未销毁的指针；`full != 0`
/// 之后调用方不能再使用该指针。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hrime_ui_destroy(handle: *mut UiHandle, full: i32) {
    let Some(ui) = (unsafe { handle.as_ref() }) else {
        return;
    };
    if full == 0 {
        {
            let mut inner = ui.shared.lock();
            inner.visible = false;
            inner.deadline = None;
        }
        ui.shared.wake();
        return;
    }
    let mut boxed = unsafe { Box::from_raw(handle) };
    boxed.destroy(true);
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

/// 原生窗口句柄（CPUI 窗口创建后写入；创建前或已销毁返回空）。TSF 侧
/// `StartUI` 用它在首次显示前预热渲染资源。
///
/// # Safety
/// `handle` 必须有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hrime_ui_hwnd(handle: *mut UiHandle) -> *mut c_void {
    match unsafe { handle.as_ref() } {
        Some(ui) => ui
            .shared
            .hwnd
            .load(std::sync::atomic::Ordering::SeqCst) as *mut c_void,
        None => std::ptr::null_mut(),
    }
}
