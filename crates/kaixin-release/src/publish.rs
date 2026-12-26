use regex::Regex;
use serde::Serialize;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::manifest;
use crate::options::Variant;
use crate::tools::{self, SigningConfig};
use crate::validation;
use crate::zip_util;
use crate::{read_utf8, Result};

const INNO_TIMEOUT_SECS: u64 = 1800;

#[derive(Serialize)]
struct InstallerRecord {
    name: String,
    bytes: u64,
    sha256: String,
}

#[derive(Serialize)]
struct ReleaseReport<'a> {
    version: &'a str,
    verification: &'a str,
    installers: Vec<InstallerRecord>,
    source_backup: String,
}

pub fn build_native_tsf(repo: &Path, profile: &str, verify: bool) -> Result<()> {
    let cmake = tools::find_cmake()?;
    let test_setting = if verify { "ON" } else { "OFF" };
    let source = repo.join("tsf-tip");

    for (arch, dir_name) in [("x64", "build-package"), ("Win32", "build-package-x86")] {
        let build = source.join(dir_name);
        let config_args = vec![
            OsString::from("-S"),
            source.as_os_str().to_os_string(),
            OsString::from("-B"),
            build.as_os_str().to_os_string(),
            OsString::from("-A"),
            OsString::from(arch),
            OsString::from(format!("-DBUILD_TESTING={test_setting}")),
        ];
        tools::run_command_checked(&cmake, &config_args, repo, None)?;

        let build_args = vec![
            OsString::from("--build"),
            build.as_os_str().to_os_string(),
            OsString::from("--config"),
            OsString::from(profile),
            OsString::from("--parallel"),
            OsString::from("1"),
            OsString::from("--"),
            OsString::from("/nodeReuse:false"),
        ];
        tools::run_command_checked(&cmake, &build_args, repo, None)?;

        if verify {
            let ctest = tools::find_ctest(&cmake)?;
            let test_args = vec![
                OsString::from("--test-dir"),
                build.as_os_str().to_os_string(),
                OsString::from("-C"),
                OsString::from(profile),
                OsString::from("--output-on-failure"),
            ];
            tools::run_command_checked(&ctest, &test_args, repo, None)?;
        }
    }
    Ok(())
}

pub fn get_release_source_paths(repo: &Path) -> Result<Vec<(String, PathBuf)>> {
    let git_name = if cfg!(windows) { "git.exe" } else { "git" };
    let git = tools::find_tool(git_name, &[])?;
    let args: Vec<OsString> = [
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
    ]
    .into_iter()
    .map(OsString::from)
    .collect();

    let raw = tools::run_capture_checked(
        &git,
        &args,
        repo,
        None,
        None,
        Duration::from_secs(120),
        None,
    )?;

    let relative_names: BTreeSet<&str> = raw
        .split('\0')
        .filter(|name| !name.is_empty() && !is_source_backup_name(name))
        .collect();

    let mut entries = Vec::with_capacity(relative_names.len());
    for relative in relative_names {
        let full = tools::ensure_within(repo, &repo.join(relative))
            .map_err(|_| format!("Source path escaped repository: {relative}"))?;
        let Ok(meta) = fs::symlink_metadata(&full) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        if tools::is_reparse_point(&full)? {
            continue;
        }
        entries.push((relative.replace('\\', "/"), full));
    }

    Ok(entries)
}

pub fn publish_release(
    repo: &Path,
    work: &Path,
    version: &str,
    stamp: &str,
    verification: &str,
    signing: &SigningConfig,
    variants: &[Variant],
) -> Result<()> {
    let mut installers = Vec::new();
    let mut records = Vec::new();
    for &variant in variants {
        let installer = compile_administrator_installer(repo, work, version, stamp, variant)?;
        tools::sign_file(signing, &installer)?;
        records.push(InstallerRecord {
            name: tools::leaf_name(&installer),
            bytes: fs::metadata(&installer)?.len(),
            sha256: tools::sha256_file_hex(&installer)?,
        });
        installers.push(installer);
    }

    let backup_name = format!("kaixin-source-{version}.zip");
    let backup_path = work.join(&backup_name);
    let source_entries = get_release_source_paths(repo)?;
    zip_util::create_zip_from_entries(&backup_path, &source_entries)?;
    zip_util::verify_zip_against_entries(&backup_path, &source_entries, Some(version))?;

    let report = ReleaseReport {
        version,
        verification,
        installers: records,
        source_backup: backup_name,
    };
    let report_path = work.join(format!("release-{version}.json"));
    let mut report_json = serde_json::to_string_pretty(&report)?;
    report_json.push('\n');
    fs::write(&report_path, report_json.as_bytes())?;

    publish_release_files(repo, &installers, &backup_path, &report_path)?;

    println!(
        "Verified release: {}",
        repo.join(format!("dist/release-{version}.json")).display()
    );
    Ok(())
}

fn compile_administrator_installer(
    repo: &Path,
    pending: &Path,
    version: &str,
    stamp: &str,
    variant: Variant,
) -> Result<PathBuf> {
    let name = variant.name();
    let stage = tools::normalize_path(&repo.join(format!("dist/kaixin-package-{name}")))?;
    if read_utf8(&stage.join("VERSION"))?.trim() != version {
        return Err(format!("Staged VERSION mismatch: {}", stage.display()).into());
    }
    manifest::assert_stage_manifests(&stage)?;
    let component = manifest::read_rapidocr_component_hash(&stage)?;
    let include_ocr = variant == Variant::Ocr;
    if include_ocr != (component != "absent") {
        return Err(format!("OCR component mismatch: {}", stage.display()).into());
    }
    let base_name = format!("kaixin-setup-{name}-{version}-{stamp}");
    let installer = pending.join(format!("{base_name}.exe"));
    let log = repo.join("dist").join(format!("inno-{base_name}.log"));
    let args = [
        OsString::from(format!("/O{}", pending.display())),
        OsString::from(format!("/DKXAppVersion={version}")),
        OsString::from(format!("/DKXPackageDir={}", stage.display())),
        OsString::from(format!("/DKXOutputBaseFilename={base_name}")),
        OsString::from(format!("/DKXIncludeOcr={}", u8::from(include_ocr))),
        OsString::from("/DKXIncludeTranslation=1"),
        OsString::from(format!("/DKXComponentRapidOcrPayload={component}")),
        repo.join("tsf-tip/installer/kaixin.iss").into_os_string(),
    ];
    println!("Compiling {base_name}.exe");
    let result = tools::run_capture(
        &tools::find_iscc()?,
        &args,
        repo,
        None,
        None,
        Duration::from_secs(INNO_TIMEOUT_SECS),
        None,
    )?;
    fs::write(&log, format!("{}{}", result.stdout, result.stderr))?;
    if result.exit_code != 0 || !installer.is_file() {
        return Err(format!("Inno Setup failed. See {}", log.display()).into());
    }
    let product_version = validation::read_pe_product_version(&installer)?;
    if product_version.trim() != version {
        return Err(format!(
            "Installer version mismatch: expected {version}, got {product_version}"
        )
        .into());
    }
    Ok(installer)
}

fn publish_release_files(
    repo: &Path,
    installers: &[PathBuf],
    backup: &Path,
    report: &Path,
) -> Result<()> {
    let dist = repo.join("dist");
    let previous = dist.join("previous-installers");
    fs::create_dir_all(&previous)?;
    let old_installer_re = Regex::new(r"(?i)^kaixin-(?:user-)?setup-(ime|ocr)-.*\.exe$")?;

    let mut moves: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut existing_dist_entries = Vec::new();
    for entry in fs::read_dir(&dist)? {
        let entry = entry?;
        let path = entry.path();
        if fs::symlink_metadata(&path)?.is_file() {
            existing_dist_entries.push(path);
        }
    }
    existing_dist_entries.sort();

    for file in existing_dist_entries {
        let name = tools::leaf_name(&file);
        if old_installer_re.is_match(&name) {
            moves.push((file, previous.join(name)));
        }
    }
    for installer in installers {
        moves.push((installer.clone(), dist.join(tools::leaf_name(installer))));
    }
    moves.push((backup.to_path_buf(), repo.join(tools::leaf_name(backup))));
    moves.push((report.to_path_buf(), dist.join(tools::leaf_name(report))));

    for (_, dst) in &moves {
        if dst.exists() {
            return Err(format!("Release destination already exists: {}", dst.display()).into());
        }
    }

    for (finished, (src, dst)) in moves.iter().enumerate() {
        if let Err(err) = fs::rename(src, dst) {
            for (orig_src, orig_dst) in moves[..finished].iter().rev() {
                let _ = fs::rename(orig_dst, orig_src);
            }
            return Err(format!(
                "Failed to publish {} to {}: {err}",
                src.display(),
                dst.display()
            )
            .into());
        }
    }

    Ok(())
}

fn is_source_backup_name(relative: &str) -> bool {
    let lower = relative.to_ascii_lowercase();
    !lower.contains(['/', '\\'])
        && (lower.ends_with(".zip") || lower.ends_with(".bundle") || lower.ends_with(".exe"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn make_temp_dir(label: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kaixin-publish-test-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn publish_release_files_archives_old_installers_and_rolls_back_on_conflict() {
        let repo = make_temp_dir("atomic");
        let dist = repo.join("dist");
        let work = dist.join(".work");
        fs::create_dir_all(&work).unwrap();

        let old_ime = dist.join("kaixin-user-setup-ime-2026.1001.1000-20261001-100000.exe");
        let old_ocr = dist.join("kaixin-setup-ocr-2026.1001.1000-20261001-100000.exe");
        fs::write(&old_ime, b"old-ime").unwrap();
        fs::write(&old_ocr, b"old-ocr").unwrap();

        let new_ocr = work.join("kaixin-setup-ocr-2026.1203.1200-20261203-120000.exe");
        let backup = work.join("kaixin-source-2026.1203.1200.zip");
        let report = work.join("release-2026.1203.1200.json");
        fs::write(&new_ocr, b"new-ocr").unwrap();
        fs::write(&backup, b"zip-bytes").unwrap();
        fs::write(&report, b"{}\n").unwrap();

        publish_release_files(&repo, &[new_ocr], &backup, &report).unwrap();

        assert!(dist
            .join("previous-installers/kaixin-user-setup-ime-2026.1001.1000-20261001-100000.exe")
            .is_file());
        assert!(dist
            .join("previous-installers/kaixin-setup-ocr-2026.1001.1000-20261001-100000.exe")
            .is_file());
        assert!(dist
            .join("kaixin-setup-ocr-2026.1203.1200-20261203-120000.exe")
            .is_file());
        assert!(repo.join("kaixin-source-2026.1203.1200.zip").is_file());
        assert!(dist.join("release-2026.1203.1200.json").is_file());

        // Pre-existing destination must be rejected without touching anything.
        let dup_ocr = work.join("kaixin-setup-ocr-2026.1203.1200-20261203-120000.exe");
        let dup_backup = work.join("kaixin-source-2026.1203.1200.zip");
        let dup_report = work.join("release-2026.1203.1200.json");
        fs::write(&dup_ocr, b"dup").unwrap();
        fs::write(&dup_backup, b"dup").unwrap();
        fs::write(&dup_report, b"dup").unwrap();
        assert!(publish_release_files(&repo, &[dup_ocr], &dup_backup, &dup_report).is_err());

        let _ = fs::remove_dir_all(&repo);
    }

    #[test]
    fn filters_source_backup_names() {
        assert!(is_source_backup_name("kaixin-source-2026.1203.1200.zip"));
        assert!(is_source_backup_name("KAIXIN-SOURCE-test.ZIP"));
        assert!(!is_source_backup_name("docs/kaixin-source-2026.zip"));
        assert!(!is_source_backup_name("VERSION"));
        assert!(is_source_backup_name(
            "kaixin-public-source-2026.1222.2133.zip"
        ));
        assert!(is_source_backup_name("kaixin-public.bundle"));
        assert!(is_source_backup_name("kaixin-setup-ime.exe"));
    }
}
