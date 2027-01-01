//! 拉起安装目录里的 `HRimeDeployer.exe`（设置窗口、`/deploy`、`/dict`、`/sync`）。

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
