//! 拉起安装目录里的 `HRimeDeployer.exe`（设置窗口、`/deploy`、`/dict`、`/sync`）。
//!
//! 统一放到后台线程里 CreateProcess：托盘菜单命令和语言栏的 `TRAY_COMMAND`
//! 请求都是同步处理（后者还握着 handler 锁、要等回包），在开了实时防护的
//! 机器上拉起一个 5MB 的新 exe 可能要几百毫秒到几秒；先回包再启动，设置窗口
//! 该开的照开，但不会把整条输入/菜单链路一起堵住。

use std::path::PathBuf;

fn deployer_path() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("HRimeDeployer.exe")))
}

pub fn launch_deployer(args: Option<&'static str>) {
    let Some(exe) = deployer_path() else {
        return;
    };
    let _ = std::thread::Builder::new()
        .name("launch-deployer".to_string())
        .spawn(move || {
            let mut command = std::process::Command::new(exe);
            if let Some(args) = args {
                command.arg(args);
            }
            let _ = command.spawn();
        });
}
