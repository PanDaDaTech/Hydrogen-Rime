//! 算法服务入口。

#![windows_subsystem = "windows"]

use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hrime_core::paths;
use hrime_server::handler::Handler;

#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;
#[cfg(windows)]
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE};
#[cfg(windows)]
use windows_sys::Win32::Security::{
    DuplicateTokenEx, GetTokenInformation, SecurityImpersonation, TokenElevation, TokenPrimary,
    TokenUser, TOKEN_ALL_ACCESS, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_ELEVATION, TOKEN_QUERY,
};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{
    CreateProcessWithTokenW, GetCurrentProcess, OpenProcess, OpenProcessToken, LOGON_WITH_PROFILE,
    PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, STARTUPINFOW,
};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};

#[cfg(windows)]
fn token_elevated(token: HANDLE) -> bool {
    let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut size = 0u32;
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            std::ptr::addr_of_mut!(elevation).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        )
    };
    ok != 0 && elevation.TokenIsElevated != 0
}

/// 读取令牌用户 SID 的原始字节（用于判断两个令牌是否同一用户身份，不引入额外 Win32 符号）。
#[cfg(windows)]
fn token_sid_bytes(token: HANDLE) -> Option<Vec<u8>> {
    let mut size = 0u32;
    unsafe { GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut size) };
    if size == 0 {
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    if unsafe { GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), size, &mut size) } == 0 {
        return None;
    }
    // TOKEN_USER 首字段是 PSID 指针；SID 结构长度为 8 + 4 * SubAuthorityCount。
    let sid = unsafe { std::ptr::read_unaligned(buf.as_ptr() as *const usize) } as *const u8;
    if sid.is_null() {
        return None;
    }
    let len = 8 + 4 * usize::from(unsafe { *sid.add(1) });
    Some(unsafe { std::slice::from_raw_parts(sid, len) }.to_vec())
}

#[cfg(windows)]
fn is_elevated() -> bool {
    let mut token: HANDLE = std::ptr::null_mut();
    let ok = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) };
    if ok == 0 {
        return false;
    }
    let elevated = token_elevated(token);
    unsafe {
        CloseHandle(token);
    }
    elevated
}

/// 用桌面 shell（explorer.exe）的令牌重启自己成普通权限，成功返回 true。
///
/// 安装器是提权运行的，直接 `Exec HRimeServer.exe` 会让服务也带着管理员令牌；
/// 这样一来命名管道、托盘图标、候选窗都处在高完整性级别，普通权限的 TSF
/// 客户端（Explorer、Edge）连不上管道，右键设置也发不过来，只能注销等开机
/// 自启的普通权限服务——所以服务发现自己在提权上下文时主动降权重启。
/// 每一步失败都把 Win32 错误码写进 `%TEMP%\hrime_server.log`，便于下次直接从
/// 日志判断降权有没有成功。
#[cfg(windows)]
fn relaunch_as_shell_user(restart_arg: bool) -> bool {
    if !is_elevated() {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else {
        hrime_server::log_line!("relaunch: current_exe failed");
        return false;
    };
    unsafe {
        let shell = GetShellWindow();
        if shell.is_null() {
            hrime_server::log_line!("relaunch: GetShellWindow is null");
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(shell, &mut pid);
        if pid == 0 {
            hrime_server::log_line!("relaunch: shell pid is 0");
            return false;
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            hrime_server::log_line!(
                "relaunch: OpenProcess(shell={}) failed err={}",
                pid,
                GetLastError()
            );
            return false;
        }
        let mut shell_token: HANDLE = std::ptr::null_mut();
        let ok = OpenProcessToken(
            process,
            TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY,
            &mut shell_token,
        );
        CloseHandle(process);
        if ok == 0 {
            hrime_server::log_line!("relaunch: OpenProcessToken failed err={}", GetLastError());
            return false;
        }
        // 只在「同一用户身份」之间降权，绝不把 SYSTEM 服务换成 explorer 用户
        // 或反之（否则管道名里的用户名变了，TSF 在原用户名下永远连不上服务）。
        let mut cur_token: HANDLE = std::ptr::null_mut();
        let mut same_user = false;
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut cur_token) != 0 {
            let cur_sid = token_sid_bytes(cur_token);
            let shell_sid = token_sid_bytes(shell_token);
            same_user = cur_sid.is_some() && cur_sid == shell_sid;
            CloseHandle(cur_token);
        }
        if !same_user {
            CloseHandle(shell_token);
            hrime_server::log_line!(
                "relaunch: shell pid={} belongs to another user identity, skip",
                pid
            );
            return false;
        }
        // 桌面 shell 自己也是提权进程时不再降权，避免反复拉起自己（这时 TSF
        // 也是提权的，本来就同级）。
        if token_elevated(shell_token) {
            CloseHandle(shell_token);
            hrime_server::log_line!("relaunch: shell={} is elevated too, skip", pid);
            return false;
        }
        let mut primary: HANDLE = std::ptr::null_mut();
        let ok = DuplicateTokenEx(
            shell_token,
            TOKEN_ALL_ACCESS,
            std::ptr::null(),
            SecurityImpersonation,
            TokenPrimary,
            &mut primary,
        );
        CloseHandle(shell_token);
        if ok == 0 {
            hrime_server::log_line!("relaunch: DuplicateTokenEx failed err={}", GetLastError());
            return false;
        }
        let exe_wide: Vec<u16> = exe
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut cmdline: Vec<u16> = std::iter::once(b'"' as u16)
            .chain(exe.as_os_str().encode_wide())
            .chain(std::iter::once(b'"' as u16))
            .collect();
        if restart_arg {
            cmdline.extend(" /restart".encode_utf16());
        }
        cmdline.push(0);
        let workdir_wide: Option<Vec<u16>> = exe.parent().map(|dir| {
            dir.as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect()
        });
        let mut startup: STARTUPINFOW = std::mem::zeroed();
        startup.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        let mut info: PROCESS_INFORMATION = std::mem::zeroed();
        let workdir_ptr = workdir_wide
            .as_ref()
            .map_or(std::ptr::null(), |dir| dir.as_ptr());
        let ok = CreateProcessWithTokenW(
            primary,
            LOGON_WITH_PROFILE,
            exe_wide.as_ptr(),
            cmdline.as_mut_ptr(),
            0,
            std::ptr::null(),
            workdir_ptr,
            &startup,
            &mut info,
        );
        let err = if ok == 0 { GetLastError() } else { 0 };
        CloseHandle(primary);
        if ok == 0 {
            hrime_server::log_line!(
                "relaunch: CreateProcessWithTokenW(shell={}) failed err={}",
                pid,
                err
            );
            return false;
        }
        hrime_server::log_line!(
            "relaunch: started unelevated server pid={} from shell={}",
            info.dwProcessId,
            pid
        );
        CloseHandle(info.hThread);
        CloseHandle(info.hProcess);
        true
    }
}

fn open_folder(path: &Path) {
    let _ = Command::new("explorer.exe").arg(path).spawn();
}

fn main() {
    let raw = std::env::args().nth(1).unwrap_or_default();
    let command = raw.trim().trim_matches('"').to_ascii_lowercase();
    hrime_server::log_line!(
        "start args={:?} command={:?} elevated={}",
        std::env::args().collect::<Vec<_>>(),
        command,
        is_elevated()
    );

    match command.as_str() {
        "/userdir" => {
            let dir = paths::user_data_dir();
            let _ = std::fs::create_dir_all(&dir);
            open_folder(&dir);
            return;
        }
        "/hrimedir" => {
            if let Ok(exe) = std::env::current_exe() {
                if let Some(dir) = exe.parent() {
                    open_folder(dir);
                }
            }
            return;
        }
        "/ascii" | "/nascii" => {
            if let Some(client) = hrime_ipc::Client::connect() {
                let menu = if command == "/ascii" {
                    hrime_ipc::TRAY_MENU_ENABLE_ASCII
                } else {
                    hrime_ipc::TRAY_MENU_DISABLE_ASCII
                };
                client.tray_command(menu, 0);
            }
            return;
        }
        _ => {}
    }

    // 安装器（提权）拉起服务、以及右键菜单「重启输入法」时，用 shell 令牌降权
    // 重启自己；`/quit` 等带参数的其它命令仍留在当前权限执行。
    let restart = command == "/restart";
    if command.is_empty() || restart {
        #[cfg(windows)]
        {
            if relaunch_as_shell_user(restart) {
                hrime_server::log_line!("parent exit after relaunch");
                return;
            }
        }
    }

    let quit = command == "/q" || command == "/quit";
    if let Some(client) = hrime_ipc::Client::connect() {
        hrime_server::log_line!(
            "found running server, request shutdown (quit={}, restart={})",
            quit,
            restart
        );
        client.shutdown_server();
        if quit {
            // 等旧服务真正退出（管道不再可连）再返回：安装器升级时会紧接着覆盖
            // 文件并拉起新服务，早返回会撞上旧进程锁文件 / 新服务误判已在运行。
            for _ in 0..100 {
                std::thread::sleep(Duration::from_millis(50));
                if hrime_ipc::Client::connect().is_none() {
                    break;
                }
            }
            return;
        }
        // 等旧服务让出管道：手动重启时旧服务可能正收尾词库写入，放宽到 6 秒，
        // 避免旧服务还没退干净新服务就放弃接管、导致重启后服务不在线。
        let max_retry = if restart { 120 } else { 10 };
        let mut retry = 0;
        while let Some(other) = hrime_ipc::Client::connect() {
            other.shutdown_server();
            retry += 1;
            if retry >= max_retry {
                hrime_server::log_line!("old server still reachable, give up takeover");
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    } else if quit {
        return;
    }

    let user_dir = paths::user_data_dir();
    let _ = std::fs::create_dir_all(&user_dir);

    let rime = match hrime_rime::Rime::get() {
        Ok(rime) => rime,
        Err(err) => {
            hrime_server::log_line!("rime.dll load failed: {err}");
            eprintln!("hrime-server: 无法加载 rime.dll：{err}");
            std::process::exit(1);
        }
    };
    // 部署进度提示走 Windows 系统通知（托盘气泡），与 C++ 把它显示在候选窗里不同。
    rime.set_notification_handler(
        Some(hrime_server::notify::on_rime_notify),
        std::ptr::null_mut(),
    );

    let shutdown = Arc::new(AtomicBool::new(false));
    hrime_server::log_line!("rime loaded, starting pipe before engine init");
    let handler = Arc::new(Mutex::new(Handler::new_deferred(
        rime,
        Arc::clone(&shutdown),
    )));
    // 托盘线程独立于管道循环：图标跟随当前会话的样式与状态刷新。
    let mut notify_tray = None;
    if let Some(tray) = hrime_server::tray::TrayNotifier::start() {
        hrime_server::log_line!("tray started");
        hrime_server::notify::install(&tray);
        notify_tray = Some(tray.clone());
        let mut guard = match handler.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.set_tray(tray);
    } else {
        hrime_server::log_line!("tray start failed");
    }

    // 引擎初始化与预热在后台线程进行；预热直接操作 librime 临时会话，不占用
    // handler 全局锁，避免预热词表期间阻塞其他客户端按键。
    {
        let init_handler = Arc::clone(&handler);
        std::thread::spawn(move || {
            {
                let mut guard = match init_handler.lock() {
                    Ok(guard) => guard,
                    Err(poisoned) => poisoned.into_inner(),
                };
                guard.initialize();
            }
            hrime_server::log_line!("engine init done, prewarming");
            let session = rime.create_session();
            if session != 0 {
                let _ = rime.get_status(session);
                let _ = rime.get_context(session);
                rime.destroy_session(session);
                hrime_server::log_line!("prewarm done");
            }
            // 手动「重启输入法」在引擎初始化与预热完成后弹一次系统通知，给出
            // 明确的「已重启完成」反馈（平时后台自启/自动拉起不弹，避免打扰）。
            if restart {
                if let Some(tray) = notify_tray {
                    tray.notify_message(
                        "输入法已重启",
                        "轻韵输入后台已就绪，可以直接输入",
                        hrime_server::tray::NotifyAction::None,
                    );
                }
            }
        });
    }

    hrime_server::log_line!("pipe listening");
    while !shutdown.load(Ordering::SeqCst) {
        let Some(connection) = hrime_ipc::server::accept() else {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        let cpid = connection.client_pid();
        hrime_server::log_line!("client connected pid={}", cpid);
        if shutdown.load(Ordering::SeqCst) {
            break;
        }
        let handler = Arc::clone(&handler);
        std::thread::spawn(move || {
            while let Some(request) = connection.read_request() {
                let msg = request.msg;
                let ipc_id = request.l_param;
                let t0 = std::time::Instant::now();
                let (lock_ms, handle_ms, result, body) = {
                    let mut guard = match handler.lock() {
                        Ok(guard) => guard,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                    let lock_ms = t0.elapsed().as_millis();
                    let t1 = std::time::Instant::now();
                    let (result, body) = guard.handle(&request);
                    let handle_ms = t1.elapsed().as_millis();
                    (lock_ms, handle_ms, result, body)
                };
                if lock_ms >= 100 || handle_ms >= 200 {
                    hrime_server::log_line!(
                        "ipc-slow msg={} ipc={} cpid={} lock_wait={}ms handle={}ms",
                        msg,
                        ipc_id,
                        cpid,
                        lock_ms,
                        handle_ms
                    );
                }
                if !connection.respond(result, &body) {
                    break;
                }
            }
            hrime_server::log_line!("client disconnected pid={}", cpid);
        });
    }
    // 退出前把托盘图标摘掉并让托盘线程收尾，避免任务栏残留幽灵图标。
    hrime_server::tray::stop();
    hrime_server::log_line!("server exit");
}
