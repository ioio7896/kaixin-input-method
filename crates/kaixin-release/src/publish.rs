use regex::Regex;
use serde::Serialize;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use crate::manifest;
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

struct InnoJobSpec {
    variant: &'static str,
    args: Vec<OsString>,
    installer_path: PathBuf,
    log_path: PathBuf,
    base_name: String,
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
    user_installer: bool,
    signing: &SigningConfig,
) -> Result<()> {
    let iscc = tools::find_iscc()?;
    let installer_paths =
        invoke_release_installers(repo, &iscc, work, version, stamp, user_installer)?;
    if installer_paths.len() != 2 {
        return Err("Expected two installers".into());
    }

    let mut records = Vec::with_capacity(installer_paths.len());
    for installer in &installer_paths {
        tools::sign_file(signing, installer)?;
        let bytes = fs::metadata(installer)?.len();
        let sha256 = tools::sha256_file_hex(installer)?;
        records.push(InstallerRecord {
            name: tools::leaf_name(installer),
            bytes,
            sha256,
        });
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

    publish_release_files(
        repo,
        &installer_paths,
        &backup_path,
        &report_path,
        user_installer,
    )?;

    println!(
        "Verified release: {}",
        repo.join(format!("dist/release-{version}.json")).display()
    );
    Ok(())
}

fn installer_names(
    version: &str,
    stamp: &str,
    user_installer: bool,
) -> [(&'static str, String); 2] {
    let setup = if user_installer {
        "kaixin-user-setup"
    } else {
        "kaixin-setup"
    };
    [
        ("ime", format!("{setup}-ime-{version}-{stamp}.exe")),
        ("ocr", format!("{setup}-ocr-{version}-{stamp}.exe")),
    ]
}

fn invoke_release_installers(
    repo: &Path,
    inno: &Path,
    pending: &Path,
    version: &str,
    stamp: &str,
    user_installer: bool,
) -> Result<Vec<PathBuf>> {
    let script_name = if user_installer {
        "kaixin-user.iss"
    } else {
        "kaixin.iss"
    };
    let script_path = repo.join("tsf-tip/installer").join(script_name);
    let names = installer_names(version, stamp, user_installer);
    let dist_dir = repo.join("dist");
    fs::create_dir_all(&dist_dir)?;

    let mut specs = Vec::with_capacity(2);
    for (variant, file_name) in names {
        let stage = tools::normalize_path(&dist_dir.join(format!("kaixin-package-{variant}")))?;
        let base_name = file_name
            .strip_suffix(".exe")
            .unwrap_or(&file_name)
            .to_owned();
        let component_id = manifest::read_rapidocr_component_hash(&stage)?;
        let ocr_flag = if variant == "ocr" { "1" } else { "0" };

        let args = vec![
            OsString::from(format!("/O{}", pending.display())),
            OsString::from(format!("/DKXAppVersion={version}")),
            OsString::from(format!("/DKXPackageDir={}", stage.display())),
            OsString::from(format!("/DKXOutputBaseFilename={base_name}")),
            OsString::from(format!("/DKXIncludeOcr={ocr_flag}")),
            OsString::from("/DKXIncludeTranslation=1"),
            OsString::from(format!("/DKXComponentRapidOcrPayload={component_id}")),
            script_path.as_os_str().to_os_string(),
        ];

        specs.push(InnoJobSpec {
            variant,
            args,
            installer_path: pending.join(&file_name),
            log_path: dist_dir.join(format!("inno-{variant}-{stamp}.log")),
            base_name,
        });
    }

    let results: Vec<(
        InnoJobSpec,
        std::result::Result<tools::CaptureResult, String>,
    )> = thread::scope(|scope| {
        let handles: Vec<_> = specs
            .into_iter()
            .map(|spec| {
                println!("Compiling {}.exe", spec.base_name);
                scope.spawn(move || {
                    let outcome = tools::run_capture(
                        inno,
                        &spec.args,
                        repo,
                        None,
                        None,
                        Duration::from_secs(INNO_TIMEOUT_SECS),
                        None,
                    )
                    .map_err(|err| err.to_string());
                    (spec, outcome)
                })
            })
            .collect();

        handles
            .into_iter()
            .map(|handle| match handle.join() {
                Ok(pair) => pair,
                Err(_) => panic!("Inno Setup worker thread panicked"),
            })
            .collect()
    });

    let mut first_error: Option<String> = None;
    for (spec, outcome) in &results {
        match outcome {
            Ok(capture) => {
                let mut combined = capture.stdout.clone();
                combined.push_str(&capture.stderr);
                let _ = fs::write(&spec.log_path, combined.as_bytes());
                if capture.exit_code != 0 || !spec.installer_path.is_file() {
                    if first_error.is_none() {
                        first_error = Some(format!(
                            "Inno Setup ({}) failed. See {}",
                            spec.variant,
                            spec.log_path.display()
                        ));
                    }
                    continue;
                }
                match validation::read_pe_product_version(&spec.installer_path) {
                    Ok(product_version) => {
                        if product_version.trim() != version && first_error.is_none() {
                            first_error = Some(format!(
                                "Installer version differs: {} (expected {version}, got {})",
                                spec.installer_path.display(),
                                product_version.trim()
                            ));
                        }
                    }
                    Err(err) => {
                        if first_error.is_none() {
                            first_error = Some(format!(
                                "Failed reading installer ProductVersion for {}: {err}",
                                spec.installer_path.display()
                            ));
                        }
                    }
                }
            }
            Err(err) => {
                let _ = fs::write(&spec.log_path, err.as_bytes());
                if first_error.is_none() {
                    first_error = Some(format!(
                        "Inno Setup ({}) execution failed: {err}",
                        spec.variant
                    ));
                }
            }
        }
    }

    if let Some(err) = first_error {
        return Err(err.into());
    }

    assert_release_installer_pair(repo, pending, version, stamp, user_installer)
}

fn assert_release_installer_pair(
    repo: &Path,
    pending: &Path,
    version: &str,
    stamp: &str,
    user_installer: bool,
) -> Result<Vec<PathBuf>> {
    let names = installer_names(version, stamp, user_installer);
    let mut installers = Vec::with_capacity(2);

    for (variant, file_name) in names {
        let installer = pending.join(&file_name);
        let len = fs::metadata(&installer).map(|meta| meta.len()).unwrap_or(0);
        if !installer.is_file() || len == 0 {
            return Err(format!(
                "Missing or empty {variant} installer: {}",
                installer.display()
            )
            .into());
        }
        let stage = repo.join(format!("dist/kaixin-package-{variant}"));
        let staged_version = read_utf8(&stage.join("VERSION"))?;
        if staged_version.trim() != version {
            return Err(format!("Staged VERSION mismatch: {}", stage.display()).into());
        }
        manifest::assert_stage_manifests(&stage)?;
        installers.push(installer);
    }

    Ok(installers)
}

fn publish_release_files(
    repo: &Path,
    installers: &[PathBuf],
    backup: &Path,
    report: &Path,
    user_installer: bool,
) -> Result<()> {
    let dist = repo.join("dist");
    let previous = dist.join("previous-installers");
    fs::create_dir_all(&previous)?;

    let prefix = if user_installer {
        "kaixin-user-setup"
    } else {
        "kaixin-setup"
    };
    let old_installer_re = Regex::new(&format!(r"(?i)^{prefix}-(ime|ocr)-.*\.exe$"))?;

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
    lower.starts_with("kaixin-source-") && lower.ends_with(".zip")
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

        let old_ime = dist.join("kaixin-setup-ime-2026.1001.1000-20261001-100000.exe");
        let old_ocr = dist.join("kaixin-setup-ocr-2026.1001.1000-20261001-100000.exe");
        fs::write(&old_ime, b"old-ime").unwrap();
        fs::write(&old_ocr, b"old-ocr").unwrap();

        let new_ime = work.join("kaixin-setup-ime-2026.1203.1200-20261203-120000.exe");
        let new_ocr = work.join("kaixin-setup-ocr-2026.1203.1200-20261203-120000.exe");
        let backup = work.join("kaixin-source-2026.1203.1200.zip");
        let report = work.join("release-2026.1203.1200.json");
        fs::write(&new_ime, b"new-ime").unwrap();
        fs::write(&new_ocr, b"new-ocr").unwrap();
        fs::write(&backup, b"zip-bytes").unwrap();
        fs::write(&report, b"{}\n").unwrap();

        publish_release_files(
            &repo,
            &[new_ime.clone(), new_ocr.clone()],
            &backup,
            &report,
            false,
        )
        .unwrap();

        assert!(dist
            .join("previous-installers/kaixin-setup-ime-2026.1001.1000-20261001-100000.exe")
            .is_file());
        assert!(dist
            .join("previous-installers/kaixin-setup-ocr-2026.1001.1000-20261001-100000.exe")
            .is_file());
        assert!(dist
            .join("kaixin-setup-ime-2026.1203.1200-20261203-120000.exe")
            .is_file());
        assert!(dist
            .join("kaixin-setup-ocr-2026.1203.1200-20261203-120000.exe")
            .is_file());
        assert!(repo.join("kaixin-source-2026.1203.1200.zip").is_file());
        assert!(dist.join("release-2026.1203.1200.json").is_file());

        // Pre-existing destination must be rejected without touching anything.
        let dup_ime = work.join("kaixin-setup-ime-2026.1203.1200-20261203-120000.exe");
        let dup_ocr = work.join("kaixin-setup-ocr-2026.1203.1200-20261203-120000.exe");
        let dup_backup = work.join("kaixin-source-2026.1203.1200.zip");
        let dup_report = work.join("release-2026.1203.1200.json");
        fs::write(&dup_ime, b"dup").unwrap();
        fs::write(&dup_ocr, b"dup").unwrap();
        fs::write(&dup_backup, b"dup").unwrap();
        fs::write(&dup_report, b"dup").unwrap();
        assert!(
            publish_release_files(&repo, &[dup_ime, dup_ocr], &dup_backup, &dup_report, false,)
                .is_err()
        );

        let _ = fs::remove_dir_all(&repo);
    }

    #[test]
    fn filters_source_backup_names() {
        assert!(is_source_backup_name("kaixin-source-2026.1203.1200.zip"));
        assert!(is_source_backup_name("KAIXIN-SOURCE-test.ZIP"));
        assert!(!is_source_backup_name("docs/kaixin-source-2026.zip"));
        assert!(!is_source_backup_name("VERSION"));
    }
}
