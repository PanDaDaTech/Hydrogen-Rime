//! 轻韵 HRime 算法服务入口：加载 librime、初始化处理器，然后循环接受命名管道
//! 连接。每条连接一个线程，处理请求时用互斥锁串行访问处理器（与 C++
//! `HRimeServerImpl` 的 `g_api_mutex` 一致）。
//!
//! 命令行与 C++ `HRimeServer.cpp` 对齐：`/userdir` 打开用户目录，`/hrimedir`
//! 打开程序目录，`/ascii` / `/nascii` 切英文状态，`/q` / `/quit` 退出正在运行
//! 的服务；无参数启动时若已有服务在跑，先让它退出再接管。

#![windows_subsystem = "windows"]

use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hrime_core::paths;
use hrime_server::handler::Handler;

fn open_folder(path: &Path) {
    let _ = Command::new("explorer.exe").arg(path).spawn();
}

fn main() {
    let raw = std::env::args().nth(1).unwrap_or_default();
    let command = raw.trim().trim_matches('"').to_ascii_lowercase();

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

    let quit = command == "/q" || command == "/quit";
    if let Some(client) = hrime_ipc::Client::connect() {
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
        // 等旧服务让出管道：最多重试 10 次，每次 50ms。
        let mut retry = 0;
        while let Some(other) = hrime_ipc::Client::connect() {
            other.shutdown_server();
            retry += 1;
            if retry >= 10 {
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
    let handler = Arc::new(Mutex::new(Handler::new(rime, Arc::clone(&shutdown))));
    // 托盘线程独立于管道循环：图标跟随当前会话的样式与状态刷新。
    if let Some(tray) = hrime_server::tray::TrayNotifier::start() {
        hrime_server::notify::install(&tray);
        let mut guard = match handler.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.set_tray(tray);
    }

    while !shutdown.load(Ordering::SeqCst) {
        let Some(connection) = hrime_ipc::server::accept() else {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        if shutdown.load(Ordering::SeqCst) {
            break;
        }
        let handler = Arc::clone(&handler);
        std::thread::spawn(move || {
            while let Some(request) = connection.read_request() {
                let (result, body) = {
                    let mut handler = match handler.lock() {
                        Ok(guard) => guard,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                    handler.handle(&request)
                };
                if !connection.respond(result, &body) {
                    break;
                }
            }
        });
    }
    // 退出前把托盘图标摘掉并让托盘线程收尾，避免任务栏残留幽灵图标。
    hrime_server::tray::stop();
}
