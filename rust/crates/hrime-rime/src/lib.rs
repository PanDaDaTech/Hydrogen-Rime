//! librime 的运行时绑定。
//!
//! 设置程序需要 librime 的三件事：部署（`deploy` + `deploy_config_file`）、
//! 用户数据同步（`sync_user_data`）和用户词典的备份 / 恢复 / 导入导出
//! （levers 模块）。这里在运行期 `LoadLibrary` `rime.dll` 再取 `rime_get_api`，
//! 不静态链接 `rime.lib`，所以编译 Rust 时不需要先编出 librime。
//!
//! 初始化参数与 C++ `Configurator::Initialize()` 对齐：共享目录取程序目录的
//! `data\`，用户目录走 `hrime-core::paths`（注册表 `RimeUserDir`，否则
//! `%APPDATA%\HRime`），`app_name = "rime.hrime"`，日志目录 `%TEMP%\rime.hrime`。

#![cfg(windows)]

pub mod ffi;

use core::ffi::{c_char, c_int};
use std::ffi::{CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use ffi::{RimeApi, RimeLeversApi, RimeModule, RimeTraits};
use hrime_core::paths;

type ModuleHandle = windows_sys::Win32::Foundation::HMODULE;

/// 进程内唯一的 librime 实例：函数表指向 librime 的全局对象，活到进程退出。
pub struct Rime {
    /// 持有 `rime.dll` 的句柄，进程退出前不卸载（与 C++ 不调 `rime_finalize` 一致）。
    _module: ModuleHandle,
    api: *const RimeApi,
}

// librime 内部对配置和词典的访问有锁；这里只读函数表并转调 C ABI。
unsafe impl Send for Rime {}
unsafe impl Sync for Rime {}

static INSTANCE: OnceLock<Result<Rime, String>> = OnceLock::new();

impl Rime {
    /// 取进程内单例：首次调用会加载 `rime.dll` 并完成 `setup` +
    /// `deployer_initialize`，失败时把原因原样缓存下来。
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
            let deployer_initialize = api_ref
                .deployer_initialize
                .ok_or_else(|| "rime.dll 缺少 deployer_initialize".to_string())?;
            deployer_initialize(std::ptr::null_mut());
        }

        Ok(Rime {
            _module: module,
            api,
        })
    }

    fn api(&self) -> &RimeApi {
        unsafe { &*self.api }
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

    /// 备份用户词典到 `<同步目录>/<词典名>.userdb.txt`，返回快照路径。
    pub fn dict_backup(&self, dict: &str) -> Result<PathBuf, String> {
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

/// 与 C++ `get_hrime_ime_name()` 一致：简体 / 繁体 / 香港 / 新加坡 / 澳门中文
/// 界面叫「轻韵」，其它语言界面叫「HRime」。
fn distribution_name() -> &'static str {
    use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;

    let lang = unsafe { GetUserDefaultUILanguage() };
    match lang {
        0x0404 | 0x0804 | 0x0C04 | 0x1004 | 0x1404 => "轻韵",
        _ => "HRime",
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
    fn traits_and_module_layout_match_header() {
        assert_eq!(size_of::<RimeTraits>(), 96);
        assert_eq!(offset_of!(RimeTraits, shared_data_dir), 8);
        assert_eq!(offset_of!(RimeTraits, modules), 56);
        assert_eq!(offset_of!(RimeTraits, log_dir), 72);
        assert_eq!(offset_of!(RimeTraits, staging_dir), 88);
        assert_eq!(size_of::<RimeModule>(), 40);
    }
}
