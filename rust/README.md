# HRime Rust + CPUI 迁移

这里是从 C++/WTL 迁到 **Rust + CPUI**（CPU 绘制，不依赖 GPU）的 Rust 工作区。
TSF（`HRimeTSF`）与 `librime` 保持 C++，不在这个工作区的迁移范围内。
迁移在 `rust-cpui` 分支上做，和 `main` 隔离。

## 工作区

| crate | 对应 C++ | 状态 |
| :--- | :--- | :--- |
| `hrime-core` | `include/HRimeUtility.h`、`HRimeDeployer/Configurator.cpp` / `UIStyleSettings.cpp` / `SettingsActions.cpp` 的纯逻辑 | 路径、custom.yaml 行级读写、样式配置读（基础 + patch）、GDI 字体族枚举、样式键表、方案列表读写、配色解析、整机备份还原 |
| `hrime-ipc` | `include/HRimeIPC.h`、`HRimeIPC/`、`HRimeIPCServer/` | 命令号与管道协议、客户端/服务端管道、维护会话、响应文本（`action=` 头 + `.`）、`CandidateInfo`/`UIStyle` 的 Boost 文本归档输出 |
| `hrime-rime` | `HRimeDeployer/Configurator.cpp`、`RimeWithHRime/RimeWithHRime.cpp` 里的 librime 调用 | 运行期动态加载 `rime.dll`：部署、同步、词典操作；会话/按键/上下文/状态/开关 |
| `hrime-server` | `HRimeServer` + `RimeWithHRime` | 已在迁移：管道服务循环、会话与按键主路径的请求处理、配置与 schema → `UIStyle`、托盘图标与菜单、部署进度的 Windows 通知；未迁移：候选窗窗口（服务端不再自绘） |
| `hrime-ui` | `HRimeUI`（候选窗） | 编成 `cdylib`（`hrime_ui.dll`）导出 C ABI；CPUI 独立线程画候选窗（横/竖排、预编辑/辅助、注释、分页、点击/滚轮/悬停回调、自动隐藏、阴影圆角）；C++ `HRimeUI` 已改成薄胶水并按进程架构加载 DLL |
| `hrime-deployer` | `HRimeDeployer`（设置窗口） | 八页全部接上真实配置或动作，部署与词典操作直接调 librime；支持 `/deploy`、`/sync`、`/dict`、`/install`、`/?` 命令行，启动前执行首次部署引导（旧配置迁移、按安装器选择写 default/方案 patch、补齐 Win11 主题） |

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
- 输入页：方案三选一（拼音 / 五笔 86 / 五笔混输）写 `default.custom.yaml` 的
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

## 算法服务（hrime-server，迁移中）

- 新的 `hrime-server.exe`：`Rime::get` 加载 `rime.dll`，`initialize_engine` 完成
  `initialize` + 必要时维护部署，然后循环 `accept` 命名管道连接（每条连接一个
  线程，请求用互斥锁串行处理）。
- 命令行与生命周期对齐 C++ `HRimeServer.cpp`：`/userdir`、`/hrimedir` 开目录，
  `/ascii` / `/nascii` 经 `TRAY_COMMAND` 切当前会话英文状态，`/q` / `/quit`
  让运行中的服务退出；无参数启动时先让旧服务退出（最多重试 10 次）再接管。
  `SHUTDOWN_SERVER` 会销毁会话、结束 librime 并叫醒 `accept` 循环。
- `handler.rs` 迁自 `RimeWithHRimeHandler` 的会话与按键主路径：
  `AddSession`（解析 `session.client_app`、套 `app_options` 与 `app_schemas`、
  内联预编辑按「按程序选项 > schema 的 `style/inline_preedit` > 基础样式」决定、
  设 `inline_preedit`/`soft_cursor`）、`ProcessKeyEvent`（含 vim_mode）、
  `_Respond`（commit / status / ctx / config / style 五段）、`_GetCandidateInfo`、
  选择/高亮/翻页/提交/清空/焦点/维护模式；`TRAY_COMMAND` 覆盖 TSF 语言栏右键
  菜单与托盘发来的全部菜单 ID（切英文、打开设置、用户词典 `/dict`、同步
  `/sync`、重新部署 `/deploy`、退出服务）。
- 响应里的 `ctx.cand=` 与 `style=` 由 `hrime-ipc::archive` 按 Boost 1.84
  （archive version 20）的文本归档格式写出，`ctx.preedit.cursor` 的下标按
  UTF-16 码元计。
- 样式（`style.rs`）对齐 `LoadHRimeUIStyle` 与 `_LoadSchemaSpecificSettings`：
  包括 `hilite_padding` 撑开 `spacing` / `candidate_spacing` / `margin` 的派生
  规则、`corner_radius` / `round_corner` 圆角别名、全屏布局关限宽与内联预编辑；
  schema 切换时按 `schema_open` 只覆盖该方案写了的键，配色按 schema 指定方案
  换（schema 里没定义就回退 hrime 配置），并解析 `schema/icon` 等图标路径。
- 托盘（`tray.rs`）对应 `HRimeTrayIcon`：独立线程持有隐藏顶层窗口，按当前会话
  样式/状态显示中文、英文、部署中（reload）图标，支持深浅色与 schema 自定义
  图标（深浅色跟任务栏 `SystemUsesLightTheme`，不是应用主题
  `AppsUseLightTheme`，否则 Win10 默认主题下深色任务栏会用到深色图标）；
  右键菜单只有打开设置、重新部署、退出三项（命令号与 C++ 一致），
  左键双击打开设置；图标资源编译期从 `resource/*.ico` 嵌入。
- 部署进度提示（`notify.rs`）对应 C++ `_ShowMessage` 的 `deploy` 分支，但改用
  Windows 系统通知（托盘气泡，`NIF_INFO`，Win10/11 进通知中心）：注册
  `set_notification_handler` 监听 librime 的 `deploy` 通知，`start` /
  `success` / `failure` 映射为「正在部署 Rime / 数据同步完成 / 有错误…」；
  失败那条点击通知直接打开 `%TEMP%\rime.hrime` 日志目录；
  托盘图标按配置隐藏时临时挂默认图标弹气泡，气泡结束或兜底定时器到点后撤掉。
  尚未迁移：候选窗窗口（`_UpdateUI`、`_ShowMessage` 的 schema / option 窗内提示）。
- C++ 侧原本未被入口调用的 `HRimeService`（Windows 服务模式）属于死代码，已删除。

## 候选窗（hrime-ui）

- `protocol.rs`：C++ 薄胶水交来的 `Context + Status + UIStyle` 二进制状态
  （`HRUI` v1，UTF-16 字符串 + 小端整数），带编解码往返单测。
- `layout.rs`：纯布局计算（横排换行、竖排注释列对齐、预编辑/辅助行、分页
  指示符、阴影/边框留白、`hilite_padding` 高亮框），可在单测里用假测量函数验证。
- `window.rs`：每个 `hrime::UI` 一个 CPUI 线程跑无边框透明候选窗；
  `canvas` 自绘背景/圆角/阴影/文字/高亮/分页；鼠标点击、悬停（HILITE 回调 /
  SEMI_HILITE 本地）、滚轮翻页、点分页经 C 回调交回；`ShowWithTimeout` 自动
  隐藏；按光标矩形避让屏幕工作区、下方放不下时翻到上方并上报 `IsReposition`。
- 事件循环线程：winit 在 Windows 上默认要求事件循环建在进程主线程，候选窗
  线程不是主线程会直接 panic。`rust/vendor/cpui` 是 cpui 0.4.3 的补丁副本
  （workspace `[patch.crates-io]` 指向它），只在 `platform.rs` 给
  `EventLoopBuilder` 加 `with_any_thread(true)`；除此之外不改上游代码。
- 诊断日志：DLL 加载（含注册表安装目录兜底）、`hrime_ui_create`、首次 `Show`
  与首次鼠标回调用 `LogUi` 追加写到 `%TEMP%\\hrime_ui.log`，方便拿现场定位。
- `lib.rs`：导出 `hrime_ui_*` C ABI；C++ `HRimeUI/HRimeUI.cpp` 只做状态序列化、
  DLL 加载（按进程架构找 `hrime_ui_x64.dll` / `hrime_ui_ARM64.dll` /
  `hrime_ui.dll`）与消息窗口回调转发。
- `main.rs`：保留的演示窗口（读当前配色画示例上下文）。
- 与旧实现的差异：竖排文字暂按竖排处理（未逐字旋转）、字体使用 CPUI 界面
  字体（不按 `font_face` 切换）、全屏输入法布局与预览窗拖拽未做。

## 安装包

`install.nsi` 按 `HRIME_ARCH=x64|x86|arm64` 分别产出带架构后缀的三个安装包；
CI 的 `build` job 编译对应目标的 Rust 三件套到 `output\rust\<arch>\`
（`HRimeServer.exe`、`HRimeDeployer.exe`、`hrime_ui.dll`），再由安装脚本打进去。
候选窗 DLL 由安装脚本放进系统目录，TSF 按自身架构加载。

## 构建

本机不需要装 Rust 工具链，构建和测试统一走 GitHub Actions 的 `rust` job
（`.github/workflows/ci.yml`）。本地只做 `cargo fmt` 之类的静态检查时再装。

```powershell
cargo test --workspace
cargo build --release -p hrime-deployer -p hrime-server -p hrime-ui
```
