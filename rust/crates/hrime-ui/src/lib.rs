//! 轻韵 HRime 候选窗导出接口。

#![cfg(windows)]

pub(crate) mod host;
pub mod layout;
pub mod protocol;
pub mod toolbar;
pub mod view;
pub mod window;

use std::ffi::c_void;

use crate::window::UiHandle;

type UiCallback = Option<extern "C" fn(*mut c_void, i32, i32)>;

/// 追加写 `%TEMP%\hrime_ui.log`，并同步写一份到 `C:\ProgramData\HRime\hrime_ui.log`
/// （AppContainer / SearchApp 的 %TEMP% 被重定向，共享目录才能收到它的候选窗日志）。
pub(crate) fn log_ui(message: &str) {
    use std::io::Write;
    let line = format!("[rust:{}] {}\n", std::process::id(), message);
    if let Some(temp) = std::env::var_os("TEMP").or_else(|| std::env::var_os("TMP")) {
        let path = std::path::PathBuf::from(temp).join("hrime_ui.log");
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = file.write_all(line.as_bytes());
        }
    }
    static DIR_ONCE: std::sync::Once = std::sync::Once::new();
    DIR_ONCE.call_once(|| {
        let _ = std::fs::create_dir_all(r"C:\ProgramData\HRime");
    });
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(r"C:\ProgramData\HRime\hrime_ui.log")
    {
        let _ = file.write_all(line.as_bytes());
    }
}

/// 创建候选窗句柄；`parent` 为宿主窗口。
#[unsafe(no_mangle)]
pub extern "C" fn hrime_ui_create(parent: *mut c_void, preview_mode: i32) -> *mut UiHandle {
    log_ui(&format!(
        "create owner=0x{:x} preview={}",
        parent as usize, preview_mode
    ));
    Box::into_raw(UiHandle::spawn(preview_mode != 0, parent as isize))
}

/// 更新候选窗 owner。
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
            log_ui(&format!("set_owner 0x{:x} -> 0x{:x}", previous as usize, owner as usize));
        }
        ui.shared.wake();
    }
}

/// 销毁句柄；`full == 0` 只隐藏并保留句柄复用。
///
/// # Safety
/// `handle` 必须有效。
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

/// 创建悬浮工具栏句柄；窗口与事件循环为进程内共享宿主单例。
#[unsafe(no_mangle)]
pub extern "C" fn hrime_toolbar_create() -> *mut toolbar::ToolbarHandle {
    log_ui("create toolbar");
    Box::into_raw(toolbar::ToolbarHandle::spawn())
}

/// 销毁工具栏句柄（注销本句柄回调；共享宿主循环常驻不退出）。
///
/// # Safety
/// `handle` 必须是由 `hrime_toolbar_create` 返回且尚未销毁的有效指针。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hrime_toolbar_destroy(handle: *mut toolbar::ToolbarHandle) {
    if !handle.is_null() {
        drop(unsafe { Box::from_raw(handle) });
        log_ui("toolbar handle destroyed");
    }
}

/// 设置工具栏按钮回调：`callback(userdata, action, 0)`，`action` 为 `toolbar::TOOLBAR_ACTION_*`。
///
/// # Safety
/// `handle` 必须有效；`callback` 必须能在任意线程被调用。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hrime_toolbar_set_callback(
    handle: *mut toolbar::ToolbarHandle,
    callback: UiCallback,
    userdata: *mut c_void,
) {
    let Some(handle) = (unsafe { handle.as_ref() }) else {
        return;
    };
    let func = callback.map(|func| func as *const () as usize).unwrap_or(0);
    handle.shared.set_callback(handle.id, func, userdata as usize);
}

/// 推送工具栏状态与配色（颜色为 ABGR `i32`，与 `UIStyle` 一致）。
///
/// # Safety
/// `handle` 必须有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hrime_toolbar_update(
    handle: *mut toolbar::ToolbarHandle,
    ascii_mode: i32,
    ascii_punct: i32,
    full_shape: i32,
    back_color: i32,
    text_color: i32,
    hilited_back_color: i32,
    border_color: i32,
) {
    let Some(handle) = (unsafe { handle.as_ref() }) else {
        return;
    };
    handle.shared.update_status(
        ascii_mode != 0,
        ascii_punct != 0,
        full_shape != 0,
        back_color,
        text_color,
        hilited_back_color,
        border_color,
    );
}

/// # Safety
/// `handle` 必须有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hrime_toolbar_show(handle: *mut toolbar::ToolbarHandle) {
    if let Some(handle) = unsafe { handle.as_ref() } {
        handle.shared.set_visible(handle.id, true);
    }
}

/// # Safety
/// `handle` 必须有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hrime_toolbar_hide(handle: *mut toolbar::ToolbarHandle) {
    if let Some(handle) = unsafe { handle.as_ref() } {
        handle.shared.set_visible(handle.id, false);
    }
}

/// # Safety
/// `handle` 必须有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hrime_toolbar_hwnd(
    handle: *mut toolbar::ToolbarHandle,
) -> *mut c_void {
    match unsafe { handle.as_ref() } {
        Some(handle) => handle.shared.hwnd.load(std::sync::atomic::Ordering::SeqCst) as *mut c_void,
        None => std::ptr::null_mut(),
    }
}
