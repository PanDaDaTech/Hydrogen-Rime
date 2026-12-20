# HRime Rust + CPUI 迁移

这里是从 C++/WTL 迁到 **Rust + CPUI**（CPU 绘制，不依赖 GPU）的 Rust 工作区。
TSF（`HRimeTSF`）与 `librime` 保持 C++，不在这个工作区的迁移范围内。
迁移在 `rust-cpui` 分支上做，和 `main` 隔离。

## 工作区

| crate | 对应 C++ | 状态 |
| :--- | :--- | :--- |
| `hrime-core` | `include/HRimeUtility.h`、`HRimeDeployer/Configurator.cpp` / `UIStyleSettings.cpp` / `SettingsActions.cpp` 的纯逻辑 | 路径、custom.yaml 行级读写、样式配置读（基础 + patch）、GDI 字体族枚举、样式键表、方案列表读写、配色解析、整机备份还原 |
| `hrime-ipc` | `include/HRimeIPC.h`、`HRimeIPC/PipeChannel.cpp` 的客户端部分 | 命名管道的维护模式切换（`START_MAINTENANCE` / `END_MAINTENANCE`）与部署互斥量 `HRimeDeployerMutex` |
| `hrime-rime` | `HRimeDeployer/Configurator.cpp` 里的 librime 调用、`rime_api.h` / `rime_levers_api.h` | 运行期动态加载 `rime.dll`：部署、同步、用户词典备份/恢复/导出/导入；不静态链接 `rime.lib` |
| `hrime-deployer` | `HRimeDeployer`（设置窗口） | 八页全部接上真实配置或动作，部署与词典操作直接调 librime |

计划中的 crate：`hrime-ui`（候选窗）、`hrime-server`（算法服务 + 托盘）。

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
- 「恢复默认」回到微软雅黑 12 磅；保存时只写改动过的键，没改的键不碰。

## 输入 / 候选窗 / 更多选项

- 样式键表迁自 `include/HRimeStyleKeys.h`（除配色外 19 项）：布尔 → `switch`，
  枚举 → `segmented`，整数 → `slider`（范围与旧窗口 `RangeForKey` 一致），
  文本（`label_format` / `mark_text`）→ `text_input`；基础配置缺键时按表里的默认值。
- 输入页：方案三选一（拼音 / 五笔 86 / 混输）写 `default.custom.yaml` 的
  `schema_list`（混输强制五笔在前）；词语联想写两个方案的
  `translator/enable_word_completion` + `enable_completion`；用户词频写两个方案的
  `translator/enable_user_dict`；标点配对、编码显示、内联编码、悬停、托盘等样式键。
- 候选窗页：布局方向、对齐方式、显示候选注释、拼音提示位数（`rime_mint` 的
  `translator/spelling_hints`，0–8）。
- 更多选项页：宽高上下限、增强定位、候选缩写长度、序号格式、标记文本；按程序
  「命令行默认英文」写 `app_options/{cmd.exe,conhost.exe,WindowsTerminal.exe}/ascii_mode`。
- 保存只写本次动过的键；没改过的键、注释、缩进、顺序一个字节都不碰。
- 按程序固定方案（`app_schemas/<exe>`）用界面增删改（exe 名自动转小写 +
  方案下拉），保存按与加载时的差异写 patch 或删键。
- 整机备份/还原：导出整个用户目录（跳过 `build`、`_before_restore_*`、
  `HRime-Backup-*`）到所选文件夹的 `HRime-Backup-年月日-时分`；还原只覆盖不删，
  覆盖前先留 `_before_restore_*`，还原后自动重新部署。还原确认在页面内完成。
- 外观页候选窗预览：按当前配色（解析 `preset_color_schemes`，含 ARGB/RGBA/ABGR
  与 C++ 同款回退链）、圆角、阴影、字号、布局方向（横排/竖排）、序号格式、
  是否显示注释实时画出模拟候选窗。

## 用户词典与算法服务

- 用户词典：直接扫用户目录的 `*.userdb` 目录；备份/恢复/导出/导入/同步沿用
  旧窗口行为（`sync/<词典名>.userdb.txt` 快照、文本导出导入）。
- 算法服务：重新部署、重启/退出 `HRimeServer.exe`、打开用户/程序/日志文件夹。
- 关于：版本（Cargo 包版本）、运行架构、主页/发布页链接、组件许可。
- **librime 接入**：部署与用户词典读写不再调用旧版 `HRimeDeployer.exe`，而是
  `hrime-rime` 在运行期 `LoadLibrary` 程序目录（或仓库 `output/`）的 `rime.dll`，
  通过 `rime_get_api` 拿函数表，按 `rime_api.h` / `rime_levers_api.h` 调用
  （结构体字段顺序与 librime `1c23358` 对齐，单测把关键偏移写死）。
  `RimeTraits` 与 C++ `Configurator::Initialize` 一致：`app_name = "rime.hrime"`、
  `distribution_code_name = "HRime"`、日志目录 `%TEMP%\rime.hrime`。
- **维护会话**：每次部署/词典操作前由 `hrime-ipc` 取 `HRimeDeployerMutex`、
  通过命名管道让 `HRimeServer.exe` 切到维护模式（服务没运行就跳过），结束后按
  「先放互斥量、再恢复服务」的顺序收尾，与 C++ `MaintenanceSession` 相同。

## 构建

本机不需要装 Rust 工具链，构建和测试统一走 GitHub Actions 的 `rust` job
（`.github/workflows/ci.yml`）。本地只做 `cargo fmt` 之类的静态检查时再装。

```powershell
cargo test --workspace
cargo build --release -p hrime-deployer
```
