//! HRime 命名管道 IPC 的协议层：管道名、命令号、客户端与共享的消息模型。

#![cfg(windows)]

pub mod archive;
pub mod model;
pub mod protocol;
pub mod server;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_PIPE_BUSY, GENERIC_READ, GENERIC_WRITE, HANDLE,
    INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FlushFileBuffers, ReadFile, WriteFile, OPEN_EXISTING,
};
use windows_sys::Win32::System::Pipes::{
    SetNamedPipeHandleState, WaitNamedPipeW, NAMED_PIPE_MODE, PIPE_READMODE_MESSAGE,
};
use windows_sys::Win32::System::Threading::{CreateMutexW, ReleaseMutex};
use windows_sys::Win32::System::WindowsProgramming::GetUserNameW;

/// 服务端自定义消息窗口的命令号（`HRIME_IPC_COMMAND`，从 `WM_APP + 1` 起按
/// C++ 枚举顺序编号，一项都不能错位）。
pub const HRIME_IPC_ECHO: u32 = 0x8000 + 1;
pub const HRIME_IPC_START_SESSION: u32 = 0x8000 + 2;
pub const HRIME_IPC_END_SESSION: u32 = 0x8000 + 3;
pub const HRIME_IPC_PROCESS_KEY_EVENT: u32 = 0x8000 + 4;
pub const HRIME_IPC_SHUTDOWN_SERVER: u32 = 0x8000 + 5;
pub const HRIME_IPC_FOCUS_IN: u32 = 0x8000 + 6;
pub const HRIME_IPC_FOCUS_OUT: u32 = 0x8000 + 7;
pub const HRIME_IPC_UPDATE_INPUT_POS: u32 = 0x8000 + 8;
pub const HRIME_IPC_START_MAINTENANCE: u32 = 0x8000 + 9;
pub const HRIME_IPC_END_MAINTENANCE: u32 = 0x8000 + 10;
pub const HRIME_IPC_COMMIT_COMPOSITION: u32 = 0x8000 + 11;
pub const HRIME_IPC_CLEAR_COMPOSITION: u32 = 0x8000 + 12;
pub const HRIME_IPC_TRAY_COMMAND: u32 = 0x8000 + 13;
pub const HRIME_IPC_SELECT_CANDIDATE_ON_CURRENT_PAGE: u32 = 0x8000 + 14;
pub const HRIME_IPC_HIGHLIGHT_CANDIDATE_ON_CURRENT_PAGE: u32 = 0x8000 + 15;
pub const HRIME_IPC_CHANGE_PAGE: u32 = 0x8000 + 16;
/// 让算法服务弹一条「用户数据同步完成」Windows 通知（部署程序的 `/sync`
/// 完成后发；C++ 侧没有对应枚举值，只走 Rust 内部协议）。
pub const HRIME_IPC_NOTIFY_SYNC_DONE: u32 = 0x8000 + 17;
/// 让服务端重读 `hrime.custom.yaml` 并重算基础与各会话样式（不重编、不重启），
/// 设置页「即改即生效」在样式类键变化后调用；Rust 内部命令，编号接在末尾。
pub const HRIME_IPC_RELOAD_STYLE: u32 = 0x8000 + 18;
/// 让服务端直接热合并输入方案相关 YAML 并对现有会话调 `select_schema`，不进维护
/// 模式、不清会话。`w_param` 为下方 `APPLY_SCHEMA_*` 位标志，`l_param != 0` 表示
/// 把活动会话切到新 `schema_list` 的首个方案；成功回 `1`，失败回 `0`。
pub const HRIME_IPC_APPLY_SCHEMA: u32 = 0x8000 + 19;
/// `HRIME_IPC_APPLY_SCHEMA` 的 `w_param` 标志：`schema_list`（`default.yaml`）变化。
pub const APPLY_SCHEMA_LIST: u32 = 1;
/// `HRIME_IPC_APPLY_SCHEMA` 的 `w_param` 标志：拼音/五笔翻译开关所在 `.schema.yaml` 变化。
pub const APPLY_SCHEMA_TRANSLATOR: u32 = 2;

/// 托盘菜单命令 ID，与 C++ `HRimeServer/resource.h` 一致（客户端 `/ascii`
/// 等命令行通过 `HRIME_IPC_TRAY_COMMAND` 的 wParam 传这些值）。
pub const TRAY_MENU_QUIT: u32 = 40001;
pub const TRAY_MENU_DEPLOY: u32 = 40002;
pub const TRAY_MENU_SETTINGS: u32 = 40008;
pub const TRAY_MENU_DICT_MANAGEMENT: u32 = 40010;
pub const TRAY_MENU_SYNC: u32 = 40012;
pub const TRAY_MENU_ENABLE_ASCII: u32 = 40013;
pub const TRAY_MENU_DISABLE_ASCII: u32 = 40014;
pub const TRAY_MENU_TOGGLE_ASCII_PUNCT: u32 = 40017;
pub const TRAY_MENU_TOGGLE_FULL_SHAPE: u32 = 40018;
pub const TRAY_MENU_HALF_SHAPE: u32 = 40019;
pub const TRAY_MENU_FULL_SHAPE: u32 = 40020;
pub const TRAY_MENU_CHINESE_PUNCT: u32 = 40021;
pub const TRAY_MENU_ENGLISH_PUNCT: u32 = 40022;
pub const TRAY_MENU_MODE_WUBI: u32 = 40023;
pub const TRAY_MENU_MODE_MIXED: u32 = 40024;
pub const TRAY_MENU_MODE_PINYIN: u32 = 40025;
pub const TRAY_MENU_ABOUT: u32 = 40026;

/// 与 C++ `HRimeDeployerMutex` 同名：部署与词典操作不能并行。
const DEPLOYER_MUTEX: &str = "HRimeDeployerMutex";
const PIPE_NAME: &str = "HRimeNamedPipe";
/// 与 C++ `kClientConnectTimeoutMs` 一致。
const CONNECT_TIMEOUT_MS: u32 = 1000;

/// 管道里传的消息体，与 C++ `hrime::PipeMessage` 同样布局（3 个 DWORD）。
#[repr(C)]
struct PipeMessage {
    msg: u32,
    w_param: u32,
    l_param: u32,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn username() -> String {
    let mut size: u32 = 256;
    let mut buffer = vec![0u16; size as usize];
    let ok = unsafe { GetUserNameW(buffer.as_mut_ptr(), &mut size) };
    if ok == 0 || size == 0 {
        return String::new();
    }
    // GetUserNameW 返回的长度包含结尾的 NUL。
    let len = (size as usize).saturating_sub(1).min(buffer.len());
    String::from_utf16_lossy(&buffer[..len])
}

/// 与服务端约定的管道全名：`\\.\pipe\<用户名>\HRimeNamedPipe`。
pub fn pipe_name() -> String {
    format!(r"\\.\pipe\{}\{}", username(), PIPE_NAME)
}

/// 一条到服务端的命名管道连接。
pub struct Client {
    handle: HANDLE,
}

impl Client {
    /// 连接服务端；服务没在运行（或等了一秒仍是 busy）时返回 `None`。
    /// C++ 那边 `Client::Connect()` 非阻塞，连不上就不进维护模式，照常操作。
    pub fn connect() -> Option<Client> {
        let name = wide(&pipe_name());
        let mut waited: u32 = 0;
        loop {
            let handle = unsafe {
                CreateFileW(
                    name.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    0,
                    std::ptr::null_mut(),
                )
            };
            if handle != INVALID_HANDLE_VALUE && !handle.is_null() {
                let mode: NAMED_PIPE_MODE = PIPE_READMODE_MESSAGE;
                let ok = unsafe {
                    SetNamedPipeHandleState(handle, &mode, std::ptr::null(), std::ptr::null())
                };
                if ok == 0 {
                    unsafe { CloseHandle(handle) };
                    return None;
                }
                return Some(Client { handle });
            }
            let err = std::io::Error::last_os_error()
                .raw_os_error()
                .map(|code| code as u32);
            if err != Some(ERROR_PIPE_BUSY) || waited >= CONNECT_TIMEOUT_MS {
                return None;
            }
            unsafe { WaitNamedPipeW(name.as_ptr(), 500) };
            waited += 500;
        }
    }

    /// 发一条消息并读回服务端的 4 字节响应。
    pub fn transact(&self, msg: u32, w_param: u32, l_param: u32) -> Option<u32> {
        let request = PipeMessage {
            msg,
            w_param,
            l_param,
        };
        let bytes = unsafe {
            std::slice::from_raw_parts(
                &request as *const PipeMessage as *const u8,
                std::mem::size_of::<PipeMessage>(),
            )
        };
        let mut written = 0u32;
        let ok = unsafe {
            WriteFile(
                self.handle,
                bytes.as_ptr(),
                bytes.len() as u32,
                &mut written,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || written as usize != bytes.len() {
            return None;
        }
        unsafe { FlushFileBuffers(self.handle) };

        let mut response = 0u32;
        let mut read = 0u32;
        let ok = unsafe {
            ReadFile(
                self.handle,
                &mut response as *mut u32 as *mut u8,
                4,
                &mut read,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || read != 4 {
            return None;
        }
        Some(response)
    }

    /// 服务端是否在线（`HRIME_IPC_ECHO` 有回应）。
    pub fn echo(&self) -> bool {
        self.transact(HRIME_IPC_ECHO, 0, 0).is_some()
    }

    pub fn start_maintenance(&self) -> bool {
        self.transact(HRIME_IPC_START_MAINTENANCE, 0, 0).is_some()
    }

    pub fn end_maintenance(&self) -> bool {
        self.transact(HRIME_IPC_END_MAINTENANCE, 0, 0).is_some()
    }

    pub fn shutdown_server(&self) -> bool {
        self.transact(HRIME_IPC_SHUTDOWN_SERVER, 0, 0).is_some()
    }

    /// 托盘命令：`w_param` 是菜单 ID（`TRAY_MENU_*`），`l_param` 是会话 id
    /// （命令行 `/ascii` 没有会话，传 0，服务端按「当前活动会话」处理）。
    pub fn tray_command(&self, menu_id: u32, session_id: u32) -> bool {
        self.transact(HRIME_IPC_TRAY_COMMAND, menu_id, session_id)
            .is_some()
    }

    /// 让服务端托盘弹一条「用户数据同步完成」系统通知。
    pub fn notify_sync_done(&self) -> bool {
        self.transact(HRIME_IPC_NOTIFY_SYNC_DONE, 0, 0).is_some()
    }

    /// 通知服务端热重载样式与按程序选项；服务不在线时返回 `false`。
    pub fn reload_style(&self) -> bool {
        self.transact(HRIME_IPC_RELOAD_STYLE, 0, 0).is_some()
    }

    /// 通知服务端立即合并方案配置并热切换/刷新输入方案（不进维护、不清会话）。
    pub fn apply_schema(&self, flags: u32, switch_active: bool) -> bool {
        self.transact(HRIME_IPC_APPLY_SCHEMA, flags, switch_active as u32) == Some(1)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.handle) };
    }
}

/// 命名互斥量 `HRimeDeployerMutex`：同一时刻只允许一个部署 / 词典操作。
pub struct ExclusiveGuard {
    handle: HANDLE,
}

impl ExclusiveGuard {
    pub fn acquire() -> Result<ExclusiveGuard, String> {
        let name = wide(DEPLOYER_MUTEX);
        let handle = unsafe { CreateMutexW(std::ptr::null(), 1, name.as_ptr()) };
        if handle.is_null() {
            return Err("无法创建部署互斥量".to_string());
        }
        if std::io::Error::last_os_error().raw_os_error() == Some(ERROR_ALREADY_EXISTS as i32) {
            unsafe { CloseHandle(handle) };
            return Err("另一个部署或词典操作正在进行，请稍后再试".to_string());
        }
        Ok(ExclusiveGuard { handle })
    }
}

impl Drop for ExclusiveGuard {
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.handle);
            CloseHandle(self.handle);
        }
    }
}

/// 维护会话：先拿互斥量，再（若服务在运行）切到维护模式，让服务端卸下
/// 用户目录里的词典和配置。离开作用域时先放开互斥量，再恢复服务——顺序
/// 与 C++ `MaintenanceSession` 一致，互斥量必须在 `EndMaintenance` 之前关掉。
pub struct Session {
    client: Option<Client>,
    guard: Option<ExclusiveGuard>,
}

impl Session {
    pub fn acquire() -> Result<Session, String> {
        let guard = ExclusiveGuard::acquire()?;
        let client = Client::connect();
        if let Some(conn) = client.as_ref() {
            conn.start_maintenance();
        }
        Ok(Session {
            client,
            guard: Some(guard),
        })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        drop(self.guard.take());
        if let Some(conn) = self.client.as_ref() {
            conn.end_maintenance();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipe_message_is_twelve_bytes() {
        assert_eq!(std::mem::size_of::<PipeMessage>(), 12);
    }

    #[test]
    fn command_numbers_match_cpp_enum() {
        assert_eq!(HRIME_IPC_ECHO, 0x8001);
        assert_eq!(HRIME_IPC_START_SESSION, 0x8002);
        assert_eq!(HRIME_IPC_END_SESSION, 0x8003);
        assert_eq!(HRIME_IPC_PROCESS_KEY_EVENT, 0x8004);
        assert_eq!(HRIME_IPC_SHUTDOWN_SERVER, 0x8005);
        assert_eq!(HRIME_IPC_FOCUS_IN, 0x8006);
        assert_eq!(HRIME_IPC_FOCUS_OUT, 0x8007);
        assert_eq!(HRIME_IPC_UPDATE_INPUT_POS, 0x8008);
        assert_eq!(HRIME_IPC_START_MAINTENANCE, 0x8009);
        assert_eq!(HRIME_IPC_END_MAINTENANCE, 0x800a);
        assert_eq!(HRIME_IPC_COMMIT_COMPOSITION, 0x800b);
        assert_eq!(HRIME_IPC_CLEAR_COMPOSITION, 0x800c);
        assert_eq!(HRIME_IPC_TRAY_COMMAND, 0x800d);
        assert_eq!(HRIME_IPC_SELECT_CANDIDATE_ON_CURRENT_PAGE, 0x800e);
        assert_eq!(HRIME_IPC_HIGHLIGHT_CANDIDATE_ON_CURRENT_PAGE, 0x800f);
        assert_eq!(HRIME_IPC_CHANGE_PAGE, 0x8010);
        assert_eq!(HRIME_IPC_NOTIFY_SYNC_DONE, 0x8011);
        assert_eq!(HRIME_IPC_RELOAD_STYLE, 0x8012);
        assert_eq!(HRIME_IPC_APPLY_SCHEMA, 0x8013);
    }

    #[test]
    fn tray_menu_ids_match_resource_header() {
        assert_eq!(TRAY_MENU_QUIT, 40001);
        assert_eq!(TRAY_MENU_DEPLOY, 40002);
        assert_eq!(TRAY_MENU_SETTINGS, 40008);
        assert_eq!(TRAY_MENU_DICT_MANAGEMENT, 40010);
        assert_eq!(TRAY_MENU_SYNC, 40012);
        assert_eq!(TRAY_MENU_ENABLE_ASCII, 40013);
        assert_eq!(TRAY_MENU_DISABLE_ASCII, 40014);
        assert_eq!(TRAY_MENU_TOGGLE_ASCII_PUNCT, 40017);
        assert_eq!(TRAY_MENU_TOGGLE_FULL_SHAPE, 40018);
        assert_eq!(TRAY_MENU_HALF_SHAPE, 40019);
        assert_eq!(TRAY_MENU_FULL_SHAPE, 40020);
        assert_eq!(TRAY_MENU_CHINESE_PUNCT, 40021);
        assert_eq!(TRAY_MENU_ENGLISH_PUNCT, 40022);
        assert_eq!(TRAY_MENU_MODE_WUBI, 40023);
        assert_eq!(TRAY_MENU_MODE_MIXED, 40024);
        assert_eq!(TRAY_MENU_MODE_PINYIN, 40025);
        assert_eq!(TRAY_MENU_ABOUT, 40026);
    }

    #[test]
    fn pipe_name_follows_server_format() {
        let name = pipe_name();
        assert!(name.starts_with(r"\\.\pipe\"));
        assert!(name.ends_with(r"\HRimeNamedPipe"));
    }
}
