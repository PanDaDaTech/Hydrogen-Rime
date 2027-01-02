//! 服务端请求处理器。

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use hrime_ipc::archive;
use hrime_ipc::model::{CandidateInfo, PreeditType, Text, UIStyle};
use hrime_ipc::protocol::{escape, Response};
use hrime_ipc::server::Request;
use hrime_ipc::{
    APPLY_SCHEMA_LIST, APPLY_SCHEMA_TRANSLATOR, ExclusiveGuard, HRIME_IPC_APPLY_SCHEMA,
    HRIME_IPC_CHANGE_PAGE, HRIME_IPC_COMMIT_COMPOSITION, HRIME_IPC_CLEAR_COMPOSITION, HRIME_IPC_ECHO,
    HRIME_IPC_END_MAINTENANCE, HRIME_IPC_END_SESSION, HRIME_IPC_FOCUS_IN, HRIME_IPC_FOCUS_OUT,
    HRIME_IPC_HIGHLIGHT_CANDIDATE_ON_CURRENT_PAGE, HRIME_IPC_NOTIFY_SYNC_DONE,
    HRIME_IPC_PROCESS_KEY_EVENT, HRIME_IPC_RELOAD_STYLE,
    HRIME_IPC_SELECT_CANDIDATE_ON_CURRENT_PAGE, HRIME_IPC_SHUTDOWN_SERVER,
    HRIME_IPC_START_MAINTENANCE, HRIME_IPC_START_SESSION, HRIME_IPC_TRAY_COMMAND,
    HRIME_IPC_UPDATE_INPUT_POS,
};
use hrime_rime::{ContextSnapshot, Rime};

use crate::style;
use crate::tray::{NotifyAction, TrayNotifier, TrayState};

/// vim_mode 用到的键码与修饰位（与 `include/KeyEvent.h` 一致）。
const KEY_ESCAPE: u32 = 0xFF1B;
const XK_C: u32 = 0x63;
const XK_C_UPPER: u32 = 0x43;
const XK_BRACKETLEFT: u32 = 0x5B;
const CONTROL_MASK: u32 = 1 << 2;
const RELEASE_MASK: u32 = 1 << 14;

fn expand_ibus_modifier(mask: u32) -> i32 {
    ((mask & 0xff) | ((mask & 0xff00) << 16)) as i32
}

fn bool_text(value: bool) -> &'static str {
    if value { "1" } else { "0" }
}

/// 文本前 `byte_index` 个字节对应的 UTF-16 code unit 数（C++ 的 `utf8towcslen`）。
fn utf16_len_prefix(text: &str, byte_index: usize) -> usize {
    let mut end = byte_index.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].encode_utf16().count()
}

fn format_label(format: &str, label: &str) -> String {
    format.replace("%s", label)
}

struct Session {
    rime_session: usize,
    style: UIStyle,
    ascii_mode: bool,
}

/// 算法服务的核心状态机。
pub struct Handler {
    rime: &'static Rime,
    sessions: HashMap<u32, Session>,
    active: u32,
    base_ipc: u32,
    next_ipc_id: u32,
    base_style: UIStyle,
    disabled: bool,
    dark_mode: bool,
    global_ascii_mode: bool,
    toolbar_mode: String,
    /// 小写 exe 名 → (option, value) 列表，来自 `app_options/<exe>/<option>`。
    app_options: HashMap<String, Vec<(String, bool)>>,
    last_schema_id: String,
    /// 收到 `SHUTDOWN_SERVER` 置位，主循环据此退出。
    shutdown: Arc<AtomicBool>,
    /// 托盘通知器；没有托盘（窗口创建失败）时为 `None`。
    tray: Option<TrayNotifier>,
}

fn base_ipc_id() -> u32 {
    let pid = std::process::id();
    let mut msbit = 0u32;
    for bit in (0..32).rev() {
        if pid & (1 << bit) != 0 {
            msbit = bit;
            break;
        }
    }
    pid << (31 - msbit)
}

/// 部署程序正在运行（持有 `HRimeDeployerMutex`）吗。
fn deployer_running() -> bool {
    match ExclusiveGuard::acquire() {
        Ok(guard) => {
            drop(guard);
            false
        }
        Err(_) => true,
    }
}

impl Handler {
    fn build(rime: &'static Rime, shutdown: Arc<AtomicBool>) -> Self {
        Handler {
            rime,
            sessions: HashMap::new(),
            active: 0,
            base_ipc: base_ipc_id(),
            next_ipc_id: base_ipc_id(),
            base_style: UIStyle::default(),
            disabled: true,
            dark_mode: style::is_user_dark_mode(),
            global_ascii_mode: false,
            toolbar_mode: "auto".to_string(),
            app_options: HashMap::new(),
            last_schema_id: String::new(),
            shutdown,
            tray: None,
        }
    }

    pub fn new(rime: &'static Rime, shutdown: Arc<AtomicBool>) -> Self {
        let mut handler = Self::build(rime, shutdown);
        handler.initialize();
        handler
    }

    /// 先建占位 handler（管道立即开始监听），再在后台锁内调用 `initialize`。
    pub fn new_deferred(rime: &'static Rime, shutdown: Arc<AtomicBool>) -> Self {
        Self::build(rime, shutdown)
    }

    /// 对应 `RimeWithHRimeHandler::Initialize`：部署程序在跑就暂停服务，
    /// 否则拉起 librime、必要时等维护部署结束，然后重新读一遍配置。
    pub fn initialize(&mut self) {
        self.disabled = deployer_running();
        if self.disabled {
            crate::log_line!("init: disabled (deployer running)");
            return;
        }
        match self.rime.initialize_engine() {
            Ok(maintenance) => {
                // `initialize_engine` 里的 start_maintenance 已同步 join 完后台维护线程，
                // 这里不能再把 disabled 留成 true：全新用户目录（如 WinPE 的 SYSTEM
                // 配置目录）首次必跑编译、maintenance=true，一旦留成 true 且服务处于
                // 无人显式发 END_MAINTENANCE 的场景，所有会话按键都被 disabled 吞掉，
                // 候选窗永远不显示。设置页能开、输入框不出正符合这个特征。
                self.disabled = false;
                crate::log_line!("init: rime initialized, maintenance={}", maintenance);
            }
            Err(err) => {
                self.disabled = true;
                crate::log_line!("init: initialize_engine failed: {}", err);
            }
        }
        let cfg = style::load_config();
        self.apply_config_snapshot(&cfg);
        self.last_schema_id.clear();
        self.push_tray();
    }

    fn apply_config_snapshot(&mut self, cfg: &hrime_core::config::StyleConfig) {
        self.base_style = style::load_style(cfg, self.dark_mode);
        self.global_ascii_mode = cfg.get_string("global_ascii").as_deref() == Some("true");
        self.toolbar_mode = cfg
            .get_string("style/toolbar_mode")
            .unwrap_or_else(|| "auto".to_string());
        let mut options: HashMap<String, Vec<(String, bool)>> = HashMap::new();
        for (app, option, value) in cfg.app_options() {
            options.entry(app).or_default().push((option, value));
        }
        self.app_options = options;
    }

    /// 设置页「即改即生效」：重读磁盘 `hrime.yaml` + `hrime.custom.yaml`，重算基础样式
    /// 和各活动会话的 schema 样式；不清会话、不重载 librime 引擎。样式随下一次
    /// `respond` 下发（设置页预览外的下一次按键/翻页/鼠标响应立即带上新样式）。
    fn reload_style(&mut self) {
        if self.disabled {
            // 维护期结束 `end_maintenance` 会走 `initialize` 读最新配置。
            return;
        }
        self.dark_mode = style::is_user_dark_mode();
        let hrime = style::load_config();
        let previous_app_options = std::mem::take(&mut self.app_options);
        self.apply_config_snapshot(&hrime);

        let keys: Vec<u32> = self.sessions.keys().copied().collect();
        for ipc_id in keys {
            let Some(rime_session) = self.session_rime(ipc_id) else {
                continue;
            };
            let schema_id = self
                .rime
                .get_status(rime_session)
                .map(|status| status.schema_id)
                .unwrap_or_default();
            let mut loaded_schema = false;
            if !schema_id.is_empty() && schema_id != ".default" {
                if let Some(schema_config) = self.rime.open_schema_config(&schema_id) {
                    self.apply_loaded_schema_style(
                        ipc_id,
                        rime_session,
                        &schema_config,
                        &hrime,
                    );
                    loaded_schema = true;
                }
            }
            if !loaded_schema {
                if let Some(session) = self.sessions.get_mut(&ipc_id) {
                    session.style = self.base_style.clone();
                }
                self.refresh_session_inline_preedit(ipc_id, rime_session);
            }

            // 只同步本次发生变化的按程序选项（例如命令行默认英文），避免改个颜色
            // 就把用户在 cmd 里手动切换的中英文状态覆盖掉。
            let app_name = self
                .rime
                .get_property(rime_session, "client_app")
                .unwrap_or_default()
                .to_lowercase();
            if let Some(new_options) = self.app_options.get(&app_name).cloned() {
                for (option, value) in new_options {
                    let previous = previous_app_options
                        .get(&app_name)
                        .and_then(|list| list.iter().find(|(k, _)| k == &option).map(|(_, v)| *v));
                    if previous != Some(value) {
                        self.rime.set_option(rime_session, &option, value);
                        if option == "ascii_mode" {
                            if let Some(session) = self.sessions.get_mut(&ipc_id) {
                                session.ascii_mode = value;
                            }
                        }
                    }
                }
            }
        }
        self.push_tray();
        crate::log_line!("reload_style: {} session(s) refreshed", self.sessions.len());
    }

    /// 输入方案 / 翻译开关热切换：在本进程（已加载 librime）直接调同步的
    /// `config_file_update` 合并改动过的 YAML，再对现有会话调 `select_schema`
    ///（上游实现为 `session->ApplySchema(new Schema(schema_id))`，直接从磁盘加载
    /// 最新 `<id>.schema.yaml`）。不进维护模式、不 `finalize`、不清会话，毫秒级完成。
    fn apply_schema_custom(&mut self, flags: u32, switch_active: bool) -> bool {
        if flags == 0 {
            return true;
        }
        // 服务端自身正在维护：设置页已把 custom 文件落盘，维护结束 `initialize()`
        // 会统一读取最新配置。
        if self.disabled {
            return true;
        }

        // 只拿部署互斥锁（串行化与外部部署 / 词典同步的写操作），不要维护会话。
        let mut guard = None;
        for attempt in 0..5 {
            match ExclusiveGuard::acquire() {
                Ok(g) => {
                    guard = Some(g);
                    break;
                }
                Err(err) => {
                    if attempt == 4 {
                        crate::log_line!("apply_schema_custom: mutex busy: {err}");
                        return false;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(120));
                }
            }
        }

        let mut targets: Vec<(String, String)> = Vec::new();
        if flags & APPLY_SCHEMA_LIST != 0 {
            targets.push(("default.yaml".to_string(), "config_version".to_string()));
        }
        if flags & APPLY_SCHEMA_TRANSLATOR != 0 {
            for id in [
                hrime_core::schemas::PINYIN_SCHEMA,
                hrime_core::schemas::WUBI_SCHEMA,
            ] {
                targets.push((format!("{id}.schema.yaml"), "schema/version".to_string()));
            }
        }
        let merged = self.rime.deploy_config_files(&targets);
        drop(guard);
        if let Err(err) = merged {
            crate::log_line!("apply_schema_custom: merge failed: {err}");
            return false;
        }

        let switch_target = if switch_active && flags & APPLY_SCHEMA_LIST != 0 {
            let custom = std::fs::read_to_string(
                hrime_core::paths::user_data_dir().join("default.custom.yaml"),
            )
            .unwrap_or_default();
            hrime_core::schemas::read_schema_list(&custom)
                .into_iter()
                .next()
                .or_else(|| Some(hrime_core::schemas::PINYIN_SCHEMA.to_string()))
        } else {
            None
        };

        let keys: Vec<u32> = self.sessions.keys().copied().collect();
        for ipc_id in keys {
            let Some(rime_session) = self.session_rime(ipc_id) else {
                continue;
            };
            let schema_id = match &switch_target {
                Some(target) => target.clone(),
                None => self
                    .rime
                    .get_status(rime_session)
                    .map(|s| s.schema_id)
                    .unwrap_or_default(),
            };
            if schema_id.is_empty() || schema_id == ".default" {
                continue;
            }
            if !self.rime.select_schema(rime_session, &schema_id) {
                crate::log_line!("apply_schema_custom: select_schema({schema_id}) failed");
                continue;
            }
            if let Some(status) = self.rime.get_status(rime_session) {
                if let Some(session) = self.sessions.get_mut(&ipc_id) {
                    session.ascii_mode = status.ascii_mode;
                }
            }
            self.load_schema_style(ipc_id, &schema_id);
        }
        if let Some(target) = &switch_target {
            self.last_schema_id = target.clone();
        }
        self.push_tray();
        crate::log_line!(
            "apply_schema_custom: flags={flags} switch={switch_active} sessions={} ok",
            self.sessions.len()
        );
        true
    }

    fn switch_schema_mode(&mut self, mode: hrime_core::schemas::SchemaMode) {
        let user_dir = hrime_core::paths::user_data_dir();
        let path = user_dir.join("default.custom.yaml");
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let current = hrime_core::schemas::read_schema_list(&text);
        let next = mode.plan_ids(&current);
        if current == next {
            crate::log_line!("switch_schema_mode: unchanged {current:?}");
            return;
        }
        crate::log_line!("switch_schema_mode: {current:?} -> {next:?}");
        let updated = hrime_core::schemas::write_schema_list(&text, &next);
        if let Err(err) = std::fs::create_dir_all(&user_dir).and_then(|_| std::fs::write(&path, updated)) {
            crate::log_line!("switch_schema_mode write failed: {err}");
            return;
        }
        self.apply_schema_custom(APPLY_SCHEMA_LIST, true);
    }

    fn refresh_session_inline_preedit(&mut self, ipc_id: u32, rime_session: usize) {
        let app_name = self
            .rime
            .get_property(rime_session, "client_app")
            .unwrap_or_default()
            .to_lowercase();
        let mut app_inline = None;
        if let Some(options) = self.app_options.get(&app_name) {
            for (option, value) in options {
                if option == "inline_preedit" {
                    app_inline = Some(*value);
                }
            }
        }
        let schema_inline = self
            .rime
            .get_status(rime_session)
            .filter(|s| !s.schema_id.is_empty() && s.schema_id != ".default")
            .and_then(|s| self.rime.schema_get_bool(&s.schema_id, "style/inline_preedit"));
        let inline_preedit =
            resolve_inline_preedit(self.base_style.inline_preedit, app_inline, schema_inline);
        if let Some(session) = self.sessions.get_mut(&ipc_id) {
            session.style.inline_preedit = inline_preedit;
        }
        self.rime
            .set_option(rime_session, "inline_preedit", inline_preedit);
        self.rime
            .set_option(rime_session, "soft_cursor", !inline_preedit);
    }

    /// 挂上托盘通知器并立刻按当前状态刷一次图标。
    pub fn set_tray(&mut self, tray: TrayNotifier) {
        self.tray = Some(tray);
        self.push_tray();
    }

    /// 把当前活动会话（没有会话就用基础样式）的托盘相关状态推给托盘线程。
    /// 与 `HRimeTrayIconState::From(style, status)` 取同一组字段。
    fn push_tray(&self) {
        let Some(tray) = &self.tray else {
            return;
        };
        let (style, ascii_mode) = match self
            .sessions
            .get(&self.active)
            .or_else(|| self.sessions.values().next())
        {
            Some(session) => (session.style.clone(), session.ascii_mode),
            None => (self.base_style.clone(), false),
        };
        tray.notify(TrayState {
            display: style.display_tray_icon,
            disabled: self.disabled,
            ascii_mode,
            zhung_icon: style.current_zhung_icon,
            ascii_icon: style.current_ascii_icon,
        });
    }

    /// 单调递增分配会话 id，不复用刚释放的号，避免旧客户端拿残留 id 串进新会话。
    fn generate_ipc_id(&mut self) -> u32 {
        for _ in 0..1024 {
            self.next_ipc_id = self.next_ipc_id.wrapping_add(1);
            if self.next_ipc_id != 0 && !self.sessions.contains_key(&self.next_ipc_id) {
                return self.next_ipc_id;
            }
        }
        self.next_ipc_id = self.base_ipc.wrapping_add(1);
        self.next_ipc_id
    }

    fn session_rime(&self, ipc_id: u32) -> Option<usize> {
        self.sessions.get(&ipc_id).map(|s| s.rime_session)
    }

    /// 处理一条管道消息，返回（响应首部 DWORD，响应正文）。
    ///
    /// 这里不再逐条写诊断日志：按键、焦点、光标位置都会经过这条热路径，而且
    /// 处理期间还握着全局 handler 锁；在开了实时防护的机器上每次写日志都会
    /// 把整条输入/菜单链路拖慢。启动、部署、托盘菜单、退出等低频事件仍记。
    pub fn handle(&mut self, request: &Request) -> (u32, String) {
        self.handle_inner(request)
    }

    fn handle_inner(&mut self, request: &Request) -> (u32, String) {
        let ipc_id = request.l_param;
        match request.msg {
            HRIME_IPC_ECHO => (if self.find_session(ipc_id) { ipc_id } else { 0 }, String::new()),
            HRIME_IPC_START_SESSION => self.add_session(&request.body),
            HRIME_IPC_END_SESSION => {
                self.remove_session(ipc_id);
                (0, String::new())
            }
            HRIME_IPC_PROCESS_KEY_EVENT => {
                // KeyEvent 打包在 wParam：低 16 位 keycode，高 16 位 mask。
                let keycode = request.w_param & 0xffff;
                let mask = request.w_param >> 16;
                let handled = self.process_key_event(keycode, mask, ipc_id);
                let body = self.respond(ipc_id).unwrap_or_default();
                (if handled { 1 } else { 0 }, body)
            }
            HRIME_IPC_SHUTDOWN_SERVER => {
                self.shutdown_server();
                (0, String::new())
            }
            HRIME_IPC_FOCUS_IN => {
                self.focus_in(ipc_id);
                (0, String::new())
            }
            HRIME_IPC_FOCUS_OUT => {
                self.focus_out();
                (0, String::new())
            }
            HRIME_IPC_UPDATE_INPUT_POS => {
                self.update_input_position(ipc_id);
                (0, String::new())
            }
            HRIME_IPC_START_MAINTENANCE => {
                self.start_maintenance();
                (0, String::new())
            }
            HRIME_IPC_END_MAINTENANCE => {
                self.end_maintenance();
                (0, String::new())
            }
            HRIME_IPC_COMMIT_COMPOSITION => {
                self.commit_composition(ipc_id);
                (0, String::new())
            }
            HRIME_IPC_CLEAR_COMPOSITION => {
                self.clear_composition(ipc_id);
                (0, String::new())
            }
            HRIME_IPC_SELECT_CANDIDATE_ON_CURRENT_PAGE => {
                let result =
                    self.select_candidate_on_current_page(ipc_id, request.w_param as usize);
                let body = self.respond(ipc_id).unwrap_or_default();
                (if result { 1 } else { 0 }, body)
            }
            HRIME_IPC_HIGHLIGHT_CANDIDATE_ON_CURRENT_PAGE => {
                let result =
                    self.highlight_candidate_on_current_page(ipc_id, request.w_param as usize);
                let body = self.respond(ipc_id).unwrap_or_default();
                (if result { 1 } else { 0 }, body)
            }
            HRIME_IPC_CHANGE_PAGE => {
                let result = self.change_page(ipc_id, request.w_param != 0);
                let body = self.respond(ipc_id).unwrap_or_default();
                (if result { 1 } else { 0 }, body)
            }
            HRIME_IPC_TRAY_COMMAND => {
                // TSF 语言栏右键菜单与托盘菜单都经这里分发：菜单 ID 与 C++
                // `HRimeServer/resource.h` 的 `ID_HRIMETRAY_*` 一致。
                match request.w_param {
                    hrime_ipc::TRAY_MENU_ENABLE_ASCII => {
                        self.set_option(request.l_param, "ascii_mode", true);
                        return (0, self.respond(request.l_param).unwrap_or_default());
                    }
                    hrime_ipc::TRAY_MENU_DISABLE_ASCII => {
                        self.set_option(request.l_param, "ascii_mode", false);
                        return (0, self.respond(request.l_param).unwrap_or_default());
                    }
                    hrime_ipc::TRAY_MENU_TOGGLE_ASCII_PUNCT => {
                        let mut ipc_id = if request.l_param != 0 { request.l_param } else { self.active };
                        if !self.sessions.contains_key(&ipc_id) {
                            ipc_id = self.active;
                        }
                        if let Some(rime_session) = self.session_rime(ipc_id) {
                            let cur = self
                                .rime
                                .get_status(rime_session)
                                .map(|s| s.ascii_punct)
                                .unwrap_or(false);
                            self.rime.set_option(rime_session, "ascii_punct", !cur);
                        }
                        return (0, self.respond(ipc_id).unwrap_or_default());
                    }
                    hrime_ipc::TRAY_MENU_TOGGLE_FULL_SHAPE => {
                        let mut ipc_id = if request.l_param != 0 { request.l_param } else { self.active };
                        if !self.sessions.contains_key(&ipc_id) {
                            ipc_id = self.active;
                        }
                        if let Some(rime_session) = self.session_rime(ipc_id) {
                            let cur = self
                                .rime
                                .get_status(rime_session)
                                .map(|s| s.full_shape)
                                .unwrap_or(false);
                            self.rime.set_option(rime_session, "full_shape", !cur);
                        }
                        return (0, self.respond(ipc_id).unwrap_or_default());
                    }
                    hrime_ipc::TRAY_MENU_HALF_SHAPE
                    | hrime_ipc::TRAY_MENU_FULL_SHAPE
                    | hrime_ipc::TRAY_MENU_CHINESE_PUNCT
                    | hrime_ipc::TRAY_MENU_ENGLISH_PUNCT => {
                        let mut ipc_id = if request.l_param != 0 { request.l_param } else { self.active };
                        if !self.sessions.contains_key(&ipc_id) {
                            ipc_id = self.active;
                        }
                        let (option, value) = match request.w_param {
                            hrime_ipc::TRAY_MENU_HALF_SHAPE => ("full_shape", false),
                            hrime_ipc::TRAY_MENU_FULL_SHAPE => ("full_shape", true),
                            hrime_ipc::TRAY_MENU_CHINESE_PUNCT => ("ascii_punct", false),
                            _ => ("ascii_punct", true),
                        };
                        self.set_option(ipc_id, option, value);
                        return (0, self.respond(ipc_id).unwrap_or_default());
                    }
                    hrime_ipc::TRAY_MENU_MODE_WUBI
                    | hrime_ipc::TRAY_MENU_MODE_MIXED
                    | hrime_ipc::TRAY_MENU_MODE_PINYIN => {
                        let mode = match request.w_param {
                            hrime_ipc::TRAY_MENU_MODE_WUBI => hrime_core::schemas::SchemaMode::Wubi,
                            hrime_ipc::TRAY_MENU_MODE_MIXED => hrime_core::schemas::SchemaMode::Mixed,
                            _ => hrime_core::schemas::SchemaMode::Pinyin,
                        };
                        self.switch_schema_mode(mode);
                        let ipc_id = if request.l_param != 0 { request.l_param } else { self.active };
                        return (0, self.respond(ipc_id).unwrap_or_default());
                    }
                    hrime_ipc::TRAY_MENU_ABOUT => crate::launcher::launch_deployer(Some("/about")),
                    hrime_ipc::TRAY_MENU_SETTINGS => crate::launcher::launch_deployer(None),
                    hrime_ipc::TRAY_MENU_DICT_MANAGEMENT => crate::launcher::launch_deployer(Some("/dict")),
                    hrime_ipc::TRAY_MENU_SYNC => crate::launcher::launch_deployer(Some("/sync")),
                    hrime_ipc::TRAY_MENU_DEPLOY => crate::launcher::launch_deployer(Some("/deploy")),
                    hrime_ipc::TRAY_MENU_QUIT => self.shutdown_server(),
                    _ => {}
                }
                (0, String::new())
            }
            HRIME_IPC_NOTIFY_SYNC_DONE => {
                // 部署程序 `/sync` 完成后经这里弹系统通知，不再自己弹提示框。
                if let Some(tray) = &self.tray {
                    let (title, body) = crate::notify::sync_done_text();
                    tray.notify_message(title, body, NotifyAction::None);
                }
                (0, String::new())
            }
            HRIME_IPC_RELOAD_STYLE => {
                self.reload_style();
                (0, String::new())
            }
            HRIME_IPC_APPLY_SCHEMA => {
                let ok = self.apply_schema_custom(request.w_param, request.l_param != 0);
                (if ok { 1 } else { 0 }, String::new())
            }
            _ => (0, String::new()),
        }
    }

    /// 退出服务：销毁会话、结束 librime、置退出标志。主循环此时可能正阻塞在
    /// `ConnectNamedPipe` 上，顺手连一条管道把它叫醒，主线程看到标志就收尾。
    fn shutdown_server(&mut self) {
        crate::log_line!("shutdown_server: {} session(s)", self.sessions.len());
        let sessions: Vec<usize> = self.sessions.values().map(|s| s.rime_session).collect();
        for rime_session in sessions {
            self.rime.destroy_session(rime_session);
        }
        self.sessions.clear();
        self.active = 0;
        self.rime.finalize();
        self.disabled = true;
        self.shutdown.store(true, Ordering::SeqCst);
        // 主线程可能还没走到 `ConnectNamedPipe`（比如刚处理完上一条连接），
        // 所以让一条小线程反复尝试连上来，直到把 accept 叫醒为止。
        std::thread::spawn(|| {
            for _ in 0..100 {
                if hrime_ipc::Client::connect().is_some() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        });
    }

    fn find_session(&self, ipc_id: u32) -> bool {
        if self.disabled {
            return false;
        }
        match self.session_rime(ipc_id) {
            Some(rime_session) => self.rime.find_session(rime_session),
            None => false,
        }
    }

    fn add_session(&mut self, body: &str) -> (u32, String) {
        let t_all = std::time::Instant::now();
        if self.disabled {
            self.end_maintenance();
            if self.disabled {
                return (0, String::new());
            }
        }
        let t_cs = std::time::Instant::now();
        let rime_session = self.rime.create_session();
        let cs_ms = t_cs.elapsed().as_millis();
        if self.global_ascii_mode {
            if let Some(ascii) = self.sessions.values().next().map(|s| s.ascii_mode) {
                self.rime.set_option(rime_session, "ascii_mode", ascii);
            }
        }
        let ipc_id = self.generate_ipc_id();
        self.sessions.insert(
            ipc_id,
            Session {
                rime_session,
                style: self.base_style.clone(),
                ascii_mode: false,
            },
        );
        let t_rci = std::time::Instant::now();
        self.read_client_info(ipc_id, body);
        let rci_ms = t_rci.elapsed().as_millis();
        let t_style = std::time::Instant::now();
        if let Some(status) = self.rime.get_status(rime_session) {
            self.last_schema_id = status.schema_id.clone();
            if let Some(session) = self.sessions.get_mut(&ipc_id) {
                session.ascii_mode = status.ascii_mode;
            }
            self.load_schema_style(ipc_id, &status.schema_id);
        }
        let style_ms = t_style.elapsed().as_millis();
        self.active = ipc_id;
        let t_resp = std::time::Instant::now();
        let response = self.respond(ipc_id).unwrap_or_default();
        let resp_ms = t_resp.elapsed().as_millis();
        let total_ms = t_all.elapsed().as_millis();
        if total_ms >= 100 {
            crate::log_line!(
                "add-session ipc={} total={}ms cs={} rci={} style={} resp={} sessions={} schema={}",
                ipc_id,
                total_ms,
                cs_ms,
                rci_ms,
                style_ms,
                resp_ms,
                self.sessions.len(),
                self.last_schema_id
            );
        }
        (ipc_id, response)
    }

    /// 解析 `StartSession` 正文里的客户端信息，套用按程序选项。
    fn read_client_info(&mut self, ipc_id: u32, body: &str) {
        let mut app_name = String::new();
        for line in body.lines() {
            if line == "." {
                break;
            }
            if let Some(rest) = line.strip_prefix("session.client_app=") {
                app_name = rest.to_lowercase();
            }
        }
        let Some(rime_session) = self.session_rime(ipc_id) else {
            return;
        };
        let mut app_inline: Option<bool> = None;
        if !app_name.is_empty() {
            self.rime.set_property(rime_session, "client_app", &app_name);
            if let Some(options) = self.app_options.get(&app_name).cloned() {
                for (option, value) in options {
                    if option == "inline_preedit" {
                        app_inline = Some(value);
                    }
                    self.rime.set_option(rime_session, &option, value);
                }
            }
        }
        // 内联预编辑：按程序选项 > 当前 schema 的 style/inline_preedit > 基础样式。
        let schema_id = self
            .rime
            .get_status(rime_session)
            .map(|status| status.schema_id)
            .unwrap_or_default();
        let schema_inline = if schema_id.is_empty() {
            None
        } else {
            self.rime
                .schema_get_bool(&schema_id, "style/inline_preedit")
        };
        let inline_preedit =
            resolve_inline_preedit(self.base_style.inline_preedit, app_inline, schema_inline);
        if let Some(session) = self.sessions.get_mut(&ipc_id) {
            session.style.inline_preedit = inline_preedit;
        }
        self.rime
            .set_option(rime_session, "inline_preedit", inline_preedit);
        self.rime
            .set_option(rime_session, "soft_cursor", !inline_preedit);
    }

    fn remove_session(&mut self, ipc_id: u32) {
        if self.disabled {
            return;
        }
        if let Some(session) = self.sessions.remove(&ipc_id) {
            self.rime.destroy_session(session.rime_session);
        }
        if self.active == ipc_id {
            self.active = 0;
        }
        self.push_tray();
    }

    fn process_key_event(&mut self, keycode: u32, mask: u32, ipc_id: u32) -> bool {
        if self.disabled {
            return false;
        }
        let Some(rime_session) = self.session_rime(ipc_id) else {
            return false;
        };
        let handled = self.rime.process_key(
            rime_session,
            keycode as i32,
            expand_ibus_modifier(mask),
        );
        // vim_mode 只在按下（非抬起）时退回命令模式。
        if !handled && (mask & RELEASE_MASK) == 0 {
            let is_vim_back = keycode == KEY_ESCAPE
                || ((mask & CONTROL_MASK) != 0
                    && (keycode == XK_C || keycode == XK_C_UPPER || keycode == XK_BRACKETLEFT));
            if is_vim_back
                && self.rime.get_option(rime_session, "vim_mode")
                && !self.rime.get_option(rime_session, "ascii_mode")
            {
                self.rime.set_option(rime_session, "ascii_mode", true);
            }
        }
        self.active = ipc_id;
        handled
    }

    fn commit_composition(&mut self, ipc_id: u32) {
        if self.disabled {
            return;
        }
        if let Some(rime_session) = self.session_rime(ipc_id) {
            self.rime.commit_composition(rime_session);
            self.active = ipc_id;
        }
    }

    fn clear_composition(&mut self, ipc_id: u32) {
        if self.disabled {
            return;
        }
        if let Some(rime_session) = self.session_rime(ipc_id) {
            self.rime.clear_composition(rime_session);
            self.active = ipc_id;
        }
    }

    fn select_candidate_on_current_page(&mut self, ipc_id: u32, index: usize) -> bool {
        if self.disabled {
            return false;
        }
        let Some(rime_session) = self.session_rime(ipc_id) else {
            return false;
        };
        let result = self
            .rime
            .select_candidate_on_current_page(rime_session, index);
        self.active = ipc_id;
        result
    }

    fn highlight_candidate_on_current_page(&mut self, ipc_id: u32, index: usize) -> bool {
        let Some(rime_session) = self.session_rime(ipc_id) else {
            return false;
        };
        let result = self
            .rime
            .highlight_candidate_on_current_page(rime_session, index);
        self.active = ipc_id;
        result
    }

    fn change_page(&mut self, ipc_id: u32, backward: bool) -> bool {
        let Some(rime_session) = self.session_rime(ipc_id) else {
            return false;
        };
        let result = self.rime.change_page(rime_session, backward);
        self.active = ipc_id;
        result
    }

    fn focus_in(&mut self, ipc_id: u32) {
        if self.disabled {
            return;
        }
        self.active = ipc_id;
    }

    fn focus_out(&mut self) {
        self.active = 0;
        if !self.disabled && self.sessions.len() > 64 {
            self.rime.cleanup_stale_sessions();
        }
    }

    fn update_input_position(&mut self, ipc_id: u32) {
        if self.disabled {
            return;
        }
        if self.active != ipc_id && self.sessions.contains_key(&ipc_id) {
            self.active = ipc_id;
        }
    }

    /// 来自语言栏等无会话客户端的开关切换。
    pub fn set_option(&mut self, ipc_id: u32, option: &str, value: bool) {
        if ipc_id == 0 {
            if self.global_ascii_mode && option == "ascii_mode" {
                let keys: Vec<u32> = self.sessions.keys().copied().collect();
                for key in keys {
                    if let Some(session) = self.sessions.get_mut(&key) {
                        let rime_session = session.rime_session;
                        session.ascii_mode = value;
                        self.rime.set_option(rime_session, option, value);
                    }
                }
            } else if let Some(rime_session) = self.session_rime(self.active) {
                self.rime.set_option(rime_session, option, value);
                if option == "ascii_mode" {
                    if let Some(session) = self.sessions.get_mut(&self.active) {
                        session.ascii_mode = value;
                    }
                }
            }
        } else if let Some(rime_session) = self.session_rime(ipc_id) {
            self.rime.set_option(rime_session, option, value);
            let target = ipc_id;
            if let Some(session) = self.sessions.get_mut(&target) {
                if option == "ascii_mode" {
                    session.ascii_mode = value;
                }
            }
        }
        self.push_tray();
    }

    fn start_maintenance(&mut self) {
        self.sessions.clear();
        self.rime.finalize();
        self.disabled = true;
        self.active = 0;
        self.push_tray();
    }

    fn end_maintenance(&mut self) {
        if self.disabled {
            self.initialize();
        }
        self.sessions.clear();
    }

    /// 当前状态是否能处理输入（测试与诊断用）。
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    /// 进入或切换到某方案时套用 schema 级样式，并把内联预编辑同步给
    /// librime（对应 C++ `_LoadSchemaSpecificSettings` + `_LoadAppInlinePreeditSet`
    /// + `_UpdateInlinePreeditStatus`）。`".default"` 是方案选单的伪方案，跳过。
    fn load_schema_style(&mut self, ipc_id: u32, schema_id: &str) {
        if schema_id.is_empty() || schema_id == ".default" {
            return;
        }
        let Some(rime_session) = self.session_rime(ipc_id) else {
            return;
        };
        let Some(schema_config) = self.rime.open_schema_config(schema_id) else {
            return;
        };
        let hrime = style::load_config();
        self.apply_loaded_schema_style(ipc_id, rime_session, &schema_config, &hrime);
    }

    fn apply_loaded_schema_style(
        &mut self,
        ipc_id: u32,
        rime_session: usize,
        schema_config: &hrime_rime::SchemaConfig,
        hrime: &hrime_core::config::StyleConfig,
    ) {
        let mut new_style =
            style::apply_schema_style(&self.base_style, schema_config, hrime, self.dark_mode);

        // 内联预编辑：按程序选项 > 当前 schema 的 style/inline_preedit > 基础样式。
        let app_name = self
            .rime
            .get_property(rime_session, "client_app")
            .unwrap_or_default()
            .to_lowercase();
        let mut app_inline = None;
        if !app_name.is_empty() {
            if let Some(options) = self.app_options.get(&app_name) {
                for (option, value) in options {
                    if option == "inline_preedit" {
                        app_inline = Some(*value);
                    }
                }
            }
        }
        let schema_inline = schema_config.boolean("style/inline_preedit");
        let inline_preedit =
            resolve_inline_preedit(self.base_style.inline_preedit, app_inline, schema_inline);
        new_style.inline_preedit = inline_preedit;

        self.rime
            .set_option(rime_session, "inline_preedit", inline_preedit);
        self.rime
            .set_option(rime_session, "soft_cursor", !inline_preedit);

        if let Some(session) = self.sessions.get_mut(&ipc_id) {
            session.style = new_style;
        }
    }

    /// 生成一次响应，对应 C++ `_Respond`。
    fn respond(&mut self, ipc_id: u32) -> Option<String> {
        let rime_session = self.session_rime(ipc_id)?;
        let mut response = Response::new();

        if let Some(commit) = self.rime.get_commit(rime_session) {
            response.action("commit");
            response.line(&format!("commit={}", escape(&commit)));
        }

        let mut is_composing = false;
        if let Some(status) = self.rime.get_status(rime_session) {
            is_composing = status.composing;
            response.action("status");
            response.line(&format!(
                "status.ascii_mode={}",
                bool_text(status.ascii_mode)
            ));
            response.line(&format!(
                "status.composing={}",
                bool_text(status.composing)
            ));
            response.line(&format!("status.disabled={}", bool_text(status.disabled)));
            response.line(&format!(
                "status.full_shape={}",
                bool_text(status.full_shape)
            ));
            response.line(&format!(
                "status.ascii_punct={}",
                bool_text(status.ascii_punct)
            ));
            response.line(&format!("status.schema_id={}", status.schema_id));
            if self.global_ascii_mode {
                let changed = self
                    .sessions
                    .get(&ipc_id)
                    .map(|s| s.ascii_mode != status.ascii_mode)
                    .unwrap_or(false);
                if changed {
                    let others: Vec<usize> = self
                        .sessions
                        .iter()
                        .filter(|(key, _)| **key != ipc_id)
                        .map(|(_, session)| session.rime_session)
                        .collect();
                    for other in others {
                        self.rime.set_option(other, "ascii_mode", status.ascii_mode);
                    }
                }
            }
            if let Some(session) = self.sessions.get_mut(&ipc_id) {
                session.ascii_mode = status.ascii_mode;
            }
            if status.schema_id != self.last_schema_id {
                self.last_schema_id = status.schema_id.clone();
                self.load_schema_style(ipc_id, &status.schema_id);
            }
        }
        // 样式在 schema 变化时可能刚被替换，这里取最新的。
        let style = self.sessions.get(&ipc_id)?.style.clone();

        if let Some(ctx) = self.rime.get_context(rime_session) {
            let has_candidates = ctx.num_candidates > 0;
            let cinfo = if has_candidates {
                Some(build_candidate_info(&style, &ctx))
            } else {
                None
            };
            if is_composing {
                response.action("ctx");
                match style.preedit_type {
                    PreeditType::PREVIEW if ctx.commit_text_preview.is_some() => {
                        let preview = ctx.commit_text_preview.clone().unwrap_or_default();
                        let len = preview.encode_utf16().count();
                        response.line(&format!("ctx.preedit={}", escape(&preview)));
                        response.line(&format!("ctx.preedit.cursor={len},{len},{len}"));
                    }
                    PreeditType::PREVIEW_ALL => {
                        append_preedit_all(&mut response, &style, &ctx, cinfo.as_ref());
                    }
                    _ => {
                        response.line(&format!("ctx.preedit={}", escape(&ctx.preedit)));
                        if ctx.sel_start <= ctx.sel_end {
                            response.line(&format!(
                                "ctx.preedit.cursor={},{},{}",
                                utf16_len_prefix(&ctx.preedit, ctx.sel_start),
                                utf16_len_prefix(&ctx.preedit, ctx.sel_end),
                                utf16_len_prefix(&ctx.preedit, ctx.cursor_pos)
                            ));
                        }
                    }
                }
            }
            if let Some(cinfo) = cinfo {
                response.push(&format!("ctx.cand={}\n", archive::candidate_info(&cinfo)));
            }
        }

        response.action("config");
        response.line(&format!(
            "config.inline_preedit={}",
            if style.inline_preedit { 1 } else { 0 }
        ));
        response.line(&format!("config.toolbar_mode={}", self.toolbar_mode));

        // style 每次都下发：StartSession 等响应正文可能被调用方丢弃，
        // 若只在首次发送会导致客户端一直停留在默认样式（全透明颜色）。
        response.action("style");
        response.push(&format!("style={}\n", archive::ui_style(&style)));

        let body = response.finish();
        self.push_tray();
        Some(body)
    }
}

fn build_candidate_info(style: &UIStyle, ctx: &ContextSnapshot) -> CandidateInfo {
    let count = ctx.candidates.len();
    let mut info = CandidateInfo {
        current_page: ctx.page_no,
        total_pages: 0,
        highlighted: ctx.highlighted,
        is_last_page: ctx.is_last_page,
        candies: Vec::with_capacity(count),
        comments: Vec::with_capacity(count),
        labels: Vec::with_capacity(count),
    };
    for (index, candidate) in ctx.candidates.iter().enumerate() {
        info.candies.push(Text::new(escape(&candidate.text)));
        let comment = if style.show_comment {
            escape(&candidate.comment)
        } else {
            String::new()
        };
        info.comments.push(Text::new(comment));
        let label = if index < ctx.select_labels.len() {
            escape(&ctx.select_labels[index])
        } else if let Some(keys) = &ctx.select_keys {
            keys.chars()
                .nth(index)
                .map(|ch| escape(&ch.to_string()))
                .unwrap_or_default()
        } else {
            ((index + 1) % 10).to_string()
        };
        info.labels.push(Text::new(label));
    }
    info
}

/// `preedit_type: preview_all`：一整行预编辑里列出所有候选。
fn append_preedit_all(
    response: &mut Response,
    style: &UIStyle,
    ctx: &ContextSnapshot,
    cinfo: Option<&CandidateInfo>,
) {
    let mut line = format!("ctx.preedit={}  [", escape(&ctx.preedit));
    let label_valid = style.label_font_point > 0;
    let comment_valid = style.comment_font_point > 0;
    let mark = if style.mark_text.is_empty() {
        "*"
    } else {
        style.mark_text.as_str()
    };
    let info = cinfo.cloned().unwrap_or_default();
    for (index, candidate) in ctx.candidates.iter().enumerate() {
        let label_w = if label_valid {
            let raw = info
                .labels
                .get(index)
                .map(|text| text.str_.as_str())
                .unwrap_or("");
            escape(&format_label(&style.label_text_format, raw))
        } else {
            String::new()
        };
        // C++ 这里把已经转义过的 cinfo.comments 再 escape 了一次，照搬。
        let comment_w = if comment_valid {
            let raw = info
                .comments
                .get(index)
                .map(|text| text.str_.as_str())
                .unwrap_or("");
            escape(raw)
        } else {
            String::new()
        };
        let prefix = if index as i32 != ctx.highlighted {
            ""
        } else {
            mark
        };
        line.push_str(&format!(
            " {}{}{} {}",
            prefix,
            label_w,
            escape(&candidate.text),
            comment_w
        ));
    }
    line.push_str(" ]");
    response.line(&line);
    if ctx.sel_start <= ctx.sel_end {
        response.line(&format!(
            "ctx.preedit.cursor={},{},{}",
            utf16_len_prefix(&ctx.preedit, ctx.sel_start),
            utf16_len_prefix(&ctx.preedit, ctx.sel_end),
            utf16_len_prefix(&ctx.preedit, ctx.cursor_pos)
        ));
    }
}

/// 内联预编辑取值的优先级，对应 C++ `_LoadAppInlinePreeditSet`：按程序选项
/// 显式给了就用它（哪怕是 `false`），否则看当前 schema 的
/// `style/inline_preedit`，都没有才回到基础样式。
fn resolve_inline_preedit(
    base: bool,
    app_option: Option<bool>,
    schema_option: Option<bool>,
) -> bool {
    app_option.or(schema_option).unwrap_or(base)
}

#[cfg(test)]
mod tests {
    use super::resolve_inline_preedit;

    #[test]
    fn inline_preedit_precedence_matches_cpp() {
        assert!(!resolve_inline_preedit(false, None, None));
        assert!(resolve_inline_preedit(true, None, None));
        assert!(resolve_inline_preedit(false, None, Some(true)));
        assert!(!resolve_inline_preedit(true, None, Some(false)));
        // 按程序选项优先于 schema，哪怕是否定的。
        assert!(!resolve_inline_preedit(false, Some(false), Some(true)));
        assert!(resolve_inline_preedit(false, Some(true), Some(false)));
    }
}
