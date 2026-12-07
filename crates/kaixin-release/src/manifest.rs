use regex::Regex;
use serde::Deserialize;
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::tools;
use crate::{read_utf8, Result};

const PACKAGE_MANIFEST_NAME: &str = "package_manifest.sha256";
const COMPONENT_MANIFEST_NAME: &str = "component_manifest.ini";
const RAPIDOCR_PREFIX: &str = "RapidOCRLite/";

#[derive(Deserialize)]
struct TrimPolicy {
    directories: Vec<String>,
    file_globs: Vec<String>,
}

pub fn trim_package_developer_assets(repo: &Path, stage_root: &Path) -> Result<()> {
    let policy_path = repo.join("shared/package_trim.json");
    let policy_text = read_utf8(&policy_path)?;
    let policy: TrimPolicy = serde_json::from_str(&policy_text).map_err(|err| {
        format!(
            "Invalid package trim policy ({}): {err}",
            policy_path.display()
        )
    })?;

    if policy.directories.is_empty() && policy.file_globs.is_empty() {
        return Ok(());
    }

    let dist_dir = repo.join("dist");
    let stage_abs = tools::ensure_within(&dist_dir, stage_root)
        .map_err(|_| format!("Unsafe package trim stage: {}", stage_root.display()))?;
    if !stage_abs.exists() || tools::is_reparse_point(&stage_abs)? {
        return Err(format!("Unsafe package trim stage: {}", stage_root.display()).into());
    }

    for relative in &policy.directories {
        let target = assert_package_trim_path(&stage_abs, relative)?;
        if !target.is_dir() {
            continue;
        }
        assert_no_reparse_descendants(&target)?;
        fs::remove_dir_all(&target)?;
    }

    for pattern in &policy.file_globs {
        let sanitized: String = pattern
            .chars()
            .map(|ch| match ch {
                '*' | '?' | '[' | ']' => '_',
                other => other,
            })
            .collect();
        let _ = assert_package_trim_path(&stage_abs, &sanitized)?;

        let matched = expand_glob_files(&stage_abs, pattern)?;
        for file_path in matched {
            let rel = file_path
                .strip_prefix(&stage_abs)
                .map_err(|_| format!("Package trim path escapes stage: {}", file_path.display()))?;
            let rel_str = rel.to_string_lossy();
            let target = assert_package_trim_path(&stage_abs, &rel_str)?;
            if target.is_file() {
                fs::remove_file(&target)?;
            }
        }
    }

    Ok(())
}

pub fn write_stage_manifests(stage_root: &Path) -> Result<()> {
    let stage_abs = tools::normalize_path(stage_root)?;
    let component_path = stage_abs.join(COMPONENT_MANIFEST_NAME);
    let manifest_path = stage_abs.join(PACKAGE_MANIFEST_NAME);

    if component_path.is_file() {
        fs::remove_file(&component_path)?;
    }

    let manifest_key = tools::path_key(&manifest_path);
    let mut files = Vec::new();
    collect_all_files(&stage_abs, &manifest_key, &mut files)?;
    files.sort_by(|a, b| {
        tools::path_key(a)
            .cmp(&tools::path_key(b))
            .then_with(|| a.cmp(b))
    });

    let mut manifest_lines = Vec::with_capacity(files.len());
    for file in &files {
        let rel = file
            .strip_prefix(&stage_abs)
            .map_err(|_| format!("File escaped stage root: {}", file.display()))?;
        let rel_forward = rel
            .to_str()
            .ok_or_else(|| format!("Non-UTF-8 staged file path: {}", file.display()))?
            .replace('\\', "/");
        let hash = tools::sha256_file_hex(file)?;
        manifest_lines.push(format!("{hash} *{rel_forward}"));
    }

    let mut manifest_body = String::new();
    for line in &manifest_lines {
        manifest_body.push_str(line);
        manifest_body.push_str("\r\n");
    }
    fs::write(&manifest_path, manifest_body.as_bytes())?;

    let matching_ocr_lines: Vec<&str> = manifest_lines
        .iter()
        .map(String::as_str)
        .filter(|line| {
            !line.trim().is_empty()
                && !line.starts_with('#')
                && line.find(" *").is_some_and(|idx| {
                    let rel = &line[idx + 2..];
                    rel.len() >= RAPIDOCR_PREFIX.len()
                        && rel[..RAPIDOCR_PREFIX.len()].eq_ignore_ascii_case(RAPIDOCR_PREFIX)
                })
        })
        .collect();

    let rapidocr_payload = if matching_ocr_lines.is_empty() {
        "absent".to_owned()
    } else {
        let mut joined = matching_ocr_lines.join("\n");
        joined.push('\n');
        tools::sha256_bytes_hex(joined.as_bytes())
    };

    let component_body = format!("[components]\r\nrapidocr_payload={rapidocr_payload}\r\n");
    fs::write(&component_path, component_body.as_bytes())?;

    let component_hash = tools::sha256_file_hex(&component_path)?;
    let component_line = format!("{component_hash} *{COMPONENT_MANIFEST_NAME}\r\n");
    let mut manifest_file = OpenOptions::new().append(true).open(&manifest_path)?;
    manifest_file.write_all(component_line.as_bytes())?;
    manifest_file.flush()?;

    Ok(())
}

pub fn assert_stage_manifests(stage_root: &Path) -> Result<()> {
    let stage_abs = tools::normalize_path(stage_root)?;
    let manifest_path = stage_abs.join(PACKAGE_MANIFEST_NAME);
    let manifest_key = tools::path_key(&manifest_path);

    let raw = fs::read(&manifest_path)
        .map_err(|err| format!("Failed to read {}: {err}", manifest_path.display()))?;
    if raw.starts_with(b"\xef\xbb\xbf") {
        return Err(format!(
            "Package manifest must be UTF-8 without BOM: {}",
            manifest_path.display()
        )
        .into());
    }
    let content = std::str::from_utf8(&raw)
        .map_err(|err| format!("Invalid UTF-8 in {}: {err}", manifest_path.display()))?;

    let line_re = Regex::new(r"^([0-9a-fA-F]{64}) \*([^\\:]+)$")?;
    let mut listed = HashSet::new();

    for line in content.lines() {
        let caps = line_re
            .captures(line)
            .ok_or_else(|| format!("Invalid package manifest line: {line}"))?;
        let expected_hash = &caps[1];
        let relative = &caps[2];
        if relative.split('/').any(|part| part == "..") {
            return Err(format!("Unsafe package entry: {relative}").into());
        }
        let candidate = tools::ensure_within(&stage_abs, &stage_abs.join(relative))
            .map_err(|_| format!("Invalid or duplicate package entry: {relative}"))?;
        let key = tools::path_key(&candidate);
        if key == manifest_key || !listed.insert(key) {
            return Err(format!("Invalid or duplicate package entry: {relative}").into());
        }
        if !candidate.is_file() {
            return Err(format!("Missing package entry: {relative}").into());
        }
        let actual_hash = tools::sha256_file_hex(&candidate)?;
        if !actual_hash.eq_ignore_ascii_case(expected_hash) {
            return Err(format!("Package hash mismatch: {relative}").into());
        }
    }

    let mut actual_files = Vec::new();
    collect_all_files(&stage_abs, &manifest_key, &mut actual_files)?;
    if listed.is_empty()
        || listed.len() != actual_files.len()
        || actual_files
            .iter()
            .any(|file| !listed.contains(&tools::path_key(file)))
    {
        return Err(format!(
            "Package manifest coverage mismatch: {}",
            stage_root.display()
        )
        .into());
    }

    println!("Verified {} package hashes", listed.len());
    Ok(())
}

pub fn read_rapidocr_component_hash(stage_root: &Path) -> Result<String> {
    let component_path = stage_root.join(COMPONENT_MANIFEST_NAME);
    let text = read_utf8(&component_path)?;
    let re = Regex::new(r"(?m)^rapidocr_payload=(absent|[a-f0-9]{64})\r?$")?;
    let caps = re
        .captures(&text)
        .ok_or_else(|| format!("Invalid OCR component manifest: {}", stage_root.display()))?;
    Ok(caps[1].to_owned())
}

fn collect_all_files(current: &Path, exclude_key: &str, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(current)? {
        let path = entry?.path();
        let meta = fs::symlink_metadata(&path)?;
        if meta.is_dir() && !tools::is_reparse_point(&path)? {
            collect_all_files(&path, exclude_key, out)?;
        } else if meta.is_file() && tools::path_key(&path) != exclude_key {
            out.push(path);
        }
    }
    Ok(())
}

fn assert_package_trim_path(root_abs: &Path, relative: &str) -> Result<PathBuf> {
    if relative.is_empty()
        || Path::new(relative).is_absolute()
        || relative.starts_with('/')
        || relative.starts_with('\\')
        || relative.contains(':')
        || relative.split(['/', '\\']).any(|part| part == "..")
    {
        return Err(format!("Unsafe package trim path: {relative}").into());
    }
    let full = tools::ensure_within(root_abs, &root_abs.join(relative))
        .map_err(|_| format!("Package trim path escapes stage: {relative}"))?;

    let mut cur = full.as_path();
    while tools::is_strictly_within(root_abs, cur) {
        if fs::symlink_metadata(cur).is_ok() && tools::is_reparse_point(cur)? {
            return Err(format!("Reparse point in package trim path: {}", cur.display()).into());
        }
        match cur.parent() {
            Some(parent) => cur = parent,
            None => break,
        }
    }
    Ok(full)
}

fn assert_no_reparse_descendants(dir: &Path) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if tools::is_reparse_point(&path)? {
            return Err(
                format!("Reparse point in package trim directory: {}", dir.display()).into(),
            );
        }
        if fs::symlink_metadata(&path)?.is_dir() {
            assert_no_reparse_descendants(&path)?;
        }
    }
    Ok(())
}

fn expand_glob_files(root_abs: &Path, pattern: &str) -> Result<Vec<PathBuf>> {
    let segments: Vec<&str> = pattern
        .split(['/', '\\'])
        .filter(|segment| !segment.is_empty())
        .collect();
    if segments.is_empty() {
        return Ok(Vec::new());
    }
    let mut results = Vec::new();
    expand_glob_step(root_abs, &segments, &mut results)?;
    Ok(results)
}

fn expand_glob_step(dir: &Path, segments: &[&str], out: &mut Vec<PathBuf>) -> Result<()> {
    let Some((&first, rest)) = segments.split_first() else {
        return Ok(());
    };
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return Ok(()),
    };
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if !wildcard_match(first, &name_str) {
            continue;
        }
        let path = entry.path();
        if tools::is_reparse_point(&path)? {
            return Err(format!("Reparse point in package trim path: {}", path.display()).into());
        }
        let meta = fs::symlink_metadata(&path)?;
        if rest.is_empty() {
            if meta.is_file() {
                out.push(path);
            }
        } else if meta.is_dir() {
            expand_glob_step(&path, rest, out)?;
        }
    }
    Ok(())
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    let pat: Vec<char> = if cfg!(windows) {
        pattern.to_lowercase().chars().collect()
    } else {
        pattern.chars().collect()
    };
    let txt: Vec<char> = if cfg!(windows) {
        text.to_lowercase().chars().collect()
    } else {
        text.chars().collect()
    };
    wildcard_match_chars(&pat, &txt)
}

fn wildcard_match_chars(pat: &[char], txt: &[char]) -> bool {
    match (pat.first(), txt.first()) {
        (None, None) => true,
        (Some('*'), _) => {
            wildcard_match_chars(&pat[1..], txt)
                || (!txt.is_empty() && wildcard_match_chars(pat, &txt[1..]))
        }
        (Some('?'), Some(_)) => wildcard_match_chars(&pat[1..], &txt[1..]),
        (Some('['), Some(&ch)) => {
            if let Some(close_rel) = pat[1..].iter().position(|&c| c == ']') {
                let class = &pat[1..1 + close_rel];
                let rest_pat = &pat[2 + close_rel..];
                if char_in_class(ch, class) {
                    wildcard_match_chars(rest_pat, &txt[1..])
                } else {
                    false
                }
            } else {
                ch == '[' && wildcard_match_chars(&pat[1..], &txt[1..])
            }
        }
        (Some(&p), Some(&t)) if p == t => wildcard_match_chars(&pat[1..], &txt[1..]),
        _ => false,
    }
}

fn char_in_class(ch: char, class: &[char]) -> bool {
    let (negate, body) = match class.first() {
        Some('!') | Some('^') => (true, &class[1..]),
        _ => (false, class),
    };
    let mut matched = false;
    let mut idx = 0;
    while idx < body.len() {
        if idx + 2 < body.len() && body[idx + 1] == '-' {
            if ch >= body[idx] && ch <= body[idx + 2] {
                matched = true;
                break;
            }
            idx += 3;
        } else {
            if ch == body[idx] {
                matched = true;
                break;
            }
            idx += 1;
        }
    }
    if negate {
        !matched
    } else {
        matched
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn make_temp_dir(label: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kaixin-manifest-test-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn write_assert_tamper_and_rapidocr_absent() {
        let stage = make_temp_dir("ime");
        fs::write(stage.join("VERSION"), "2026.1203.1200\n").unwrap();
        fs::create_dir_all(stage.join("lexicon")).unwrap();
        fs::write(stage.join("lexicon/lexicon.pack"), b"pack-bytes").unwrap();

        write_stage_manifests(&stage).unwrap();
        assert_stage_manifests(&stage).unwrap();
        assert_eq!(read_rapidocr_component_hash(&stage).unwrap(), "absent");

        // Verify no BOM and CRLF endings.
        let raw_manifest = fs::read(stage.join(PACKAGE_MANIFEST_NAME)).unwrap();
        assert!(!raw_manifest.starts_with(b"\xef\xbb\xbf"));
        assert!(String::from_utf8(raw_manifest).unwrap().contains("\r\n"));

        // Tamper with a file -> hash mismatch must fail.
        fs::write(stage.join("lexicon/lexicon.pack"), b"tampered").unwrap();
        assert!(assert_stage_manifests(&stage).is_err());

        // Restore and add an unlisted file -> coverage mismatch must fail.
        fs::write(stage.join("lexicon/lexicon.pack"), b"pack-bytes").unwrap();
        assert_stage_manifests(&stage).unwrap();
        fs::write(stage.join("extra.txt"), b"unlisted").unwrap();
        assert!(assert_stage_manifests(&stage).is_err());

        let _ = fs::remove_dir_all(&stage);
    }

    #[test]
    fn rapidocr_payload_hash_matches_spec() {
        let stage = make_temp_dir("ocr");
        fs::write(stage.join("VERSION"), "2026.1203.1200\n").unwrap();
        fs::create_dir_all(stage.join("RapidOCRLite/models")).unwrap();
        fs::write(stage.join("RapidOCRLite/rapidocrlite.dll"), b"dll-content").unwrap();
        fs::write(stage.join("RapidOCRLite/models/a.onnx"), b"model-content").unwrap();

        write_stage_manifests(&stage).unwrap();
        assert_stage_manifests(&stage).unwrap();

        let h_model = tools::sha256_bytes_hex(b"model-content");
        let h_dll = tools::sha256_bytes_hex(b"dll-content");
        // Sorted by path: RapidOCRLite/models/a.onnx comes before RapidOCRLite/rapidocrlite.dll.
        let expected_input = format!(
            "{h_model} *RapidOCRLite/models/a.onnx\n{h_dll} *RapidOCRLite/rapidocrlite.dll\n"
        );
        let expected_hash = tools::sha256_bytes_hex(expected_input.as_bytes());
        assert_eq!(read_rapidocr_component_hash(&stage).unwrap(), expected_hash);

        let _ = fs::remove_dir_all(&stage);
    }

    #[test]
    fn trim_developer_assets_removes_matching_dirs_and_globs() {
        let repo = make_temp_dir("trim");
        let shared = repo.join("shared");
        let stage = repo.join("dist/kaixin-package-ime");
        fs::create_dir_all(&shared).unwrap();
        fs::create_dir_all(stage.join("debug-tools")).unwrap();
        fs::create_dir_all(stage.join("sub")).unwrap();
        fs::write(stage.join("debug-tools/helper.txt"), b"tmp").unwrap();
        fs::write(stage.join("app.pdb"), b"pdb").unwrap();
        fs::write(stage.join("sub/keep.txt"), b"keep").unwrap();
        fs::write(stage.join("sub/drop.pdb"), b"pdb2").unwrap();

        fs::write(
            shared.join("package_trim.json"),
            r#"{"directories":["debug-tools"],"file_globs":["*.pdb","sub/*.pdb"]}"#,
        )
        .unwrap();

        trim_package_developer_assets(&repo, &stage).unwrap();
        assert!(!stage.join("debug-tools").exists());
        assert!(!stage.join("app.pdb").exists());
        assert!(!stage.join("sub/drop.pdb").exists());
        assert!(stage.join("sub/keep.txt").is_file());

        // Traversal inside policy must fail.
        fs::write(
            shared.join("package_trim.json"),
            r#"{"directories":["../outside"],"file_globs":[]}"#,
        )
        .unwrap();
        assert!(trim_package_developer_assets(&repo, &stage).is_err());

        let _ = fs::remove_dir_all(&repo);
    }
}
