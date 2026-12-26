//! 托盘图标与右键菜单，对应 C++ `HRimeServer/HRimeTrayIcon.cpp` 与
//! `SystemTraySDK.cpp` 里实际用到的部分。
//!
//! 托盘线程独占一个隐藏的顶层窗口：接收 `Shell_NotifyIconW` 的回调消息并弹出
//! 菜单。刷新状态由管道线程写进共享槽后 `PostMessageW(WM_TRAY_REFRESH)` 唤醒，
//! `Shell_NotifyIconW` 只在托盘线程里调（避免 C++ 注释里说的「任务栏 UI 线程
//! 等管道、服务端等任务栏线程」那种死锁）。
//!
//! 图标资源统一用品牌图标 `resource/hrime.ico` 编译期嵌入，运行时不依赖安装
//! 目录里有 ico 文件；schema 自定义图标（`schema/icon` 等解析出来的文件路径）
//! 优先于默认图标。

use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NOTIFYICONDATAW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics,
    KillTimer, LoadImageW, MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage,
    RegisterClassExW,
    RegisterWindowMessageW, SetForegroundWindow, SetMenuDefaultItem, TrackPopupMenu,
    SetTimer, TranslateMessage, HICON, IMAGE_ICON, LR_DEFAULTCOLOR, LR_LOADFROMFILE, SM_CXSMICON,
    TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CLOSE, WM_DESTROY, WM_LBUTTONDBLCLK,
    WM_NULL, WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW, WS_POPUP,
};

const TRAY_ICON_ID: u32 = 1;
const WM_TRAY_NOTIFY: u32 = WM_APP + 100;
const WM_TRAY_REFRESH: u32 = WM_APP + 101;
const WM_TRAY_MESSAGE: u32 = WM_APP + 102;

/// 气泡提示期间临时挂上的图标兜底定时器：专注助手等把气泡静默掉时收不到
/// 气泡回调，到点后靠它把临时图标撤掉。
const TEMP_ICON_TIMER: usize = 1;
const TEMP_ICON_TIMEOUT_MS: u32 = 6000;

// 老式（未 NIM_SETVERSION）气泡通知回调：lParam 直接是这几个值。
const NIN_BALLOONHIDE: isize = 0x403;
const NIN_BALLOONTIMEOUT: isize = 0x404;
const NIN_BALLOONUSERCLICK: isize = 0x405;

/// 轻韵品牌图标（托盘、气泡通知、部署中统一使用，不再显示中/英字形或沙漏）。
const ICO_HRIME: &[u8] = include_bytes!("../../../../resource/hrime.ico");

/// 点击气泡通知时要执行的动作。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NotifyAction {
    None,
    /// 打开日志目录（`%TEMP%\rime.hrime`）。
    OpenLogDir,
}

/// 托盘刷新用的状态快照，对应 C++ `HRimeTrayIconState`。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayState {
    pub display: bool,
    pub disabled: bool,
    pub ascii_mode: bool,
    pub zhung_icon: String,
    pub ascii_icon: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Initial,
    Zhung,
    Ascii,
    Disabled,
}

struct Applied {
    shown: bool,
    mode: Mode,
    dark: bool,
    zhung_icon: String,
    ascii_icon: String,
    /// `HICON` 存成整数，让共享状态保持 `Send + Sync`。
    icon: isize,
    /// 当前图标是为弹气泡临时挂的（托盘本来应该隐藏），气泡结束后要撤掉。
    temp_icon: bool,
    /// 最近一次应用的状态，临时图标撤掉后据此恢复常驻图标。
    state: Option<TrayState>,
}

struct TrayShared {
    /// 托盘窗口句柄（`HWND` 当整数存）；窗口建好前是 0。
    hwnd: AtomicIsize,
    /// 待应用的最新状态，多次刷新只取最后一次。
    pending: Mutex<Option<TrayState>>,
    /// 待弹出的系统通知（标题、正文、点击动作）。
    message: Mutex<Option<(String, String, NotifyAction)>>,
    /// 当前这条气泡被点击时执行的动作。
    click_action: Mutex<NotifyAction>,
    applied: Mutex<Applied>,
}

impl TrayShared {
    fn new() -> Self {
        TrayShared {
            hwnd: AtomicIsize::new(0),
            pending: Mutex::new(None),
            message: Mutex::new(None),
            click_action: Mutex::new(NotifyAction::None),
            applied: Mutex::new(Applied {
                shown: false,
                mode: Mode::Initial,
                dark: false,
                zhung_icon: String::new(),
                ascii_icon: String::new(),
                icon: 0,
                temp_icon: false,
                state: None,
            }),
        }
    }
}

/// 算法的请求处理器通过它把托盘状态推给托盘线程。
#[derive(Clone)]
pub struct TrayNotifier {
    shared: Arc<TrayShared>,
}

impl TrayNotifier {
    /// 启动托盘线程并创建隐藏窗口。返回 `None` 表示窗口创建失败（没有托盘，
    /// 服务本身照常工作）。
    pub fn start() -> Option<TrayNotifier> {
        let shared = Arc::new(TrayShared::new());
        *lock(&SHARED) = Some(Arc::clone(&shared));

        let (sender, receiver) = std::sync::mpsc::channel::<isize>();
        let thread_shared = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("hrime-tray".to_string())
            .spawn(move || {
                let hwnd = create_tray_window();
                crate::log_line!("tray window hwnd=0x{:x}", hwnd as usize);
                thread_shared.hwnd.store(hwnd as isize, Ordering::SeqCst);
                let _ = sender.send(hwnd as isize);
                if hwnd.is_null() {
                    return;
                }
                run_message_loop();
                remove_icon(&thread_shared, hwnd);
            })
            .ok()?;

        let hwnd = receiver.recv().ok()?;
        if hwnd == 0 {
            return None;
        }
        Some(TrayNotifier { shared })
    }

    /// 记下最新状态并唤醒托盘线程。任何线程都可以调用。
    pub fn notify(&self, state: TrayState) {
        *lock(&self.shared.pending) = Some(state);
        let hwnd = self.shared.hwnd.load(Ordering::SeqCst);
        if hwnd != 0 {
            unsafe {
                PostMessageW(hwnd as HWND, WM_TRAY_REFRESH, 0, 0);
            }
        }
    }

    /// 弹一条 Windows 通知（托盘气泡）。任何线程都可以调用；部署进度提示
    /// 走这里。`title` 是加粗标题、`body` 是正文；`action` 是用户点击这条
    /// 通知时要执行的动作。
    pub fn notify_message(&self, title: &str, body: &str, action: NotifyAction) {
        let hwnd = self.shared.hwnd.load(Ordering::SeqCst);
        if hwnd == 0 {
            return;
        }
        *lock(&self.shared.message) = Some((title.to_string(), body.to_string(), action));
        unsafe {
            PostMessageW(hwnd as HWND, WM_TRAY_MESSAGE, 0, 0);
        }
    }
}

/// 停止托盘线程前摘掉图标；服务退出时调用。
pub fn stop() {
    let shared = {
        let mut slot = lock(&SHARED);
        slot.take()
    };
    let Some(shared) = shared else {
        return;
    };
    let hwnd = shared.hwnd.load(Ordering::SeqCst);
    if hwnd == 0 {
        return;
    }
    let hwnd = hwnd as HWND;
    let applied = lock(&shared.applied);
    unsafe {
        if applied.shown {
            shell_notify(hwnd, applied.icon as HICON, "", NIM_DELETE);
        }
        PostMessageW(hwnd, WM_CLOSE, 0, 0);
    }
}

/// 只有一个托盘窗口；`WndProc` 拿不到 `self`，从全局取共享状态。
static SHARED: Mutex<Option<Arc<TrayShared>>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 托盘提示与窗口标题：中文系统叫「轻韵」，其它叫「HRime」，与 C++
/// `get_hrime_ime_name()` 一致。
fn ime_name() -> &'static str {
    let language = unsafe { GetUserDefaultUILanguage() };
    if (language & 0x3ff) == 0x04 {
        "轻韵"
    } else {
        "HRime"
    }
}

fn taskbar_created_message() -> u32 {
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    *MESSAGE.get_or_init(|| unsafe {
        let name = wide("TaskbarCreated");
        RegisterWindowMessageW(name.as_ptr())
    })
}

/// 从 `.ico` 容器里挑一个最合适的图像条目。返回（数据偏移、长度、宽、高）。
fn pick_ico_entry(bytes: &[u8], size: i32) -> Option<(usize, usize, i32, i32)> {
    if bytes.len() < 6 || u16::from_le_bytes([bytes[2], bytes[3]]) != 1 {
        return None;
    }
    let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
    let mut entries: Vec<(i32, i32, usize, usize)> = Vec::new();
    for index in 0..count {
        let base = 6 + index * 16;
        if base + 16 > bytes.len() {
            break;
        }
        let width = if bytes[base] == 0 {
            256
        } else {
            bytes[base] as i32
        };
        let height = if bytes[base + 1] == 0 {
            256
        } else {
            bytes[base + 1] as i32
        };
        let length = u32::from_le_bytes([
            bytes[base + 8],
            bytes[base + 9],
            bytes[base + 10],
            bytes[base + 11],
        ]) as usize;
        let offset = u32::from_le_bytes([
            bytes[base + 12],
            bytes[base + 13],
            bytes[base + 14],
            bytes[base + 15],
        ]) as usize;
        if offset
            .checked_add(length)
            .is_none_or(|end| end > bytes.len())
        {
            continue;
        }
        entries.push((width, height, offset, length));
    }
    let hit = entries
        .iter()
        .find(|(width, height, _, _)| *width == size && *height == size)
        .or_else(|| {
            entries
                .iter()
                .filter(|(width, height, _, _)| *width >= size && *height >= size)
                .min_by_key(|(width, height, _, _)| width * height)
        })
        .or_else(|| entries.iter().max_by_key(|(width, height, _, _)| width * height))?;
    Some((hit.2, hit.3, hit.0, hit.1))
}

fn icon_from_ico(bytes: &[u8], size: i32) -> Option<HICON> {
    let (offset, length, width, height) = pick_ico_entry(bytes, size)?;
    let icon = unsafe {
        CreateIconFromResourceEx(
            bytes.as_ptr().add(offset),
            length as u32,
            1,
            0x0003_0000,
            width,
            height,
            LR_DEFAULTCOLOR,
        )
    };
    if icon.is_null() { None } else { Some(icon) }
}

fn icon_from_file(path: &str, size: i32) -> Option<HICON> {
    if path.is_empty() {
        return None;
    }
    let path = wide(path);
    let handle = unsafe {
        LoadImageW(
            std::ptr::null_mut(),
            path.as_ptr(),
            IMAGE_ICON,
            size,
            size,
            LR_LOADFROMFILE | LR_DEFAULTCOLOR,
        )
    };
    if handle.is_null() {
        None
    } else {
        Some(handle as HICON)
    }
}

/// 选图标：schema 指定了当前模式的图标文件就先用它，否则统一用内嵌的轻韵
/// 品牌图标（中/英字形不再作为托盘图标，避免与系统输入指示器重复）。
fn select_icon(mode: Mode, state: &TrayState, size: i32) -> Option<HICON> {
    let file_path = match mode {
        Mode::Ascii => state.ascii_icon.as_str(),
        Mode::Zhung => state.zhung_icon.as_str(),
        _ => "",
    };
    if let Some(icon) = icon_from_file(file_path, size) {
        return Some(icon);
    }
    icon_from_ico(ICO_HRIME, size)
}

/// `NOTIFYICONDATAW` 在 32 位 Windows 上按 1 字节对齐打包，不能对它的定长
/// 字符数组取引用（E0793），统一走裸指针复制。
///
/// # Safety
/// `dst` 必须指向至少 `cap` 个可写的 `u16`。
unsafe fn copy_wide(dst: *mut u16, cap: usize, src: &[u16]) {
    let len = src.len().min(cap);
    if len > 0 {
        unsafe {
            std::ptr::copy_nonoverlapping(src.as_ptr(), dst, len);
        }
    }
}

fn shell_notify(hwnd: HWND, icon: HICON, tip: &str, message: u32) -> bool {
    unsafe {
        let mut data: NOTIFYICONDATAW = std::mem::zeroed();
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = hwnd;
        data.uID = TRAY_ICON_ID;
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = WM_TRAY_NOTIFY;
        data.hIcon = icon;
        let tip_wide = wide(tip);
        // szTip 容量 128（含结尾 NUL）
        copy_wide(std::ptr::addr_of_mut!(data.szTip).cast::<u16>(), 128, &tip_wide);
        Shell_NotifyIconW(message, &data) != 0
    }
}

fn remove_icon(shared: &TrayShared, hwnd: HWND) {
    let mut applied = lock(&shared.applied);
    if applied.shown {
        shell_notify(hwnd, applied.icon as HICON, "", NIM_DELETE);
        applied.shown = false;
    }
}

/// 在已有托盘图标上弹一条气泡通知（`NIF_INFO`）。`title` 是加粗标题，
/// `body` 是正文；通知头部的应用名与图标由 exe 版本资源（轻韵）和托盘图标
/// （轻韵 logo）决定。
fn shell_info(hwnd: HWND, icon: HICON, title: &str, body: &str) -> bool {
    unsafe {
        let mut data: NOTIFYICONDATAW = std::mem::zeroed();
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = hwnd;
        data.uID = TRAY_ICON_ID;
        data.uFlags = NIF_INFO;
        data.hIcon = icon;
        data.dwInfoFlags = NIIF_INFO;
        let body = wide(body);
        // szInfo 容量 256、szInfoTitle 容量 64（均含结尾 NUL）
        copy_wide(std::ptr::addr_of_mut!(data.szInfo).cast::<u16>(), 256, &body);
        let title = wide(title);
        copy_wide(
            std::ptr::addr_of_mut!(data.szInfoTitle).cast::<u16>(),
            64,
            &title,
        );
        Shell_NotifyIconW(NIM_MODIFY, &data) != 0
    }
}

/// 弹系统通知。图标没显示（`display_tray_icon` 关闭且未在部署）时临时挂一个
/// 品牌图标把气泡带出来，气泡结束或兜底定时器到点后撤掉。
fn show_balloon(shared: &TrayShared, hwnd: HWND, title: &str, body: &str) {
    let mut applied = lock(&shared.applied);
    let icon = if applied.shown && applied.icon != 0 {
        applied.icon as HICON
    } else {
        let size = unsafe { GetSystemMetrics(SM_CXSMICON) };
        let Some(icon) = icon_from_ico(ICO_HRIME, size) else {
            return;
        };
        if applied.icon != 0 {
            unsafe {
                DestroyIcon(applied.icon as HICON);
            }
        }
        applied.icon = icon as isize;
        applied.temp_icon = true;
        applied.mode = Mode::Initial;
        applied.zhung_icon.clear();
        applied.ascii_icon.clear();
        if shell_notify(hwnd, icon, ime_name(), NIM_ADD) {
            applied.shown = true;
        } else {
            return;
        }
        unsafe {
            SetTimer(hwnd, TEMP_ICON_TIMER, TEMP_ICON_TIMEOUT_MS, None);
        }
        icon
    };
    shell_info(hwnd, icon, title, body);
}

/// 气泡结束（超时/点击/兜底定时器）：撤掉临时图标，按最近状态恢复常驻图标。
fn clear_temp_icon(shared: &TrayShared, hwnd: HWND) {
    let state = {
        let mut applied = lock(&shared.applied);
        if !applied.temp_icon {
            return;
        }
        unsafe {
            KillTimer(hwnd, TEMP_ICON_TIMER);
        }
        applied.temp_icon = false;
        if applied.shown {
            shell_notify(hwnd, applied.icon as HICON, "", NIM_DELETE);
            applied.shown = false;
        }
        applied.mode = Mode::Initial;
        applied.state.clone()
    };
    if let Some(state) = state {
        if state.display || state.disabled {
            apply_state(shared, hwnd, state);
        }
    }
}

/// 对应 C++ `HRimeTrayIcon::Refresh`：按状态决定隐藏 / 显示哪种模式的图标。
fn apply_state(shared: &TrayShared, hwnd: HWND, state: TrayState) {
    let dark = crate::style::is_taskbar_dark_mode();
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) };
    let mut applied = lock(&shared.applied);
    applied.state = Some(state.clone());
    if dark != applied.dark {
        applied.dark = dark;
        applied.mode = Mode::Initial;
    }
    if !state.display && !state.disabled {
        // 气泡临时图标由气泡收尾逻辑撤，这里只记下「本该隐藏」。
        if applied.temp_icon {
            applied.mode = Mode::Initial;
            return;
        }
        if applied.mode != Mode::Initial || applied.shown {
            if applied.shown {
                shell_notify(hwnd, applied.icon as HICON, "", NIM_DELETE);
                applied.shown = false;
            }
            applied.mode = Mode::Initial;
        }
        return;
    }
    let mode = if state.disabled {
        Mode::Disabled
    } else if state.ascii_mode {
        Mode::Ascii
    } else {
        Mode::Zhung
    };
    if applied.shown
        && applied.mode == mode
        && applied.zhung_icon == state.zhung_icon
        && applied.ascii_icon == state.ascii_icon
    {
        return;
    }
    let Some(icon) = select_icon(mode, &state, size) else {
        return;
    };
    if applied.icon != 0 {
        unsafe {
            DestroyIcon(applied.icon as HICON);
        }
    }
    applied.icon = icon as isize;
    applied.mode = mode;
    applied.zhung_icon = state.zhung_icon;
    applied.ascii_icon = state.ascii_icon;
    if applied.temp_icon {
        applied.temp_icon = false;
        unsafe {
            KillTimer(hwnd, TEMP_ICON_TIMER);
        }
    }
    let message = if applied.shown { NIM_MODIFY } else { NIM_ADD };
    if shell_notify(hwnd, icon, ime_name(), message) {
        applied.shown = true;
    }
}

/// 在资源管理器里打开日志目录，没有就建出来。
fn open_log_dir() {
    let dir = hrime_core::paths::log_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::process::Command::new("explorer.exe").arg(&dir).spawn();
}

/// 用户点了气泡：执行这条通知带的动作（目前只有「打开日志目录」）。
fn run_balloon_click(shared: &TrayShared) {
    let action = *lock(&shared.click_action);
    if action == NotifyAction::OpenLogDir {
        open_log_dir();
    }
}

fn launch_deployer(args: Option<&str>) {
    let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.to_path_buf()))
    else {
        return;
    };
    let mut command = std::process::Command::new(dir.join("HRimeDeployer.exe"));
    if let Some(args) = args {
        command.arg(args);
    }
    let _ = command.spawn();
}

/// 与 C++ `HRimeServerApp::SetupMenuHandlers` 一致：托盘里只有设置、部署、退出
/// 三项，且都直接动作（不经过 librime）。
fn run_menu_command(id: u32) {
    crate::log_line!("tray menu command {}", id);
    match id {
        hrime_ipc::TRAY_MENU_QUIT => {
            if let Some(client) = hrime_ipc::Client::connect() {
                client.shutdown_server();
            }
        }
        hrime_ipc::TRAY_MENU_SETTINGS => launch_deployer(None),
        hrime_ipc::TRAY_MENU_DEPLOY => launch_deployer(Some("/deploy")),
        _ => {}
    }
}

fn show_menu(hwnd: HWND) {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        let settings = wide("打开设置(&S)");
        let deploy = wide("重新部署(&R)");
        let quit = wide("退出(&Q)");
        AppendMenuW(
            menu,
            MF_STRING,
            hrime_ipc::TRAY_MENU_SETTINGS as usize,
            settings.as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(
            menu,
            MF_STRING,
            hrime_ipc::TRAY_MENU_DEPLOY as usize,
            deploy.as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            hrime_ipc::TRAY_MENU_QUIT as usize,
            quit.as_ptr(),
        );
        SetMenuDefaultItem(menu, hrime_ipc::TRAY_MENU_SETTINGS, 0);

        let mut position = POINT { x: 0, y: 0 };
        GetCursorPos(&mut position);
        SetForegroundWindow(hwnd);
        let command = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            position.x,
            position.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        if command != 0 {
            run_menu_command(command as u32);
        }
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    message: u32,
    w_param: WPARAM,
    l_param: LPARAM,
) -> LRESULT {
    let shared = lock(&SHARED).clone();
    if let Some(shared) = shared {
        if message == WM_TRAY_NOTIFY {
            if l_param == NIN_BALLOONUSERCLICK {
                run_balloon_click(&shared);
                clear_temp_icon(&shared, hwnd);
                return 0;
            }
            if l_param == NIN_BALLOONTIMEOUT || l_param == NIN_BALLOONHIDE {
                clear_temp_icon(&shared, hwnd);
                return 0;
            }
            let event = (l_param & 0xffff) as u32;
            if event == WM_RBUTTONUP {
                crate::log_line!("tray right click");
                show_menu(hwnd);
            } else if event == WM_LBUTTONDBLCLK {
                run_menu_command(hrime_ipc::TRAY_MENU_SETTINGS);
            }
            return 0;
        }
        if message == WM_TRAY_REFRESH {
            let pending = lock(&shared.pending).take();
            if let Some(state) = pending {
                apply_state(&shared, hwnd, state);
            }
            return 0;
        }
        if message == WM_TRAY_MESSAGE {
            let pending = lock(&shared.message).take();
            if let Some((title, body, action)) = pending {
                *lock(&shared.click_action) = action;
                show_balloon(&shared, hwnd, &title, &body);
            }
            return 0;
        }
        if message == WM_TIMER && w_param == TEMP_ICON_TIMER {
            clear_temp_icon(&shared, hwnd);
            return 0;
        }
        if message == taskbar_created_message() {
            // 资源管理器重启后任务栏会把旧图标清掉，这里按当前状态重新加回去。
            let applied = lock(&shared.applied);
            if applied.shown {
                shell_notify(hwnd, applied.icon as HICON, ime_name(), NIM_ADD);
            }
            return 0;
        }
        if message == WM_DESTROY {
            unsafe {
                PostQuitMessage(0);
            }
            return 0;
        }
    }
    unsafe { DefWindowProcW(hwnd, message, w_param, l_param) }
}

fn create_tray_window() -> HWND {
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let class_name = wide("HRimeTrayWindowClass");
        let class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        RegisterClassExW(&class);
        // 隐藏的顶层窗口：消息专用窗口收不到 TaskbarCreated 广播。
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            class_name.as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        )
    }
}

fn run_message_loop() {
    unsafe {
        let mut message: MSG = std::mem::zeroed();
        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{pick_ico_entry, ICO_HRIME};

    #[test]
    fn picks_an_entry_from_embedded_icons() {
        for size in [16, 20, 24, 32] {
            let (offset, length, width, height) = pick_ico_entry(ICO_HRIME, size).unwrap();
            assert!(width >= size && height >= size);
            assert!(offset + length <= ICO_HRIME.len());
            assert!(length > 0);
        }
    }

    #[test]
    fn rejects_invalid_icon_data() {
        assert!(pick_ico_entry(&[], 16).is_none());
        assert!(pick_ico_entry(&[0, 0, 2, 0, 1, 0], 16).is_none());
        // 条目声明的数据范围超出文件长度时跳过。
        let mut truncated = vec![0u8; 6 + 16];
        truncated[2] = 1;
        truncated[4] = 1;
        truncated[6] = 16;
        truncated[7] = 16;
        truncated[14] = 0xff;
        truncated[15] = 0xff;
        assert!(pick_ico_entry(&truncated, 16).is_none());
    }
}
