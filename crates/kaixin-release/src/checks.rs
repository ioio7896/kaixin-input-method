use regex::bytes::Regex as BytesRegex;
use regex::Regex;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::env;
use std::fs::{self, File};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use crate::contracts::OrderedMap;
use crate::{read_utf8, Result};

// ============================================================================
// 1. UTF-8 & Mojibake source checks (port of scripts/check_utf8_sources.py)
// ============================================================================

const EXCLUDED_DIR_NAMES: &[&str] = &[
    ".cache",
    ".git",
    ".gradle",
    ".mypy_cache",
    ".pytest_cache",
    ".ruff_cache",
    ".venv",
    "_archived_python_legacy",
    "__pycache__",
    "build",
    "build-codex",
    "build-package",
    "build-package-x86",
    "dist",
    "models",
    "node_modules",
    "site-packages",
    "target",
    "venv",
    "\u{5916}\u{6302}\u{8bcd}\u{5e93}",
];

const EXCLUDED_FILE_NAMES: &[&str] = &["\u{526a}\u{8d34}\u{677f}\u{6587}\u{672c}.txt"];

const MOJIBAKE_CHECK_EXCLUDED_DIR_NAMES: &[&str] = &["data", "lexicon"];

const TEXT_SUFFIXES: &[&str] = &[
    ".cmake",
    ".cmd",
    ".cpp",
    ".c",
    ".def",
    ".filters",
    ".h",
    ".hpp",
    ".ini",
    ".ipp",
    ".iss",
    ".json",
    ".lock",
    ".md",
    ".manifest",
    ".py",
    ".rc",
    ".rs",
    ".slnx",
    ".ps1",
    ".toml",
    ".txt",
    ".yaml",
    ".yml",
];

const TEXT_FILENAMES: &[&str] = &[
    ".clang-format",
    ".editorconfig",
    ".gitignore",
    "license",
    "notice",
    "readme",
    "version",
];

// Encoded as Unicode escapes so this source file never trips mojibake detectors.
const MOJIBAKE_FRAGMENTS: &[&str] = &[
    "\u{00ef}\u{00bf}\u{00bd}",
    "\u{fffd}",
    "\u{5bee}\u{20ac}",
    "\u{9225}",
    "\u{9286}",
    "\u{6fc4}\u{20ac}",
    "\u{9428}",
    "\u{9422}",
    "\u{9359}",
    "\u{9352}",
    "\u{7ecb}",
    "\u{93c2}",
    "\u{6d60}",
    "\u{53c6}\u{5a09}",
];

const MOJIBAKE_PREFIXES: &[&str] = &[
    "\u{7f02}", "\u{9353}", "\u{9411}", "\u{68f0}", "\u{64b3}", "\u{951b}", "\u{6d93}", "\u{59af}",
    "\u{93cc}", "\u{7ee0}", "\u{5a23}", "\u{934f}",
];

fn mojibake_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        let mut parts: Vec<String> =
            Vec::with_capacity(MOJIBAKE_FRAGMENTS.len() + MOJIBAKE_PREFIXES.len());
        for fragment in MOJIBAKE_FRAGMENTS {
            parts.push(regex::escape(fragment));
        }
        for prefix in MOJIBAKE_PREFIXES {
            parts.push(format!(r"{}[^\sA-Za-z0-9]{{1,8}}", regex::escape(prefix)));
        }
        Regex::new(&parts.join("|")).expect("valid mojibake regex")
    })
}

fn is_utf8_excluded(rel: &Path) -> bool {
    rel.components().any(|comp| {
        let part = comp.as_os_str().to_string_lossy();
        EXCLUDED_DIR_NAMES.contains(&part.as_ref())
            || part.starts_with(".venv")
            || part.starts_with("build-")
            || part.starts_with("kaixin-diagnostics-")
    })
}

fn posix_suffix(name: &str) -> &str {
    if let Some(dot) = name.rfind('.') {
        let prefix = &name[..dot];
        if !prefix.is_empty() && !prefix.bytes().all(|b| b == b'.') {
            return &name[dot..];
        }
    }
    ""
}

fn is_text_candidate(path: &Path) -> bool {
    let Some(name_os) = path.file_name() else {
        return false;
    };
    let name = name_os.to_string_lossy().to_lowercase();
    if TEXT_FILENAMES.contains(&name.as_str()) {
        return true;
    }
    let suffix = posix_suffix(&name);
    if TEXT_SUFFIXES.contains(&suffix) {
        return true;
    }
    name.ends_with(".vcxproj")
}

fn should_check_mojibake(rel: &Path) -> bool {
    if rel.components().any(|comp| {
        let part = comp.as_os_str().to_string_lossy();
        MOJIBAKE_CHECK_EXCLUDED_DIR_NAMES.contains(&part.as_ref())
    }) {
        return false;
    }
    let name = rel
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    !matches!(posix_suffix(&name), ".json" | ".lock" | ".txt")
}

fn collect_utf8_text_files(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = read_dir.flatten().map(|e| e.path()).collect();
    entries.sort_by(|a, b| {
        let an = a
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let bn = b
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        an.cmp(&bn)
    });

    for path in entries {
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        if path.is_dir() {
            if !is_utf8_excluded(rel) {
                collect_utf8_text_files(root, &path, out);
            }
            continue;
        }
        if path.is_file() && is_utf8_source(rel) {
            out.push(path);
        }
    }
}

fn is_utf8_source(rel: &Path) -> bool {
    !is_utf8_excluded(rel)
        && is_text_candidate(rel)
        && !rel.file_name().is_some_and(|name| {
            EXCLUDED_FILE_NAMES.contains(&name.to_string_lossy().to_lowercase().as_str())
        })
}

fn check_single_utf8_file(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    let rel_posix = path_to_posix(rel);
    let bytes = match fs::read(path) {
        Ok(data) => data,
        Err(err) => return Some(format!("{rel_posix}: {err}")),
    };
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text,
        Err(err) => {
            return Some(format!(
                "{rel_posix}: invalid UTF-8 at byte {} ({err})",
                err.valid_up_to()
            ));
        }
    };
    if should_check_mojibake(rel) {
        let re = mojibake_re();
        for (idx, line) in text.lines().enumerate() {
            if re.is_match(line) {
                let snippet: String = line.trim().chars().take(120).collect();
                return Some(format!(
                    "{rel_posix}:{}: likely mojibake text: {snippet}",
                    idx + 1
                ));
            }
        }
    }
    None
}

pub fn check_utf8_sources(repo: &Path) -> Result<()> {
    let root = repo.canonicalize().unwrap_or_else(|_| repo.to_path_buf());
    if !root.is_dir() {
        return Err(format!("root directory not found: {}", root.display()).into());
    }
    let mut files = Vec::new();
    if repo.join(".git").exists() {
        // Match the release inventory, including new untracked sources. Local
        // ignored workspaces may contain binary lock files and unrelated notes.
        for relative in git_ls_files_z(repo)? {
            if !is_utf8_source(Path::new(&relative)) {
                continue;
            }
            let path = root.join(&relative);
            match fs::symlink_metadata(&path) {
                Ok(meta) if meta.is_file() => {
                    if !path.canonicalize()?.starts_with(&root) {
                        return Err(format!("Source path escaped repository: {relative}").into());
                    }
                    files.push(path);
                }
                Ok(_) => {}
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(err.into()),
            }
        }
    } else {
        collect_utf8_text_files(&root, &root, &mut files);
    }
    if files.is_empty() {
        println!(
            "UTF-8 check passed: 0 text files scanned under {}",
            root.display()
        );
        return Ok(());
    }
    let mut issues = Vec::new();
    for path in &files {
        if let Some(issue) = check_single_utf8_file(&root, path) {
            issues.push(issue);
        }
    }
    if !issues.is_empty() {
        eprintln!(
            "UTF-8 check failed: {} file(s) are not valid UTF-8",
            issues.len()
        );
        for issue in &issues {
            eprintln!("  - {issue}");
        }
        return Err(format!(
            "UTF-8 check failed ({} issue(s)): {}",
            issues.len(),
            issues.join("; ")
        )
        .into());
    }
    println!("UTF-8 check passed: {} text file(s) scanned", files.len());
    Ok(())
}

// ============================================================================
// 2. Shared cross-language rules (port of scripts/check_shared_rules.py)
// ============================================================================

const APP_PATH_NAME: &str = "kaixin";
const CONFIG_FILE_NAME: &str = "kaixin.ini";
const LOG_DIR_NAME: &str = "logs";
const ENGINE_PIPE_BASE: &str = r"\\.\pipe\KaixinInput_Engine_V6";
const ENGINE_MUTEX_BASE: &str = r"Local\KaixinInput_Engine_Mutex_V6";
const FNV64_OFFSET: u64 = 1_469_598_103_934_665_603;
const FNV64_PRIME: u64 = 1_099_511_628_211;

fn strip_windows_verbatim_prefix(text: &str) -> String {
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    if let Some(rest) = text.strip_prefix(r"\\?\UNC") {
        return format!(r"\\{}", rest.trim_start_matches('\\'));
    }
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        return rest.to_owned();
    }
    if let Some(rest) = text.strip_prefix(r"\\?") {
        return rest.trim_start_matches('\\').to_owned();
    }
    text.to_owned()
}

fn stable_path_hash(text: &str) -> u64 {
    let lower = text.to_lowercase();
    let mut hash = FNV64_OFFSET;
    for unit in lower.encode_utf16() {
        hash ^= u64::from(unit);
        hash = hash.wrapping_mul(FNV64_PRIME);
    }
    hash
}

fn suffix_for_install_root(path: &str) -> String {
    format!(
        "{:016x}",
        stable_path_hash(&strip_windows_verbatim_prefix(path))
    )
}

fn pipe_name_for_suffix(app_version: &str, suffix: &str) -> String {
    if suffix.is_empty() {
        format!("{ENGINE_PIPE_BASE}_{app_version}")
    } else {
        format!("{ENGINE_PIPE_BASE}_{app_version}_{suffix}")
    }
}

fn mutex_name_for_suffix(app_version: &str, suffix: &str) -> String {
    if suffix.is_empty() {
        format!("{ENGINE_MUTEX_BASE}_{app_version}")
    } else {
        format!("{ENGINE_MUTEX_BASE}_{app_version}_{suffix}")
    }
}

pub fn check_shared_rules(repo: &Path) -> Result<()> {
    let app_version = read_utf8(&repo.join("VERSION"))?.trim().to_owned();
    let mut errors = Vec::new();
    let plain = r"C:\Program Files (x86)\kaixin";
    let verbatim = r"\\?\C:\Program Files (x86)\kaixin";
    let expected = "70489ba2d8c271ce";

    if strip_windows_verbatim_prefix(verbatim) != plain {
        errors.push("verbatim path prefix was not stripped correctly".to_owned());
    }
    for sample in [plain, verbatim] {
        let actual = suffix_for_install_root(sample);
        if actual != expected {
            errors.push(format!(
                "suffix mismatch for {sample}: got {actual}, expected {expected}"
            ));
        }
    }
    if pipe_name_for_suffix(&app_version, expected)
        != format!("{ENGINE_PIPE_BASE}_{app_version}_{expected}")
    {
        errors.push("pipe name derivation mismatch".to_owned());
    }
    if mutex_name_for_suffix(&app_version, expected)
        != format!("{ENGINE_MUTEX_BASE}_{app_version}_{expected}")
    {
        errors.push("mutex name derivation mismatch".to_owned());
    }
    if APP_PATH_NAME != "kaixin" || CONFIG_FILE_NAME != "kaixin.ini" || LOG_DIR_NAME != "logs" {
        errors.push("shared app path constants changed unexpectedly".to_owned());
    }

    if !errors.is_empty() {
        for err in &errors {
            eprintln!("ERROR: {err}");
        }
        return Err(errors.join("; ").into());
    }
    println!("shared rules check passed");
    Ok(())
}

// ============================================================================
// 3. Crate architecture boundary checks (port of scripts/check_architecture.py)
// ============================================================================

struct ParsedCrateManifest {
    lib_path: Option<String>,
    build_script: BuildScriptSpec,
    dependencies: HashSet<String>,
}

enum BuildScriptSpec {
    Default,
    Disabled,
    Custom(String),
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if in_double {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
        } else if in_single {
            if ch == '\'' {
                in_single = false;
            }
        } else {
            match ch {
                '"' => in_double = true,
                '\'' => in_single = true,
                '#' => return &line[..idx],
                _ => {}
            }
        }
    }
    line
}

fn unquote_toml_string(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        serde_json::from_str::<String>(trimmed).ok()
    } else if trimmed.len() >= 2 && trimmed.starts_with('\'') && trimmed.ends_with('\'') {
        Some(trimmed[1..trimmed.len() - 1].to_owned())
    } else {
        None
    }
}

fn parse_crate_manifest(text: &str) -> ParsedCrateManifest {
    let mut section = String::new();
    let mut lib_path = None;
    let mut build_script = BuildScriptSpec::Default;
    let mut dependencies = HashSet::new();

    for raw_line in text.lines() {
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("[[") && line.ends_with("]]") {
            section = line[2..line.len() - 2].trim().to_owned();
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_owned();
            continue;
        }
        let Some((raw_key, raw_val)) = line.split_once('=') else {
            continue;
        };
        let key = raw_key
            .trim()
            .trim_matches('"')
            .trim_matches('\'')
            .to_owned();
        let val = raw_val.trim();

        match section.as_str() {
            "lib" if key == "path" => {
                if let Some(s) = unquote_toml_string(val) {
                    lib_path = Some(s);
                }
            }
            "package" if key == "build" => {
                if val == "false" {
                    build_script = BuildScriptSpec::Disabled;
                } else if let Some(s) = unquote_toml_string(val) {
                    build_script = BuildScriptSpec::Custom(s);
                }
            }
            "dependencies" => {
                dependencies.insert(key);
            }
            other if other.ends_with(".dependencies") => {
                dependencies.insert(key);
            }
            _ => {}
        }
    }

    ParsedCrateManifest {
        lib_path,
        build_script,
        dependencies,
    }
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            collect_rs_files(&path, out)?;
        } else if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"))
        {
            out.push(path);
        }
    }
    Ok(())
}

pub fn check_architecture(repo: &Path) -> Result<()> {
    static PATH_ATTR_RE: OnceLock<Regex> = OnceLock::new();
    let path_attr_re = PATH_ATTR_RE
        .get_or_init(|| Regex::new(r#"#\[path\s*=\s*"([^"]+)"\]"#).expect("valid path attr regex"));
    let canonical_repo = repo.canonicalize().unwrap_or_else(|_| repo.to_path_buf());

    for name in ["kaixin-common", "kaixin-core"] {
        let directory = repo.join("crates").join(name).canonicalize()?;
        let manifest_text = read_utf8(&directory.join("Cargo.toml"))?;
        let manifest = parse_crate_manifest(&manifest_text);

        let mut paths = vec![manifest.lib_path.unwrap_or_else(|| "src/lib.rs".to_owned())];
        match manifest.build_script {
            BuildScriptSpec::Disabled => {}
            BuildScriptSpec::Default => {
                if directory.join("build.rs").exists() {
                    paths.push("build.rs".to_owned());
                }
            }
            BuildScriptSpec::Custom(build) => {
                if directory.join(&build).exists() {
                    paths.push(build);
                }
            }
        }

        for relative in paths {
            let target = directory
                .join(&relative)
                .canonicalize()
                .map_err(|_| format!("{name} must own its source: {relative}"))?;
            if !target.starts_with(&directory) || !target.is_file() {
                return Err(format!("{name} must own its source: {relative}").into());
            }
        }

        let forbidden: &[&str] = if name == "kaixin-common" {
            &["pinyin-ime", "kaixin-core"]
        } else {
            &["pinyin-ime"]
        };
        if forbidden
            .iter()
            .any(|dep| manifest.dependencies.contains(*dep))
        {
            return Err(format!("Invalid dependency direction in {name}").into());
        }

        let mut rs_files = Vec::new();
        collect_rs_files(&directory, &mut rs_files)?;
        for source in rs_files {
            let text = read_utf8(&source)?;
            let parent = source.parent().unwrap_or(&directory);
            for cap in path_attr_re.captures_iter(&text) {
                let relative = &cap[1];
                let resolved = parent.join(relative).canonicalize();
                let inside = resolved
                    .as_ref()
                    .is_ok_and(|target| target.starts_with(&directory));
                if !inside {
                    let display = source
                        .strip_prefix(&canonical_repo)
                        .map(path_to_posix)
                        .unwrap_or_else(|_| source.display().to_string());
                    return Err(format!("Cross-crate source include in {display}").into());
                }
            }
        }
    }

    println!("Crate source boundaries checked");
    Ok(())
}

// ============================================================================
// 4. Public privacy check (port of scripts/check_public_privacy.py)
// ============================================================================

const LOCAL_ROOT_FILES: &[&str] = &["kaixin-source-*.zip", "20??_??_??-??_??_??*"];

const PRIVATE_NAMES: &[&str] = &[
    "user_dict.sqlite",
    "user_dict.kxj",
    "clipboard_store.sqlite",
    "clipboard_store.kxj",
    "clipboard_manager_window.sqlite",
    "ocr_history.sqlite",
    "runtime_events.sqlite",
    "cedict_cache.sqlite",
    "engine_capability.",
];

const PRIVATE_PARTS: &[&str] = &[
    ".git",
    "dist",
    "target",
    "__pycache__",
    "_archived_python_legacy",
    ".agents",
    ".codex",
    ".aws",
    ".ssh",
    ".gnupg",
    ".lexicon_cache",
];

const PRIVATE_CONFIGS: &[&str] = &[
    "kaixin.ini",
    "config.private.ini",
    ".git-credentials",
    ".netrc",
    "_netrc",
    ".pypirc",
    "id_rsa",
    "id_dsa",
    "id_ecdsa",
    "id_ed25519",
];

const PRIVATE_SUFFIXES: &[&str] = &[".log", ".pfx", ".p12", ".pem", ".key", ".dmp", ".pdb"];

fn secret_patterns() -> &'static [BytesRegex] {
    static PATTERNS: OnceLock<Vec<BytesRegex>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        [
            r"(?-u)-----BEGIN [A-Z ]*PRIVATE KEY-----",
            r"(?-u)AKIA[0-9A-Z]{16}",
            r"(?-u)gh[pousr]_[A-Za-z0-9_]{20,}",
            r"(?-u)github_pat_[A-Za-z0-9_]{40,}",
            r"(?-u)sk-[A-Za-z0-9_-]{20,}",
        ]
        .into_iter()
        .map(|pat| BytesRegex::new(pat).expect("valid secret regex"))
        .collect()
    })
}

fn win_home_path_re() -> &'static BytesRegex {
    static RE: OnceLock<BytesRegex> = OnceLock::new();
    RE.get_or_init(|| {
        BytesRegex::new(r#"(?i-u)[a-z]:[\\/]+Users[\\/]+([^\\/\s"<>]+)"#)
            .expect("valid windows home path regex")
    })
}

fn unix_home_path_re() -> &'static BytesRegex {
    static RE: OnceLock<BytesRegex> = OnceLock::new();
    RE.get_or_init(|| {
        BytesRegex::new(r#"(?i-u)/(?:Users|home)/[^/\s"<>]+"#).expect("valid unix home path regex")
    })
}

fn workspace_path_re() -> &'static BytesRegex {
    static RE: OnceLock<BytesRegex> = OnceLock::new();
    RE.get_or_init(|| {
        BytesRegex::new(r"(?i-u)G:[\\/]+code1[\\/]+").expect("valid workspace path regex")
    })
}

fn has_home_path(data: &[u8]) -> bool {
    if unix_home_path_re().is_match(data) {
        return true;
    }
    for cap in win_home_path_re().captures_iter(data) {
        let user = &cap[1];
        let end = cap.get(0).map_or(data.len(), |m| m.end());
        let is_public_or_default =
            user.eq_ignore_ascii_case(b"public") || user.eq_ignore_ascii_case(b"default");
        let followed_by_sep_or_eof = end == data.len() || matches!(data[end], b'\\' | b'/');
        if !(is_public_or_default && followed_by_sep_or_eof) {
            return true;
        }
    }
    false
}

/// Simple fnmatchcase-compatible wildcard matching (`*` and `?`).
fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_pi: Option<usize> = None;
    let mut star_ti = 0usize;

    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_pi = Some(pi);
            pi += 1;
            star_ti = ti;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

pub fn privacy_violations(relative: &str, data: &[u8]) -> Vec<String> {
    let normalized = relative.replace('\\', "/");
    let raw_parts: Vec<&str> = normalized
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    let parts: Vec<String> = raw_parts.iter().map(|part| part.to_lowercase()).collect();
    let raw_name = raw_parts.last().copied().unwrap_or("");
    let name = parts.last().map(String::as_str).unwrap_or("");
    let suffix = posix_suffix(name);

    let mut reasons = Vec::new();
    if parts.len() == 1
        && LOCAL_ROOT_FILES
            .iter()
            .any(|pattern| wildcard_match(pattern, name))
    {
        reasons.push("local source backup or development transcript".to_owned());
    }
    if parts.iter().any(|part| {
        PRIVATE_PARTS.contains(&part.as_str())
            || part.starts_with(".venv")
            || part.starts_with("kaixin-diagnostics-")
    }) {
        reasons.push("private/generated directory".to_owned());
    }
    if PRIVATE_NAMES.iter().any(|prefix| name.starts_with(prefix)) {
        reasons.push("private runtime data".to_owned());
    }
    if PRIVATE_CONFIGS.contains(&name)
        || name.ends_with(".local.ini")
        || (parts.iter().any(|p| p == ".cargo")
            && (name == "credentials" || name == "credentials.toml"))
    {
        reasons.push("private configuration/credential file".to_owned());
    }
    if PRIVATE_SUFFIXES.contains(&suffix) || raw_name.starts_with(".env") {
        reasons.push("private/generated file".to_owned());
    }
    if secret_patterns()
        .iter()
        .any(|pattern| pattern.is_match(data))
    {
        reasons.push("possible credential".to_owned());
    }
    if has_home_path(data) || workspace_path_re().is_match(data) {
        reasons.push("personal absolute path".to_owned());
    }
    reasons
}

fn git_ls_files_z(repo: &Path) -> Result<Vec<String>> {
    let output = Command::new("git")
        .args([
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "-z",
        ])
        .current_dir(repo)
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "git ls-files failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    let mut paths = Vec::new();
    for entry in output.stdout.split(|&b| b == 0) {
        if entry.is_empty() {
            continue;
        }
        paths.push(String::from_utf8(entry.to_vec())?);
    }
    Ok(paths)
}

pub fn check_public_privacy(repo: &Path) -> Result<()> {
    let paths = git_ls_files_z(repo)?;
    let mut errors: Vec<(String, Vec<String>)> = Vec::new();
    for name in &paths {
        let path = repo.join(name);
        if path.is_file() {
            let data = fs::read(&path)?;
            let reasons = privacy_violations(name, &data);
            if !reasons.is_empty() {
                errors.push((name.clone(), reasons));
            }
        }
    }
    for (name, reasons) in &errors {
        println!("{name}: {}", reasons.join(", "));
    }
    println!(
        "Public privacy check: {} files, {} violation(s)",
        paths.len(),
        errors.len()
    );
    if !errors.is_empty() {
        return Err(format!("Public privacy check failed: {} violation(s)", errors.len()).into());
    }
    Ok(())
}

// ============================================================================
// 5. Open-source readiness & AI-generated frozen data verification
//    (port of scripts/check_open_source_readiness.py + verify_ai_generated_data.py)
// ============================================================================

const REQUIRED_PUBLIC_FILES: &[&str] = &[
    "LICENSE",
    "LICENSE_SCOPE.md",
    "NOTICE",
    "THIRD_PARTY_NOTICES.md",
    "CONTRIBUTING.md",
    "SECURITY.md",
    "CODE_OF_CONDUCT.md",
    "CHANGELOG.md",
    ".github/pull_request_template.md",
    ".github/ISSUE_TEMPLATE/bug_report.yml",
    "docs/licenses/OCR_MODELS.md",
    "docs/licenses/S2T_SOURCE.md",
    "docs/licenses/CORPUS_SOURCE.md",
    "docs/licenses/PROJECT_DATA.md",
    "docs/licenses/AI_DATA_PROVENANCE.md",
    "docs/licenses/AI_DATA_VERIFICATION.md",
];

const OSS_FORBIDDEN_PARTS: &[&str] = &[
    "_archived_python_legacy",
    "__pycache__",
    "build",
    "dist",
    "bin",
    "obj",
    "publish",
];

const OSS_FORBIDDEN_SUFFIXES: &[&str] = &[".pfx", ".p12", ".pem", ".key", ".dmp", ".pdb"];
const OSS_FORBIDDEN_NAMES: &[&str] = &["pinyin-ime/data/corpus.txt"];

const AI_TEXT_FILES: &[(&str, &str, usize, usize)] = &[
    (
        "data_sources/lexicon_fragments/zh-ext/china_prefecture_level_admin_333.txt",
        "cf0c9a8322b253fa7b5218134238054ca947431bc43a47d3f2a526e17fb8ed67",
        333,
        3,
    ),
    (
        "data_sources/lexicon_fragments/zh-ext/county_admin_short_names_2024.txt",
        "e370c5f6d9c3d1465852a89c2e43095407491267a6f9afbc8d9288e873a7a3cd",
        2770,
        3,
    ),
    (
        "data_sources/lexicon_fragments/zh-ext/hangzhou_metro_stations_262.txt",
        "c59fd37d8889097f7dfa46f5a0ea8ed147edafa671083f5eac5500d338d8321b",
        262,
        3,
    ),
    (
        "data_sources/lexicon_fragments/zh-ext/hangzhou_admin.txt",
        "082e70434a94ed31820657c8a673d44b801f4e5c1a9aa90add5503cf105fe463",
        300,
        3,
    ),
    (
        "data_sources/lexicon_fragments/zh-ext/hangzhou_business.txt",
        "bbf6c97ba7a70c210302521a422da5f02f70fb4e8ceacc3a653f7c1bd8864e2d",
        85,
        3,
    ),
    (
        "data_sources/lexicon_fragments/zh-ext/hangzhou_food_culture.txt",
        "52fa56b9e6f6fcb4efe447fa13d2aa319353eb68a4bd6d7882aa35a2bd9691fe",
        75,
        3,
    ),
    (
        "data_sources/lexicon_fragments/zh-ext/hangzhou_landmarks_life.txt",
        "7b1758d0ccebaf53bcfe6bf3242b8e665edd0c005695f410779e0b0e4fd589c6",
        165,
        3,
    ),
    (
        "data_sources/lexicon_fragments/zh-ext/hangzhou_local_culture.txt",
        "9244048090e2759942537d9c99fd46cb3fece27d33db709f3deaa60a9ae574f4",
        65,
        3,
    ),
    (
        "data_sources/lexicon_fragments/zh-ext/hangzhou_new_places.txt",
        "c47fc6428fdc481d8389e5c0ce0657fb46fb782aad19c08fd22e07f8ad2b7e62",
        131,
        3,
    ),
    (
        "data_sources/lexicon_fragments/zh-ext/hangzhou_public_services.txt",
        "e25892eb12a1e83bc26e0e4e888e74258db28263a68a156edfc63df67a1b5dae",
        165,
        3,
    ),
    (
        "data_sources/lexicon_fragments/zh-ext/hangzhou_transport.txt",
        "cec8680c6d790c5845559745b6e74ae7eeac99e653188ab20a16cc4e94066f85",
        445,
        3,
    ),
    (
        "data_sources/kaixin/common_phrases.tsv",
        "76ebea960afc6618592b9082a80ec96dc929db1897481b0246f6d0254aab2cb5",
        41,
        3,
    ),
    (
        "data_sources/kaixin/polyphone_corrections.tsv",
        "3eb7dfba9a6dbf79fafd37fdac78d309915013be68cf56ec10c625ed93aadcd6",
        148,
        2,
    ),
    (
        "data_sources/kaixin/pronunciation_aliases.tsv",
        "c8eddab0e56f4b730f8651f7fe51453c1cd3ecdf56045429fbb3fe19c0d50e06",
        124,
        4,
    ),
    (
        "data_sources/kaixin/core_priority_corrections.tsv",
        "0801fa27ad3943c7207ca9cb8d46a39754238ad7633db709ecd469a3e7cae765",
        38,
        2,
    ),
    (
        "data_sources/kaixin/pronunciation_exclusions.tsv",
        "e10c95ce4999b9e3d252e91f4c8c28b9ca512f88632f61b08b30e33be3de1a0f",
        19,
        4,
    ),
    (
        "data_sources/kaixin/recall_phrases.tsv",
        "55d491e7ca248924d80ec08f297807a8612b6e6dbe95f8b552cbfd7ec81195b8",
        7,
        3,
    ),
];

const AI_SQLITE_FILE: &str = "pinyin-ime/data/s2t_chars.sqlite";
const AI_SQLITE_SHA256: &str = "f09b4aa90b1569a22c49d222e7930bf98406b81a1a12c581a6b67f9e3915cc3a";

fn high_confidence_secrets() -> &'static [BytesRegex] {
    static PATTERNS: OnceLock<Vec<BytesRegex>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        [
            r"(?-u)-----BEGIN [A-Z ]*PRIVATE KEY-----",
            r"(?-u)AKIA[0-9A-Z]{16}",
            r"(?-u)gh[pousr]_[A-Za-z0-9_]{20,}",
            r"(?-u)sk-[A-Za-z0-9_-]{20,}",
        ]
        .into_iter()
        .map(|pat| BytesRegex::new(pat).expect("valid secret regex"))
        .collect()
    })
}

fn sha256_file_hex(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    io::copy(&mut file, &mut hasher)?;
    Ok(format!("{:x}", hasher.finalize()))
}

pub fn verify_ai_generated_data(repo: &Path) -> Result<()> {
    let mut errors: Vec<String> = Vec::new();
    for &(relative, expected_hash, expected_rows, columns) in AI_TEXT_FILES {
        let path = repo.join(relative);
        if !path.is_file() {
            errors.push(format!("missing frozen data file: {relative}"));
            continue;
        }
        let actual_hash = sha256_file_hex(&path)?;
        if actual_hash != expected_hash {
            errors.push(format!("SHA-256 mismatch for {relative}: {actual_hash}"));
        }
        let text = fs::read_to_string(&path)?;
        let rows: Vec<&str> = text
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .collect();
        if rows.len() != expected_rows {
            errors.push(format!("row-count mismatch for {relative}: {}", rows.len()));
        }
        let mut keys: HashSet<(&str, &str)> = HashSet::with_capacity(rows.len());
        let scoped_correction = relative == "data_sources/kaixin/polyphone_corrections.tsv";
        for (idx, row) in rows.iter().enumerate() {
            let number = idx + 1;
            let fields: Vec<&str> = row.split('\t').collect();
            if fields.len() != columns && !(scoped_correction && fields.len() == 3) {
                errors.push(format!(
                    "{relative}: data row {number} has {} columns",
                    fields.len()
                ));
                continue;
            }
            if fields.iter().any(|field| field.trim().is_empty()) {
                errors.push(format!(
                    "{relative}: data row {number} contains an empty field"
                ));
            }
            if !keys.insert((fields[0], fields[1])) {
                errors.push(format!(
                    "{relative}: duplicate term/pinyin pair at data row {number}"
                ));
            }
            if scoped_correction && fields.len() == 3 && !matches!(fields[2], "exact" | "substring")
            {
                errors.push(format!(
                    "{relative}: data row {number} has an invalid correction scope"
                ));
            }
            if columns == 3 {
                if !fields[2].parse::<i64>().is_ok_and(|w| w > 0) {
                    errors.push(format!(
                        "{relative}: data row {number} has an invalid weight"
                    ));
                }
            } else if columns == 4 {
                if !fields[2].parse::<i64>().is_ok_and(|w| w > 0) {
                    errors.push(format!(
                        "{relative}: data row {number} has an invalid weight"
                    ));
                }
                if !matches!(
                    fields[3],
                    "primary" | "alternate" | "colloquial" | "historical"
                ) {
                    errors.push(format!(
                        "{relative}: data row {number} has an invalid pronunciation label"
                    ));
                }
            }
        }
    }

    let database = repo.join(AI_SQLITE_FILE);
    if !database.is_file() {
        errors.push(format!("missing frozen data file: {AI_SQLITE_FILE}"));
    } else {
        let bytes = fs::read(&database)?;
        if !bytes.starts_with(b"SQLite format 3\0") {
            errors.push(format!("SQLite header check failed: {AI_SQLITE_FILE}"));
        }
        let actual_hash = format!("{:x}", Sha256::digest(&bytes));
        if actual_hash != AI_SQLITE_SHA256 {
            errors.push(format!(
                "SHA-256 mismatch for {AI_SQLITE_FILE}: {actual_hash}"
            ));
        }
    }

    if !errors.is_empty() {
        for err in &errors {
            eprintln!("error: {err}");
        }
        return Err(format!(
            "AI-assisted data verification failed with {} error(s):\n{}",
            errors.len(),
            errors.join("\n")
        )
        .into());
    }
    println!(
        "AI-assisted data verification passed: {} files",
        AI_TEXT_FILES.len() + 1
    );
    Ok(())
}

fn contains_forbidden_directory(relative: &str) -> bool {
    let parts: Vec<String> = relative
        .replace('\\', "/")
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .map(str::to_lowercase)
        .collect();
    for (index, part) in parts.iter().enumerate() {
        if !OSS_FORBIDDEN_PARTS.contains(&part.as_str()) {
            continue;
        }
        if part == "bin"
            && index == 2
            && parts[0] == "pinyin-ime"
            && parts[1] == "src"
            && parts[2] == "bin"
        {
            continue;
        }
        return true;
    }
    false
}

fn license_status_value(path: &Path) -> Result<Option<String>> {
    let text = read_utf8(path)?;
    for line in text.lines() {
        if line
            .as_bytes()
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"status:"))
        {
            return Ok(Some(line[7..].trim().to_lowercase()));
        }
    }
    Ok(None)
}

pub fn check_open_source_readiness(repo: &Path, release_mode: bool) -> Result<()> {
    let mut errors: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    if release_mode {
        if let Err(err) = verify_ai_generated_data(repo) {
            errors.push(format!("AI-assisted data verification failed:\n{err}"));
        }
    }

    for relative in REQUIRED_PUBLIC_FILES {
        if !repo.join(relative).is_file() {
            errors.push(format!(
                "missing required public-repository file: {relative}"
            ));
        }
    }

    let cargo_toml = read_utf8(&repo.join("pinyin-ime/Cargo.toml"))?;
    for field in [r#"license = "Apache-2.0""#, "rust-version =", "readme ="] {
        if !cargo_toml.contains(field) {
            errors.push(format!("Cargo.toml is missing package metadata: {field}"));
        }
    }

    if release_mode {
        let licenses_dir = repo.join("docs/licenses");
        if licenses_dir.is_dir() {
            let mut records: Vec<PathBuf> = fs::read_dir(&licenses_dir)?
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_file()
                        && p.extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
                })
                .collect();
            records.sort();
            for record in records {
                let status = license_status_value(&record)?;
                let rel = record
                    .strip_prefix(repo)
                    .map(path_to_posix)
                    .unwrap_or_else(|_| record.display().to_string());
                let name = record
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if status.as_deref() == Some("blocked") {
                    errors.push(format!("release-blocking license record: {rel}"));
                } else if name != "README.md" && status.as_deref() != Some("verified") {
                    errors.push(format!("license record has no verified status: {rel}"));
                }
            }
        }
    }

    let inside_git = Command::new("git")
        .args(["rev-parse", "--is-inside-work-tree"])
        .current_dir(repo)
        .output()
        .is_ok_and(|out| out.status.success());

    if !inside_git {
        warnings.push("not an initialized Git worktree; tracked-file checks were skipped".into());
    } else {
        let tracked = git_ls_files_z(repo)?;
        for posix in tracked {
            if OSS_FORBIDDEN_NAMES.contains(&posix.as_str()) {
                errors.push(format!("unverified generated data is tracked: {posix}"));
            }
            if contains_forbidden_directory(&posix) {
                errors.push(format!("build/private directory is tracked: {posix}"));
            }
            let lower_name = posix.rsplit('/').next().unwrap_or("").to_lowercase();
            if OSS_FORBIDDEN_SUFFIXES.contains(&posix_suffix(&lower_name)) {
                errors.push(format!("private or generated file is tracked: {posix}"));
            }
            if posix
                .split('/')
                .next()
                .is_some_and(|first| first.starts_with("kaixin-diagnostics-"))
            {
                errors.push(format!("diagnostic export is tracked: {posix}"));
            }
            let absolute = repo.join(&posix);
            if let Ok(meta) = fs::metadata(&absolute) {
                if meta.is_file() {
                    if meta.len() > 20 * 1024 * 1024 {
                        errors.push(format!("tracked file exceeds 20 MiB: {posix}"));
                    }
                    if meta.len() <= 5 * 1024 * 1024 {
                        let data = fs::read(&absolute)?;
                        if high_confidence_secrets()
                            .iter()
                            .any(|pattern| pattern.is_match(&data))
                        {
                            errors.push(format!(
                                "possible high-confidence secret in tracked file: {posix}"
                            ));
                        }
                    }
                }
            }
        }
    }

    for warning in &warnings {
        println!("warning: {warning}");
    }
    for error in &errors {
        eprintln!("error: {error}");
    }
    if !errors.is_empty() {
        return Err(format!(
            "open-source readiness failed with {} error(s)",
            errors.len()
        )
        .into());
    }
    println!("open-source repository structure checks passed");
    Ok(())
}

// ============================================================================
// 6. Release toolchain check (port of scripts/check_release_toolchain.py)
// ============================================================================

pub fn check_release_toolchain(repo: &Path) -> Result<()> {
    let raw = read_utf8(&repo.join("release-toolchain.json"))?;
    let expected: OrderedMap<String> = serde_json::from_str(&raw)?;
    let rustc_expected = expected
        .iter()
        .find(|(k, _)| k == "rustc")
        .map(|(_, v)| v.as_str())
        .ok_or("release-toolchain.json missing rustc version")?;

    for (tool, version) in expected.iter() {
        let output = Command::new(tool).arg("--version").output()?;
        if !output.status.success() {
            return Err(format!(
                "{tool} --version failed ({}): {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            )
            .into());
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let actual = stdout
            .split_whitespace()
            .nth(1)
            .ok_or_else(|| format!("unexpected {tool} --version output: {}", stdout.trim()))?;
        if actual != version {
            return Err(format!(
                "Release requires {tool} {version}, found {actual}; install/select Rust {rustc_expected} before building"
            )
            .into());
        }
    }

    let workflow = read_utf8(&repo.join(".github/workflows/public-repository.yml"))?;
    if !workflow.contains(&format!("dtolnay/rust-toolchain@{rustc_expected}")) {
        return Err("CI toolchain differs from release-toolchain.json".into());
    }
    Ok(())
}

// ============================================================================
// 7. Installer source & release source encoding checks
//    (port of scripts/check_installer_sources.ps1 + Assert-ReleaseSourceEncoding)
// ============================================================================

fn validate_assembly_manifest_xml(text: &str) -> Result<()> {
    let mut stack: Vec<String> = Vec::new();
    let mut root_element: Option<String> = None;
    let bytes = text.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let Some(rel_end) = text[i..].find('>') else {
            return Err("Unclosed XML tag in manifest".into());
        };
        let end = i + rel_end;
        let inner = text[i + 1..end].trim();
        if inner.starts_with('?') && inner.ends_with('?') {
            // XML processing instruction (e.g., <?xml ... ?>)
        } else if inner.starts_with("!--") {
            let Some(comment_rel) = text[i..].find("-->") else {
                return Err("Unclosed XML comment in manifest".into());
            };
            i += comment_rel + 3;
            continue;
        } else if let Some(closing) = inner.strip_prefix('/') {
            let tag = closing.trim();
            match stack.pop() {
                Some(open) if open == tag => {}
                Some(open) => {
                    return Err(format!(
                        "Mismatched XML closing tag </{tag}> for <{open}> in manifest"
                    )
                    .into());
                }
                None => {
                    return Err(format!("Unexpected XML closing tag </{tag}> in manifest").into());
                }
            }
        } else {
            let self_closing = inner.ends_with('/');
            let body = inner.trim_end_matches('/').trim();
            let tag = body
                .split_whitespace()
                .next()
                .ok_or("Empty XML tag in manifest")?;
            if root_element.is_none() {
                root_element = Some(tag.to_owned());
            }
            if !self_closing {
                stack.push(tag.to_owned());
            }
        }
        i = end + 1;
    }

    if !stack.is_empty() {
        return Err(format!("Unclosed XML element(s) in manifest: {}", stack.join(", ")).into());
    }
    if root_element.as_deref() != Some("assembly") {
        return Err("Manifest root XML element must be <assembly>".into());
    }
    if !text.contains("<assembly") || !text.contains("</assembly>") {
        return Err("Manifest must contain <assembly> and </assembly>".into());
    }
    Ok(())
}

fn assert_path_contains(path: &Path, needle: &str) -> Result<()> {
    let text = read_utf8(path)?;
    if !text.contains(needle) {
        return Err(format!(
            "Source {} does not contain required text: {needle}",
            path.display()
        )
        .into());
    }
    Ok(())
}

pub fn check_installer_sources(repo: &Path) -> Result<()> {
    let installer = repo.join("tsf-tip/installer");
    if !installer.is_dir() {
        return Err(format!("Missing installer directory: {}", installer.display()).into());
    }

    for entry in fs::read_dir(&installer)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_file()
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("ps1"))
        {
            let _ = read_utf8(&path)?;
        }
    }

    let required = [
        "restart_stale_hosts.ps1",
        "export_diagnostics.ps1",
        "kaixin.iss",
        "kaixin-user.iss",
        "kaixin-payload.iss",
        "kaixin-common-code.iss",
        "srf_ime_desktop.exe.manifest",
    ];
    for name in required {
        if !installer.join(name).is_file() {
            return Err(format!("Missing installer source: {name}").into());
        }
    }

    let native_setup_sources = [
        "pinyin-ime/src/bin/srf_ime_setup.rs",
        "pinyin-ime/src/bin/srf_ime_setup/config_migrate.rs",
        "pinyin-ime/src/bin/srf_ime_setup/manifest.rs",
        "pinyin-ime/src/bin/srf_ime_setup/win_acl.rs",
        "pinyin-ime/src/bin/srf_ime_setup/win_system.rs",
    ];
    for rel in native_setup_sources {
        if !repo.join(rel).is_file() {
            return Err(format!("Missing native setup source: {rel}").into());
        }
    }

    let win_system = repo.join("pinyin-ime/src/bin/srf_ime_setup/win_system.rs");
    for needle in [
        "restore_microsoft_pinyin",
        "InputMethodOverride",
        "RunOnce",
        "remove_tip_from_loaded_user_registry",
    ] {
        assert_path_contains(&win_system, needle)?;
    }

    let iss_path = installer.join("kaixin.iss");
    for needle in [
        "PrivilegesRequired=admin",
        "ArchitecturesAllowed=x64os",
        "RemoveCurrentUserData()",
        "srf_ime_setup.exe",
    ] {
        assert_path_contains(&iss_path, needle)?;
    }

    let manifest_text = read_utf8(&installer.join("srf_ime_desktop.exe.manifest"))?;
    validate_assembly_manifest_xml(&manifest_text)?;

    println!("Installer source check passed");
    Ok(())
}

const RELEASE_SOURCE_EXTENSIONS: &[&str] = &[
    ".rs", ".cpp", ".h", ".hpp", ".ipp", ".ps1", ".json", ".toml", ".yml", ".yaml", ".iss", ".md",
];

pub fn check_release_source_encoding(repo: &Path) -> Result<()> {
    let canonical_repo = repo.canonicalize()?;
    let mut unique = BTreeSet::new();
    for rel in git_ls_files_z(repo)? {
        if !rel.is_empty() && !wildcard_match("kaixin-source-*.zip", &rel) {
            unique.insert(rel);
        }
    }

    for relative in unique {
        let path = repo.join(&relative);
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        let resolved = path.canonicalize()?;
        if !resolved.starts_with(&canonical_repo) {
            return Err(format!("Source path escaped repository: {relative}").into());
        }
        let lower_name = relative.rsplit('/').next().unwrap_or("").to_lowercase();
        let suffix = posix_suffix(&lower_name);
        if RELEASE_SOURCE_EXTENSIONS.contains(&suffix) {
            let bytes = fs::read(&resolved)?;
            if std::str::from_utf8(&bytes).is_err() {
                return Err(format!("Invalid UTF-8 source: {relative}").into());
            }
        }
    }
    Ok(())
}

// ============================================================================
// 8. Package manifest validation (port of scripts/check_package_manifest.py)
// ============================================================================

const PACKAGE_HASH_MANIFEST: &str = "package_manifest.sha256";
const COMPONENT_MANIFEST: &str = "component_manifest.ini";
const PACKAGE_REQUIRED_FILES: &[&str] = &[
    "srf_ime_setup.exe",
    "srf_ime_engine.exe",
    "srf_ime_desktop.exe",
    "current_runtime_payload.txt",
    "model-data/manifest.sha256",
    PACKAGE_HASH_MANIFEST,
    COMPONENT_MANIFEST,
    "build-manifest.json",
];
const RAPIDOCR_DIR: &str = "RapidOCRLite";
const RAPIDOCR_DLL_NAME: &str = "rapidocrlite.dll";
const RAPIDOCR_REQUIRED_MODELS: &[&str] = &[
    "PP-OCRv6_det_medium.onnx",
    "PP-OCRv6_det_small.onnx",
    "PP-OCRv6_rec_medium.onnx",
    "PP-OCRv6_rec_small.onnx",
    "ppocrv6_dict.txt",
];

fn manifest_relative_path(root: &Path, canonical_root: &Path, rel: &str) -> Result<PathBuf> {
    if rel.contains('\\') || rel.starts_with('/') {
        return Err(format!("unsafe package manifest path: {rel}").into());
    }
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.is_empty()
        || parts
            .iter()
            .any(|part| part.is_empty() || *part == ".." || part.contains(':'))
    {
        return Err(format!("unsafe package manifest path: {rel}").into());
    }
    let mut joined = root.to_path_buf();
    for part in parts {
        joined.push(part);
    }
    let resolved = joined.canonicalize().unwrap_or_else(|_| joined.clone());
    if resolved.exists() && !resolved.starts_with(canonical_root) {
        return Err(format!("package manifest path escapes staged package root: {rel}").into());
    }
    Ok(resolved)
}

fn collect_all_entries(root: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let mut entries: Vec<PathBuf> = fs::read_dir(root)?.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        out.push(path.clone());
        let meta = fs::symlink_metadata(&path)?;
        if !meta.file_type().is_symlink() && meta.is_dir() {
            collect_all_entries(&path, out)?;
        }
    }
    Ok(())
}

fn validate_package_hash_manifest(package: &Path, errors: &mut Vec<String>) {
    static LINE_RE: OnceLock<Regex> = OnceLock::new();
    let line_re = LINE_RE
        .get_or_init(|| Regex::new(r"^([0-9a-fA-F]{64}) \*(.+)$").expect("valid manifest regex"));

    let manifest_path = package.join(PACKAGE_HASH_MANIFEST);
    if !manifest_path.is_file() {
        return;
    }
    let canonical_root = match package.canonicalize() {
        Ok(p) => p,
        Err(err) => {
            errors.push(format!("cannot resolve package root: {err}"));
            return;
        }
    };
    let canonical_manifest = manifest_path
        .canonicalize()
        .unwrap_or_else(|_| manifest_path.clone());

    let text = match read_utf8(&manifest_path) {
        Ok(t) => t,
        Err(err) => {
            errors.push(format!("invalid {PACKAGE_HASH_MANIFEST}: {err}"));
            return;
        }
    };

    let mut listed: HashSet<String> = HashSet::new();
    let mut verified = 0usize;
    for (idx, line) in text.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some(cap) = line_re.captures(trimmed) else {
            errors.push(format!(
                "{PACKAGE_HASH_MANIFEST}:{line_no}: invalid line: {trimmed}"
            ));
            continue;
        };
        let expected = cap[1].to_lowercase();
        let rel = &cap[2];
        let target = match manifest_relative_path(package, &canonical_root, rel) {
            Ok(path) => path,
            Err(err) => {
                errors.push(err.to_string());
                continue;
            }
        };
        if !target.is_file() {
            errors.push(format!(
                "{PACKAGE_HASH_MANIFEST}:{line_no}: missing file: {rel}"
            ));
            continue;
        }
        match sha256_file_hex(&target) {
            Ok(actual) if actual == expected => {}
            Ok(_) => {
                errors.push(format!(
                    "{PACKAGE_HASH_MANIFEST}:{line_no}: SHA-256 mismatch: {rel}"
                ));
                continue;
            }
            Err(err) => {
                errors.push(format!(
                    "{PACKAGE_HASH_MANIFEST}:{line_no}: read error for {rel}: {err}"
                ));
                continue;
            }
        }
        if let Ok(rel_canon) = target.strip_prefix(&canonical_root) {
            listed.insert(path_to_posix(rel_canon).to_lowercase());
            verified += 1;
        }
    }

    if verified == 0 {
        errors.push(format!(
            "{PACKAGE_HASH_MANIFEST} contains no verified entries"
        ));
    }

    let manifest_key = canonical_manifest
        .strip_prefix(&canonical_root)
        .map(|p| path_to_posix(p).to_lowercase())
        .unwrap_or_else(|_| PACKAGE_HASH_MANIFEST.to_lowercase());

    let mut all_entries = Vec::new();
    if collect_all_entries(&canonical_root, &mut all_entries).is_ok() {
        let mut actual_files: BTreeSet<String> = BTreeSet::new();
        for entry in all_entries {
            if entry.is_file() && entry != canonical_manifest {
                if let Ok(rel) = entry.strip_prefix(&canonical_root) {
                    actual_files.insert(path_to_posix(rel).to_lowercase());
                }
            }
        }
        let missing: Vec<String> = actual_files
            .into_iter()
            .filter(|f| !listed.contains(f))
            .collect();
        if !missing.is_empty() {
            let preview = missing
                .iter()
                .take(10)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            let suffix = if missing.len() <= 10 {
                String::new()
            } else {
                format!(", ... +{} more", missing.len() - 10)
            };
            errors.push(format!(
                "{PACKAGE_HASH_MANIFEST} does not cover staged files: {preview}{suffix}"
            ));
        }
    }

    if listed.contains(&manifest_key) {
        errors.push(format!("{PACKAGE_HASH_MANIFEST} must not hash itself"));
    }
}

fn validate_rapidocr_layout(package: &Path, include_ocr: bool) -> Vec<String> {
    let mut errors = Vec::new();
    let root = package.join(RAPIDOCR_DIR);
    let meta = fs::symlink_metadata(&root);
    if !include_ocr {
        if meta.is_ok() {
            errors.push(format!("IME-only package must not include {RAPIDOCR_DIR}"));
        }
        return errors;
    }
    let Ok(meta) = meta else {
        return vec![format!(
            "missing or invalid staged OCR directory: {RAPIDOCR_DIR}"
        )];
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return vec![format!(
            "missing or invalid staged OCR directory: {RAPIDOCR_DIR}"
        )];
    }

    let mut required: BTreeSet<String> = [
        "LICENSE".to_owned(),
        "README.md".to_owned(),
        "README-CN.md".to_owned(),
        RAPIDOCR_DLL_NAME.to_owned(),
    ]
    .into_iter()
    .collect();
    for model in RAPIDOCR_REQUIRED_MODELS {
        required.insert(format!("models/{model}"));
    }
    let mut allowed = required.clone();
    allowed.insert("windows-utf8.patch".to_owned());
    allowed.insert("models/PP-OCRv6_det_int8.onnx".to_owned());

    let mut entries = Vec::new();
    if let Err(err) = collect_all_entries(&root, &mut entries) {
        errors.push(format!("failed scanning {RAPIDOCR_DIR}: {err}"));
        return errors;
    }

    let mut seen: HashSet<String> = HashSet::new();
    for path in entries {
        let Ok(rel_path) = path.strip_prefix(&root) else {
            continue;
        };
        let relative = path_to_posix(rel_path);
        let Ok(entry_meta) = fs::symlink_metadata(&path) else {
            errors.push(format!(
                "unexpected staged OCR entry: {RAPIDOCR_DIR}/{relative}"
            ));
            continue;
        };
        if !entry_meta.file_type().is_symlink() && entry_meta.is_dir() && relative == "models" {
            continue;
        }
        if !entry_meta.file_type().is_symlink()
            && entry_meta.is_file()
            && allowed.contains(&relative)
        {
            if entry_meta.len() == 0 {
                errors.push(format!("empty staged OCR file: {RAPIDOCR_DIR}/{relative}"));
            }
            seen.insert(relative);
        } else {
            errors.push(format!(
                "unexpected staged OCR entry: {RAPIDOCR_DIR}/{relative}"
            ));
        }
    }

    for name in required {
        if !seen.contains(&name) {
            errors.push(format!("missing staged OCR file: {RAPIDOCR_DIR}/{name}"));
        }
    }
    errors
}

fn validate_slim_package_layout(package: &Path, errors: &mut Vec<String>) {
    for name in [
        "LICENSE",
        "LICENSE_SCOPE.md",
        "NOTICE",
        "THIRD_PARTY_NOTICES.md",
    ] {
        let path = package.join(name);
        let ok = fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() > 0);
        if !ok {
            errors.push(format!("missing staged project license/notice: {name}"));
        }
    }

    for relative in ["srf_ime_translate.exe", "models/translate"] {
        if package.join(relative).exists() {
            errors.push(format!(
                "removed translation runtime is still packaged: {relative}"
            ));
        }
    }

    errors.extend(validate_rapidocr_layout(
        package,
        package.join(RAPIDOCR_DIR).is_dir(),
    ));
}

fn parse_ini_sections(text: &str) -> HashMap<String, HashMap<String, String>> {
    let mut sections: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut current_section = String::new();
    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            current_section = trimmed[1..trimmed.len() - 1].trim().to_lowercase();
            sections.entry(current_section.clone()).or_default();
            continue;
        }
        if let Some((key, value)) = trimmed.split_once('=').or_else(|| trimmed.split_once(':')) {
            sections
                .entry(current_section.clone())
                .or_default()
                .insert(key.trim().to_lowercase(), value.trim().to_owned());
        }
    }
    sections
}

fn validate_component_manifest(package: &Path, errors: &mut Vec<String>) {
    let package_manifest = package.join(PACKAGE_HASH_MANIFEST);
    let component_manifest = package.join(COMPONENT_MANIFEST);
    if !package_manifest.is_file() || !component_manifest.is_file() {
        return;
    }
    let package_text = match read_utf8(&package_manifest) {
        Ok(t) => t,
        Err(_) => return,
    };
    let package_lines: Vec<&str> = package_text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();

    let component_text = match read_utf8(&component_manifest) {
        Ok(t) => t,
        Err(err) => {
            errors.push(format!("invalid {COMPONENT_MANIFEST}: {err}"));
            return;
        }
    };
    let sections = parse_ini_sections(&component_text);

    const COMPONENT_PREFIXES: &[(&str, &str)] = &[("rapidocr_payload", "RapidOCRLite/")];

    for &(name, prefix) in COMPONENT_PREFIXES {
        let prefix_lower = prefix.to_lowercase();
        let matching: Vec<&str> = package_lines
            .iter()
            .copied()
            .filter(|line| {
                line.split_once(" *")
                    .is_some_and(|(_, rel)| rel.to_lowercase().starts_with(&prefix_lower))
            })
            .collect();
        let expected = if matching.is_empty() {
            "absent".to_owned()
        } else {
            let mut payload = matching.join("\n");
            payload.push('\n');
            format!("{:x}", Sha256::digest(payload.as_bytes()))
        };
        let actual = sections
            .get("components")
            .and_then(|sec| sec.get(name))
            .map(|v| v.trim().to_lowercase())
            .unwrap_or_default();
        if actual != expected {
            let actual_display = if actual.is_empty() {
                "(missing)"
            } else {
                actual.as_str()
            };
            errors.push(format!(
                "{COMPONENT_MANIFEST} component '{name}' mismatch: expected={expected} actual={actual_display}"
            ));
        }
    }
}

pub fn check_package_manifests(repo: &Path) -> Result<()> {
    let dist = repo.join("dist");
    let package_names = [
        "kaixin-package",
        "kaixin-package-ime",
        "kaixin-package-ocr",
        "kaixin-package-full",
    ];
    let packages: Vec<PathBuf> = package_names
        .iter()
        .map(|name| dist.join(name))
        .filter(|path| path.exists())
        .collect();

    if packages.is_empty() {
        println!("Package manifest check skipped: no staged package directories found");
        return Ok(());
    }

    let mut errors: Vec<String> = Vec::new();
    for package in &packages {
        let package_label = package
            .strip_prefix(repo)
            .map(path_to_posix)
            .unwrap_or_else(|_| package.display().to_string());

        for name in PACKAGE_REQUIRED_FILES {
            if !package.join(name).is_file() {
                errors.push(format!(
                    "{package_label}: missing staged package file: {name}"
                ));
            }
        }

        let before = errors.len();
        validate_package_hash_manifest(package, &mut errors);
        validate_slim_package_layout(package, &mut errors);
        validate_component_manifest(package, &mut errors);
        for err in &mut errors[before..] {
            *err = format!("{package_label}: {err}");
        }

        let manifest_path = package.join("build-manifest.json");
        if manifest_path.is_file() {
            match read_utf8(&manifest_path).and_then(|raw| Ok(serde_json::from_str::<Value>(&raw)?))
            {
                Ok(manifest) => {
                    for key in ["profile", "artifacts", "runtime_payload"] {
                        if manifest.get(key).is_none() {
                            errors.push(format!(
                                "{package_label}: build-manifest.json missing key: {key}"
                            ));
                        }
                    }
                }
                Err(err) => {
                    errors.push(format!(
                        "{package_label}: invalid build-manifest.json: {err}"
                    ));
                }
            }
        }

        let payload_manifest = package.join("current_runtime_payload.txt");
        if payload_manifest.is_file() {
            match fs::read(&payload_manifest) {
                Ok(bytes) if bytes.is_ascii() => {
                    let rel = String::from_utf8_lossy(&bytes).trim().to_owned();
                    let canonical_pkg = package.canonicalize().unwrap_or_else(|_| package.clone());
                    let payload = package.join(&rel);
                    let resolved_payload =
                        payload.canonicalize().unwrap_or_else(|_| payload.clone());
                    if !resolved_payload.starts_with(&canonical_pkg) {
                        errors.push(format!(
                            "{package_label}: runtime payload escapes staged package root"
                        ));
                    }
                    if !resolved_payload.join("x64/srf_tsf_tip.dll").is_file() {
                        errors.push(format!(
                            "{package_label}: runtime payload missing x64/srf_tsf_tip.dll"
                        ));
                    }
                    if !resolved_payload.join("x86/srf_tsf_tip.dll").is_file() {
                        errors.push(format!(
                            "{package_label}: runtime payload missing x86/srf_tsf_tip.dll"
                        ));
                    }
                }
                Ok(_) => {
                    errors.push(format!(
                        "{package_label}: current_runtime_payload.txt is not valid ASCII"
                    ));
                }
                Err(err) => {
                    errors.push(format!(
                        "{package_label}: failed to read current_runtime_payload.txt: {err}"
                    ));
                }
            }
        }
    }

    if !errors.is_empty() {
        for err in &errors {
            eprintln!("ERROR: {err}");
        }
        return Err(format!("Package manifest check failed ({} error(s))", errors.len()).into());
    }
    let names = packages
        .iter()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect::<Vec<_>>()
        .join(", ");
    println!("Package manifest check passed: {names}");
    Ok(())
}

// ============================================================================
// 9. Skin validation & runtime log collection (port of scripts/build_extras.py)
// ============================================================================

const THEME_REQUIRED_KEYS: &[&str] = &[
    "name",
    "window_bg",
    "header_bg",
    "text",
    "selected_bg",
    "selected_text",
];

const THEME_COLOR_KEYS: &[&str] = &[
    "window_bg",
    "window_bg_to",
    "header_bg",
    "header_bg_to",
    "border",
    "divider",
    "item_bg",
    "item_border",
    "hover_bg",
    "hover_border",
    "selected_bg",
    "selected_border",
    "pressed_bg",
    "pressed_border",
    "text",
    "muted_text",
    "selected_text",
    "selected_muted_text",
    "badge_bg",
    "badge_border",
    "badge_text",
    "chip_bg",
    "chip_border",
    "chip_text",
    "chip_active_bg",
    "chip_active_border",
    "chip_active_text",
    "selected_outline",
];

const THEME_CONTRAST_CHECKS: &[(&str, &str, Option<&str>, f64)] = &[
    ("text", "item_bg", Some("window_bg"), 4.2),
    ("muted_text", "item_bg", Some("window_bg"), 3.2),
    ("selected_text", "selected_bg", None, 4.2),
    ("selected_muted_text", "selected_bg", None, 3.2),
    ("badge_text", "badge_bg", None, 3.6),
    ("chip_text", "chip_bg", None, 3.6),
    ("chip_active_text", "chip_active_bg", None, 4.2),
];

const THEME_NUMERIC_RANGES: &[(&str, f64, f64, &str, &str)] = &[
    ("selected_accent_width", 0.0, 8.0, "0", "8"),
    ("selected_ring_opacity", 0.0, 1.0, "0.0", "1.0"),
    ("border_opacity", 0.0, 1.0, "0.0", "1.0"),
    ("divider_opacity", 0.0, 1.0, "0.0", "1.0"),
    ("shadow_opacity", 0.0, 1.0, "0.0", "1.0"),
    ("shadow_size", 0.0, 24.0, "0", "24"),
    ("font_weight", 300.0, 700.0, "300", "700"),
    ("selected_font_weight", 400.0, 800.0, "400", "800"),
    ("label_font_weight", 400.0, 800.0, "400", "800"),
    ("chip_font_weight", 350.0, 700.0, "350", "700"),
    ("show_animation_ms", 0.0, 240.0, "0", "240"),
    ("selection_animation_ms", 0.0, 240.0, "0", "240"),
    ("hover_animation_ms", 0.0, 240.0, "0", "240"),
    ("press_animation_ms", 0.0, 240.0, "0", "240"),
    ("page_animation_ms", 0.0, 240.0, "0", "240"),
];

fn parse_theme_color(value: Option<&Value>) -> Option<(u8, u8, u8)> {
    let text = value?.as_str()?.trim();
    let hex = text.strip_prefix('#').unwrap_or(text);
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some((r, g, b))
}

fn relative_luminance((r, g, b): (u8, u8, u8)) -> f64 {
    fn channel(v: u8) -> f64 {
        let s = f64::from(v) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
}

fn contrast_ratio(a: (u8, u8, u8), b: (u8, u8, u8)) -> f64 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

fn validate_theme_json(path: &Path) -> Result<Vec<String>> {
    let parent_name = path
        .parent()
        .and_then(Path::file_name)
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let theme_name = format!("{parent_name}/{file_name}");

    let raw = fs::read_to_string(path)
        .map_err(|err| format!("Could not read theme file: {} ({err})", path.display()))?;
    let data: Value = serde_json::from_str(&raw)
        .map_err(|err| format!("Could not read theme file: {} ({err})", path.display()))?;
    let Some(map) = data.as_object() else {
        return Err(format!("Theme root must be a JSON object: {}", path.display()).into());
    };

    let mut warnings = Vec::new();
    let missing: Vec<&str> = THEME_REQUIRED_KEYS
        .iter()
        .copied()
        .filter(|key| !map.contains_key(*key))
        .collect();
    if !missing.is_empty() {
        warnings.push(format!(
            "{theme_name}: missing required keys: {}",
            missing.join(", ")
        ));
    }

    for &key in THEME_COLOR_KEYS {
        if let Some(val) = map.get(key) {
            if !val.is_null() && parse_theme_color(Some(val)).is_none() {
                warnings.push(format!(
                    "{theme_name}: field {key} is not a valid color (#RRGGBB expected)"
                ));
            }
        }
    }

    for &(fg_key, bg_key, bg_fallback, min_ratio) in THEME_CONTRAST_CHECKS {
        let fg = parse_theme_color(map.get(fg_key));
        let bg = parse_theme_color(map.get(bg_key))
            .or_else(|| bg_fallback.and_then(|fb| parse_theme_color(map.get(fb))));
        if let (Some(fg), Some(bg)) = (fg, bg) {
            let ratio = contrast_ratio(fg, bg);
            if ratio < min_ratio {
                warnings.push(format!(
                    "{theme_name}: {fg_key} on {bg_key} contrast is {ratio:.2}:1 (recommended >= {min_ratio:.1}:1)"
                ));
            }
        }
    }

    for key in ["shadow_enabled", "animations_enabled"] {
        if let Some(val) = map.get(key) {
            if !val.is_boolean() {
                warnings.push(format!("{theme_name}: {key} should be boolean"));
            }
        }
    }

    for &(key, lo, hi, lo_label, hi_label) in THEME_NUMERIC_RANGES {
        if let Some(val) = map.get(key) {
            let valid = val.as_f64().is_some_and(|num| num >= lo && num <= hi);
            if !valid {
                warnings.push(format!(
                    "{theme_name}: {key} should be numeric in range {lo_label}..{hi_label}"
                ));
            }
        }
    }

    if let Some(val) = map.get("selected_indicator") {
        let valid = val
            .as_str()
            .is_some_and(|s| matches!(s, "left_bar" | "bottom_bar" | "outline" | "none"));
        if !valid {
            warnings.push(format!(
                "{theme_name}: selected_indicator should be left_bar, bottom_bar, outline, or none"
            ));
        }
    }

    Ok(warnings)
}

pub fn check_skins(repo: &Path) -> Result<()> {
    let skins_root = repo.join("skins");
    if !skins_root.is_dir() {
        return Err(format!("skins directory not found: {}", skins_root.display()).into());
    }
    let mut theme_files = Vec::new();
    for entry in fs::read_dir(&skins_root)? {
        let entry = entry?;
        let candidate = entry.path().join("theme.json");
        if candidate.is_file() {
            theme_files.push(candidate);
        }
    }
    theme_files.sort_by(|a, b| {
        path_to_posix(a)
            .to_lowercase()
            .cmp(&path_to_posix(b).to_lowercase())
    });
    if theme_files.is_empty() {
        return Err(format!("no skin theme.json found: {}", skins_root.display()).into());
    }

    let mut warnings = Vec::new();
    for theme in &theme_files {
        warnings.extend(validate_theme_json(theme)?);
    }
    println!("Skin validation passed: {} themes", theme_files.len());
    for warning in warnings {
        println!("Skin warning: {warning}");
    }
    Ok(())
}

fn known_runtime_logs() -> Vec<String> {
    let current = ["tsf.log", "engine.log", "tray.log", "clipboard.log"];
    let mut logs: Vec<String> = current.iter().map(|s| (*s).to_owned()).collect();
    for name in current {
        let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
        logs.push(format!("{stem}.previous.log"));
        for index in 2..=5 {
            logs.push(format!("{stem}.previous.{index}.log"));
        }
    }
    for extra in [
        "compatibility.log",
        "install_user.log",
        "install_machine.log",
        "install_language_list.log",
        "uninstall_user.log",
        "uninstall_machine.log",
        "register.log",
        "tip_registration.log",
        "tip_registration_user.log",
    ] {
        logs.push(extra.to_owned());
    }
    logs
}

fn runtime_log_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(local_app_data) = env::var("LOCALAPPDATA") {
        if !local_app_data.is_empty() {
            let base = PathBuf::from(local_app_data);
            roots.push(base.join("kaixin").join("logs"));
            roots.push(base.join("kaixin"));
        }
    }
    if let Ok(program_data) = env::var("PROGRAMDATA") {
        if !program_data.is_empty() {
            roots.push(PathBuf::from(program_data).join("kaixin"));
        }
    }
    let mut unique = Vec::new();
    let mut seen = HashSet::new();
    for root in roots {
        let key = root.to_string_lossy().to_lowercase();
        if seen.insert(key) {
            unique.push(root);
        }
    }
    unique
}

fn sanitize_label_component(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_underscore = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '-') {
            out.push(ch);
            prev_underscore = false;
        } else if !prev_underscore {
            out.push('_');
            prev_underscore = true;
        }
    }
    if out.is_empty() {
        "root".to_owned()
    } else {
        out
    }
}

pub fn collect_logs(repo: &Path) -> Result<()> {
    let dest_root = repo.join("dist/runtime-logs");
    let known = known_runtime_logs();
    let mut copied = 0usize;
    let mut used_labels: HashSet<String> = HashSet::new();

    for source_root in runtime_log_roots() {
        if !source_root.is_dir() {
            continue;
        }
        let leaf = source_root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "logs".to_owned());
        let label = if used_labels.contains(&leaf.to_lowercase()) {
            let parent_name = source_root
                .parent()
                .and_then(Path::file_name)
                .map(|n| sanitize_label_component(&n.to_string_lossy()))
                .unwrap_or_else(|| "root".to_owned());
            format!("{parent_name}-{leaf}")
        } else {
            leaf
        };
        used_labels.insert(label.to_lowercase());
        let source_dest_root = dest_root.join(&label);
        fs::create_dir_all(&source_dest_root)?;

        for name in &known {
            let src = source_root.join(name);
            if !src.is_file() {
                continue;
            }
            fs::copy(&src, source_dest_root.join(name))?;
            copied += 1;
        }
    }

    println!("Collected {copied} runtime logs in {}", dest_root.display());
    Ok(())
}

// ============================================================================
// Shared path helpers
// ============================================================================

fn path_to_posix(path: &Path) -> String {
    let mut parts = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Normal(s) => parts.push(s.to_string_lossy().into_owned()),
            Component::CurDir => parts.push(".".to_owned()),
            Component::ParentDir => parts.push("..".to_owned()),
            Component::Prefix(p) => parts.push(p.as_os_str().to_string_lossy().into_owned()),
            Component::RootDir => {}
        }
    }
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_scan_includes_sources_and_skips_gradle_cache_locks() {
        assert!(is_utf8_source(Path::new("Cargo.lock")));
        assert!(is_utf8_source(Path::new("文档/输入法.md")));
        assert!(!is_utf8_source(Path::new(
            "android/.gradle/cache/file.lock"
        )));
    }

    #[test]
    fn privacy_detects_secrets_paths_and_private_files() {
        // Construct sensitive samples dynamically so this source file never triggers privacy checks.
        let fake_aws = [b"AKIA".as_slice(), b"1234567890ABCDEF"].concat();
        assert!(privacy_violations("src/config.rs", &fake_aws)
            .iter()
            .any(|r| r == "possible credential"));

        let fake_key = [b"-----BEGIN RSA ".as_slice(), b"PRIVATE KEY-----"].concat();
        assert!(privacy_violations("notes.txt", &fake_key)
            .iter()
            .any(|r| r == "possible credential"));

        let fake_home = ["C:", "Users", "alice", "Documents"].join("\\");
        assert!(privacy_violations("docs/a.md", fake_home.as_bytes())
            .iter()
            .any(|r| r == "personal absolute path"));

        let public_home = ["C:", "Users", "Public", "Documents"].join("\\");
        assert!(privacy_violations("docs/a.md", public_home.as_bytes()).is_empty());

        let default_home = ["C:", "Users", "Default"].join("\\");
        assert!(privacy_violations("docs/a.md", default_home.as_bytes()).is_empty());

        let workspace = ["G:", "code1", "project"].join("\\");
        assert!(privacy_violations("docs/a.md", workspace.as_bytes())
            .iter()
            .any(|r| r == "personal absolute path"));

        assert!(privacy_violations("kaixin-source-2026.1201.1200.zip", b"")
            .iter()
            .any(|r| r == "local source backup or development transcript"));
        assert!(privacy_violations("dist/out.txt", b"")
            .iter()
            .any(|r| r == "private/generated directory"));
        assert!(privacy_violations("kaixin.ini", b"")
            .iter()
            .any(|r| r == "private configuration/credential file"));
        assert!(privacy_violations("debug.log", b"")
            .iter()
            .any(|r| r == "private/generated file"));
        assert!(privacy_violations(".env.local", b"")
            .iter()
            .any(|r| r == "private/generated file"));
        assert!(privacy_violations("src/main.rs", b"fn main() {}").is_empty());
    }

    #[test]
    fn mojibake_regex_detects_corrupted_text_and_allows_clean_utf8() {
        let bad_fragment = "hello \u{5bee}\u{20ac} world";
        let bad_prefix = "\u{7f02}\u{4e2d}\u{6587}";
        let replacement = "bad \u{fffd} char";
        assert!(mojibake_re().is_match(bad_fragment));
        assert!(mojibake_re().is_match(bad_prefix));
        assert!(mojibake_re().is_match(replacement));
        assert!(!mojibake_re().is_match("fn main() { println!(\"hello world\"); }"));
    }

    #[test]
    fn wcag_contrast_ratio_matches_standard_values() {
        let bw = contrast_ratio((0, 0, 0), (255, 255, 255));
        assert!((bw - 21.0).abs() < 1e-6);
        let same = contrast_ratio((120, 120, 120), (120, 120, 120));
        assert!((same - 1.0).abs() < 1e-6);
        assert_eq!(
            parse_theme_color(Some(&Value::String("#1a2B3c".into()))),
            Some((0x1a, 0x2b, 0x3c))
        );
        assert_eq!(
            parse_theme_color(Some(&Value::String("not-a-color".into()))),
            None
        );
    }

    #[test]
    fn shared_rules_hash_and_verbatim_prefix_match_spec() {
        let plain = r"C:\Program Files (x86)\kaixin";
        let verbatim = r"\\?\C:\Program Files (x86)\kaixin";
        assert_eq!(strip_windows_verbatim_prefix(verbatim), plain);
        assert_eq!(
            strip_windows_verbatim_prefix(r"\\?\UNC\server\share\dir"),
            r"\\server\share\dir"
        );
        assert_eq!(suffix_for_install_root(plain), "70489ba2d8c271ce");
        assert_eq!(suffix_for_install_root(verbatim), "70489ba2d8c271ce");
    }

    #[test]
    fn known_runtime_logs_matches_expected_entries() {
        let logs = known_runtime_logs();
        assert_eq!(logs.len(), 33);
        assert!(logs.contains(&"tsf.log".to_owned()));
        assert!(logs.contains(&"engine.previous.5.log".to_owned()));
        assert!(logs.contains(&"tip_registration_user.log".to_owned()));
    }
}
