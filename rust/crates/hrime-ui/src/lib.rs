//! 轻韵 HRime 候选窗（Rust + CPUI 迁移版）。
//!
//! 当前已迁移：候选窗视图模型（`view.rs`，把 IPC 的 `Context` + `UIStyle`
//! 整理成渲染层要画的候选项）与一个用 CPUI 画的候选窗演示程序（`main.rs`）。
//! 还没迁移：TSF 进程内的窗口桥接（`hrime::UI` 的 C ABI）、D2D 级排版与交互
//! （点击选区、滚轮翻页、悬停高亮）、预览模式。

#![cfg(windows)]

pub mod view;
