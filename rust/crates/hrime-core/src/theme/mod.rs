//! PanDa 设计令牌（oklch -> sRGB 运行时换算，与 PanDaPE-Maker 同源）。

pub mod color;
pub mod tokens;

/// 界面明暗模式。`Tokens::with_hue` 只接受解析后的 `Light` / `Dark`，
/// `Auto` 先通过 [`ThemeMode::resolve`] 结合系统应用明暗得出。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Auto,
    Light,
    Dark,
}

impl ThemeMode {
    pub fn resolve(self, system_dark: bool) -> Self {
        match self {
            ThemeMode::Auto => {
                if system_dark {
                    ThemeMode::Dark
                } else {
                    ThemeMode::Light
                }
            }
            other => other,
        }
    }
}
