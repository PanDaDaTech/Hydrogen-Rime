# HRime Rust + CPUI 迁移

这里是从 C++/WTL 迁到 **Rust + CPUI**（CPU 绘制，不依赖 GPU）的 Rust 工作区。
TSF（`HRimeTSF`）与 `librime` 保持 C++，不在这个工作区的迁移范围内。

## 工作区

| crate | 对应 C++ | 状态 |
| :--- | :--- | :--- |
| `hrime-core` | `include/HRimeUtility.h`、`HRimeDeployer/Configurator.cpp` 里的纯逻辑 | 开始迁移 |
| `hrime-deployer` | `HRimeDeployer`（设置窗口） | 窗口骨架 + 导航 |

计划中的 crate：`hrime-ui`（候选窗）、`hrime-server`（算法服务 + 托盘）、
`hrime-ipc`（管道协议，TSF 侧按现有协议对接）。

## 构建

本机不需要装 Rust 工具链，构建和测试统一走 GitHub Actions 的 `rust` job
（`.github/workflows/ci.yml`）。本地只做 `cargo fmt` 之类的静态检查时再装。

```powershell
cargo test --workspace
cargo build --release -p hrime-deployer
```
