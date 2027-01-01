//! 命名管道服务端，对应 C++ `HRimeIPCServer` 的 `PipeServer`。

use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_MORE_DATA, ERROR_PIPE_CONNECTED, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{ReadFile, WriteFile, PIPE_ACCESS_DUPLEX};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
    PIPE_READMODE_MESSAGE, PIPE_TYPE_MESSAGE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};

use crate::pipe_name;

const BUFFER_SIZE: u32 = 64 * 1024;
const MESSAGE_SIZE: usize = 12;
/// winbase.h 的 `PIPE_REJECT_REMOTE_CLIENTS`：只允许本机会话连接。
/// 注意它是 **dwPipeMode** 的标志（第三参数），不是 dwOpenMode；放进 dwOpenMode
/// 会让 CreateNamedPipeW 直接报 ERROR_INVALID_PARAMETER，服务就再也建不出管道。
const PIPE_REJECT_REMOTE_CLIENTS: u32 = 0x0000_0008;

/// 给命名管道一个显式安全描述符。
///
/// 需要同时满足三类客户端：
/// 1. 提权上下文跑服务、普通 Medium 客户端连入：默认 DACL 只给 Administrators/SYSTEM，
///    且高完整性对象默认带 High 标签会挡 Medium 写；这里给 `WD`/`SY`/`BA` 读写，
///    并把完整性标签降到 Low（`NW` = 禁止向上写，Low/Medium/High 均 >= Low 都可写）。
/// 2. AppContainer / UWP 宿主（SearchApp.exe 等，`appc=1`）：它们的受限令牌访问检查
///    不认 `WD`（Everyone），必须显式授权给 `S-1-15-2-1`（ALL APPLICATION PACKAGES）
///    和 `S-1-15-2-2`（ALL RESTRICTED APPLICATION PACKAGES），否则 CreateFile 报
///    ERROR_ACCESS_DENIED(5)，TSF 激活正常但永远 `no-server`。
/// 3. 保持 `PIPE_REJECT_REMOTE_CLIENTS` 仅本机连接；SID 用显式 `S-1-15-2-*` 字符串，
///    避免依赖 SDDL 别名在旧系统上的解析差异。
fn pipe_security() -> SECURITY_ATTRIBUTES {
    static DESCRIPTOR: OnceLock<usize> = OnceLock::new();
    let descriptor = *DESCRIPTOR.get_or_init(|| {
        let sddl = wide(
            "D:(A;;GRGW;;;WD)(A;;GRGW;;;S-1-15-2-1)(A;;GRGW;;;S-1-15-2-2)(A;;GRGW;;;SY)(A;;GRGW;;;BA)S:(ML;;NW;;;LW)",
        );
        let mut sd: *mut std::ffi::c_void = std::ptr::null_mut();
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut sd,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            0
        } else {
            sd as usize
        }
    });
    SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor as *mut std::ffi::c_void,
        bInheritHandle: 0,
    }
}

/// 客户端发来的一条消息：`PipeMessage`（msg / wParam / lParam）加可选正文。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub msg: u32,
    pub w_param: u32,
    pub l_param: u32,
    pub body: String,
}

/// 已建立连接的一条管道；断开或离开作用域时自动关闭。
pub struct Connection {
    handle: HANDLE,
}

// 管道句柄是内核对象，本身不绑定线程；每条连接只交给一个服务线程顺序读写，
// 不会并发访问，所以可以安全地 move 进 `thread::spawn`。
unsafe impl Send for Connection {}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn decode_utf16(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .take_while(|&unit| unit != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// 解析一条读到的原始消息；不足 12 字节返回 `None`。
pub fn parse_request(bytes: &[u8]) -> Option<Request> {
    if bytes.len() < MESSAGE_SIZE {
        return None;
    }
    let msg = u32::from_le_bytes(bytes[0..4].try_into().ok()?);
    let w_param = u32::from_le_bytes(bytes[4..8].try_into().ok()?);
    let l_param = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
    let body = decode_utf16(&bytes[MESSAGE_SIZE..]);
    Some(Request {
        msg,
        w_param,
        l_param,
        body,
    })
}

/// 创建管道实例并阻塞等待客户端连接，对应 `PipeServer::Listen` 的一次循环。
pub fn accept() -> Option<Connection> {
    let name = wide(&pipe_name());
    let sa = pipe_security();
    let sa_ptr: *const SECURITY_ATTRIBUTES = if sa.lpSecurityDescriptor.is_null() {
        std::ptr::null()
    } else {
        &sa
    };
    let handle = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX,
            PIPE_TYPE_MESSAGE
                | PIPE_READMODE_MESSAGE
                | PIPE_WAIT
                | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            BUFFER_SIZE,
            BUFFER_SIZE,
            0,
            sa_ptr,
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        return None;
    }
    let ok = unsafe { ConnectNamedPipe(handle, std::ptr::null_mut()) };
    if ok == 0 {
        // 客户端可能在 ConnectNamedPipe 之前就已经连上，这时报 ERROR_PIPE_CONNECTED。
        let err = std::io::Error::last_os_error()
            .raw_os_error()
            .map(|code| code as u32);
        if err != Some(ERROR_PIPE_CONNECTED) {
            unsafe { CloseHandle(handle) };
            return None;
        }
    }
    Some(Connection { handle })
}

impl Connection {
    /// 取客户端进程 PID（用于把管道连接与具体应用进程对应起来诊断）。
    pub fn client_pid(&self) -> u32 {
        let mut pid = 0u32;
        let ok = unsafe { GetNamedPipeClientProcessId(self.handle, &mut pid) };
        if ok != 0 { pid } else { 0 }
    }

    /// 读一条消息（消息模式下大于 64KB 的消息按 `ERROR_MORE_DATA` 续读拼完整）；
    /// 连接断开或帧不完整时返回 `None`。
    pub fn read_request(&self) -> Option<Request> {
        const MAX_MESSAGE: usize = 4 * 1024 * 1024;
        let mut buffer = vec![0u8; BUFFER_SIZE as usize];
        let mut all = Vec::with_capacity(BUFFER_SIZE as usize);
        loop {
            let mut read = 0u32;
            let ok = unsafe {
                ReadFile(
                    self.handle,
                    buffer.as_mut_ptr(),
                    buffer.len() as u32,
                    &mut read,
                    std::ptr::null_mut(),
                )
            };
            if ok != 0 {
                all.extend_from_slice(&buffer[..read as usize]);
                break;
            }
            let err = std::io::Error::last_os_error()
                .raw_os_error()
                .map(|code| code as u32);
            if err != Some(ERROR_MORE_DATA) || all.len() + buffer.len() > MAX_MESSAGE {
                return None;
            }
            all.extend_from_slice(&buffer);
        }
        if all.len() < MESSAGE_SIZE {
            return None;
        }
        parse_request(&all)
    }

    /// 回一条消息：4 字节结果 + 可选 UTF-16 正文。
    pub fn respond(&self, result: u32, body: &str) -> bool {
        let mut bytes = Vec::with_capacity(4 + body.len() * 2);
        bytes.extend_from_slice(&result.to_le_bytes());
        for unit in body.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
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
        ok != 0 && written as usize == bytes.len()
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        unsafe {
            DisconnectNamedPipe(self.handle);
            CloseHandle(self.handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(msg: u32, w_param: u32, l_param: u32, body: &str) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&msg.to_le_bytes());
        bytes.extend_from_slice(&w_param.to_le_bytes());
        bytes.extend_from_slice(&l_param.to_le_bytes());
        for unit in body.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn parses_plain_message() {
        let raw = encode(crate::HRIME_IPC_START_MAINTENANCE, 0, 0, "");
        assert_eq!(
            parse_request(&raw),
            Some(Request {
                msg: crate::HRIME_IPC_START_MAINTENANCE,
                w_param: 0,
                l_param: 0,
                body: String::new(),
            })
        );
    }

    #[test]
    fn parses_message_with_utf16_body() {
        let body = "action=session\nsession.client_app=code.exe\n.\n";
        let raw = encode(crate::HRIME_IPC_START_SESSION, 0, 0, body);
        let req = parse_request(&raw).unwrap();
        assert_eq!(req.msg, crate::HRIME_IPC_START_SESSION);
        assert_eq!(req.body, body);
    }

    #[test]
    fn rejects_short_frame() {
        assert!(parse_request(&[0u8; 8]).is_none());
    }

    #[test]
    fn pipe_attributes_are_accepted_by_windows() {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Pipes::CreateNamedPipeW;

        let name = wide(r"\\.\pipe\HRimePipeSelfTest");
        let sa = pipe_security();
        assert!(!sa.lpSecurityDescriptor.is_null());
        let handle = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_MESSAGE
                    | PIPE_READMODE_MESSAGE
                    | PIPE_WAIT
                    | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                BUFFER_SIZE,
                BUFFER_SIZE,
                0,
                &sa,
            )
        };
        assert!(!handle.is_null() && handle != INVALID_HANDLE_VALUE);
        unsafe {
            CloseHandle(handle);
        }
    }
}
