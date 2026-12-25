//! 轻韵 HRime 算法服务（Rust 迁移版）。
//!
//! 当前已迁移：命名管道服务端（`hrime-ipc::server`）、会话与按键主路径的请求
//! 处理器（`handler.rs`）、`/q` 等命令行（`main.rs`）、从用户配置与 schema
//! 生成 `UIStyle`（`style.rs`，含 schema 级样式覆盖与图标）、托盘图标与菜单
//! （`tray.rs`）。
//! 还没迁移：Windows 服务模式、部署进度通知弹窗与候选窗窗口。

#![cfg(windows)]

pub mod handler;
pub mod style;
pub mod tray;
