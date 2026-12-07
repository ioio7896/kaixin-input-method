use chrono::{DateTime, Datelike, FixedOffset, Timelike, Utc};
use regex::Regex;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::{read_utf8, Result};

const PACKAGE_MANIFESTS: &[&str] = &["pinyin-ime/Cargo.toml", "crates/kaixin-core/Cargo.toml"];
const LOCK_FILES: &[&str] = &["Cargo.lock", "pinyin-ime/Cargo.lock"];

fn semver_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)$").expect("valid semver regex")
    })
}

fn manifest_version_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?m)^version = "[^"\n]+"$"#).expect("valid manifest regex"))
}

fn lock_version_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?m)(^name = "(?:pinyin-ime|kaixin-core)"\nversion = ")[^"\n]+(")$"#)
            .expect("valid lockfile regex")
    })
}

fn readme_version_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"当前版本为 \*\*[^*]+\*\*").expect("valid readme version regex"))
}

fn timestamp_version_for(now: DateTime<Utc>) -> String {
    let shanghai = FixedOffset::east_opt(8 * 3600).expect("UTC+8 offset is valid");
    let local = now.with_timezone(&shanghai);
    let mmdd = local.month() * 100 + local.day();
    let hhmm = local.hour() * 100 + local.minute();
    format!("{}.{mmdd}.{hhmm}", local.year())
}

pub fn timestamp_version_now() -> String {
    timestamp_version_for(Utc::now())
}

fn extract_package_version(toml_text: &str) -> Option<String> {
    let mut in_package = false;
    for raw_line in toml_text.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_package = line == "[package]";
            continue;
        }
        if in_package {
            if let Some((key, val)) = line.split_once('=') {
                if key.trim() == "version" {
                    let val = val.trim();
                    if val.len() >= 2 && val.starts_with('"') && val.ends_with('"') {
                        return Some(val[1..val.len() - 1].to_owned());
                    }
                }
            }
        }
    }
    None
}

fn extract_lock_package_versions(lock_text: &str) -> Vec<(String, String)> {
    let mut packages = Vec::new();
    let mut in_package = false;
    let mut current_name: Option<String> = None;
    let mut current_version: Option<String> = None;

    let flush = |name: &mut Option<String>,
                 version: &mut Option<String>,
                 out: &mut Vec<(String, String)>| {
        if let (Some(n), Some(v)) = (name.take(), version.take()) {
            out.push((n, v));
        }
    };

    for raw_line in lock_text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[[package]]" {
            flush(&mut current_name, &mut current_version, &mut packages);
            in_package = true;
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            flush(&mut current_name, &mut current_version, &mut packages);
            in_package = false;
            continue;
        }
        if in_package {
            if let Some((key, val)) = line.split_once('=') {
                let key = key.trim();
                let val = val.trim();
                if val.len() >= 2 && val.starts_with('"') && val.ends_with('"') {
                    let unquoted = val[1..val.len() - 1].to_owned();
                    if key == "name" {
                        current_name = Some(unquoted);
                    } else if key == "version" {
                        current_version = Some(unquoted);
                    }
                }
            }
        }
    }
    flush(&mut current_name, &mut current_version, &mut packages);
    packages
}

pub fn check_version_consistency(repo: &Path) -> Result<()> {
    let version = read_utf8(&repo.join("VERSION"))?.trim().to_owned();
    let mut errors = Vec::new();

    if !semver_re().is_match(&version) {
        errors.push(format!("Invalid numeric SemVer: {version}"));
    }

    for relative in PACKAGE_MANIFESTS {
        let text = read_utf8(&repo.join(relative))?;
        let found = extract_package_version(&text);
        if found.as_deref() != Some(version.as_str()) {
            errors.push(format!("{relative} does not match VERSION={version}"));
        }
    }

    for relative in LOCK_FILES {
        let path = repo.join(relative);
        if !path.is_file() {
            continue;
        }
        let text = read_utf8(&path)?;
        for (name, pkg_version) in extract_lock_package_versions(&text) {
            if matches!(name.as_str(), "pinyin-ime" | "kaixin-core") && pkg_version != version {
                errors.push(format!(
                    "{relative}: {name} does not match VERSION={version}"
                ));
            }
        }
    }

    let readme = read_utf8(&repo.join("README.md"))?;
    if !readme.contains(&format!("当前版本为 **{version}**")) {
        errors.push("README.md does not match VERSION".to_owned());
    }

    if !errors.is_empty() {
        return Err(errors.join("\n").into());
    }
    Ok(())
}

pub fn set_release_version(repo: &Path, new_version: &str) -> Result<()> {
    if !semver_re().is_match(new_version) {
        return Err(format!("Invalid numeric SemVer: {new_version}").into());
    }

    let mut updates: Vec<(PathBuf, String)> = Vec::with_capacity(6);

    for relative in PACKAGE_MANIFESTS {
        let path = repo.join(relative);
        let text = read_utf8(&path)?.replace("\r\n", "\n");
        let count = manifest_version_re().find_iter(&text).count();
        if count != 1 {
            return Err(
                format!("Expected 1 package version field in {relative}, found {count}").into(),
            );
        }
        let updated = manifest_version_re()
            .replace(&text, format!(r#"version = "{new_version}""#))
            .into_owned();
        updates.push((path, updated));
    }

    for relative in LOCK_FILES {
        let path = repo.join(relative);
        let text = read_utf8(&path)?.replace("\r\n", "\n");
        let count = lock_version_re().find_iter(&text).count();
        if count != 2 {
            return Err(format!(
                "Expected 2 application version fields in {relative}, found {count}"
            )
            .into());
        }
        let replacement = format!("${{1}}{new_version}${{2}}");
        let updated = lock_version_re()
            .replace_all(&text, replacement.as_str())
            .into_owned();
        updates.push((path, updated));
    }

    let readme_path = repo.join("README.md");
    let readme_text = read_utf8(&readme_path)?.replace("\r\n", "\n");
    let readme_count = readme_version_re().find_iter(&readme_text).count();
    if readme_count != 1 {
        return Err(format!("Expected 1 README version marker, found {readme_count}").into());
    }
    let updated_readme = readme_version_re()
        .replace(&readme_text, format!("当前版本为 **{new_version}**"))
        .into_owned();
    updates.push((readme_path, updated_readme));
    updates.push((repo.join("VERSION"), format!("{new_version}\n")));

    for (path, content) in updates {
        fs::write(path, content.as_bytes())?;
    }

    check_version_consistency(repo)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_repo(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "kaixin-version-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(dir.join("pinyin-ime")).unwrap();
        fs::create_dir_all(dir.join("crates/kaixin-core")).unwrap();
        dir
    }

    fn seed_repo(dir: &Path, ver: &str) {
        fs::write(dir.join("VERSION"), format!("{ver}\n")).unwrap();
        fs::write(
            dir.join("pinyin-ime/Cargo.toml"),
            format!("[package]\nname = \"pinyin-ime\"\nversion = \"{ver}\"\nedition = \"2021\"\n"),
        )
        .unwrap();
        fs::write(
            dir.join("crates/kaixin-core/Cargo.toml"),
            format!("[package]\nname = \"kaixin-core\"\nversion = \"{ver}\"\nedition = \"2021\"\n"),
        )
        .unwrap();
        let lock = format!(
            "version = 4\n\n[[package]]\nname = \"kaixin-core\"\nversion = \"{ver}\"\n\n[[package]]\nname = \"pinyin-ime\"\nversion = \"{ver}\"\n"
        );
        fs::write(dir.join("Cargo.lock"), &lock).unwrap();
        fs::write(dir.join("pinyin-ime/Cargo.lock"), &lock).unwrap();
        fs::write(
            dir.join("README.md"),
            format!("# 开心输入法\n\n当前版本为 **{ver}**，目标平台为 64 位 Windows。\n"),
        )
        .unwrap();
    }

    #[test]
    fn timestamp_version_strips_leading_zeros_in_shanghai_tz() {
        // 2026-01-05 16:07:00 UTC == 2026-01-06 00:07:00 Asia/Shanghai
        let utc = Utc.with_ymd_and_hms(2026, 1, 5, 16, 7, 0).unwrap();
        assert_eq!(timestamp_version_for(utc), "2026.106.7");

        // 2026-12-03 04:16:00 UTC == 2026-12-03 12:16:00 Asia/Shanghai
        let utc2 = Utc.with_ymd_and_hms(2026, 12, 3, 4, 16, 0).unwrap();
        assert_eq!(timestamp_version_for(utc2), "2026.1203.1216");
    }

    #[test]
    fn set_and_check_version_consistency_updates_all_six_files() {
        let dir = temp_repo("roundtrip");
        seed_repo(&dir, "2026.1201.2259");

        check_version_consistency(&dir).expect("seeded repo should be consistent");
        set_release_version(&dir, "2026.1203.1230").expect("version update should succeed");
        check_version_consistency(&dir).expect("updated repo should be consistent");

        assert_eq!(
            fs::read_to_string(dir.join("VERSION")).unwrap(),
            "2026.1203.1230\n"
        );
        assert!(fs::read_to_string(dir.join("README.md"))
            .unwrap()
            .contains("当前版本为 **2026.1203.1230**"));

        // Introduce drift in Cargo.lock and confirm check fails.
        let drifted = fs::read_to_string(dir.join("Cargo.lock"))
            .unwrap()
            .replacen("2026.1203.1230", "2026.1201.0", 1);
        fs::write(dir.join("Cargo.lock"), drifted).unwrap();
        assert!(check_version_consistency(&dir).is_err());

        // Invalid SemVer must be rejected.
        assert!(set_release_version(&dir, "2026.01.02").is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}
