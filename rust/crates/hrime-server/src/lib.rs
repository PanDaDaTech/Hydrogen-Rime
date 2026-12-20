//! 轻韵 HRime 算法服务（Rust 迁移版）。
//!
//! 当前已迁移：命名管道服务端（`hrime-ipc::server`）、会话与按键主路径的请求
//! 处理器（`handler.rs`）、从用户配置生成 `UIStyle`（`style.rs`）。
//! 还没迁移：Windows 服务模式、托盘图标、`/q` 退出、按程序内联预编辑与
//! schema 级样式覆盖、部署进度通知弹窗。

#![cfg(windows)]

pub mod handler;
pub mod style;
