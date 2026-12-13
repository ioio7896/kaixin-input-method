use super::*;

pub const STYLES: &[(&str, &str)] = &[
    ("natural", "自然"),
    ("chat", "简洁口语"),
    ("business", "商务正式"),
    ("technical", "技术专业"),
    ("support", "电商客服"),
    ("literal", "忠实直译"),
    ("polish", "润色"),
];
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TranslationPrefs {
    pub inline: bool,
    pub delay: u64,
    pub style: String,
    pub performance: String,
    pub history: bool,
    pub bilingual: bool,
    pub compact: bool,
    pub shortcut: String,
}
impl Default for TranslationPrefs {
    fn default() -> Self {
        Self {
            inline: false,
            delay: 200,
            style: "natural".into(),
            performance: "smart".into(),
            history: false,
            bilingual: false,
            compact: true,
            shortcut: "Tab".into(),
        }
    }
}
impl TranslationPrefs {
    fn path() -> PathBuf {
        continuous_mode_flag_path().with_file_name("hy2.json")
    }
    pub fn load() -> Self {
        std::fs::read(Self::path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub fn save(&self) -> Result<(), String> {
        let path = Self::path();
        std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(&path, serde_json::to_vec(self).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let flag = path.with_file_name("translate_inline.flag");
        if self.inline {
            std::fs::write(
                flag,
                format!("{} {}", self.delay.clamp(100, 1000), self.shortcut),
            )
            .map_err(|e| e.to_string())?;
        } else if flag.exists() {
            std::fs::remove_file(flag).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Deserialize)]
pub struct Term {
    pub language: String,
    pub source: String,
    pub translation: String,
}
#[cfg(windows)]
pub fn terms() -> Result<Vec<Term>, String> {
    let mut r = ExternalTranslationRequest::new("", "kaixin-glossary");
    r.action = "terms".into();
    Ok(send_request_once_for_response(&r)?.terms)
}
#[cfg(windows)]
pub fn engine_command(action: &str, mode: &str) -> Result<String, String> {
    let mut r = ExternalTranslationRequest::new("", "kaixin-engine");
    r.action = action.into();
    r.performance = mode.into();
    if action == "release" || pipe_available() {
        send_request_once_for_response(&r)?;
    } else {
        send_request_for_response(&r)?;
    }
    Ok("HY2 已接受请求".into())
}

#[cfg(windows)]
type CacheKey = (String, String, String, String, String);
#[cfg(windows)]
pub(super) static HOT: Mutex<std::collections::VecDeque<(CacheKey, TranslationCallbackEvent)>> =
    Mutex::new(std::collections::VecDeque::new());
#[cfg(windows)]
pub(super) fn cache_key(r: &ExternalTranslationRequest) -> Option<CacheKey> {
    if r.ephemeral || !r.no_history || r.text.len() > 1024 || !pipe_path_available(HYMT_PIPE_PATH) {
        return None;
    }
    let mut query = ExternalTranslationRequest::new("", "kaixin-cache");
    query.action = "revision".into();
    let revision = send_request_once_for_response(&query).ok()?.revision?;
    Some((
        revision,
        r.text.clone(),
        r.source.clone(),
        r.target.clone(),
        r.style.clone(),
    ))
}
#[cfg(windows)]
#[derive(Clone)]
pub(super) struct PreviewSender {
    pub(super) terminal_only: bool,
    pub(super) sender: mpsc::SyncSender<TranslationCallbackEvent>,
    pub(super) wake: Arc<dyn Fn() + Send + Sync>,
    pub(super) key: Option<CacheKey>,
}
#[cfg(windows)]
impl PreviewSender {
    pub(super) fn send(&self, event: TranslationCallbackEvent) {
        if self.terminal_only && event.event_name != "completed" {
            return;
        }
        if event.event_name == "completed" && event.text.as_ref().is_some_and(|t| t.len() <= 4096) {
            if let (Some(key), Ok(mut cache)) = (&self.key, HOT.lock()) {
                cache.retain(|(k, _)| k != key);
                cache.push_front((key.clone(), event.clone()));
                cache.truncate(256);
            }
        }
        if event.event_name == "progress" {
            if self.sender.try_send(event).is_err() {
                return;
            }
        } else {
            let _ = self.sender.send(event);
        }
        (self.wake)();
    }
}

#[cfg(windows)]
pub fn live_status() -> String {
    if !pipe_available() {
        return "翻译服务未启动".into();
    }
    let mut r = ExternalTranslationRequest::new("", "kaixin-status");
    r.action = "capabilities".into();
    match send_request_once_for_response(&r) {
        Ok(v) => format!(
            "{} · {} · {} · 排队 {}",
            v.provider,
            if v.model_ready == Some(false) {
                "模型缺失"
            } else if v.engine_loaded == Some(true) {
                "模型已加载"
            } else {
                "待加载"
            },
            v.compute_backend,
            v.queued
        ),
        Err(e) => e,
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn disabled_by_default_and_legacy_requests_do_not_log() {
        let prefs: TranslationPrefs = serde_json::from_str("{}").unwrap();
        assert!(!prefs.inline && !prefs.history && prefs.compact);
        let legacy: ExternalTranslationRequest =
            serde_json::from_str(r#"{"text":"hello"}"#).unwrap();
        assert!(legacy.no_history);
        assert_eq!(prefs.delay, 200);
    }
    fn event(kind: &str) -> TranslationCallbackEvent {
        serde_json::from_value(serde_json::json!({"event":kind,"request_id":"live","text":"你好"}))
            .unwrap()
    }
    #[test]
    fn pressure_preserves_terminal_event_and_wakes_ui() {
        let (sender, rx) = mpsc::sync_channel(2);
        let wakes = Arc::new(SessionCounter::new(0));
        let count = wakes.clone();
        let tx = PreviewSender {
            sender,
            wake: Arc::new(move || {
                count.fetch_add(1, SessionOrdering::Relaxed);
            }),
            key: None,
            terminal_only: false,
        };
        for _ in 0..32 {
            tx.send(event("progress"));
        }
        let worker = thread::spawn(move || tx.send(event("completed")));
        let events: Vec<_> = rx.iter().map(|e| e.event_name).collect();
        worker.join().unwrap();
        assert_eq!(events, ["progress", "progress", "completed"]);
        assert!(wakes.load(SessionOrdering::Relaxed) >= 3);
    }
    #[test]
    fn inline_consumer_only_receives_complete_text() {
        let (sender, rx) = mpsc::sync_channel(1);
        let tx = PreviewSender {
            sender,
            wake: Arc::new(|| {}),
            key: None,
            terminal_only: true,
        };
        tx.send(event("progress"));
        tx.send(event("completed"));
        assert_eq!(rx.try_recv().unwrap().event_name, "completed");
    }
}
