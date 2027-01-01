//! librime 的运行时绑定。

#![cfg(windows)]

pub mod ffi;

use core::ffi::{c_char, c_int};
use std::ffi::{CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use ffi::{RimeApi, RimeContext, RimeLeversApi, RimeModule, RimeStatus, RimeTraits};
use hrime_core::paths;

type ModuleHandle = windows_sys::Win32::Foundation::HMODULE;

/// 一个已打开的 schema 配置（`schema_open`）。读取方法与 C++ 的
/// `config_get_string` / `config_get_int` / `config_get_bool` 一一对应；
/// Drop 时调 `config_close`。只在当前线程、当前调用内使用。
pub struct SchemaConfig {
    config: std::cell::UnsafeCell<ffi::RimeConfig>,
    get_string:
        unsafe extern "C" fn(*mut ffi::RimeConfig, *const c_char, *mut c_char, usize) -> ffi::Bool,
    get_int: unsafe extern "C" fn(*mut ffi::RimeConfig, *const c_char, *mut c_int) -> ffi::Bool,
    get_bool: unsafe extern "C" fn(*mut ffi::RimeConfig, *const c_char, *mut ffi::Bool) -> ffi::Bool,
    close: unsafe extern "C" fn(*mut ffi::RimeConfig) -> ffi::Bool,
}

impl SchemaConfig {
    pub fn string(&self, key: &str) -> Option<String> {
        let key = cstring(key).ok()?;
        let mut buffer = [0u8; 2048];
        let ok = unsafe {
            (self.get_string)(
                self.config.get(),
                key.as_ptr(),
                buffer.as_mut_ptr() as *mut c_char,
                buffer.len() - 1,
            )
        };
        if ok == 0 {
            return None;
        }
        let len = buffer.iter().position(|&byte| byte == 0).unwrap_or(buffer.len());
        Some(String::from_utf8_lossy(&buffer[..len]).into_owned())
    }

    pub fn int(&self, key: &str) -> Option<i32> {
        let key = cstring(key).ok()?;
        let mut value: c_int = 0;
        let ok = unsafe { (self.get_int)(self.config.get(), key.as_ptr(), &mut value) };
        if ok != 0 { Some(value) } else { None }
    }

    pub fn boolean(&self, key: &str) -> Option<bool> {
        let key = cstring(key).ok()?;
        let mut value: ffi::Bool = 0;
        let ok = unsafe { (self.get_bool)(self.config.get(), key.as_ptr(), &mut value) };
        if ok != 0 { Some(value != 0) } else { None }
    }
}

impl Drop for SchemaConfig {
    fn drop(&mut self) {
        unsafe {
            (self.close)(self.config.get());
        }
    }
}

/// 进程内唯一的 librime 实例：函数表指向 librime 的全局对象，活到进程退出。
pub struct Rime {
    /// 持有 `rime.dll` 的句柄，进程退出前不卸载（与 C++ 不调 `rime_finalize` 一致）。
    _module: ModuleHandle,
    api: *const RimeApi,
    /// `deployer_initialize` 只调一次；设置程序走 deployer 角色，算法服务走
    /// `initialize` 角色，两边不混用。
    deployer: OnceLock<Result<(), String>>,
}

// librime 内部对配置和词典的访问有锁；这里只读函数表并转调 C ABI。
unsafe impl Send for Rime {}
unsafe impl Sync for Rime {}

static INSTANCE: OnceLock<Result<Rime, String>> = OnceLock::new();

impl Rime {
    /// 取进程内单例：首次调用会加载 `rime.dll` 并完成 `setup`（与 C++
    /// `RimeWithHRimeHandler::_Setup` / `Configurator::Initialize` 的前半段一致），
    /// 失败时把原因原样缓存下来。之后设置程序调 `ensure_deployer`，算法服务调
    /// `initialize_engine`。
    pub fn get() -> Result<&'static Rime, String> {
        match INSTANCE.get_or_init(Rime::create) {
            Ok(rime) => Ok(rime),
            Err(err) => Err(err.clone()),
        }
    }

    fn create() -> Result<Rime, String> {
        let module = load_module()?;
        let api = unsafe { resolve_api(module)? };

        let user_dir = paths::user_data_dir();
        let shared_dir = resolve_shared_dir();
        let log_dir = paths::log_dir();
        let _ = std::fs::create_dir_all(&user_dir);
        let _ = std::fs::create_dir_all(&log_dir);

        // 这些字符串只要在 setup 调用期间有效：librime 在 setup 里会把它们
        // 复制进自己的全局 traits（C++ 侧也是局部变量传进去的）。
        let shared = path_cstring(&shared_dir)?;
        let user = path_cstring(&user_dir)?;
        let log = path_cstring(&log_dir)?;
        let dist_name = cstring(distribution_name())?;
        let code_name = cstring("HRime")?;
        let version = cstring(env!("CARGO_PKG_VERSION"))?;
        let app_name = cstring("rime.hrime")?;

        let mut traits = RimeTraits {
            data_size: (std::mem::size_of::<RimeTraits>() - std::mem::size_of::<c_int>()) as c_int,
            shared_data_dir: shared.as_ptr(),
            user_data_dir: user.as_ptr(),
            distribution_name: dist_name.as_ptr(),
            distribution_code_name: code_name.as_ptr(),
            distribution_version: version.as_ptr(),
            app_name: app_name.as_ptr(),
            modules: std::ptr::null(),
            min_log_level: 0,
            log_dir: log.as_ptr(),
            prebuilt_data_dir: shared.as_ptr(),
            staging_dir: std::ptr::null(),
        };

        unsafe {
            let api_ref = &*api;
            let setup = api_ref
                .setup
                .ok_or_else(|| "rime.dll 缺少 setup".to_string())?;
            setup(&mut traits);
        }

        Ok(Rime {
            _module: module,
            api,
            deployer: OnceLock::new(),
        })
    }

    fn api(&self) -> &RimeApi {
        unsafe { &*self.api }
    }

    /// 设置程序（部署 / 词典 / 同步）用的角色初始化：`deployer_initialize(NULL)`。
    /// 与 C++ `Configurator::Initialize` 一致，进程内只调一次。
    fn ensure_deployer(&self) -> Result<(), String> {
        match self.deployer.get_or_init(|| {
            let deployer_initialize = self
                .api()
                .deployer_initialize
                .ok_or_else(|| "rime.dll 缺少 deployer_initialize".to_string())?;
            unsafe { deployer_initialize(std::ptr::null_mut()) };
            Ok(())
        }) {
            Ok(()) => Ok(()),
            Err(err) => Err(err.clone()),
        }
    }

    /// 算法服务用的角色初始化：`initialize(NULL)`，必要时跑一次维护部署并等它
    /// 结束。返回是否进过维护（对应 C++ `m_disabled`）。
    pub fn initialize_engine(&self) -> Result<bool, String> {
        let api = self.api();
        let initialize = api
            .initialize
            .ok_or_else(|| "rime.dll 缺少 initialize".to_string())?;
        unsafe { initialize(std::ptr::null_mut()) };
        let mut maintenance = false;
        if let Some(start_maintenance) = api.start_maintenance {
            if unsafe { start_maintenance(0) } != 0 {
                maintenance = true;
                if let Some(join) = api.join_maintenance_thread {
                    unsafe { join() };
                }
            }
        }
        Ok(maintenance)
    }

    /// 注册 librime 通知回调（部署进度、方案切换、开关变化）。
    pub fn set_notification_handler(
        &self,
        handler: Option<
            unsafe extern "C" fn(
                *mut core::ffi::c_void,
                ffi::RimeSessionId,
                *const c_char,
                *const c_char,
            ),
        >,
        context: *mut core::ffi::c_void,
    ) {
        if let Some(set) = self.api().set_notification_handler {
            unsafe { set(handler, context) };
        }
    }

    /// 新建一个会话，失败返回 0。
    pub fn create_session(&self) -> ffi::RimeSessionId {
        match self.api().create_session {
            Some(create) => unsafe { create() },
            None => 0,
        }
    }

    pub fn find_session(&self, session: ffi::RimeSessionId) -> bool {
        match self.api().find_session {
            Some(find) => (unsafe { find(session) }) != 0,
            None => false,
        }
    }

    pub fn destroy_session(&self, session: ffi::RimeSessionId) {
        if let Some(destroy) = self.api().destroy_session {
            unsafe { destroy(session) };
        }
    }

    /// 送一个按键，返回 librime 是否处理了它。
    pub fn process_key(&self, session: ffi::RimeSessionId, keycode: i32, mask: i32) -> bool {
        match self.api().process_key {
            Some(process) => (unsafe { process(session, keycode, mask) }) != 0,
            None => false,
        }
    }

    pub fn commit_composition(&self, session: ffi::RimeSessionId) -> bool {
        match self.api().commit_composition {
            Some(commit) => (unsafe { commit(session) }) != 0,
            None => false,
        }
    }

    pub fn clear_composition(&self, session: ffi::RimeSessionId) {
        if let Some(clear) = self.api().clear_composition {
            unsafe { clear(session) };
        }
    }

    pub fn select_candidate_on_current_page(
        &self,
        session: ffi::RimeSessionId,
        index: usize,
    ) -> bool {
        match self.api().select_candidate_on_current_page {
            Some(select) => (unsafe { select(session, index) }) != 0,
            None => false,
        }
    }

    pub fn highlight_candidate_on_current_page(
        &self,
        session: ffi::RimeSessionId,
        index: usize,
    ) -> bool {
        match self.api().highlight_candidate_on_current_page {
            Some(highlight) => (unsafe { highlight(session, index) }) != 0,
            None => false,
        }
    }

    pub fn change_page(&self, session: ffi::RimeSessionId, backward: bool) -> bool {
        match self.api().change_page {
            Some(change) => (unsafe { change(session, if backward { 1 } else { 0 }) }) != 0,
            None => false,
        }
    }

    /// 结束使用（进维护模式时调；释放会话与全局资源）。
    pub fn finalize(&self) {
        if let Some(finalize) = self.api().finalize {
            unsafe { finalize() };
        }
    }

    pub fn cleanup_stale_sessions(&self) {
        if let Some(cleanup) = self.api().cleanup_stale_sessions {
            unsafe { cleanup() };
        }
    }

    pub fn set_option(&self, session: ffi::RimeSessionId, option: &str, value: bool) {
        if let (Some(set), Ok(name)) = (self.api().set_option, cstring(option)) {
            unsafe { set(session, name.as_ptr(), if value { 1 } else { 0 }) };
        }
    }

    pub fn get_option(&self, session: ffi::RimeSessionId, option: &str) -> bool {
        match (self.api().get_option, cstring(option)) {
            (Some(get), Ok(name)) => (unsafe { get(session, name.as_ptr()) }) != 0,
            _ => false,
        }
    }

    pub fn set_property(&self, session: ffi::RimeSessionId, prop: &str, value: &str) {
        if let (Some(set), Ok(prop), Ok(value)) =
            (self.api().set_property, cstring(prop), cstring(value))
        {
            unsafe { set(session, prop.as_ptr(), value.as_ptr()) };
        }
    }

    pub fn get_property(&self, session: ffi::RimeSessionId, prop: &str) -> Option<String> {
        let get = self.api().get_property?;
        let prop = cstring(prop).ok()?;
        let mut buffer = [0u8; 256];
        let ok = unsafe { get(session, prop.as_ptr(), buffer.as_mut_ptr() as *mut c_char, buffer.len()) };
        if ok == 0 {
            return None;
        }
        let len = buffer.iter().position(|&byte| byte == 0).unwrap_or(buffer.len());
        Some(String::from_utf8_lossy(&buffer[..len]).into_owned())
    }

    pub fn select_schema(&self, session: ffi::RimeSessionId, schema_id: &str) -> bool {
        match (self.api().select_schema, cstring(schema_id)) {
            (Some(select), Ok(id)) => (unsafe { select(session, id.as_ptr()) }) != 0,
            _ => false,
        }
    }

    /// 打开某个方案部署后的配置（`schema_open`，已合并该方案的 custom patch）。
    /// 方案不存在时返回 `None`。句柄用完自动 `config_close`。
    pub fn open_schema_config(&self, schema_id: &str) -> Option<SchemaConfig> {
        let api = self.api();
        let open = api.schema_open?;
        let close = api.config_close?;
        let get_string = api.config_get_string?;
        let get_int = api.config_get_int?;
        let get_bool = api.config_get_bool?;
        let id = cstring(schema_id).ok()?;
        let mut config = ffi::RimeConfig {
            ptr: std::ptr::null_mut(),
        };
        if unsafe { open(id.as_ptr(), &mut config) } == 0 {
            return None;
        }
        Some(SchemaConfig {
            config: std::cell::UnsafeCell::new(config),
            get_string,
            get_int,
            get_bool,
            close,
        })
    }

    /// 从当前部署的 schema 配置里读一个布尔项；schema 不存在或键缺失返回 `None`。
    pub fn schema_get_bool(&self, schema_id: &str, key: &str) -> Option<bool> {
        self.open_schema_config(schema_id)?.boolean(key)
    }

    /// 取会话状态（方案、开关、是否在组合输入中）。librime 侧的内存在这里释放。
    pub fn get_status(&self, session: ffi::RimeSessionId) -> Option<StatusSnapshot> {
        let api = self.api();
        let get = api.get_status?;
        let free = api.free_status?;
        let mut status: RimeStatus = zeroed_struct();
        if unsafe { get(session, &mut status) } == 0 {
            return None;
        }
        let snapshot = StatusSnapshot {
            schema_id: cstr_to_string(status.schema_id),
            schema_name: cstr_to_string(status.schema_name),
            disabled: status.is_disabled != 0,
            composing: status.is_composing != 0,
            ascii_mode: status.is_ascii_mode != 0,
            full_shape: status.is_full_shape != 0,
            simplified: status.is_simplified != 0,
            traditional: status.is_traditional != 0,
            ascii_punct: status.is_ascii_punct != 0,
        };
        unsafe { free(&mut status) };
        Some(snapshot)
    }

    /// 取当前上下文：预编辑、候选列表、选中项与页码。librime 侧的内存在这里释放。
    pub fn get_context(&self, session: ffi::RimeSessionId) -> Option<ContextSnapshot> {
        let api = self.api();
        let get = api.get_context?;
        let free = api.free_context?;
        let mut ctx: RimeContext = zeroed_struct();
        if unsafe { get(session, &mut ctx) } == 0 {
            return None;
        }
        let preedit = cstr_to_string(ctx.composition.preedit);
        let count = ctx.menu.num_candidates.max(0) as usize;
        let mut candidates = Vec::with_capacity(count);
        if !ctx.menu.candidates.is_null() && count > 0 {
            let slice = unsafe { std::slice::from_raw_parts(ctx.menu.candidates, count) };
            for cand in slice {
                candidates.push(CandidateSnapshot {
                    text: cstr_to_string(cand.text),
                    comment: cstr_to_string(cand.comment),
                });
            }
        }
        let mut select_labels = Vec::new();
        if !ctx.select_labels.is_null() {
            for index in 0..count {
                let label = unsafe { *ctx.select_labels.add(index) };
                if label.is_null() {
                    break;
                }
                select_labels.push(cstr_to_string(label));
            }
        }
        let select_keys = if ctx.menu.select_keys.is_null() {
            None
        } else {
            Some(cstr_to_string(ctx.menu.select_keys))
        };
        let snapshot = ContextSnapshot {
            preedit,
            cursor_pos: ctx.composition.cursor_pos.max(0) as usize,
            sel_start: ctx.composition.sel_start.max(0) as usize,
            sel_end: ctx.composition.sel_end.max(0) as usize,
            commit_text_preview: if ctx.commit_text_preview.is_null() {
                None
            } else {
                Some(cstr_to_string(ctx.commit_text_preview))
            },
            page_size: ctx.menu.page_size,
            page_no: ctx.menu.page_no,
            is_last_page: ctx.menu.is_last_page != 0,
            highlighted: ctx.menu.highlighted_candidate_index,
            num_candidates: ctx.menu.num_candidates,
            candidates,
            select_labels,
            select_keys,
        };
        unsafe { free(&mut ctx) };
        Some(snapshot)
    }

    /// 取待上屏的提交文本（有提交时才返回 `Some`，取完即清掉）。
    pub fn get_commit(&self, session: ffi::RimeSessionId) -> Option<String> {
        let api = self.api();
        let get = api.get_commit?;
        let free = api.free_commit?;
        let mut commit: ffi::RimeCommit = zeroed_struct();
        if unsafe { get(session, &mut commit) } == 0 {
            return None;
        }
        let text = cstr_to_string(commit.text);
        unsafe { free(&mut commit) };
        Some(text)
    }

    fn run_task(&self, name: &CStr) {
        if let Some(run_task) = self.api().run_task {
            unsafe { run_task(name.as_ptr()) };
        }
    }

    /// 取 levers 模块的函数表，并校验它至少有我们需要的那几个词典接口。
    fn levers(&self) -> Result<&'static RimeLeversApi, String> {
        let api = self.api();
        let find_module = api
            .find_module
            .ok_or_else(|| "rime.dll 缺少 find_module".to_string())?;
        let module: *mut RimeModule = unsafe { find_module(c"levers".as_ptr()) };
        if module.is_null() {
            return Err("rime.dll 没有 levers 模块".to_string());
        }
        let get_api = unsafe { (*module).get_api }
            .ok_or_else(|| "levers 模块没有 get_api".to_string())?;
        let levers = unsafe { get_api() } as *const RimeLeversApi;
        if levers.is_null() {
            return Err("levers 模块没有返回 API".to_string());
        }
        let data_size = unsafe { (*levers).data_size } as usize;
        let needed = std::mem::offset_of!(RimeLeversApi, import_user_dict)
            + std::mem::size_of::<usize>();
        if data_size + std::mem::size_of::<c_int>() < needed {
            return Err("rime.dll 的 levers 接口版本过旧".to_string());
        }
        Ok(unsafe { &*levers })
    }

    /// `EnsureLeversReady`：确认 levers 在，再跑 `installation_update` 让
    /// librime 把同步目录等初始化好（用户刚装好时 `sync\` 目录还不存在）。
    fn prepare_levers(&self) -> Result<&'static RimeLeversApi, String> {
        let levers = self.levers()?;
        self.run_task(c"installation_update");
        Ok(levers)
    }

    /// 重新部署：与 C++ `Configurator::UpdateWorkspace` 里调 librime 的部分
    /// 一致，失败与否看 librime 日志（旧窗口同样不看返回值）。
    pub fn deploy(&self) -> Result<(), String> {
        self.ensure_deployer()?;
        let api = self.api();
        let deploy = api
            .deploy
            .ok_or_else(|| "rime.dll 缺少 deploy".to_string())?;
        unsafe { deploy() };
        if let Some(deploy_config_file) = api.deploy_config_file {
            if let (Ok(file), Ok(key)) = (cstring("hrime.yaml"), cstring("config_version")) {
                unsafe { deploy_config_file(file.as_ptr(), key.as_ptr()) };
            }
        }
        Ok(())
    }

    /// 定向重编若干 custom 配置对应的合并产物：上游 `deploy_config_file` 同步执行
    /// `RunTask("config_file_update", ...)`，只按时间戳差异重建目标 YAML，不重编词库。
    /// 每项是 `(文件名, version_key)`，例如 `("default.yaml", "config_version")` 或
    /// `("rime_mint.schema.yaml", "schema/version")`（文件名须带 `.yaml` 后缀）。
    pub fn deploy_config_files(&self, targets: &[(String, String)]) -> Result<(), String> {
        self.ensure_deployer()?;
        let deploy_config_file = self
            .api()
            .deploy_config_file
            .ok_or_else(|| "rime.dll 缺少 deploy_config_file".to_string())?;
        for (file_name, version_key) in targets {
            let file = cstring(file_name)?;
            let key = cstring(version_key)?;
            if unsafe { deploy_config_file(file.as_ptr(), key.as_ptr()) } == 0 {
                return Err(format!("编译配置失败：{file_name}"));
            }
        }
        Ok(())
    }

    /// 备份用户词典到 `<同步目录>/<词典名>.userdb.txt`，返回快照路径。
    pub fn dict_backup(&self, dict: &str) -> Result<PathBuf, String> {
        self.ensure_deployer()?;
        let levers = self.prepare_levers()?;
        let name = cstring(dict)?;
        let backup = levers
            .backup_user_dict
            .ok_or_else(|| "levers 缺少 backup_user_dict".to_string())?;
        if unsafe { backup(name.as_ptr()) } == 0 {
            return Err(format!("备份用户词典失败：{dict}"));
        }
        let dir = self
            .sync_dir()
            .unwrap_or_else(|| paths::sync_dir(&paths::user_data_dir()));
        Ok(dir.join(format!("{dict}.userdb.txt")))
    }

    /// 从快照文件恢复用户词典。
    pub fn dict_restore(&self, snapshot: &Path) -> Result<(), String> {
        self.ensure_deployer()?;
        let levers = self.prepare_levers()?;
        let path = path_cstring(snapshot)?;
        let restore = levers
            .restore_user_dict
            .ok_or_else(|| "levers 缺少 restore_user_dict".to_string())?;
        if unsafe { restore(path.as_ptr()) } == 0 {
            return Err(format!("恢复用户词典失败：{}", snapshot.display()));
        }
        Ok(())
    }

    /// 把用户词典导出为文本，返回导出的词条数。
    pub fn dict_export(&self, dict: &str, file: &Path) -> Result<i32, String> {
        self.ensure_deployer()?;
        let levers = self.prepare_levers()?;
        let name = cstring(dict)?;
        let path = path_cstring(file)?;
        let export = levers
            .export_user_dict
            .ok_or_else(|| "levers 缺少 export_user_dict".to_string())?;
        let count = unsafe { export(name.as_ptr(), path.as_ptr()) };
        if count < 0 {
            return Err(format!("导出用户词典失败：{dict}"));
        }
        Ok(count)
    }

    /// 从文本文件导入到用户词典，返回导入的词条数。
    pub fn dict_import(&self, dict: &str, file: &Path) -> Result<i32, String> {
        self.ensure_deployer()?;
        let levers = self.prepare_levers()?;
        let name = cstring(dict)?;
        let path = path_cstring(file)?;
        let import = levers
            .import_user_dict
            .ok_or_else(|| "levers 缺少 import_user_dict".to_string())?;
        let count = unsafe { import(name.as_ptr(), path.as_ptr()) };
        if count < 0 {
            return Err(format!("导入用户词典失败：{dict}"));
        }
        Ok(count)
    }

    /// 与同步目录双向合并词条和配置（`sync_user_data` 是异步维护任务，
    /// 随后 `join_maintenance_thread` 等它跑完）。
    pub fn sync(&self) -> Result<(), String> {
        self.ensure_deployer()?;
        let api = self.api();
        let sync = api
            .sync_user_data
            .ok_or_else(|| "rime.dll 缺少 sync_user_data".to_string())?;
        if unsafe { sync() } == 0 {
            return Err("同步用户数据失败".to_string());
        }
        if let Some(join) = api.join_maintenance_thread {
            unsafe { join() };
        }
        Ok(())
    }

    fn sync_dir(&self) -> Option<PathBuf> {
        let get = self.api().get_user_data_sync_dir?;
        let mut buffer = [0u8; 1024];
        unsafe { get(buffer.as_mut_ptr() as *mut c_char, buffer.len()) };
        let len = buffer.iter().position(|&byte| byte == 0).unwrap_or(buffer.len());
        if len == 0 {
            return None;
        }
        let text = String::from_utf8_lossy(&buffer[..len]).into_owned();
        Some(PathBuf::from(text))
    }
}

/// 取到的会话状态快照（字段与 `RimeStatus` 对应，字符串已拷贝成 Rust String）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatusSnapshot {
    pub schema_id: String,
    pub schema_name: String,
    pub disabled: bool,
    pub composing: bool,
    pub ascii_mode: bool,
    pub full_shape: bool,
    pub simplified: bool,
    pub traditional: bool,
    pub ascii_punct: bool,
}

/// 当前页的一个候选。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CandidateSnapshot {
    pub text: String,
    pub comment: String,
}

/// 一次 `get_context` 的完整快照。`cursor_pos` / `sel_start` / `sel_end` 是
/// `preedit`（UTF-8）里的字节偏移，与 librime 返回的 `RimeComposition` 一致。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContextSnapshot {
    pub preedit: String,
    pub cursor_pos: usize,
    pub sel_start: usize,
    pub sel_end: usize,
    pub commit_text_preview: Option<String>,
    pub page_size: i32,
    pub page_no: i32,
    pub is_last_page: bool,
    pub highlighted: i32,
    pub num_candidates: i32,
    pub candidates: Vec<CandidateSnapshot>,
    pub select_labels: Vec<String>,
    pub select_keys: Option<String>,
}

fn cstr_to_string(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned()
}

/// 清零并填好 librime 的 `data_size`（`RIME_STRUCT` 宏做的事）。
fn zeroed_struct<T>() -> T {
    let mut value: T = unsafe { std::mem::zeroed() };
    let size = (std::mem::size_of::<T>() - std::mem::size_of::<c_int>()) as c_int;
    // 这些结构体的第一个字段都是 int data_size。
    unsafe {
        *(std::ptr::addr_of_mut!(value) as *mut c_int) = size;
    }
    value
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn cstring(text: &str) -> Result<CString, String> {
    CString::new(text).map_err(|_| format!("文本包含 NUL 字节：{text}"))
}

fn path_cstring(path: &Path) -> Result<CString, String> {
    cstring(&path.to_string_lossy())
}

/// 按 librime 的加载顺序找 `rime.dll`：程序目录（安装后的正常位置）→
/// 仓库的 `output/`、`lib64/`（从 `rust/target/release` 直接跑）→ 系统搜索路径。
fn load_module() -> Result<ModuleHandle, String> {
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;

    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("rime.dll"));
            if let Some(root) = dir.ancestors().nth(3) {
                candidates.push(root.join("output").join("rime.dll"));
                candidates.push(root.join("lib64").join("rime.dll"));
            }
        }
    }
    candidates.push(PathBuf::from("rime.dll"));

    for candidate in candidates {
        let text = candidate.to_string_lossy().to_string();
        let w = wide(&text);
        let module = unsafe { LoadLibraryW(w.as_ptr()) };
        if !module.is_null() {
            return Ok(module);
        }
    }
    Err("找不到 rime.dll（应放在程序目录或系统搜索路径里）".to_string())
}

unsafe fn resolve_api(module: ModuleHandle) -> Result<*const RimeApi, String> {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;

    let proc = unsafe { GetProcAddress(module, b"rime_get_api\0".as_ptr()) };
    let Some(proc) = proc else {
        return Err("rime.dll 里没有 rime_get_api".to_string());
    };
    let get_api: ffi::RimeGetApiFn = unsafe { std::mem::transmute(proc) };
    let api = unsafe { get_api() };
    if api.is_null() {
        return Err("rime_get_api 返回空指针".to_string());
    }
    // 版本闸门：我们依赖的字段必须在这个 rime.dll 的 RimeApi 里存在。
    let data_size = unsafe { (*api).data_size } as usize;
    let needed =
        std::mem::offset_of!(RimeApi, get_user_data_sync_dir) + std::mem::size_of::<usize>();
    if data_size + std::mem::size_of::<c_int>() < needed {
        return Err("rime.dll 版本过旧：缺少设置程序需要的接口".to_string());
    }
    Ok(api)
}

fn distribution_name() -> &'static str {
    use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;

    if unsafe { GetUserDefaultUILanguage() } == 0x0804 {
        "轻韵"
    } else {
        "HRime"
    }
}

/// 共享数据目录：优先程序同级 `data\`；从仓库里跑时退回 `output\data`。
fn resolve_shared_dir() -> PathBuf {
    let installed = paths::shared_data_dir();
    if installed.is_dir() {
        return installed;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if let Some(root) = dir.ancestors().nth(3) {
                let candidate = root.join("output").join("data");
                if candidate.is_dir() {
                    return candidate;
                }
            }
        }
    }
    installed
}

#[cfg(test)]
mod tests {
    use super::ffi::*;
    use core::mem::{offset_of, size_of};

    /// 字段偏移按 librime `rime_api.h` 里函数指针的序号写死：抄漏一个、
    /// 顺序错了或类型宽度不对，这里就会失败。
    #[test]
    fn rime_api_layout_matches_header() {
        assert_eq!(size_of::<RimeApi>(), 8 + 98 * 8);
        assert_eq!(offset_of!(RimeApi, data_size), 0);
        assert_eq!(offset_of!(RimeApi, setup), 8);
        assert_eq!(offset_of!(RimeApi, deployer_initialize), 8 + 7 * 8);
        assert_eq!(offset_of!(RimeApi, deploy), 8 + 9 * 8);
        assert_eq!(offset_of!(RimeApi, deploy_config_file), 8 + 11 * 8);
        assert_eq!(offset_of!(RimeApi, sync_user_data), 8 + 12 * 8);
        assert_eq!(offset_of!(RimeApi, find_module), 8 + 49 * 8);
        assert_eq!(offset_of!(RimeApi, run_task), 8 + 50 * 8);
        assert_eq!(offset_of!(RimeApi, get_user_data_sync_dir), 8 + 55 * 8);
        assert_eq!(offset_of!(RimeApi, change_page), 8 + 97 * 8);
    }

    #[test]
    fn levers_api_layout_matches_header() {
        assert_eq!(size_of::<RimeLeversApi>(), 8 + 32 * 8);
        assert_eq!(offset_of!(RimeLeversApi, backup_user_dict), 8 + 27 * 8);
        assert_eq!(offset_of!(RimeLeversApi, restore_user_dict), 8 + 28 * 8);
        assert_eq!(offset_of!(RimeLeversApi, export_user_dict), 8 + 29 * 8);
        assert_eq!(offset_of!(RimeLeversApi, import_user_dict), 8 + 30 * 8);
    }

    #[test]
    fn context_and_status_layout_match_header() {
        assert_eq!(size_of::<RimeComposition>(), 24);
        assert_eq!(offset_of!(RimeComposition, preedit), 16);
        assert_eq!(size_of::<RimeCandidate>(), 24);
        assert_eq!(size_of::<RimeMenu>(), 40);
        assert_eq!(offset_of!(RimeMenu, candidates), 24);
        assert_eq!(offset_of!(RimeMenu, select_keys), 32);
        assert_eq!(size_of::<RimeCommit>(), 16);
        assert_eq!(size_of::<RimeContext>(), 88);
        assert_eq!(offset_of!(RimeContext, composition), 8);
        assert_eq!(offset_of!(RimeContext, menu), 32);
        assert_eq!(offset_of!(RimeContext, commit_text_preview), 72);
        assert_eq!(offset_of!(RimeContext, select_labels), 80);
        assert_eq!(size_of::<RimeStatus>(), 56);
        assert_eq!(offset_of!(RimeStatus, schema_id), 8);
        assert_eq!(offset_of!(RimeStatus, is_disabled), 24);
        assert_eq!(offset_of!(RimeStatus, is_ascii_punct), 48);
        assert_eq!(size_of::<RimeConfig>(), core::mem::size_of::<usize>());
    }

    #[test]
    fn traits_and_module_layout_match_header() {
        assert_eq!(size_of::<RimeTraits>(), 96);
        assert_eq!(offset_of!(RimeTraits, shared_data_dir), 8);
        assert_eq!(offset_of!(RimeTraits, modules), 56);
        assert_eq!(offset_of!(RimeTraits, log_dir), 72);
        assert_eq!(offset_of!(RimeTraits, staging_dir), 88);
        assert_eq!(size_of::<RimeModule>(), 40);
    }
}
