//! 进程内唯一的 CPUI 多窗口宿主（`hrime-ui-host`）：winit 每进程只能建一个 EventLoop，
//! 工具栏与候选窗若各自 `cpui::run` 会互抢导致 `hwnd=0`。此处用 `run_in_background` 常驻循环，
//! 以命名 `Window` 挂多个子 App，经 `AppControl::run_child_window` 隔离更新。

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Once, OnceLock};
use std::time::{Duration, Instant};

use cpui::{App, AppControl, FontSpec, FontStack, Options, Ui, Waker, Window};

use crate::log_ui;
use crate::toolbar::{ToolbarApp, global_toolbar, toolbar_window, toolbar_window_options};
use crate::window::{
    EMBEDDED_FALLBACK_FONT, Shared, UiApp, candidate_font_set, candidate_window_options,
};

struct CandRegistry {
    cands: HashMap<u64, Arc<Shared>>,
}

static REGISTRY: OnceLock<Mutex<CandRegistry>> = OnceLock::new();
static NEXT_CAND_ID: AtomicU64 = AtomicU64::new(1);
static START_HOST: Once = Once::new();
static HOST_WAKER: OnceLock<Waker> = OnceLock::new();

fn registry() -> &'static Mutex<CandRegistry> {
    REGISTRY.get_or_init(|| Mutex::new(CandRegistry { cands: HashMap::new() }))
}

fn lock_registry() -> std::sync::MutexGuard<'static, CandRegistry> {
    match registry().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn wake_host() {
    if let Some(waker) = HOST_WAKER.get() {
        waker.wake();
    }
}

pub(crate) fn cand_window(id: u64) -> Window {
    Window::named(("hrime-cand", id))
}

pub(crate) fn register_candidate(shared: Arc<Shared>) -> u64 {
    let id = NEXT_CAND_ID.fetch_add(1, Ordering::Relaxed);
    {
        lock_registry().cands.insert(id, shared);
    }
    ensure_host_started();
    wake_host();
    id
}

pub(crate) fn unregister_candidate(id: u64) {
    {
        lock_registry().cands.remove(&id);
    }
    wake_host();
}

/// 惰性拉起进程唯一的宿主事件循环线程；重复调用无副作用。
pub(crate) fn ensure_host_started() {
    START_HOST.call_once(|| {
        let spawn_result = std::thread::Builder::new()
            .name("hrime-ui-host".to_string())
            .spawn(|| {
                log_ui("ui host thread started (single shared EventLoop)");
                // 宿主窗口共享同一 FontSystem，合并候选窗字体与 MiSans 栈保证 Custom 索引通用。
                let mut fonts = candidate_font_set();
                let misans_kind = fonts.add(FontStack::proportional(vec![FontSpec::Bytes(
                    EMBEDDED_FALLBACK_FONT,
                )]));
                let options = Options::new("HRime UI Host")
                    .size(2.0, 2.0)
                    .visible(false)
                    .fonts(fonts);
                let app = HostApp::new(misans_kind);
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    cpui::run_in_background(options, app)
                }));
                match result {
                    Ok(Ok(())) => log_ui("ui host event loop exited normally"),
                    Ok(Err(err)) => {
                        log_ui(&format!("ui host event loop failed (no retry on EventLoop): {err}"))
                    }
                    Err(payload) => {
                        let msg = payload
                            .downcast_ref::<&str>()
                            .map(|s| (*s).to_string())
                            .or_else(|| payload.downcast_ref::<String>().cloned())
                            .unwrap_or_else(|| "non-string panic payload".to_string());
                        log_ui(&format!("ui host thread panicked: {msg}"));
                    }
                }
            });
        match spawn_result {
            Ok(_) => {}
            Err(err) => log_ui(&format!("ui host thread spawn failed: {err}")),
        }
    });
}

struct HostApp {
    cands: HashMap<u64, UiApp>,
    by_key: HashMap<Window, u64>,
    cand_open: HashSet<u64>,
    open_attempts: HashMap<u64, (u32, Instant)>,
    toolbar: ToolbarApp,
    toolbar_opened: bool,
}

impl HostApp {
    fn new(misans_kind: cpui::FontKind) -> Self {
        Self {
            cands: HashMap::new(),
            by_key: HashMap::new(),
            cand_open: HashSet::new(),
            open_attempts: HashMap::new(),
            toolbar: ToolbarApp::new(global_toolbar(), misans_kind),
            toolbar_opened: false,
        }
    }
}

impl App for HostApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let key = ui.window();
        if key == toolbar_window() {
            self.toolbar.ui(ui);
            return;
        }
        if let Some(id) = self.by_key.get(&key).copied() {
            if let Some(ui_app) = self.cands.get_mut(&id) {
                ui_app.ui(ui);
            }
        }
    }

    fn after_frame(&mut self, window: Window, raw_handle: usize) {
        if window == toolbar_window() {
            self.toolbar.after_frame(window, raw_handle);
            return;
        }
        if let Some(id) = self.by_key.get(&window).copied() {
            if let Some(ui_app) = self.cands.get_mut(&id) {
                ui_app.after_frame(window, raw_handle);
            }
        }
    }

    /// 弹出窗没有关闭按钮；外部发来的关闭请求一律拦下，防止 `Runner` 自行移除 `View`
    /// 后与 `HostApp` 的窗口表失去同步。销毁统一由 `destroy` -> `requests.close` 走 `remove`。
    fn close_requested(&mut self, _window: Window) -> bool {
        false
    }

    fn update(&mut self, app: &mut AppControl<'_>) {
        if HOST_WAKER.get().is_none() {
            let _ = HOST_WAKER.set(app.waker());
        }
        if !self.toolbar_opened {
            app.open_window(toolbar_window(), toolbar_window_options());
            self.toolbar_opened = true;
        }
        app.run_child_window(toolbar_window(), &mut self.toolbar);

        let snapshot: Vec<(u64, Arc<Shared>)> = {
            let guard = lock_registry();
            guard
                .cands
                .iter()
                .map(|(id, shared)| (*id, Arc::clone(shared)))
                .collect()
        };
        let mut live_ids = HashSet::with_capacity(snapshot.len());
        for (id, shared) in &snapshot {
            if !shared.lock().closed {
                live_ids.insert(*id);
            }
        }

        // 已注销或已 closed 的候选窗：解绑 AttachThreadInput、关窗口、从宿主表移除。
        let to_close: Vec<u64> = self
            .cand_open
            .iter()
            .copied()
            .filter(|id| !live_ids.contains(id))
            .collect();
        for id in to_close {
            if let Some(mut ui_app) = self.cands.remove(&id) {
                ui_app.cleanup();
            }
            self.by_key.remove(&cand_window(id));
            self.cand_open.remove(&id);
            self.open_attempts.remove(&id);
            app.close_window(cand_window(id));
        }

        let now = Instant::now();
        for (id, shared) in snapshot {
            if !live_ids.contains(&id) {
                continue;
            }
            let key = cand_window(id);
            let view_open = app.windows().contains(&key);
            if !self.cand_open.contains(&id) || !view_open {
                // 若 create 阶段失败被 Runner 摘除（如极端 owner 失效），冷却 800ms 后重开；
                // 第二次起退化为无初始 owner 建窗（owner 之后由 after_frame 动态维护）。
                let should_try = self
                    .open_attempts
                    .get(&id)
                    .map_or(true, |(_, at)| now.duration_since(*at) >= Duration::from_millis(800));
                if should_try {
                    let attempt = self
                        .open_attempts
                        .get(&id)
                        .map_or(0, |(count, _)| *count);
                    let options = if attempt == 0 {
                        candidate_window_options(
                            shared.owner.load(Ordering::SeqCst),
                            true,
                        )
                    } else {
                        log_ui(&format!(
                            "candidate window retry id={} attempt={} without initial owner",
                            id,
                            attempt + 1
                        ));
                        candidate_window_options(0, false)
                    };
                    app.open_window(key, options);
                    self.cand_open.insert(id);
                    self.open_attempts.insert(id, (attempt + 1, now));
                }
            }
            if !self.cands.contains_key(&id) {
                self.by_key.insert(key, id);
                self.cands.insert(id, UiApp::new(shared));
            }
        }

        let mut open_ids: Vec<u64> = self.cands.keys().copied().collect();
        open_ids.sort_unstable();
        for id in open_ids {
            if let Some(ui_app) = self.cands.get_mut(&id) {
                app.run_child_window(cand_window(id), ui_app);
            }
        }
    }
}
