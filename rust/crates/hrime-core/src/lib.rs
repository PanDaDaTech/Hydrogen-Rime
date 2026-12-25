//! HRime 的 Rust 公共逻辑：不依赖窗口，也不依赖 librime。
//!
//! 迁移统一用「hrime」命名，和 C++ 侧的 `HRime*` 对应。

pub mod backup;
pub mod bootstrap;
pub mod color;
pub mod config;
pub mod custom_yaml;
pub mod fonts;
pub mod paths;
pub mod schemas;
pub mod style;
