use super::*;

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ClipboardDiagnostics {
    pub enabled: bool,
    pub private: bool,
    pub running: bool,
    pub event_mode: bool,
    pub retrying: bool,
    pub history_disabled: bool,
    pub uptime_secs: u64,
    pub saved: u64,
    pub read_failures: u64,
    pub duplicates: u64,
    pub filtered: u64,
    pub save_failures: u64,
    pub pending: usize,
    pub last_error: Option<String>,
    pub notice: Option<String>,
}

#[derive(Default)]
struct State {
    started: Option<Instant>,
    heartbeat: Option<Instant>,
    read_error: bool,
    write_error: bool,
    counters: ClipboardDiagnostics,
}

fn state() -> std::sync::MutexGuard<'static, State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    lock(STATE.get_or_init(Default::default))
}

pub(super) fn monitor(enabled: bool) {
    let mut stats = state();
    if enabled {
        stats.started.get_or_insert_with(Instant::now);
    } else {
        stats.started = None;
        stats.heartbeat = None;
        stats.read_error = false;
    }
}

pub(super) fn heartbeat() {
    state().heartbeat = Some(Instant::now());
}

// Only fixed categories and counters enter the diagnostic state. Never include
// clipboard values, process names, file paths or arbitrary OS error strings.
pub(super) fn fault(reason: &'static str) {
    state().counters.last_error = Some(reason.into());
}

pub(super) fn read_failed(reason: &'static str) {
    let mut stats = state();
    stats.read_error = true;
    stats.counters.read_failures += 1;
    stats.counters.last_error = Some(reason.into());
}

pub(super) fn read_ok() {
    state().read_error = false;
}

pub(super) fn filtered() {
    state().counters.filtered += 1;
}

pub(super) fn duplicate() {
    state().counters.duplicates += 1;
}

pub(super) fn save_failed(reason: &'static str) {
    let mut stats = state();
    stats.write_error = true;
    stats.counters.save_failures += 1;
    stats.counters.last_error = Some(reason.into());
}

pub(super) fn saved(count: usize) {
    let mut stats = state();
    stats.write_error = false;
    stats.counters.saved += count as u64;
}

pub(super) fn warning() -> Option<String> {
    let stats = state();
    let stalled = stats.started.is_some_and(|s| s.elapsed().as_secs() >= 8)
        && !stats.heartbeat.is_some_and(|t| t.elapsed().as_secs() < 8);
    if stalled {
        Some("后台读取长时间无响应，请重新启用后台保存或重启输入法。".into())
    } else if stats.write_error {
        Some("保存异常，请检查磁盘空间和文件占用。待写记录会自动重试。".into())
    } else if stats.read_error {
        Some("读取剪贴板失败，若持续异常请重新启用后台保存。".into())
    } else {
        None
    }
}

pub fn capture_diagnostics() -> Result<ClipboardDiagnostics, String> {
    if !STORE_OWNER.load(Ordering::Acquire) {
        return remote(ClipboardRequest::Diagnostics);
    }
    ensure_background_poller_started();
    let prefs = clipboard_prefs();
    let pending = lock(&pending_ops().0).len();
    let notice = warning().or_else(|| lock(&CAPTURE_NOTICE).clone());
    let stats = state();
    Ok(ClipboardDiagnostics {
        enabled: prefs.background_enabled,
        private: prefs.privacy_enabled,
        running: stats.started.is_some()
            && stats.heartbeat.is_some_and(|t| t.elapsed().as_secs() < 8),
        retrying: stats.read_error || stats.write_error,
        history_disabled: prefs.max_history_items == 0,
        event_mode: CLIPBOARD_EVENT_MODE.load(Ordering::Acquire),
        uptime_secs: stats.started.map_or(0, |t| t.elapsed().as_secs()),
        pending,
        notice,
        ..stats.counters.clone()
    })
}
