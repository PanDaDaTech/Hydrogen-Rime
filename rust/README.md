# HRime Rust + CPUI 迁移

这里是从 C++/WTL 迁到 **Rust + CPUI**（CPU 绘制，不依赖 GPU）的 Rust 工作区。
TSF（`HRimeTSF`）与 `librime` 保持 C++，不在这个工作区的迁移范围内。
迁移在 `rust-cpui` 分支上做，和 `main` 隔离。

## 工作区

| crate | 对应 C++ | 状态 |
| :--- | :--- | :--- |
| `hrime-core` | 原 C++ `HRimeDeployer` 配置逻辑的 Rust 实现 | 路径、custom.yaml 行级读写、样式配置读（基础 + patch）、样式键表、方案列表读写、配色解析、整机备份还原 |
| `hrime-ipc` | `include/HRimeIPC.h`、`HRimeIPC/` | 命令号与管道协议、客户端/服务端管道、维护会话、响应文本（`action=` 头 + `.`）、`CandidateInfo`/`UIStyle` 的 Boost 文本归档输出 |
| `hrime-rime` | 原 C++ `Configurator` / 算法服务里的 librime 调用 | 运行期动态加载 `rime.dll`：部署、同步、词典操作；会话/按键/上下文/状态/开关 |
| `hrime-server` | 原 C++ `HRimeServer` + `RimeWithHRime`（C++ 工程已删除） | 已在迁移：管道服务循环、会话与按键主路径的请求处理、配置与 schema → `UIStyle`、托盘图标与菜单、部署进度的 Windows 通知；未迁移：候选窗窗口（服务端不再自绘） |
| `hrime-ui` | `HRimeUI`（候选窗 + 悬浮工具栏） | 编成 `cdylib`（`hrime_ui.dll`）导出 C ABI；CPUI 共享单宿主事件循环 `host.rs`（`hrime-ui-host`）多窗口托管候选窗（横/竖排、预编辑/辅助、注释、分页、点击/滚轮/悬停回调、自动隐藏、阴影圆角）与悬浮工具栏，避免多 EventLoop 互抢导致候选窗建不出 HWND；C++ `HRimeUI` 已改成薄胶水并按进程架构加载 DLL |
| `hrime-deployer` | 设置窗口（原 C++ `HRimeDeployer` 工程已删除） | 6 个导航页（外观 / 输入 / 候选窗 / 高级 / 词典与备份 / 关于），无边框自绘标题栏 + PanDa 令牌组件；防抖自动落盘应用（样式热重载 + select_schema 直切），悬浮 toast 反馈结果，无常驻状态底栏；候选窗页含候选词个数（`menu/page_size`，3–9）与悬浮工具栏模式；关于页含品牌/许可证、日志查看与 ZIP 诊断包导出、相关链接；词典与同步直接调 librime；支持 `/deploy`、`/sync`、`/dict`、`/about`、`/?` 命令行 |

## 外观页目前接了什么

- 读 `%APPDATA%\HRime\hrime.custom.yaml`（或注册表 `RimeUserDir`）+ 共享目录
  `data\hrime.yaml`，按 rime 的「基础 + patch」语义合并出生效配置。
- 明暗模式三态（跟随系统 / 浅色 / 深色）→ `style/color_scheme` +
  `style/color_scheme_dark`（与 `UIStyleSettings::GetColorMode` 一致）。
- 配色方案列表来自基础配置的 `preset_color_schemes`（仅保留 `hrime`「HRime」与 `hrime_dark`「HRime Dark」，Win11 主题已移除），按背景明度自动区分浅色与深色下拉；跟随系统时浅、深色配色各自可选，`Light` 只写 `color_scheme` 并移除 `color_scheme_dark`，`Dark` 把所选深色配色写入 `color_scheme`，`FollowSystem` 写 `color_scheme` + `color_scheme_dark`。旧 id `win11light` / `win11dark` / `default` / `default_dark` / `panda` / `panda_dark` 在 `config.rs`（`canonical_scheme_id`）与 `color.rs` 统一归一到 `hrime` / `hrime_dark`，用户旧配置无需手工迁移。
- 字号（8–32 磅，三键 `font_point` / `label_font_point` / `comment_font_point` 一起写）与 `style/layout/corner_radius` / `shadow_radius` 滑杆放在外观页，可切换浅色/深色预览。
- 字体固定为微软雅黑：取消字体页与 GDI 字族枚举（`hrime-core/src/fonts.rs` 已删除），不写 `font_face`；启动准备阶段会清掉旧版设置页写入的含 `Segoe UI Emoji` 的 `font_face` patch。
- 写入只改 `patch:` 段里对应的行，其余行（注释、缩进、顺序）原样保留。

## 输入 / 候选窗 / 更多选项

- 样式键表在 `hrime-core/src/style.rs`（13 个键，含外观页的悬浮工具栏三档 `style/toolbar_mode`（位于候选窗页）：`auto` 自动 / `always` 始终显示 / `never` 关闭；`hover_type` 与宽高上下限
  `min_width` / `max_width` / `min_height` / `max_height` 已连同「按程序固定方案」
  `app_schemas` 一起移除，服务端同步删除 `app_schemas` 读取与应用逻辑）：布尔 → 开关，
  枚举 → `segmented`，整数 → `slider`，文本 → `text_input`。
- 输入页：方案三选一（拼音 / 五笔 86 / 五笔混输）写 `default.custom.yaml` 的
  `schema_list`（混输时 `SchemaMode::plan_ids` 保留用户已有的方案顺序）；词语补全只写两个方案的
  `translator/enable_word_completion`（不连写 `enable_completion`）；
  用户词频写 `translator/enable_user_dict`；内联编码、编码显示方式、标点配对、托盘图标。
- 候选窗页：候选词个数（`menu/page_size`，3–9，写 `default.custom.yaml` 后随 `APPLY_SCHEMA_LIST` 热应用）、悬浮工具栏、排列方向、行内对齐、滚轮翻页、显示候选注释、拼音提示位数
  （`rime_mint` 的 `translator/spelling_hints`，0–8）、序号格式、标记文本、候选缩写长度。
- 高级页：增强定位、命令行默认英文（写
  `app_options/{cmd.exe,conhost.exe,WindowsTerminal.exe,powershell.exe,pwsh.exe}/ascii_mode`）。
- 自动保存应用与悬浮提示（无手动保存按钮、无常驻状态底栏，结果用底部悬浮胶囊提示显示约 1.8s，失败 3.6s；纯 UI 定时重绘防抖）：
  1. **防抖驱动**：草稿指纹变化后安排 `apply_at`（输入方案切换 30ms，其它改动 300ms），`ui()` 里用 `ui.request_repaint_after(40ms)` 驱动 `update` 到点执行；在到期前改回原值则直接撤销本次应用。
  2. **纯样式、`app_options` 与内联编码**：同步写 `hrime.custom.yaml` 后发 IPC `HRIME_IPC_RELOAD_STYLE`（`0x8012`）调服务端 `reload_style()` 重算 `base_style` 与各会话样式（只同步本次变化的 `app_options`），不清会话、不重启 librime。
  3. **输入方案与方案级开关**：写盘落盘后发新 IPC `HRIME_IPC_APPLY_SCHEMA`（`0x8013`），由**服务端进程自身**拿 `HRimeDeployerMutex`（`ExclusiveGuard`，不进维护模式）同步调 `deploy_config_files` 合并对应 YAML（只按时间戳合并，不重编词库），随后对现有会话直接 `RimeSelectSchema`（上游 `session->ApplySchema(new Schema(id))`，从磁盘构造 Schema 套用到该会话）：切方案时切到 `default.custom.yaml` 的 `schema_list[0]` 并更新 `last_schema_id` 与托盘图标；仅改翻译开关时保留各会话当前方案重套一次以刷新配置。设置端不在线兜底时才在本地拿互斥锁合并 YAML，不走 `Session::acquire` 维护会话。
  关窗前（`close_requested` 与标题栏关闭按钮）调 `flush_before_close` 同步执行 `apply_now()` 落盘并下发，没有需要等待的后台编译线程。
- 整机备份/还原移到「词典与备份」页：导出用户数据（跳过 `build`、`_before_restore_*`、
  `HRime-Backup-*`）到所选文件夹；还原只覆盖不删，覆盖前先留 `_before_restore_*`，
  还原后自动重新部署。还原确认在页面内完成。
- 外观页候选窗预览：按当前配色、圆角、阴影、字号、排列方向、序号格式、注释与标记文本
  实时画出模拟候选窗，支持浅色/深色预览切换。

## 用户词典与关于页

- 用户词典：直接扫用户目录的 `*.userdb` 目录；备份/恢复/导出/导入/同步沿用
  旧窗口行为（`sync/<词典名>.userdb.txt` 快照、文本导出导入）。
- 关于页（对齐 PanDaPE-Maker）：品牌卡（60×60 品牌标、名称、版本/架构 chip、标语、
  许可证与「许可协议 / 开源仓库」按钮）→「日志」卡（`查看日志` 打开日志目录，`保存日志`
  调 `system::pick_save_file` 选路径并调 `hrime-core/src/log_bundle.rs` 导出纯 std store-only
  ZIP：最近最多 12 个 `.log/.txt` 各取末尾 512 KiB 加 `HRime_说明.txt`）→「相关链接」卡
  （问题反馈 `/issues`、版本发布 `/releases`）→「目录位置」卡（用户数据目录与安装目录）。
  词典页的备份/恢复/导入导出/同步等操作结果统一走悬浮 toast，不再写底栏状态。
- **librime 接入**：部署与用户词典读写不再调用旧版 `HRimeDeployer.exe`，而是
  `hrime-rime` 在运行期 `LoadLibrary` 程序目录（或仓库 `output/`）的 `rime.dll`，
  通过 `rime_get_api` 拿函数表，按 `rime_api.h` / `rime_levers_api.h` 调用
  （结构体字段顺序与 librime `1c23358` 对齐，单测把关键偏移写死）。
  `RimeTraits` 与 C++ `Configurator::Initialize` 一致：`app_name = "rime.hrime"`、
  `distribution_code_name = "HRime"`、日志目录 `%TEMP%\rime.hrime`。
- **维护会话**：仅词典备份/恢复/导入导出/用户数据同步等词典级操作（以及 `/deploy`）
  由 `hrime-ipc` 取 `HRimeDeployerMutex`、通过命名管道让 `HRimeServer.exe` 切到维护模式
  （服务没运行就跳过），结束后按「先放互斥量、再恢复服务」的顺序收尾；输入方案切换与
  样式热更新不走维护会话。

## 算法服务（hrime-server，迁移中）

- 新的 `hrime-server.exe`：`Rime::get` 加载 `rime.dll`，`initialize_engine` 完成
  `initialize` + 必要时维护部署，然后循环 `accept` 命名管道连接（每条连接一个
  线程，请求用互斥锁串行处理）。
- 命令行与生命周期对齐 C++ `HRimeServer.cpp`：`/userdir`、`/hrimedir` 开目录，
  `/ascii` / `/nascii` 经 `TRAY_COMMAND` 切当前会话英文状态，`/q` / `/quit`
  让运行中的服务退出；`/restart`（语言栏右键「重启输入法」）请求重启：提权时带参降权重启，
  让旧服务退出最多等 6 秒（120×50ms），引擎初始化与预热完成后弹「输入法已重启」系统通知。
  `SHUTDOWN_SERVER` 会销毁会话、结束 librime 并叫醒 `accept` 循环。
- `handler.rs` 迁自 `RimeWithHRimeHandler` 的会话与按键主路径：
  `AddSession`（解析 `session.client_app`、套 `app_options`、
  内联预编辑按「按程序选项 > schema 的 `style/inline_preedit` > 基础样式」决定、
  设 `inline_preedit`/`soft_cursor`）、`ProcessKeyEvent`（含 vim_mode）、
  `_Respond`（commit / status / ctx / config / style 五段）、`_GetCandidateInfo`、
  选择/高亮/翻页/提交/清空/焦点/维护模式；`TRAY_COMMAND` 覆盖 TSF 语言栏右键
  菜单与托盘发来的菜单 ID（切英文、打开设置、用户词典 `/dict`、同步 `/sync` 等，
  以及悬浮工具栏用的 `TRAY_MENU_TOGGLE_ASCII_PUNCT`（`40017`）切中英文标点、显式半/全角与标点 `40019`–`40022`、方案模式 `40023`–`40025`、关于 `/about`（`40026`），以及
  `TRAY_MENU_TOGGLE_FULL_SHAPE`（`40018`）切全/半角，直接 `set_option` 取反后返回最新响应，
  不进维护模式、不重启引擎；IPC 协议仍兼容旧的部署/退出命令字）。`respond` 额外下发
  `status.ascii_punct` 与 `config.toolbar_mode`（随 `reload_style` 热更新到 TSF）。另有 `HRIME_IPC_RELOAD_STYLE`（`0x8012`）调
  `reload_style()` 热重载磁盘样式与 `app_options`，维护期（`disabled`）跳过并由恢复时的
  `initialize()` 兜底读取最新配置。另有 `HRIME_IPC_APPLY_SCHEMA`（`0x8013`）做方案直切：
  `w_param` 为位标志（`APPLY_SCHEMA_LIST=1` 定向合并 `default.yaml`/`default.custom.yaml` 与方案
  版本键，`APPLY_SCHEMA_TRANSLATOR=2` 合并两个翻译方案配置），`l_param != 0` 表示切到
  `default.custom.yaml` 首方案，`l_param == 0` 表示保留各会话当前方案重套以刷新翻译开关。
  服务端 `initialize` 在 join 完首次维护部署后明确 `disabled = false`（修复全新用户目录
  如 WinPE SYSTEM 首跑维护后输入被永久锁死的问题）；提权重启降权时校验 explorer shell
  令牌与当前进程 SID 一致才降权（避免跨用户切换身份导致命名管道用户名错位）。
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
  右键菜单只保留「打开设置」（双击默认项同为打开设置），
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
  （workspace `[patch.crates-io]` 指向它），包含两处补丁：① `platform.rs` 给
  `EventLoopBuilder` 加 `with_any_thread(true)`；② 新增 `platform/windows/minimize.rs`
  并在 `platform::minimize` 调用，修复无边框分层窗口最小化残留桌面标题小条的问题
  （winit 对无装饰窗口在 `IsIconic` 时仍对 `WM_NCCALCSIZE` 返回 0，子类过程仅在最小化
  态把它交回 `DefWindowProcW` 计算非客户区，普通态保持原无边框透明渲染不变）。
- 诊断日志：DLL 加载（含注册表安装目录兜底）、`hrime_ui_create`、首次 `Show`
  与首次鼠标回调用 `LogUi` 追加写到 `%TEMP%\\hrime_ui.log`，方便拿现场定位。
- `lib.rs`：导出 `hrime_ui_*` C ABI；C++ `HRimeUI/HRimeUI.cpp` 只做状态序列化、
  DLL 加载（按进程架构找 `hrime_ui_x64.dll` / `hrime_ui_ARM64.dll` /
  `hrime_ui.dll`）与消息窗口回调转发。
- `toolbar.rs` 与 `host.rs`：悬浮工具栏与候选窗共用 `hrime-ui-host` 单事件循环（`cpui::run_in_background` + 命名 `Window`，
  `AppControl::run_child_window` 重映射子 App 的 `Window::MAIN`、子 `quit()` 只关子窗口），候选窗分层位图绘制与 owner/Z 序逻辑不变。
  工具栏为进程内单例（卡片 124×24 逻辑像素，5 段各 24 宽），图标文字取 `text_color`、悬停 `hilited_back_color`，保留紫渐变 logo，
  月相用实心圆覆盖画月牙；软键盘图标改为镂空键盘外框（外框实心色 + 底色内腔 + 顶行四键 + 底行小键与长空格）。
  默认位置在右下角任务栏上方（`work_bottom_limit`：工作区未排除任务栏时按 48 逻辑像素预估任务栏高度，右边距 18、下边距 16），
  跨隐藏/再显示保留已拖拽位置。多 TSF 句柄共享状态：`visible_owner` 句柄销毁时移交给剩余最小句柄而非直接隐藏；C++ `Toolbar::Show/Hide`
  不再用本地 `visible_` 短路 IPC；`OnKillThreadFocus` 与 `_SyncToolbar` 不再因焦点离开文本框而隐藏常驻工具栏。显示期间每 800ms 节流检查
  `IsWindowVisible`（不可见则 `SW_SHOWNOACTIVATE` 唤出）并带 `SWP_SHOWWINDOW` 重申 `HWND_TOPMOST`。
  右键原生菜单：设置属性（`40008`）、快速切换子菜单（半/全角与中文/英文标点）、隐藏状态栏、纯五笔/五笔拼音混输/纯拼音（`40023`–`40025`
  写 `default.custom.yaml` 后 `apply_schema_custom` 热切换，普通 `MFT_STRING` + `MFS_CHECKED` 勾号标注当前模式，`ReadSchemaModeForMenu`
  从 `schema_list:` 下一行起扫避免首行误判返回 -1）、帮助子菜单（内含 `关于(&A)`，`40026` 启动 deployer `/about`）。
  软键盘动作 `5` 不再要求焦点在输入框（`1`–`6` 范围校验即可），后台线程按 `HKeyboard.exe` → 固定 `X:\Program Files\SOFT\FreeVK\FreeVK.exe`
  → 各盘浅层 `FreeVK.exe` → `OSK.exe` 尝试，统一 `LaunchExe`（先 `ShellExecuteW` 后 `CreateProcessW` 兜底）并记录日志。

- `main.rs`：保留的演示窗口（读当前配色画示例上下文）。
- 与旧实现的差异：竖排文字暂按竖排处理（未逐字旋转）、字体使用 CPUI 界面
  字体（不按 `font_face` 切换）、全屏输入法布局与预览窗拖拽未做。

## 安装包

安装脚本入口 `output/install.nsi`（约百行：元数据、页面、多语言字符串、模块引入），
其余按职责拆到 `output/nsis/`：
- `common.nsh`：注册表路径常量、`IsUpgrade` 变量与 `HRIME_REG_VIEW64` 视图宏（消除重复的
  `IsNativeARM64`/`IsNativeAMD64` 分支块）；
- `pages.nsh`：安装向导自定义页（用户数据目录、输入模式、词语补全）；
- `install.nsh`：旧小狼毫迁移、覆盖升级清理（升级前清空开始菜单旧目录，确保旧版多余快捷方式
  不残留）、`.onInit` 与唯一主安装 `Section`；开始菜单只创建「输入法设置」与「卸载」两个
  快捷方式，用专用 `IsUpgrade` 变量替代原先借用 `$0` 传 `"Upgrade"` 的做法；
- `uninstall.nsh`：卸载段。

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
