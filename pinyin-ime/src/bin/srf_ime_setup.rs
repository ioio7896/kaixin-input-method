#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
mod config_migrate {
    include!("srf_ime_setup/config_migrate.rs");
}

#[cfg(windows)]
mod manifest {
    include!("srf_ime_setup/manifest.rs");
}

#[cfg(windows)]
mod win_acl {
    include!("srf_ime_setup/win_acl.rs");
}

#[cfg(windows)]
mod win_system {
    include!("srf_ime_setup/win_system.rs");
}

#[cfg(windows)]
mod cli {
    use crate::config_migrate::migrate_user_config;
    use crate::manifest::{
        install_payload_paths, normalize_lexical, path_within_root, relative_to_root,
        resolve_runtime_payload_arch_root, resolve_runtime_payload_root, sha256_file_hex,
        verify_install_manifest, verify_package_hash_manifest, write_atomic,
        write_runtime_payload_markers, RUNTIME_PAYLOAD_MANIFEST_NAME, RUNTIME_PAYLOAD_ROOT_NAME,
        RUNTIME_SUCCESS_MANIFEST_NAME,
    };
    use crate::win_acl::set_install_directory_access;
    use crate::win_system::{
        add_tip_to_current_user_language_list, assert_trusted_install_root, check_com_registration,
        check_profile_registry, cleanup_old_runtime_payloads, clear_stale_input_method_override,
        clear_tip_com_view, clear_transient_user_state, current_session_id,
        current_user_sid_string, default_user_install_root, ensure_ctfmon_running,
        find_desktop_user_sid, finish_user_class_switch, format_health_value,
        invoke_desktop_user_task, is_current_process_elevated, is_machine_install_root,
        is_reparse_point, is_tip_in_user_language_list, legacy_user_install_present,
        machine_install_root, probe_engine_health, register_hkcu_runonce_cleanup,
        registered_tip_dll, remove_kaixin_user_data, remove_machine_state_root,
        remove_tip_from_loaded_user_registry, remove_tray_run_entries, remove_tree_no_follow,
        remove_uninstall_registry_entry, restore_microsoft_pinyin, retire_user_install_listing,
        run_regsvr32, schedule_pending_delete_tree, schedule_self_deferred_dir_delete,
        start_tray_helper, stop_helpers_for_upgrade, stop_running_helpers, switch_user_classes,
        update_text_input_services, user_state_root, write_install_maintenance_flag,
        write_tray_run_entry, DesktopTaskOutcome, RegsvrMode, UpgradeStop, SIMPLIFIED_CHINESE_TIP,
    };
    use chrono::Local;
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::path::{Path, PathBuf};

    struct Logger {
        path: Option<PathBuf>,
        echo_stdout: bool,
    }

    impl Logger {
        fn new(path: Option<PathBuf>, echo_stdout: bool) -> Self {
            Self { path, echo_stdout }
        }

        fn log(&mut self, msg: &str) {
            if self.echo_stdout {
                println!("{msg}");
            }
            if let Some(ref p) = self.path {
                if let Some(parent) = p.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(p) {
                    let stamp = Local::now().format("%Y-%m-%d %H:%M:%S");
                    let _ = writeln!(f, "{stamp} {msg}");
                }
            }
        }
    }

    fn exe_dir() -> PathBuf {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."))
    }

    fn take_flag_value(args: &[String], idx: &mut usize, flag: &str) -> Result<String, String> {
        *idx += 1;
        args.get(*idx)
            .cloned()
            .ok_or_else(|| format!("missing value for {flag}"))
    }

    fn core_manifest_files(root: &Path, dll_x64: &Path, dll_x86: &Path) -> Vec<String> {
        vec![
            RUNTIME_PAYLOAD_MANIFEST_NAME.to_string(),
            "VERSION".to_string(),
            "srf_ime_setup.exe".to_string(),
            "srf_ime_desktop.exe".to_string(),
            "srf_ime_engine.exe".to_string(),
            r"model-data\manifest.sha256".to_string(),
            relative_to_root(root, dll_x64),
            relative_to_root(root, dll_x86),
        ]
    }

    fn has_non_empty_lexicon_file(dir: &Path) -> bool {
        let Ok(entries) = fs::read_dir(dir) else {
            return false;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if is_reparse_point(&path) {
                continue;
            }
            if path.is_dir() {
                if has_non_empty_lexicon_file(&path) {
                    return true;
                }
            } else if path.is_file() {
                let is_lexicon_ext = path.extension().is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("kxl") || ext.eq_ignore_ascii_case("txt")
                });
                if is_lexicon_ext && fs::metadata(&path).is_ok_and(|m| m.len() > 0) {
                    return true;
                }
            }
        }
        false
    }

    fn verify_core_runtime_assets(root: &Path, log: &mut dyn FnMut(&str)) -> Result<(), String> {
        let model_dir = root.join("model-data");
        let manifest_path = model_dir.join("manifest.sha256");
        if !manifest_path.is_file() {
            return Err(format!(
                "Missing required model manifest: {}",
                manifest_path.display()
            ));
        }
        let raw = fs::read_to_string(&manifest_path)
            .map_err(|e| format!("read {}: {e}", manifest_path.display()))?;
        let raw = raw.strip_prefix('\u{feff}').unwrap_or(&raw);

        let mut verified_model_files = 0usize;
        let mut saw_compiled_model = false;
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let (hash_part, name_part, prefer_hashed_prefix) =
                if let Some((h, n)) = trimmed.split_once('\t') {
                    (h.trim(), n.trim(), true)
                } else if let Some((h, n)) = trimmed.split_once(" *") {
                    (h.trim(), n.trim(), false)
                } else {
                    return Err(format!(
                        "Invalid model-data manifest line in {}: {trimmed}",
                        manifest_path.display()
                    ));
                };
            if hash_part.len() != 64 || !hash_part.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(format!(
                    "Invalid SHA-256 hash in {}: {trimmed}",
                    manifest_path.display()
                ));
            }
            if name_part.is_empty()
                || name_part.contains(':')
                || name_part.contains('/')
                || name_part.contains('\\')
                || name_part == "."
                || name_part == ".."
            {
                return Err(format!(
                    "Unsafe model-data manifest filename in {}: {name_part}",
                    manifest_path.display()
                ));
            }
            let candidate = if prefer_hashed_prefix {
                let hashed =
                    model_dir.join(format!("{}-{name_part}", hash_part.to_ascii_lowercase()));
                if hashed.is_file() {
                    hashed
                } else {
                    model_dir.join(name_part)
                }
            } else {
                model_dir.join(name_part)
            };
            if !path_within_root(&model_dir, &candidate) {
                return Err(format!(
                    "Model-data manifest path escapes model-data directory: {name_part}"
                ));
            }
            let meta = fs::metadata(&candidate).map_err(|_| {
                format!(
                    "Missing required model-data file referenced by manifest: {}",
                    candidate.display()
                )
            })?;
            if !meta.is_file() || meta.len() == 0 {
                return Err(format!(
                    "Required model-data file is missing or empty: {}",
                    candidate.display()
                ));
            }
            if name_part.eq_ignore_ascii_case("compiled_model.bin")
                || name_part
                    .to_ascii_lowercase()
                    .ends_with("-compiled_model.bin")
            {
                saw_compiled_model = true;
            }
            verified_model_files += 1;
        }
        if verified_model_files == 0 {
            return Err(format!(
                "Model-data manifest is empty: {}",
                manifest_path.display()
            ));
        }
        if !saw_compiled_model {
            return Err(format!(
                "Model-data manifest missing compiled_model.bin: {}",
                manifest_path.display()
            ));
        }

        let lexicon_dir = root.join("lexicon");
        if !lexicon_dir.is_dir() {
            return Err(format!(
                "Missing required lexicon directory: {}",
                lexicon_dir.display()
            ));
        }
        if !has_non_empty_lexicon_file(&lexicon_dir) {
            return Err(format!(
                "Lexicon directory contains no non-empty .kxl/.txt lexicon file: {}",
                lexicon_dir.display()
            ));
        }

        log(&format!(
            "OK: verified core runtime assets (model_files={verified_model_files}, lexicon=ok)"
        ));
        Ok(())
    }

    fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
        fs::create_dir_all(dst).map_err(|e| format!("create dir {}: {e}", dst.display()))?;
        let entries = fs::read_dir(src).map_err(|e| format!("read dir {}: {e}", src.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("read entry {}: {e}", src.display()))?;
            let from = entry.path();
            let to = dst.join(entry.file_name());
            if from.is_dir() {
                copy_dir_recursive(&from, &to)?;
            } else {
                fs::copy(&from, &to)
                    .map_err(|e| format!("copy {} -> {}: {e}", from.display(), to.display()))?;
            }
        }
        Ok(())
    }

    fn copy_package_to_install_root(
        source_root: &Path,
        install_root: &Path,
        logger: &mut Logger,
    ) -> Result<(), String> {
        let src = normalize_lexical(source_root);
        let dst = normalize_lexical(install_root);
        if src
            .to_string_lossy()
            .eq_ignore_ascii_case(&dst.to_string_lossy())
        {
            logger.log("SKIP: install root equals source root; not copying package files");
            return Ok(());
        }
        assert_trusted_install_root(&dst)?;
        if let UpgradeStop::EngineBusy(pids, reason) = stop_helpers_for_upgrade(&dst)? {
            return Err(format!(
                "Old engine remains active (PID {pids:?}): {reason}"
            ));
        }
        // Loaded TIPs and their private dependencies remain usable until their host exits.
        fs::create_dir_all(&dst)
            .map_err(|e| format!("create install root {}: {e}", dst.display()))?;
        copy_dir_recursive(&src, &dst)?;
        logger.log("OK: copied package files");
        Ok(())
    }

    const ROLLBACK_FILE: &str = "previous_machine_registration.json";

    #[derive(serde::Deserialize, serde::Serialize)]
    struct PreviousRegistration {
        dlls: [Option<PathBuf>; 2],
        current: Option<Vec<u8>>,
        successful: Option<Vec<u8>>,
    }

    fn read_optional_file(path: &Path) -> Result<Option<Vec<u8>>, String> {
        match fs::read(path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("read {}: {e}", path.display())),
        }
    }

    impl PreviousRegistration {
        fn capture(root: &Path, machine: bool) -> Result<Self, String> {
            Ok(Self {
                dlls: [
                    registered_tip_dll(machine, "x64"),
                    registered_tip_dll(machine, "x86"),
                ],
                current: read_optional_file(&root.join(RUNTIME_PAYLOAD_MANIFEST_NAME))?,
                successful: read_optional_file(&root.join(RUNTIME_SUCCESS_MANIFEST_NAME))?,
            })
        }

        fn has_old_dll(&self) -> bool {
            self.dlls.iter().any(Option::is_some)
        }

        fn restore(&self, root: &Path, machine: bool, log: &mut Logger) -> Result<(), String> {
            if !self.has_old_dll() {
                return Ok(());
            }
            let reg_log = if machine {
                root.join("tip_registration.log")
            } else {
                user_state_root()?.join("tip_registration_user.log")
            };
            let mut errors = Vec::new();
            for (arch, dll) in ["x64", "x86"].into_iter().zip(&self.dlls) {
                let result = match dll {
                    Some(path) => {
                        // Never execute an elevated rollback DLL from an untrusted location.
                        let within_install = path.ancestors().any(|ancestor| {
                            if machine {
                                is_machine_install_root(ancestor)
                            } else {
                                ancestor == root || is_machine_install_root(ancestor)
                            }
                        });
                        if !path.is_absolute()
                            || !within_install
                            || !path
                                .file_name()
                                .is_some_and(|n| n.eq_ignore_ascii_case("srf_tsf_tip.dll"))
                            || path
                                .components()
                                .any(|c| matches!(c, std::path::Component::ParentDir))
                            || path.ancestors().any(is_reparse_point)
                        {
                            Err(format!(
                                "Untrusted previous {arch} TIP path {}",
                                path.display()
                            ))
                        } else {
                            run_regsvr32(
                                arch,
                                path,
                                RegsvrMode::Register { machine },
                                Some(&reg_log),
                            )
                        }
                    }
                    None => clear_tip_com_view(machine, arch),
                };
                if let Err(e) = result {
                    errors.push(e);
                }
            }
            if !errors.is_empty() {
                return Err(errors.join("; "));
            }
            for (name, bytes) in [
                (RUNTIME_SUCCESS_MANIFEST_NAME, &self.successful),
                (RUNTIME_PAYLOAD_MANIFEST_NAME, &self.current),
            ] {
                let path = root.join(name);
                match bytes {
                    Some(data) => write_atomic(&path, data)?,
                    None if path.exists() => fs::remove_file(&path)
                        .map_err(|e| format!("remove {}: {e}", path.display()))?,
                    None => {}
                }
            }
            log.log("OK: restored previous TIP registration and runtime markers");
            Ok(())
        }
    }

    fn finish_machine_upgrade(args: &[String], rollback: bool) -> Result<i32, String> {
        if args.len() != 2 || args[0] != "--root" {
            return Err("expected --root <machine install directory>".into());
        }
        let root = normalize_lexical(Path::new(&args[1]));
        if !is_machine_install_root(&root) || root.ancestors().any(is_reparse_point) {
            return Err("expected trusted machine installation directory".into());
        }
        let snapshot = root.join(ROLLBACK_FILE);
        let Some(bytes) = read_optional_file(&snapshot)? else {
            return Ok(0);
        };
        let previous: PreviousRegistration = serde_json::from_slice(&bytes)
            .map_err(|e| format!("read machine upgrade checkpoint: {e}"))?;
        let mut log = Logger::new(Some(root.join("install_machine.log")), false);
        if rollback {
            previous.restore(&root, true, &mut log)?;
        } else if let Some(active) = resolve_runtime_payload_root(&root, true)? {
            cleanup_old_runtime_payloads(&root, &active, &mut |m| log.log(m));
        }
        fs::remove_file(snapshot).map_err(|e| format!("remove machine upgrade checkpoint: {e}"))?;
        Ok(0)
    }

    fn log_runtime_payload_hashes(
        install_root: &Path,
        payload_root: &Path,
        dll_x64: &Path,
        dll_x86: &Path,
        logger: &mut Logger,
    ) -> Result<(), String> {
        let rel = relative_to_root(install_root, payload_root);
        let h64 = sha256_file_hex(dll_x64)?;
        let h86 = sha256_file_hex(dll_x86)?;
        logger.log(&format!(
            "OK: verified runtime payload={rel} x64={} sha256={h64} x86={} sha256={h86}",
            dll_x64.display(),
            dll_x86.display()
        ));
        Ok(())
    }

    fn run_health_check(
        install_root: &Path,
        payload_root: &Path,
        dll_x64: &Path,
        dll_x86: &Path,
        machine_registration: bool,
        language_list_expected: bool,
        logger: &mut Logger,
    ) -> bool {
        let version = fs::read_to_string(install_root.join("VERSION"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "(missing)".to_string());
        let com_status = check_com_registration(dll_x64, dll_x86, machine_registration);
        let profile_status = check_profile_registry(machine_registration);
        let language_status = if !language_list_expected {
            "skipped".to_string()
        } else if is_tip_in_user_language_list(SIMPLIFIED_CHINESE_TIP) {
            "ok".to_string()
        } else {
            "missing".to_string()
        };
        let probe = probe_engine_health(install_root);

        let mut reasons = Vec::new();
        if com_status != "ok" {
            reasons.push(format!("com_{com_status}"));
        }
        if profile_status != "ok" {
            reasons.push(format!("profile_{profile_status}"));
        }
        if language_status != "ok" && language_status != "skipped" {
            reasons.push(format!("language_{language_status}"));
        }
        if probe.status != "ok" {
            reasons.push(format!("engine_probe_{}", probe.status));
        }

        let healthy = reasons.is_empty();
        let status = if healthy { "ok" } else { "failed" };
        let reason = if healthy {
            "none".to_string()
        } else {
            reasons.join("+")
        };
        logger.log(&format!(
            "event=install_health_check status={} version={} machine={} install_root={} payload_root={} com={} profile={} language_list={} engine_probe={} engine_direct_probe={} engine_pipe_probe={} probe_exit={} probe_reason={} reason={}",
            format_health_value(status),
            format_health_value(&version),
            if machine_registration { 1 } else { 0 },
            format_health_value(&install_root.display().to_string()),
            format_health_value(&payload_root.display().to_string()),
            format_health_value(&com_status),
            format_health_value(&profile_status),
            format_health_value(&language_status),
            format_health_value(&probe.status),
            format_health_value(&probe.direct),
            format_health_value(&probe.pipe),
            format_health_value(&probe.exit_code),
            format_health_value(&probe.reason),
            format_health_value(&reason),
        ));
        healthy
    }

    fn cmd_stop_processes(args: &[String]) -> Result<i32, String> {
        let mut set_maintenance = false;
        let mut clear_maintenance = false;
        let mut for_upgrade = false;
        let mut include_user_install = false;
        let mut root = None;
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--set-maintenance" => set_maintenance = true,
                "--clear-maintenance" => clear_maintenance = true,
                "--for-upgrade" => for_upgrade = true,
                "--include-legacy-user" => include_user_install = true,
                "--root" => root = Some(PathBuf::from(take_flag_value(args, &mut i, "--root")?)),
                other => return Err(format!("unknown stop-processes flag: {other}")),
            }
            i += 1;
        }
        if set_maintenance {
            write_install_maintenance_flag(true);
        }
        let result = if for_upgrade {
            let root = root.unwrap_or_else(exe_dir);
            let mut logger =
                Logger::new(Some(user_state_root()?.join("upgrade_helpers.log")), true);
            let outcome = (|| {
                if include_user_install {
                    let user_root = default_user_install_root()?;
                    if legacy_user_install_present(&user_root) {
                        if let UpgradeStop::EngineBusy(pids, reason) =
                            stop_helpers_for_upgrade(&user_root)?
                        {
                            return Ok(UpgradeStop::EngineBusy(
                                pids,
                                format!("previous user install {}: {reason}", user_root.display()),
                            ));
                        }
                    }
                }
                stop_helpers_for_upgrade(&root)
            })()
            .inspect_err(|err| logger.log(&format!("Upgrade preparation failed: {err}")))?;
            match outcome {
                UpgradeStop::Ready => {
                    logger.log("OK: previous engine process has exited");
                    0
                }
                UpgradeStop::EngineBusy(pids, reason) => {
                    logger.log(&format!(
                        "Old engine remains active, PID {pids:?}, reason={reason}, install root {}",
                        root.display()
                    ));
                    12
                }
            }
        } else {
            let stopped = stop_running_helpers();
            println!("OK: stopped {stopped} helper process(es)");
            0
        };
        if clear_maintenance {
            write_install_maintenance_flag(false);
        }
        Ok(result)
    }

    fn cmd_install_machine(args: &[String]) -> Result<i32, String> {
        let mut root: Option<PathBuf> = None;
        let mut source: Option<PathBuf> = None;
        let mut verify_core_only = false;
        let mut skip_verify = false;
        let mut skip_acl = false;
        let mut skip_registration = false;
        let mut skip_runtime_cleanup = false;
        let mut staged_runtime = false;

        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--root" => root = Some(PathBuf::from(take_flag_value(args, &mut i, "--root")?)),
                "--source" => {
                    source = Some(PathBuf::from(take_flag_value(args, &mut i, "--source")?))
                }
                "--verify-core-only" => verify_core_only = true,
                "--skip-verify" => skip_verify = true,
                "--skip-acl" => skip_acl = true,
                "--skip-registration" => skip_registration = true,
                "--skip-runtime-cleanup" => skip_runtime_cleanup = true,
                "--staged-runtime" => staged_runtime = true,
                other => return Err(format!("unknown install-machine flag: {other}")),
            }
            i += 1;
        }

        let install_root = normalize_lexical(&root.unwrap_or_else(machine_install_root));
        assert_trusted_install_root(&install_root)?;
        if !is_machine_install_root(&install_root) || install_root.ancestors().any(is_reparse_point)
        {
            return Err("expected trusted machine installation directory".into());
        }
        let mut logger = Logger::new(Some(install_root.join("install_machine.log")), false);
        logger.log("event=install_session_start");
        logger.log(&format!(
            "BEGIN: srf_ime_setup install-machine root={} verify_core_only={} skip_verify={}",
            install_root.display(),
            verify_core_only,
            skip_verify
        ));

        let result = (|| -> Result<(), String> {
            let previous = PreviousRegistration::capture(&install_root, true)?;
            if let Some(ref src) = source {
                copy_package_to_install_root(src, &install_root, &mut logger)?;
            }

            let (payload_root, dll_x64, dll_x86) =
                install_payload_paths(&install_root, staged_runtime)?;
            if !dll_x64.is_file() {
                return Err(format!("Missing required file: {}", dll_x64.display()));
            }
            if !dll_x86.is_file() {
                return Err(format!("Missing required file: {}", dll_x86.display()));
            }

            if skip_verify {
                logger.log("SKIP: package integrity verification suppressed by caller");
            } else {
                let core = if verify_core_only {
                    Some(core_manifest_files(&install_root, &dll_x64, &dll_x86))
                } else {
                    None
                };
                let mut stop_fn = || {
                    let _ = stop_helpers_for_upgrade(&install_root);
                };
                verify_install_manifest(
                    &install_root,
                    core.as_deref(),
                    staged_runtime,
                    &mut stop_fn,
                    &mut |m| logger.log(m),
                )?;
                verify_core_runtime_assets(&install_root, &mut |m| logger.log(m))?;
            }

            if !skip_acl {
                set_install_directory_access(&install_root, true)?;
                logger.log("OK: verified machine install directory ACL");
            }

            if staged_runtime {
                let snapshot = serde_json::to_vec(&previous).map_err(|e| e.to_string())?;
                write_atomic(&install_root.join(ROLLBACK_FILE), &snapshot)?;
            }
            log_runtime_payload_hashes(
                &install_root,
                &payload_root,
                &dll_x64,
                &dll_x86,
                &mut logger,
            )?;

            if !skip_registration {
                let reg_log = install_root.join("tip_registration.log");
                let reg_res = (|| -> Result<(), String> {
                    run_regsvr32(
                        "x64",
                        &dll_x64,
                        RegsvrMode::Register { machine: true },
                        Some(&reg_log),
                    )?;
                    run_regsvr32(
                        "x86",
                        &dll_x86,
                        RegsvrMode::Register { machine: true },
                        Some(&reg_log),
                    )?;
                    let status = check_com_registration(&dll_x64, &dll_x86, true);
                    if status != "ok" {
                        return Err(format!("machine COM registration: {status}"));
                    }
                    write_runtime_payload_markers(&install_root, &payload_root)
                })();
                if let Err(err) = reg_res {
                    let msg = format!(
                        "TIP registration failed. Detail log: {}. {err}",
                        reg_log.display()
                    );
                    logger.log(&format!("FAIL: {msg}"));
                    previous
                        .restore(&install_root, true, &mut logger)
                        .map_err(|restore| format!("{msg}; rollback: {restore}"))?;
                    return Err(msg);
                }
                logger.log(&format!(
                    "OK: completed TIP registration; detail log: {}",
                    reg_log.display()
                ));
            } else {
                write_runtime_payload_markers(&install_root, &payload_root)?;
            }

            if skip_runtime_cleanup || staged_runtime {
                logger.log("SKIP: runtime payload cleanup suppressed by caller");
            } else {
                cleanup_old_runtime_payloads(&install_root, &payload_root, &mut |m| logger.log(m));
            }

            logger.log(&format!(
                "OK: machine install complete for {}",
                install_root.display()
            ));
            Ok(())
        })();

        if let Err(ref err) = result {
            logger.log(&format!("FAIL: {err}"));
            return Err(err.clone());
        }
        Ok(0)
    }

    fn cmd_install_user(args: &[String]) -> Result<i32, String> {
        let mut root: Option<PathBuf> = None;
        let mut source: Option<PathBuf> = None;
        let mut use_machine = false;
        let mut desktop_task = false;
        let mut verify_core_only = false;
        let mut skip_verify = false;
        let mut skip_acl = false;
        let mut skip_registration = false;
        let mut skip_language_list = false;
        let mut skip_tray = false;
        let mut skip_text_service_restart = false;
        let mut skip_health_check = false;
        let mut skip_runtime_cleanup = false;
        let mut staged_runtime = false;
        let mut report_setup_status = false;
        let mut status_file: Option<PathBuf> = None;

        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--root" => root = Some(PathBuf::from(take_flag_value(args, &mut i, "--root")?)),
                "--source" => {
                    source = Some(PathBuf::from(take_flag_value(args, &mut i, "--source")?))
                }
                "--use-machine-registration" => use_machine = true,
                "--desktop-task" => desktop_task = true,
                "--verify-core-only" => verify_core_only = true,
                "--skip-verify" => skip_verify = true,
                "--skip-acl" => skip_acl = true,
                "--skip-registration" => skip_registration = true,
                "--skip-language-list" => skip_language_list = true,
                "--skip-tray" => skip_tray = true,
                "--skip-text-service-restart" => skip_text_service_restart = true,
                "--skip-health-check" => skip_health_check = true,
                "--skip-runtime-cleanup" => skip_runtime_cleanup = true,
                "--staged-runtime" => staged_runtime = true,
                "--report-setup-status" => report_setup_status = true,
                "--status-file" => {
                    status_file = Some(PathBuf::from(take_flag_value(
                        args,
                        &mut i,
                        "--status-file",
                    )?))
                }
                other => return Err(format!("unknown install-user flag: {other}")),
            }
            i += 1;
        }

        let install_root = match root {
            Some(p) => normalize_lexical(&p),
            None if use_machine => {
                let dir = normalize_lexical(&exe_dir());
                if is_machine_install_root(&dir) {
                    dir
                } else {
                    machine_install_root()
                }
            }
            None => default_user_install_root()?,
        };
        let use_machine = use_machine || is_machine_install_root(&install_root);

        let mut scheduler_fallback_note: Option<String> = None;
        if use_machine && !desktop_task && is_current_process_elevated() {
            let Some(sid) = find_desktop_user_sid() else {
                let mut machine_logger =
                    Logger::new(Some(install_root.join("install_machine.log")), true);
                machine_logger.log(&format!(
                    "OK: no signed-in interactive desktop user found (session={}); deferring per-user input method setup to Windows Active Setup on next user logon",
                    current_session_id()
                ));
                if let Some(ref sf) = status_file {
                    if let Err(err) = fs::write(sf, if report_setup_status { "11" } else { "0" }) {
                        machine_logger.log(&format!(
                            "FAIL: could not write setup status file {}: {err}",
                            sf.display()
                        ));
                        eprintln!(
                            "ERROR: could not write setup status file {}: {err}",
                            sf.display()
                        );
                    }
                }
                return Ok(if report_setup_status { 11 } else { 0 });
            };
            let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
            let mut forwarded = vec![
                "install-user".to_string(),
                "--root".to_string(),
                format!("\"{}\"", install_root.display()),
                "--desktop-task".to_string(),
                "--use-machine-registration".to_string(),
            ];
            if verify_core_only {
                forwarded.push("--verify-core-only".to_string());
            }
            if skip_verify {
                forwarded.push("--skip-verify".to_string());
            }
            if skip_acl {
                forwarded.push("--skip-acl".to_string());
            }
            if skip_registration {
                forwarded.push("--skip-registration".to_string());
            }
            if skip_language_list {
                forwarded.push("--skip-language-list".to_string());
            }
            if skip_tray {
                forwarded.push("--skip-tray".to_string());
            }
            if skip_text_service_restart {
                forwarded.push("--skip-text-service-restart".to_string());
            }
            if skip_health_check {
                forwarded.push("--skip-health-check".to_string());
            }
            if skip_runtime_cleanup {
                forwarded.push("--skip-runtime-cleanup".to_string());
            }
            if report_setup_status {
                forwarded.push("--report-setup-status".to_string());
            }
            match invoke_desktop_user_task("KaixinInputSetup", &sid, &exe, &forwarded)? {
                DesktopTaskOutcome::Completed(code) => {
                    if report_setup_status && code == 10 {
                        return Ok(10);
                    }
                    if code != 0 {
                        return Err(format!("Desktop user setup failed ({code})."));
                    }
                    return Ok(0);
                }
                DesktopTaskOutcome::FallbackInProcess(reason) => {
                    scheduler_fallback_note = Some(format!(
                        "WARN: Task Scheduler unavailable ({reason}); elevated TokenUser matches desktop user ({sid}), falling back to in-process user setup"
                    ));
                }
            }
        }

        let state_root = user_state_root()?;
        let log_path = state_root.join("install_user.log");
        let mut logger = Logger::new(Some(log_path), false);
        logger.log("event=install_session_start");
        logger.log(&format!(
            "BEGIN: srf_ime_setup install-user root={} use_machine={} verify_core_only={} skip_verify={}",
            install_root.display(),
            use_machine,
            verify_core_only,
            skip_verify
        ));
        if let Some(ref note) = scheduler_fallback_note {
            logger.log(note);
            eprintln!("{note}");
        }

        let mut previous_registration = None;
        let mut user_classes_parked = false;
        let legacy_user_root = default_user_install_root()?;
        let migrating_user_install =
            use_machine && !skip_registration && legacy_user_install_present(&legacy_user_root);
        let outcome = (|| -> Result<i32, String> {
            if let Some(ref src) = source {
                assert_trusted_install_root(&install_root)?;
                copy_package_to_install_root(src, &install_root, &mut logger)?;
            }

            let (payload_root, dll_x64, dll_x86) =
                install_payload_paths(&install_root, staged_runtime)?;
            if !dll_x64.is_file() {
                return Err(format!("Missing required file: {}", dll_x64.display()));
            }
            if !dll_x86.is_file() {
                return Err(format!("Missing required file: {}", dll_x86.display()));
            }

            if skip_verify {
                logger.log("SKIP: package integrity verification delegated to machine step");
            } else {
                let core = if verify_core_only {
                    Some(core_manifest_files(&install_root, &dll_x64, &dll_x86))
                } else {
                    None
                };
                let mut stop_fn = || {
                    let _ = stop_helpers_for_upgrade(&install_root);
                };
                verify_install_manifest(
                    &install_root,
                    core.as_deref(),
                    staged_runtime,
                    &mut stop_fn,
                    &mut |m| logger.log(m),
                )?;
                verify_core_runtime_assets(&install_root, &mut |m| logger.log(m))?;
            }

            if !(skip_acl || use_machine) {
                set_install_directory_access(&install_root, false)?;
                logger.log("OK: verified user install directory ACL");
            }

            if migrating_user_install {
                write_install_maintenance_flag(true);
                if let UpgradeStop::EngineBusy(pids, reason) =
                    stop_helpers_for_upgrade(&legacy_user_root)?
                {
                    return Err(format!(
                        "Previous per-user engine is still active (PID {pids:?}): {reason}"
                    ));
                }
                logger.log("OK: previous per-user engine stopped; retaining original profile data");
            }
            clear_transient_user_state(&mut |m| logger.log(m))?;
            logger.log("event=install_session_start");
            if let Some(ref note) = scheduler_fallback_note {
                logger.log(note);
            }

            let config_path = state_root.join("kaixin.ini");
            migrate_user_config(&config_path, &install_root, &mut |m| logger.log(m))?;

            log_runtime_payload_hashes(
                &install_root,
                &payload_root,
                &dll_x64,
                &dll_x86,
                &mut logger,
            )?;

            if !skip_registration {
                ensure_ctfmon_running(&mut |m| logger.log(m));
                let reg_log = state_root.join("tip_registration_user.log");
                let reg_res = if use_machine {
                    let com_status = check_com_registration(&dll_x64, &dll_x86, true);
                    if com_status != "ok" {
                        Err(format!(
                            "Machine COM registration needs repair: {com_status}"
                        ))
                    } else {
                        user_classes_parked = true;
                        switch_user_classes(true)?;
                        run_regsvr32("x64", &dll_x64, RegsvrMode::EnableProfile, Some(&reg_log))
                    }
                } else {
                    previous_registration =
                        Some(PreviousRegistration::capture(&install_root, false)?);
                    (|| -> Result<(), String> {
                        run_regsvr32(
                            "x64",
                            &dll_x64,
                            RegsvrMode::Register { machine: false },
                            Some(&reg_log),
                        )?;
                        run_regsvr32(
                            "x86",
                            &dll_x86,
                            RegsvrMode::Register { machine: false },
                            Some(&reg_log),
                        )?;
                        Ok(())
                    })()
                };
                if let Err(err) = reg_res {
                    let msg = format!(
                        "Current-user TIP setup failed. Detail log: {}. {err}",
                        reg_log.display()
                    );
                    if !use_machine
                        && report_setup_status
                        && !crate::win_system::machine_tip_profile_exists()
                    {
                        logger.log(&msg);
                        return Ok(10);
                    }
                    return Err(msg);
                }
                logger.log(&format!(
                    "OK: completed current-user TIP setup; detail log: {}",
                    reg_log.display()
                ));
            }

            if !skip_language_list {
                match add_tip_to_current_user_language_list(SIMPLIFIED_CHINESE_TIP, &mut |m| {
                    logger.log(m)
                }) {
                    Ok(()) => {
                        clear_stale_input_method_override(&mut |m| logger.log(m));
                    }
                    Err(err) => {
                        logger.log(&format!(
                            "WARN: current-user language list setup failed; continuing install: {err}"
                        ));
                    }
                }
            }

            write_install_maintenance_flag(false);
            update_text_input_services(!skip_text_service_restart, &mut |m| logger.log(m));

            let healthy = if skip_health_check {
                logger.log("SKIP: current-user install health check suppressed by caller");
                true
            } else {
                run_health_check(
                    &install_root,
                    &payload_root,
                    &dll_x64,
                    &dll_x86,
                    use_machine,
                    !skip_language_list,
                    &mut logger,
                )
            };

            if !healthy && user_classes_parked {
                return Ok(10);
            }
            if !skip_tray {
                write_tray_run_entry(&install_root, &mut |m| logger.log(m))?;
                start_tray_helper(&install_root, &mut |m| logger.log(m));
            }
            if healthy && !skip_registration && !use_machine {
                write_runtime_payload_markers(&install_root, &payload_root)?;
                if !skip_runtime_cleanup {
                    cleanup_old_runtime_payloads(&install_root, &payload_root, &mut |m| {
                        logger.log(m)
                    });
                }
            }
            if !healthy
                && previous_registration
                    .as_ref()
                    .is_some_and(PreviousRegistration::has_old_dll)
            {
                return Ok(10);
            }
            logger.log(&format!(
                "OK: current-user setup complete for {}",
                install_root.display()
            ));
            if report_setup_status && !skip_health_check && !healthy {
                Ok(10)
            } else {
                Ok(0)
            }
        })();

        let outcome = if user_classes_parked {
            if matches!(&outcome, Ok(0)) {
                finish_user_class_switch(&mut |m| logger.log(m));
                if migrating_user_install {
                    retire_user_install_listing(&mut |m| logger.log(m));
                }
                outcome
            } else {
                match switch_user_classes(false) {
                    Ok(()) => outcome,
                    Err(e) => Err(format!("machine activation failed ({outcome:?}); restore previous per-user registration: {e}")),
                }
            }
        } else {
            outcome
        };
        let outcome = if !matches!(&outcome, Ok(0)) {
            if let Some(previous) = previous_registration {
                match previous.restore(&install_root, false, &mut logger) {
                    Ok(()) => outcome,
                    Err(e) => Err(format!(
                        "current-user upgrade failed ({outcome:?}); rollback: {e}"
                    )),
                }
            } else {
                outcome
            }
        } else {
            outcome
        };
        write_install_maintenance_flag(false);

        let final_code = match &outcome {
            Ok(code) => *code,
            Err(err) => {
                logger.log(&format!("FAIL: {err}"));
                1
            }
        };
        if let Some(ref sf) = status_file {
            if let Err(err) = fs::write(sf, final_code.to_string()) {
                logger.log(&format!(
                    "FAIL: could not write setup status file {}: {err}",
                    sf.display()
                ));
                eprintln!(
                    "ERROR: could not write setup status file {}: {err}",
                    sf.display()
                );
            }
        }
        outcome
    }

    fn cmd_uninstall_user(args: &[String]) -> Result<i32, String> {
        let mut root: Option<PathBuf> = None;
        let mut from_machine = false;
        let mut desktop_task = false;
        let mut skip_registration = false;
        let mut skip_language_list = false;
        let mut skip_runtime_cleanup = false;
        let mut status_file: Option<PathBuf> = None;

        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--root" => root = Some(PathBuf::from(take_flag_value(args, &mut i, "--root")?)),
                "--from-machine-uninstaller" => from_machine = true,
                "--desktop-task" => desktop_task = true,
                "--skip-registration" => skip_registration = true,
                "--skip-language-list" => skip_language_list = true,
                "--skip-runtime-cleanup" => skip_runtime_cleanup = true,
                "--status-file" => {
                    status_file = Some(PathBuf::from(take_flag_value(
                        args,
                        &mut i,
                        "--status-file",
                    )?))
                }
                other => return Err(format!("unknown uninstall-user flag: {other}")),
            }
            i += 1;
        }

        let install_root = normalize_lexical(&root.unwrap_or_else(exe_dir));

        if from_machine && !desktop_task {
            if let (Some(desktop_sid), Some(current_sid)) =
                (find_desktop_user_sid(), current_user_sid_string())
            {
                if !desktop_sid.eq_ignore_ascii_case(&current_sid) {
                    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
                    let mut forwarded = vec![
                        "uninstall-user".to_string(),
                        "--root".to_string(),
                        format!("\"{}\"", install_root.display()),
                        "--desktop-task".to_string(),
                        "--skip-runtime-cleanup".to_string(),
                    ];
                    if skip_language_list {
                        forwarded.push("--skip-language-list".to_string());
                    }
                    if skip_registration {
                        forwarded.push("--skip-registration".to_string());
                    }
                    match invoke_desktop_user_task(
                        "KaixinInputUninstall",
                        &desktop_sid,
                        &exe,
                        &forwarded,
                    )? {
                        DesktopTaskOutcome::Completed(code) => {
                            if code != 0 {
                                return Err(format!(
                                    "Desktop user uninstall cleanup failed ({code})."
                                ));
                            }
                            return Ok(0);
                        }
                        DesktopTaskOutcome::FallbackInProcess(reason) => {
                            eprintln!(
                                "WARN: Task Scheduler unavailable ({reason}); falling back to in-process user uninstall"
                            );
                        }
                    }
                }
            }
        }

        let mut logger = Logger::new(None, true);
        let mut failures: Vec<String> = Vec::new();

        remove_tray_run_entries(&mut |m| logger.log(m));

        if !skip_language_list {
            if let Err(err) = restore_microsoft_pinyin(&mut |m| logger.log(m)) {
                failures.push(err);
            }
        }

        let payload_root = resolve_runtime_payload_root(&install_root, true)?;
        let x64_root = resolve_runtime_payload_arch_root(&install_root, "x64", true)?;
        let x86_root = resolve_runtime_payload_arch_root(&install_root, "x86", true)?;
        let dll_x64 = x64_root
            .map(|d| d.join("srf_tsf_tip.dll"))
            .or_else(|| payload_root.map(|d| d.join("srf_tsf_tip.dll")))
            .unwrap_or_else(|| install_root.join("srf_tsf_tip.dll"));
        let dll_x86 = x86_root.map(|d| d.join("srf_tsf_tip.dll"));

        if !skip_registration && dll_x64.is_file() {
            if let Err(err) = run_regsvr32(
                "x64",
                &dll_x64,
                RegsvrMode::Unregister { machine: false },
                None,
            ) {
                failures.push(err);
            }
            if let Some(ref x86) = dll_x86 {
                if x86.is_file() {
                    if let Err(err) =
                        run_regsvr32("x86", x86, RegsvrMode::Unregister { machine: false }, None)
                    {
                        failures.push(err);
                    }
                }
            }
        } else {
            logger.log("SKIP: TIP unregistration not requested or DLL missing");
        }

        let _ = stop_running_helpers();
        if let Err(err) = remove_kaixin_user_data(&mut |m| logger.log(m)) {
            failures.push(err);
        }

        if !(skip_runtime_cleanup || from_machine) {
            let runtime_root = install_root.join(RUNTIME_PAYLOAD_ROOT_NAME);
            if runtime_root.exists()
                && !schedule_pending_delete_tree(&runtime_root, &mut |m| logger.log(m))
            {
                let marker = install_root.join(RUNTIME_PAYLOAD_MANIFEST_NAME);
                let _ = register_hkcu_runonce_cleanup(&runtime_root, Some(&marker), &mut |m| {
                    logger.log(m)
                });
            }
        }

        let final_code = if failures.is_empty() { 0 } else { 1 };
        if let Some(ref sf) = status_file {
            if let Err(err) = fs::write(sf, final_code.to_string()) {
                logger.log(&format!(
                    "FAIL: could not write uninstall status file {}: {err}",
                    sf.display()
                ));
                eprintln!(
                    "ERROR: could not write uninstall status file {}: {err}",
                    sf.display()
                );
            }
        }
        if !failures.is_empty() {
            return Err(failures.join("\n"));
        }
        Ok(0)
    }

    fn cmd_uninstall_machine(args: &[String]) -> Result<i32, String> {
        let mut root: Option<PathBuf> = None;
        let mut skip_file_removal = false;
        let mut skip_registration = false;
        let mut skip_uninstall_entry = false;
        let mut skip_current_user_cleanup = false;
        let mut skip_language_list = false;

        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--root" => root = Some(PathBuf::from(take_flag_value(args, &mut i, "--root")?)),
                "--skip-file-removal" => skip_file_removal = true,
                "--skip-registration" => skip_registration = true,
                "--skip-uninstall-entry" => skip_uninstall_entry = true,
                "--skip-current-user-cleanup" => skip_current_user_cleanup = true,
                "--skip-language-list" => skip_language_list = true,
                other => return Err(format!("unknown uninstall-machine flag: {other}")),
            }
            i += 1;
        }

        let install_root = normalize_lexical(&root.unwrap_or_else(exe_dir));
        let mut logger = Logger::new(None, true);

        if !skip_current_user_cleanup {
            let mut u_args = vec![
                "--root".to_string(),
                install_root.display().to_string(),
                "--from-machine-uninstaller".to_string(),
                "--skip-registration".to_string(),
                "--skip-runtime-cleanup".to_string(),
            ];
            if skip_language_list {
                u_args.push("--skip-language-list".to_string());
            }
            let _ = cmd_uninstall_user(&u_args)?;
        }

        let payload_root = resolve_runtime_payload_root(&install_root, true)?;
        let x64_root = resolve_runtime_payload_arch_root(&install_root, "x64", true)?;
        let x86_root = resolve_runtime_payload_arch_root(&install_root, "x86", true)?;
        let dll_x64 = x64_root
            .map(|d| d.join("srf_tsf_tip.dll"))
            .or_else(|| payload_root.map(|d| d.join("srf_tsf_tip.dll")))
            .unwrap_or_else(|| install_root.join("srf_tsf_tip.dll"));
        let dll_x86 = x86_root.map(|d| d.join("srf_tsf_tip.dll"));

        if !skip_registration && dll_x64.is_file() {
            if let Err(err) = run_regsvr32(
                "x64",
                &dll_x64,
                RegsvrMode::Unregister { machine: true },
                None,
            ) {
                logger.log(&format!("WARN: x64 TIP unregistration failed: {err}"));
            }
            if let Some(ref x86) = dll_x86 {
                if x86.is_file() {
                    if let Err(err) =
                        run_regsvr32("x86", x86, RegsvrMode::Unregister { machine: true }, None)
                    {
                        logger.log(&format!("WARN: x86 TIP unregistration failed: {err}"));
                    }
                }
            }
            remove_tip_from_loaded_user_registry(SIMPLIFIED_CHINESE_TIP, &mut |m| logger.log(m));
        }

        if !skip_uninstall_entry {
            remove_uninstall_registry_entry(true, &mut |m| logger.log(m));
        }

        if let Err(err) = remove_machine_state_root() {
            logger.log(&format!("WARN: could not remove machine state root: {err}"));
        }

        if !skip_file_removal {
            assert_trusted_install_root(&install_root)?;
            if !install_root.join("srf_ime_setup.exe").is_file() && !dll_x64.is_file() {
                return Err(format!(
                    "Refusing to remove {} because no install sentinel files were found.",
                    install_root.display()
                ));
            }
            schedule_self_deferred_dir_delete(&install_root);
            if !schedule_pending_delete_tree(&install_root, &mut |m| logger.log(m)) {
                let _ = register_hkcu_runonce_cleanup(&install_root, None, &mut |m| logger.log(m));
            }
        }

        logger.log(&format!(
            "OK: uninstall cleanup complete for {}",
            install_root.display()
        ));
        Ok(0)
    }

    fn cmd_repair(args: &[String]) -> Result<i32, String> {
        let mut root: Option<PathBuf> = None;
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--root" => root = Some(PathBuf::from(take_flag_value(args, &mut i, "--root")?)),
                other => return Err(format!("unknown repair flag: {other}")),
            }
            i += 1;
        }
        let install_root = normalize_lexical(&root.unwrap_or_else(exe_dir));
        let machine = is_machine_install_root(&install_root);
        let mut user_args = vec!["--root".to_string(), install_root.display().to_string()];

        if machine {
            user_args.push("--use-machine-registration".to_string());
        }
        if machine && is_current_process_elevated() {
            println!("正在全量校验安装包文件并修复系统级 TSF 注册…");
            let m_args = vec!["--root".to_string(), install_root.display().to_string()];
            if let Err(err) = cmd_install_machine(&m_args) {
                write_install_maintenance_flag(false);
                return Err(err);
            }
            user_args.push("--skip-verify".to_string());
            user_args.push("--skip-runtime-cleanup".to_string());
        } else {
            println!("正在全量校验安装包文件并修复当前用户输入法配置…");
        }

        let code = cmd_install_user(&user_args)?;
        write_install_maintenance_flag(false);
        if code != 0 {
            return Err(format!("Repair failed with exit code {code}"));
        }
        println!("开心输入法修复完成。");
        Ok(0)
    }

    fn cmd_cleanup_runtime(args: &[String]) -> Result<i32, String> {
        let mut root: Option<PathBuf> = None;
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--root" => root = Some(PathBuf::from(take_flag_value(args, &mut i, "--root")?)),
                other => return Err(format!("unknown cleanup-runtime flag: {other}")),
            }
            i += 1;
        }
        let install_root = normalize_lexical(&root.unwrap_or_else(exe_dir));
        if install_root.join(ROLLBACK_FILE).exists() {
            return Ok(0);
        }
        if let Some(staged) =
            read_optional_file(&install_root.join(crate::manifest::STAGED_RUNTIME_MANIFEST_NAME))?
        {
            if Some(staged)
                != read_optional_file(&install_root.join(RUNTIME_PAYLOAD_MANIFEST_NAME))?
            {
                // The installer may be between staging the new payload and committing its registration.
                return Ok(0);
            }
        }
        let Some(payload_root) = resolve_runtime_payload_root(&install_root, true)? else {
            return Ok(0);
        };
        let mut logger = Logger::new(None, false);
        cleanup_old_runtime_payloads(&install_root, &payload_root, &mut |m| logger.log(m));
        Ok(0)
    }

    fn cmd_verify_manifest(args: &[String]) -> Result<i32, String> {
        let mut root: Option<PathBuf> = None;
        let mut core_files: Vec<String> = Vec::new();
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--root" => root = Some(PathBuf::from(take_flag_value(args, &mut i, "--root")?)),
                "--core-file" => core_files.push(take_flag_value(args, &mut i, "--core-file")?),
                other => return Err(format!("unknown verify-manifest flag: {other}")),
            }
            i += 1;
        }
        let target = root.ok_or_else(|| "missing --root".to_string())?;
        let mut logger = Logger::new(None, true);
        let core_opt = if core_files.is_empty() {
            None
        } else {
            Some(core_files.as_slice())
        };
        let mut noop = || {};
        verify_package_hash_manifest(&target, core_opt, &mut noop, &mut |m| logger.log(m))?;
        Ok(0)
    }

    fn cmd_ensure_acl(args: &[String]) -> Result<i32, String> {
        let mut root: Option<PathBuf> = None;
        let mut machine = false;
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--root" => root = Some(PathBuf::from(take_flag_value(args, &mut i, "--root")?)),
                "--machine" => machine = true,
                other => return Err(format!("unknown ensure-acl flag: {other}")),
            }
            i += 1;
        }
        let target = root.ok_or_else(|| "missing --root".to_string())?;
        set_install_directory_access(&target, machine)?;
        Ok(0)
    }

    pub fn run() -> i32 {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if args.is_empty() {
            eprintln!(
                "Usage: srf_ime_setup <stop-processes|install-machine|install-user|uninstall-user|uninstall-machine|repair|cleanup-runtime|verify-manifest|ensure-acl> [options]"
            );
            return 2;
        }
        let sub = args[0].as_str();
        let rest = &args[1..];
        let res = match sub {
            "stop-processes" => cmd_stop_processes(rest),
            "install-machine" => cmd_install_machine(rest),
            "rollback-machine" => finish_machine_upgrade(rest, true),
            "finish-machine" => finish_machine_upgrade(rest, false),
            "install-user" => cmd_install_user(rest),
            "uninstall-user" => cmd_uninstall_user(rest),
            "uninstall-machine" => cmd_uninstall_machine(rest),
            "repair" => cmd_repair(rest),
            "cleanup-runtime" => cmd_cleanup_runtime(rest),
            "verify-manifest" => cmd_verify_manifest(rest),
            "ensure-acl" => cmd_ensure_acl(rest),
            other => Err(format!("unknown subcommand: {other}")),
        };
        match res {
            Ok(code) => code,
            Err(err) => {
                eprintln!("ERROR: {err}");
                1
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::time::{SystemTime, UNIX_EPOCH};

        fn unique_temp_dir(tag: &str) -> PathBuf {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            std::env::temp_dir().join(format!("kaixin-setup-{tag}-{unique}"))
        }

        #[test]
        fn verify_core_runtime_assets_checks_model_manifest_and_lexicon() {
            let root = unique_temp_dir("assets");
            let model_dir = root.join("model-data");
            let lex_zh = root.join("lexicon").join("zh");
            fs::create_dir_all(&model_dir).unwrap();
            fs::create_dir_all(&lex_zh).unwrap();

            let hash = "a".repeat(64);
            let compiled_file = model_dir.join(format!("{hash}-compiled_model.bin"));
            fs::write(&compiled_file, b"model-bytes").unwrap();
            fs::write(
                model_dir.join("manifest.sha256"),
                format!("{hash}\tcompiled_model.bin\n"),
            )
            .unwrap();
            fs::write(lex_zh.join("core.txt"), "ni\t你\t100\n").unwrap();

            let mut logs = Vec::new();
            verify_core_runtime_assets(&root, &mut |m| logs.push(m.to_string())).unwrap();

            // Empty compiled_model.bin must fail.
            fs::write(&compiled_file, b"").unwrap();
            let err = verify_core_runtime_assets(&root, &mut |_| {}).unwrap_err();
            assert!(err.contains("missing or empty"));

            // Restore compiled_model.bin, remove lexicon .txt -> must fail.
            fs::write(&compiled_file, b"model-bytes").unwrap();
            fs::remove_file(lex_zh.join("core.txt")).unwrap();
            let err = verify_core_runtime_assets(&root, &mut |_| {}).unwrap_err();
            assert!(err.contains("no non-empty .kxl/.txt"));

            // Adding a .kxl file must pass.
            fs::write(root.join("lexicon").join("base.kxl"), b"kxl-data").unwrap();
            verify_core_runtime_assets(&root, &mut |_| {}).unwrap();

            // Missing model manifest must fail.
            fs::remove_file(model_dir.join("manifest.sha256")).unwrap();
            let err = verify_core_runtime_assets(&root, &mut |_| {}).unwrap_err();
            assert!(err.contains("Missing required model manifest"));

            let _ = fs::remove_dir_all(&root);
        }
    }
}

#[cfg(windows)]
fn main() {
    std::process::exit(cli::run());
}
