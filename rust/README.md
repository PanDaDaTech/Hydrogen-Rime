# HRime Rust + CPUI 迁移

这里是从 C++/WTL 迁到 **Rust + CPUI**（CPU 绘制，不依赖 GPU）的 Rust 工作区。
TSF（`HRimeTSF`）与 `librime` 保持 C++，不在这个工作区的迁移范围内。
迁移在 `rust-cpui` 分支上做，和 `main` 隔离。

## 工作区

| crate | 对应 C++ | 状态 |
| :--- | :--- | :--- |
| `hrime-core` | `include/HRimeUtility.h`、`HRimeDeployer/Configurator.cpp` / `UIStyleSettings.cpp` 的纯逻辑 | 路径、custom.yaml 行级读写、样式配置读（基础 + patch）、GDI 字体族枚举 |
| `hrime-deployer` | `HRimeDeployer`（设置窗口） | 窗口骨架 + 导航；「外观」「字体」两页接上真实配置读写 |

计划中的 crate：`hrime-ui`（候选窗）、`hrime-server`（算法服务 + 托盘）、
`hrime-ipc`（管道协议，TSF 侧按现有协议对接）。

## 外观页目前接了什么

- 读 `%APPDATA%\HRime\hrime.custom.yaml`（或注册表 `RimeUserDir`）+ 共享目录
  `data\hrime.yaml`，按 rime 的「基础 + patch」语义合并出生效配置。
- 明暗模式三态（跟随系统 / 浅色 / 深色）→ `style/color_scheme` +
  `style/color_scheme_dark`（与 `UIStyleSettings::GetColorMode` 一致）。
- 配色方案列表来自基础配置的 `preset_color_schemes`（深色方案不单独列）。
- 候选窗 `style/layout/corner_radius` / `shadow_radius`。
- 保存只改 `patch:` 段里对应的行，其余行（注释、缩进、顺序）原样保留。

## 字体页目前接了什么

- 字体族用 GDI `EnumFontFamiliesExW`（`GB2312_CHARSET`）枚举中文字体，去掉 `@`
  竖排变体；`combobox` 可直接输入筛选。
- 候选词 / 序号 / 注释统一一套字体与字号：选字体时三个 `*_font_face` 键的
  首选字族一起换，并保留各自逗号后的回退链；字号滑杆 8–32 磅。
- 「恢复默认」回到微软雅黑 12 磅；保存时只写改动过的键，没改的键从 patch 删掉
  回到基础配置。

## 构建

本机不需要装 Rust 工具链，构建和测试统一走 GitHub Actions 的 `rust` job
（`.github/workflows/ci.yml`）。本地只做 `cargo fmt` 之类的静态检查时再装。

```powershell
cargo test --workspace
cargo build --release -p hrime-deployer
```
