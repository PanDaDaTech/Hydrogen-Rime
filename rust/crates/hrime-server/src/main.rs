//! 轻韵 HRime 算法服务入口：加载 librime、初始化处理器，然后循环接受命名管道
//! 连接。每条连接一个线程，处理请求时用互斥锁串行访问处理器（与 C++
//! `HRimeServerImpl` 的 `g_api_mutex` 一致）。

use std::sync::{Arc, Mutex};

use hrime_server::handler::Handler;

fn main() {
    let rime = match hrime_rime::Rime::get() {
        Ok(rime) => rime,
        Err(err) => {
            eprintln!("hrime-server: 无法加载 rime.dll：{err}");
            std::process::exit(1);
        }
    };
    let handler = Arc::new(Mutex::new(Handler::new(rime)));

    loop {
        let Some(connection) = hrime_ipc::server::accept() else {
            std::thread::sleep(std::time::Duration::from_millis(50));
            continue;
        };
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
}
