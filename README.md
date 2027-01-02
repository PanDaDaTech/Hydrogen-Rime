# 轻韵 HRime

基于 [中州韵输入法引擎 / Rime](https://rime.im/) 与 [小狼毫](https://github.com/rime/weasel) 的 Windows 简体中文发行版。面向大陆用户与 WinPE 环境做了取舍：默认简体、默认现代主题、安装即用。

- 名称：**轻韵 HRime**（仓库 Hydrogen-Rime）
- 上游：`rime/weasel`
- 授权：GPLv3

## 与上游的差异

### 简体中文优先

- 只注册简体中文（`zh-CN`）语言配置，不再提供繁体、香港、澳门、新加坡选项，避免语言栏里出现多个重复条目。
- 全部界面文案按大陆用语重做：设置、用户文件夹、数据同步、方案菜单等，不再是繁体或“台味简体”。
- 安装器与部署器只保留简体中文和英文两套资源。

### 内置输入方案

安装时可选三种模式，部署时只生成所选方案，减少首次部署时间：

| 模式 | 方案 |
| :--- | :--- |
| 纯拼音 | 白霜拼音 `rime_mint`（默认主方案，词库来自 rime-frost） |
| 纯五笔 | 五笔 86 `wubi86_jidian`（极点五笔码表） |
| 混输（默认） | 五笔混输：五笔 86 + 白霜拼音，五笔方案内可直接用拼音反查、混打 |

- 拼音词库参考 [清风输入法](https://github.com/huanfeng/WindInput) 的取用：使用 [白霜拼音 rime-frost](https://github.com/gaboolic/rime-frost) 的 `8105`、`41448`、`base`、`ext`、`others`、`corrections` 词表（为减小安装包体积，`ext` 扩展词库只保留权重 ≥50 的词条，过滤约 19 万条超低频词）；五笔 86 码表来自 [rime-wubi86-jidian](https://github.com/KyleBing/rime-wubi86-jidian)（极点五笔）。
- 为减小安装包体积移除了简繁转换（不再分发 `s2t.json` / `STPhrases.ocd2` / `STCharacters.ocd2`，去掉 `transcription` 开关、`simplifier@transcription_cc` 过滤器与 `Ctrl+Shift+1` 快捷键），固定简体输出；Emoji 候选与 `41448` 生僻字表保留。
- 方案标识沿用 `rime_mint` 以兼容已有用户配置，方案菜单显示名改为「白霜拼音」。
- 只内置白霜拼音与五笔 86；小鹤双拼、五笔 98、部件拼音、地球拼音、九宫格均已移除，方案里对它们的反查引用也一并裁掉。
- **不内置英文方案**（`melt_eng`）与中英混输：需要输入英文时直接用系统的英文键盘或 `Shift` 切换即可，候选窗不会再混进英文词条。
- 「词语补全」（输入码未输完时预测补出整词）可在安装时勾选，也可安装后在设置页修改；不影响五笔词组前缀补全。

### 外观

- 移除 Win11 主题，默认且唯一主题为与设置页同设计令牌的 **HRime**（`hrime`，浅色）与 **HRime Dark**（`hrime_dark`，深色），默认跟随系统自动切换；旧配置里的 `default` / `default_dark` / `win11light` / `win11dark` / `panda` / `panda_dark` 自动归一到这两款，无需手工迁移。候选窗、托盘图标、语言栏图标一并适配深色模式。
- 托盘图标使用黑白两套字形，不再出现深色任务栏上看不清的情况。
- 去掉部署、同步时的「维护中」气泡提示。

### WinPE 适配

- 服务端不再拒绝 `SYSTEM` 用户，PE 的 SYSTEM 桌面可以直接运行算法服务。
- `cmd.exe` / `conhost.exe` 默认不再强制英文模式，命令行里也能直接打中文。
- 安装器不再结束 `ctfmon.exe`；交互安装结束时会重启 `explorer.exe`，让已加载旧 TSF DLL 的资源管理器立刻换上新版（静默安装不碰桌面，便于写进 PE 启动脚本）。
- 安装器提供静默参数，便于写进 PE 启动脚本。
- PE 下默认开启**悬浮工具栏**并隐藏 TSF 语言栏图标：屏幕右下角为接近 175% DPI 微信尺寸的迷你五段横条（卡片 124×24 逻辑像素），配色沿用主题文字色 `text_color` 与淡粉悬停 `hilited_back_color`，顺序为 `[品牌 logo] [中/英] [全/半角] [软键盘] [标点]`：logo 为紫渐变三竖条品牌标（点击打开设置），「中/英」与错位标点用内嵌裁剪 MiSans 渲染，全/半角为月牙=半角、满月=全角，软键盘优先启动程序目录 `HKeyboard.exe`，WinPE 下找不到则自动在系统盘/固定盘浅层查找 `FreeVK.exe` 并调用（再没有才回退系统 `OSK.exe`）。按住可拖动位置，不抢输入焦点，显示期间节流重申置顶防遮挡。右键工具栏弹出原生菜单（设置属性 / 快速切换（半角、全角、中文标点、英文标点）/ 隐藏状态栏 / 纯五笔、五笔拼音混输、纯拼音热切换 / 帮助直跳关于页）；选「隐藏状态栏」会恢复语言栏图标并在本次激活期间隐藏工具栏，切换输入法或重启后恢复。普通 Windows 默认不显示工具条，可在设置页「外观 → 悬浮工具栏」（`style/toolbar_mode`）调整。

### 稳定性

- 客户端管道 I/O 全部限时：连接 1 秒、读写 2 秒，超时即断开并进入退避。服务端繁忙或未启动时，输入法切换不再冻结应用 UI 线程（上游长期存在的问题，在 PE 上尤其明显）。
- 服务端不可达时按 5 秒节流尝试拉起，不再每次按键都等待。

### 其他

- 移除 WinSparkle 自动更新，安装包不再附带更新组件；版本更新由发布页手动下载。托盘和语言栏菜单里的「检查更新」一并去掉。
- 去掉托盘菜单的「帮助文档」「参加讨论」，以及方案菜单设置里的「获取更多输入方案…」入口；安装包不再附带 `7z.exe`、`curl.exe` 及其许可文件。
- 候选窗只显示候选词本身，不再附带拼音音节与〔…〕注记。
- 设置窗口改用 PanDa 风格无边框卡片布局，精简为 6 个导航页（外观、输入、候选窗、高级、词典与备份、关于），取消手动保存改为「即改即生效」（自动落盘 + 后台自动应用），底栏只显示应用状态；外观页可实时预览浅色/深色候选窗，字体固定为微软雅黑（不再提供字族选择）。
- 应用图标换成 HRime 的新图标（安装包、程序、托盘、语言栏同款）。
- 精简菜单与后台概念：语言栏右键菜单只留「输入法设置、用户词典管理、用户数据同步、重启输入法」，托盘菜单只留「打开设置」，开始菜单只保留「输入法设置」和「卸载」两个快捷方式（安装选项、说明书、程序/用户文件夹、词典、同步等入口均不再生成，安装时的用户目录、输入模式与词语补全在安装向导页选择），设置页不再暴露「算法服务 / 重新部署 / 退出服务」。重启输入法会在后台就绪后弹 Windows 通知提示。
- 源码、工程、目录、类名与对外标识全部统一为 HRime 命名：`hrime.sln`、`HRime*` 目录、`HRimeServer.exe`、`HRimeDeployer.exe`、`HRimeSetup.exe`、`hrime*.dll` / `hrime.ime`、`Software\Rime\HRime`、`hrime.yaml`。装过改名前的旧版本可以直接覆盖升级，安装包会先调用旧版卸载器清掉旧文件与语言栏登记，再把用户数据目录、界面语言、日志级别迁到新键。
- 安装包文件名、卸载项、开始菜单、程序集信息统一为 轻韵 HRime。

## 安装

系统要求：Windows 8.1 及以上（32 位 / 64 位 / ARM64）。

1. 从 [Releases](https://github.com/PanDaDaTech/Hydrogen-Rime/releases) 下载 `hrime-*-installer.exe`。
2. 运行安装器，选择用户目录、输入模式与是否启用词语补全。
3. 安装完成后，用 `Ctrl+空格` 或 `Win+空格` 切换到「轻韵」。

静默安装：

```bat
hrime-0.18.0.0-installer.exe /S /PY      :: 纯拼音
hrime-0.18.0.0-installer.exe /S /WB      :: 纯五笔
hrime-0.18.0.0-installer.exe /S /HS      :: 混输（默认）
hrime-0.18.0.0-installer.exe /S /NOASS   :: 关闭词语补全
```

### WinPE

安装器会自动处理服务启动，不会重启外壳进程。若要把输入法固化进 PE 镜像：

1. 正常安装，或把程序目录整体复制到镜像。
2. 将 `HRimeServer.exe`、`HRimeDeployer.exe`、`rime.dll`、`hrime*.dll` 与 `data\` 放到镜像内固定路径。
3. 在 PE 启动脚本中执行一次 `HRimeDeployer.exe /deploy` 预编译配置，随后启动 `HRimeServer.exe`。若 PE 内以 SYSTEM 身份运行且尚未拉起服务，TSF 检测到当前用户的命名管道无监听时会自动拉起与当前用户身份一致的 `HRimeServer.exe`（不会跨用户借用其它会话的服务或切换管道身份）。
4. 用户目录默认写入 `%APPDATA%\HRime`（和官方小狼毫的 `%APPDATA%\Rime` 分开，装在一起不会互相写坏词库），PE 下通常是 `X:\Users\Default\AppData\Roaming\HRime`；RAM 盘上的改动重启即失效，需要持久化时请写进镜像。
5. 悬浮工具栏默认在 PE（通过注册表 `SYSTEM\CurrentControlSet\Control\MiniNT` 判定）自动显示、同时隐藏 TSF 语言栏图标；如需关闭或改回语言栏图标，在设置页「外观 → 悬浮工具栏」选「关闭」即可。

## 使用

- `Ctrl+`` 或 `F4`：呼出方案菜单，切换输入方案或模式。
- 语言栏右键菜单：输入法设置、用户词典管理、用户数据同步、重启输入法；托盘图标菜单：打开设置。
- 用户词库与配置位于 `%APPDATA%\HRime`。设置页所有修改即改即生效：纯样式与按程序选项写盘后通过 IPC 热重载到运行中的后台（不清会话、不重启引擎）；输入方案切换与方案类改动（方案列表、词语补全、用户词频、拼音提示）写盘后直接下发服务端热切换：服务端在当前进程内定向合并对应 YAML，再对现有会话直接执行 `select_schema`（切方案）或重套当前方案（刷翻译开关），不进入维护模式、不清会话、不重启引擎，均无需手动重新部署。设置窗口已修复无边框最小化残留桌面小条的问题。

定制方法见 Rime 官方 [《定制指南》](https://github.com/rime/home/wiki/CustomizationGuide) 与本仓库 [Wiki](https://github.com/PanDaDaTech/Hydrogen-Rime/wiki)。

## 构建

依赖 Visual Studio 2022、Boost 1.84、NSIS、librime 子模块。

```bat
git submodule update --init --recursive
build.bat arm64 installer
```

产物在 `output\archives\`。NSIS 安装脚本入口为 `output\install.nsi`，其余拆分到 `output\nsis\`（`common.nsh` 常量/宏、`pages.nsh` 安装向导自定义页、`install.nsh` 初始化与安装段、`uninstall.nsh` 卸载段）。CI 使用 GitHub Actions，推送到任意分支即触发构建，打 `x.y.z` 标签会生成草稿 Release。

## 致谢

- [Rime](https://rime.im/) / [小狼毫](https://github.com/rime/weasel)：输入法引擎与 Windows 前端。
- [白霜拼音 rime-frost](https://github.com/gaboolic/rime-frost)：拼音词库；[极点五笔 rime-wubi86-jidian](https://github.com/KyleBing/rime-wubi86-jidian)：五笔 86 码表。
- [薄荷拼音 oh-my-rime](https://github.com/Mintimate/oh-my-rime)：方案配置与 Lua 扩展。
- [清风输入法 WindInput](https://github.com/huanfeng/WindInput)：词库取用参考。
- 上游作者佛振（式恕堂）及所有 Rime 贡献者。

## 许可

GPLv3，详见 [LICENSE.txt](LICENSE.txt)。
