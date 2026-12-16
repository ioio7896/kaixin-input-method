#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CorrectionPrefs {
    pub enabled: bool,
    pub level: CorrectionLevel,
    pub remember: bool,
    pub allow_first: bool,
    pub protect_english: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CorrectionLevel {
    Light,
    Medium,
    Strong,
}

impl Default for CorrectionPrefs {
    fn default() -> Self {
        Self {
            enabled: true,
            level: CorrectionLevel::Strong,
            remember: true,
            allow_first: true,
            protect_english: true,
        }
    }
}

fn parse_bool(value: &str, default: bool) -> bool {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" | "enabled" => true,
        "0" | "false" | "no" | "off" | "disabled" => false,
        _ => default,
    }
}

fn parse_level(value: &str, default: CorrectionLevel) -> CorrectionLevel {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "light" | "lite" | "low" | "conservative" | "轻" | "轻纠错" => {
            CorrectionLevel::Light
        }
        "2" | "medium" | "normal" | "default" | "mid" | "中" | "中纠错" => {
            CorrectionLevel::Medium
        }
        "3" | "strong" | "high" | "aggressive" | "强" | "强纠错" => CorrectionLevel::Strong,
        _ => default,
    }
}

impl CorrectionPrefs {
    pub fn from_values(enabled: bool, level: &str) -> Self {
        let disabled = matches!(
            level.trim().to_ascii_lowercase().as_str(),
            "0" | "off" | "disabled" | "关闭"
        );
        Self {
            enabled: enabled && !disabled,
            level: parse_level(level, CorrectionLevel::Strong),
            ..Self::default()
        }
    }
}
impl CorrectionLevel {
    pub fn as_config(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Medium => "medium",
            Self::Strong => "strong",
        }
    }
}

pub(crate) fn parse_correction_section(text: &str) -> CorrectionPrefs {
    let mut out = CorrectionPrefs::default();
    let mut level = None;
    let mut legacy = "strong";
    let mut in_section = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') && line.len() >= 2 {
            in_section = line[1..line.len() - 1]
                .trim()
                .eq_ignore_ascii_case("correction");
            continue;
        }
        if !in_section {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k.trim().to_ascii_lowercase().as_str() {
            "enabled" => out.enabled = parse_bool(v, out.enabled),
            "level" => level = Some(v),
            "mode" | "strategy" => legacy = v,
            "remember" => out.remember = parse_bool(v, out.remember),
            "allow_first" => out.allow_first = parse_bool(v, out.allow_first),
            "protect_english" => out.protect_english = parse_bool(v, out.protect_english),
            _ => {}
        }
    }
    let mode = CorrectionPrefs::from_values(out.enabled, level.unwrap_or(legacy));
    CorrectionPrefs {
        enabled: mode.enabled,
        level: mode.level,
        ..out
    }
}

pub fn get_correction_prefs() -> CorrectionPrefs {
    crate::runtime_config::snapshot().correction
}

#[test]
fn numeric_and_named_modes_agree() {
    for (old, new) in [
        ("0", "off"),
        ("1", "light"),
        ("2", "medium"),
        ("3", "strong"),
    ] {
        let read = |v| {
            parse_correction_section(&format!(
                "[correction]\nlevel={v}\nenabled=1\nremember=0\nallow_first=0\nprotect_english=0"
            ))
        };
        let cfg = read(old);
        assert_eq!(cfg, read(new));
        assert_eq!(cfg.enabled, old != "0");
        assert!(!cfg.remember && !cfg.allow_first && !cfg.protect_english);
    }
    assert!(!parse_correction_section("[correction]\nenabled=0\nlevel=2").enabled);
}
