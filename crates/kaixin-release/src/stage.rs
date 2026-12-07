use chrono::Utc;
use regex::Regex;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use crate::manifest;
use crate::pack;
use crate::tools::{self, SigningConfig};
use crate::validation;
use crate::zip_util;
use crate::{read_utf8, Result};

const MODEL_FILES: [&str; 5] = [
    "compiled_model.bin",
    "s2t_chars.tsv",
    "symbol_catalog.tsv",
    "pronunciation_aliases.tsv",
    "pronunciation_exclusions.tsv",
];

const RAPIDOCR_ROOT_FILES: [&str; 4] =
    ["README.md", "README-CN.md", "LICENSE", "windows-utf8.patch"];

pub struct StageOptions<'a> {
    pub repo: &'a Path,
    pub output_root: &'a Path,
    pub include_ocr: bool,
    pub profile: &'a str,
    pub lexicon_profile: &'a str,
    pub tip_dll_x64: &'a Path,
    pub tip_dll_x86: &'a Path,
    pub prepared_lexicon_dir: Option<&'a Path>,
    pub version: &'a str,
    pub stamp: &'a str,
    pub commit: &'a str,
    pub variant_name: &'a str,
    pub work_dir: &'a Path,
    pub smoke: bool,
    pub runtime_profile: bool,
    pub portable: bool,
    pub signing: &'a SigningConfig,
}

pub struct StageOnlyOptions<'a> {
    pub repo: &'a Path,
    pub output_root: Option<&'a Path>,
    pub include_ocr: bool,
    pub profile: &'a str,
    pub lexicon_profile: &'a str,
    pub tip_dll_x64: Option<&'a Path>,
    pub overlay_exe_x64: Option<&'a Path>,
    pub tip_dll_x86: Option<&'a Path>,
    pub overlay_exe_x86: Option<&'a Path>,
    pub prepared_lexicon_dir: Option<&'a Path>,
    pub zip: bool,
}

#[derive(Serialize)]
struct BuildManifestArtifact {
    path: String,
    bytes: u64,
}

#[derive(Serialize)]
struct BuildManifest<'a> {
    schema: u32,
    version: &'a str,
    profile: String,
    package_variant: &'a str,
    runtime_payload: String,
    artifacts: Vec<BuildManifestArtifact>,
}

struct CoreStageRequest<'a> {
    repo: &'a Path,
    output_root: &'a Path,
    include_ocr: bool,
    profile: &'a str,
    lexicon_profile: &'a str,
    tip_dll_x64: Option<&'a Path>,
    overlay_exe_x64: Option<&'a Path>,
    tip_dll_x86: Option<&'a Path>,
    overlay_exe_x86: Option<&'a Path>,
    prepared_lexicon_dir: Option<&'a Path>,
}

pub fn stage_package(opts: &StageOptions<'_>) -> Result<PathBuf> {
    let output_abs = tools::normalize_path(opts.output_root)?;
    stage_core(&CoreStageRequest {
        repo: opts.repo,
        output_root: &output_abs,
        include_ocr: opts.include_ocr,
        profile: opts.profile,
        lexicon_profile: opts.lexicon_profile,
        tip_dll_x64: Some(opts.tip_dll_x64),
        overlay_exe_x64: None,
        tip_dll_x86: Some(opts.tip_dll_x86),
        overlay_exe_x86: None,
        prepared_lexicon_dir: opts.prepared_lexicon_dir,
    })?;

    let runtime = validation::assert_release_payload(&output_abs, opts.version, opts.include_ocr)?;

    if opts.smoke {
        validation::test_staged_engine(
            opts.repo,
            &output_abs,
            &runtime,
            opts.version,
            opts.work_dir,
            opts.commit,
            opts.profile,
        )?;
        if opts.runtime_profile {
            let bin_dir = opts
                .repo
                .join("pinyin-ime/target")
                .join(opts.profile.to_ascii_lowercase());
            validation::run_runtime_hot_cold_perf(
                &bin_dir,
                &output_abs.join("lexicon"),
                opts.work_dir,
            )?;
        }
    }

    let binaries = collect_signable_binaries(&output_abs, &runtime)?;
    for binary in &binaries {
        tools::sign_file(opts.signing, binary)?;
    }

    let runtime_rel = relative_forward(&output_abs, &runtime)?;
    let mut artifacts = Vec::with_capacity(binaries.len());
    for binary in &binaries {
        let bytes = fs::metadata(binary)?.len();
        artifacts.push(BuildManifestArtifact {
            path: relative_forward(&output_abs, binary)?,
            bytes,
        });
    }

    let build_manifest = BuildManifest {
        schema: 1,
        version: opts.version,
        profile: opts.profile.to_ascii_lowercase(),
        package_variant: opts.variant_name,
        runtime_payload: runtime_rel,
        artifacts,
    };
    fs::write(
        output_abs.join("build-manifest.json"),
        serde_json::to_string_pretty(&build_manifest)?,
    )?;

    manifest::write_stage_manifests(&output_abs)?;
    manifest::assert_stage_manifests(&output_abs)?;

    if opts.smoke && opts.include_ocr {
        validation::test_staged_ocr(opts.repo, &output_abs, opts.version, opts.work_dir)?;
    }

    if opts.portable {
        let dist = opts.repo.join("dist");
        fs::create_dir_all(&dist)?;
        let portable_path = dist.join(format!(
            "kaixin-portable-{}-{}-{}-{}.zip",
            opts.variant_name, opts.version, opts.profile, opts.stamp
        ));
        let pending = opts
            .work_dir
            .join(format!("portable-{}.zip", opts.variant_name));
        zip_util::create_zip_from_dir(&output_abs, &pending)?;
        move_file_clean(&pending, &portable_path)?;
        let latest = dist.join(format!("kaixin-portable-{}.zip", opts.variant_name));
        fs::copy(&portable_path, &latest)?;
        println!("Portable ZIP: {}", portable_path.display());
    }

    Ok(runtime)
}

pub fn stage_only(opts: &StageOnlyOptions<'_>) -> Result<PathBuf> {
    let default_output = opts.repo.join("dist/kaixin-package");
    let output_abs = tools::normalize_path(opts.output_root.unwrap_or(&default_output))?;

    stage_core(&CoreStageRequest {
        repo: opts.repo,
        output_root: &output_abs,
        include_ocr: opts.include_ocr,
        profile: opts.profile,
        lexicon_profile: opts.lexicon_profile,
        tip_dll_x64: opts.tip_dll_x64,
        overlay_exe_x64: opts.overlay_exe_x64,
        tip_dll_x86: opts.tip_dll_x86,
        overlay_exe_x86: opts.overlay_exe_x86,
        prepared_lexicon_dir: opts.prepared_lexicon_dir,
    })?;

    manifest::write_stage_manifests(&output_abs)?;

    if opts.zip {
        let mut zip_name = output_abs.as_os_str().to_os_string();
        zip_name.push(".zip");
        let zip_path = PathBuf::from(zip_name);
        if zip_path.exists() {
            fs::remove_file(&zip_path)?;
        }
        zip_util::create_zip_from_dir(&output_abs, &zip_path)?;
        println!("Created zip package: {}", zip_path.display());
    }

    Ok(output_abs)
}

fn stage_core(req: &CoreStageRequest<'_>) -> Result<()> {
    if !matches!(req.profile, "Debug" | "Release") {
        return Err(format!("Unsupported build profile: {}", req.profile).into());
    }
    if !matches!(req.lexicon_profile, "standard" | "full") {
        return Err(format!("Unsupported lexicon profile: {}", req.lexicon_profile).into());
    }

    let repo = tools::normalize_path(req.repo)?;
    let output_root = tools::normalize_path(req.output_root)?;
    let tsf_root = repo.join("tsf-tip");
    let installer_dir = tsf_root.join("installer");
    let profile_lower = req.profile.to_ascii_lowercase();
    let target_bin = repo.join("pinyin-ime/target").join(&profile_lower);

    let (tip_dll_x64, overlay_exe_x64) = resolve_runtime_pair(
        req.tip_dll_x64,
        req.overlay_exe_x64,
        &[
            tsf_root.join("build-current/Release/srf_tsf_tip.dll"),
            tsf_root.join("build-current/srf_tsf_tip.dll"),
            tsf_root.join("build-package/Release/srf_tsf_tip.dll"),
            tsf_root.join("build-package/srf_tsf_tip.dll"),
            tsf_root.join("build-codex/Release/srf_tsf_tip.dll"),
            tsf_root.join("build/Release/srf_tsf_tip.dll"),
            tsf_root.join("build/srf_tsf_tip.dll"),
        ],
        "x64",
    )?;

    let (tip_dll_x86, overlay_exe_x86) = resolve_runtime_pair(
        req.tip_dll_x86,
        req.overlay_exe_x86,
        &[
            tsf_root.join("build-package-x86/Release/srf_tsf_tip.dll"),
            tsf_root.join("build-package-x86/srf_tsf_tip.dll"),
        ],
        "x86",
    )?;

    let bake_lexicon_exe = target_bin.join("bake_lexicon.exe");
    let setup_exe = target_bin.join("srf_ime_setup.exe");
    let desktop_exe = target_bin.join("srf_ime_desktop.exe");
    let engine_exe = target_bin.join("srf_ime_engine.exe");
    let clipboard_svc_exe = target_bin.join("srf_ime_clipboard_svc.exe");

    let desktop_manifest = installer_dir.join("srf_ime_desktop.exe.manifest");
    let user_data_manifest = installer_dir.join("user_data_manifest.json");
    let restart_hosts_ps1 = installer_dir.join("restart_stale_hosts.ps1");
    let export_diag_ps1 = installer_dir.join("export_diagnostics.ps1");

    let version_file = repo.join("VERSION");
    let project_license = repo.join("LICENSE");
    let license_scope = repo.join("LICENSE_SCOPE.md");
    let project_notice = repo.join("NOTICE");
    let third_party_notices = repo.join("THIRD_PARTY_NOTICES.md");

    let generated_license_dir = repo.join("docs/licenses/generated");
    let distribution_license_dir = repo.join("docs/licenses/distribution");
    let lexicon_dir = repo.join("lexicon");
    let font_dir = repo.join("font1");
    let skin_dir = repo.join("skins");
    let assets_dir = repo.join("assets");
    let rapid_ocr_dir = repo.join("RapidOCRLite");

    if !lexicon_dir.is_dir() {
        return Err("No lexicon directory found. Expected repo_root\\lexicon.".into());
    }

    for required in [
        &desktop_exe,
        &desktop_manifest,
        &tip_dll_x64,
        &overlay_exe_x64,
        &tip_dll_x86,
        &overlay_exe_x86,
        &bake_lexicon_exe,
        &setup_exe,
        &engine_exe,
        &clipboard_svc_exe,
        &user_data_manifest,
        &restart_hosts_ps1,
        &export_diag_ps1,
        &version_file,
        &project_license,
        &license_scope,
        &project_notice,
        &third_party_notices,
    ] {
        if !required.is_file() {
            return Err(format!("Missing build output: {}", required.display()).into());
        }
    }

    let model_source = repo.join("pinyin-ime/target/model-data");
    let model_manifest = model_source.join("manifest.sha256");
    let model_entries = parse_model_manifest(&model_manifest)?;

    let tip_hash = tools::sha256_file_hex(&tip_dll_x64)?;
    let x86_tip_hash = tools::sha256_file_hex(&tip_dll_x86)?;
    let package_stamp = Utc::now().format("%Y%m%d%H%M%S");
    let runtime_payload_id = format!(
        "pkg-{package_stamp}-tip64-{}-tip32-{}",
        &tip_hash[..8],
        &x86_tip_hash[..8]
    );
    let runtime_relative_marker = format!("runtime\\{runtime_payload_id}");
    let runtime_output_root = output_root.join("runtime").join(&runtime_payload_id);
    let runtime_output_x64 = runtime_output_root.join("x64");
    let runtime_output_x86 = runtime_output_root.join("x86");

    fs::create_dir_all(&output_root)?;

    let mut managed_entries: HashSet<String> = [
        "current_runtime_payload.txt",
        "package_manifest.sha256",
        "component_manifest.ini",
        "VERSION",
        "restart_stale_hosts.ps1",
        "export_diagnostics.ps1",
        "runtime",
        "srf_ime_setup.exe",
        "srf_ime_desktop.exe",
        "srf_ime_desktop.exe.manifest",
        "model-data",
        "srf_ime_engine.exe",
        "srf_ime_clipboard_svc.exe",
        "user_data_manifest.json",
        "LICENSE",
        "LICENSE_SCOPE.md",
        "NOTICE",
        "licenses",
        "THIRD_PARTY_NOTICES.md",
        "lexicon",
    ]
    .into_iter()
    .map(str::to_ascii_lowercase)
    .collect();

    if font_dir.exists() {
        managed_entries.insert("font1".to_owned());
    }
    if skin_dir.exists() {
        managed_entries.insert("skins".to_owned());
    }
    if assets_dir.exists() {
        managed_entries.insert("assets".to_owned());
    }
    if req.include_ocr && rapid_ocr_dir.exists() {
        managed_entries.insert("rapidocrlite".to_owned());
    }

    for entry in fs::read_dir(&output_root)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if !managed_entries.contains(&name) {
            tools::remove_path_with_retry(&entry.path())?;
        }
    }

    tools::remove_path_with_retry(&output_root.join("runtime"))?;
    fs::create_dir_all(&runtime_output_x64)?;
    fs::create_dir_all(&runtime_output_x86)?;

    copy_file_if_changed(&tip_dll_x64, &runtime_output_x64.join("srf_tsf_tip.dll"))?;
    copy_file_if_changed(&tip_dll_x86, &runtime_output_x86.join("srf_tsf_tip.dll"))?;
    copy_file_if_changed(
        &overlay_exe_x64,
        &runtime_output_x64.join("srf_ime_overlay.exe"),
    )?;
    copy_file_if_changed(
        &overlay_exe_x86,
        &runtime_output_x86.join("srf_ime_overlay.exe"),
    )?;
    copy_file_if_changed(&setup_exe, &output_root.join("srf_ime_setup.exe"))?;

    let model_output = output_root.join("model-data");
    tools::remove_path_with_retry(&model_output)?;
    fs::create_dir_all(&model_output)?;
    for name in MODEL_FILES {
        let hashed_name = &model_entries[name];
        let src = model_source.join(hashed_name);
        if !src.is_file() {
            return Err(format!("Missing model data file: {}", src.display()).into());
        }
        copy_file_if_changed(&src, &model_output.join(hashed_name))?;
    }
    copy_file_if_changed(&model_manifest, &model_output.join("manifest.sha256"))?;

    copy_file_if_changed(&desktop_exe, &output_root.join("srf_ime_desktop.exe"))?;
    copy_file_if_changed(
        &desktop_manifest,
        &output_root.join("srf_ime_desktop.exe.manifest"),
    )?;
    copy_file_if_changed(&engine_exe, &output_root.join("srf_ime_engine.exe"))?;
    copy_file_if_changed(
        &clipboard_svc_exe,
        &output_root.join("srf_ime_clipboard_svc.exe"),
    )?;

    copy_powershell_utf8_bom(
        &restart_hosts_ps1,
        &output_root.join("restart_stale_hosts.ps1"),
    )?;
    copy_powershell_utf8_bom(
        &export_diag_ps1,
        &output_root.join("export_diagnostics.ps1"),
    )?;

    copy_file_if_changed(
        &user_data_manifest,
        &output_root.join("user_data_manifest.json"),
    )?;
    copy_file_if_changed(&version_file, &output_root.join("VERSION"))?;
    copy_file_if_changed(&project_license, &output_root.join("LICENSE"))?;
    copy_file_if_changed(&license_scope, &output_root.join("LICENSE_SCOPE.md"))?;
    copy_file_if_changed(&project_notice, &output_root.join("NOTICE"))?;
    write_utf8_no_bom(
        &third_party_notices,
        &output_root.join("THIRD_PARTY_NOTICES.md"),
    )?;

    let staged_license_dir = output_root.join("licenses");
    if generated_license_dir.exists() || distribution_license_dir.exists() {
        tools::remove_path_with_retry(&staged_license_dir)?;
        fs::create_dir_all(&staged_license_dir)?;
        if distribution_license_dir.is_dir() {
            for entry in fs::read_dir(&distribution_license_dir)? {
                let entry = entry?;
                let path = entry.path();
                if path.is_file() {
                    copy_file_if_changed(&path, &staged_license_dir.join(entry.file_name()))?;
                }
            }
        }
        let rust_license_report = generated_license_dir.join("rust-dependencies.html");
        if rust_license_report.is_file() {
            copy_file_if_changed(
                &rust_license_report,
                &staged_license_dir.join("rust-dependencies.html"),
            )?;
        }
    } else {
        tools::remove_path_with_retry(&staged_license_dir)?;
    }

    fs::write(
        output_root.join("current_runtime_payload.txt"),
        runtime_relative_marker.as_bytes(),
    )?;

    stage_lexicon(
        &repo,
        &lexicon_dir,
        &output_root.join("lexicon"),
        &bake_lexicon_exe,
        req.lexicon_profile,
        req.prepared_lexicon_dir,
    )?;

    if font_dir.is_dir() {
        sync_directory_contents(&font_dir, &output_root.join("font1"), &[], &[])?;
    }
    if skin_dir.is_dir() {
        sync_directory_contents(&skin_dir, &output_root.join("skins"), &[], &[])?;
    }
    if assets_dir.is_dir() {
        sync_directory_contents(&assets_dir, &output_root.join("assets"), &[], &[])?;
    }

    if req.include_ocr && rapid_ocr_dir.is_dir() {
        stage_rapidocr(&rapid_ocr_dir, &output_root.join("RapidOCRLite"))?;
    } else {
        tools::remove_path_with_retry(&output_root.join("RapidOCRLite"))?;
    }

    manifest::trim_package_developer_assets(&repo, &output_root)?;

    println!("Staged package: {}", output_root.display());
    println!("OCR extension: {}", req.include_ocr);
    println!("Translation runtime: external WinTranslator (not bundled)");
    Ok(())
}

fn resolve_runtime_pair(
    tip_override: Option<&Path>,
    overlay_override: Option<&Path>,
    candidates: &[PathBuf],
    arch: &str,
) -> Result<(PathBuf, PathBuf)> {
    let (tip_dll, default_overlay) = if let Some(explicit_tip) = tip_override {
        if !explicit_tip.is_file() {
            return Err(format!("Missing {arch} build output: {}", explicit_tip.display()).into());
        }
        let full_tip = tools::normalize_path(explicit_tip)?;
        let default_ov = full_tip
            .parent()
            .ok_or_else(|| format!("Invalid {arch} TSF DLL path: {}", full_tip.display()))?
            .join("srf_ime_overlay.exe");
        (full_tip, default_ov)
    } else {
        let mut found = None;
        for candidate in candidates {
            if let Some(parent) = candidate.parent() {
                let overlay = parent.join("srf_ime_overlay.exe");
                if candidate.is_file() && overlay.is_file() {
                    found = Some((
                        tools::normalize_path(candidate)?,
                        tools::normalize_path(&overlay)?,
                    ));
                    break;
                }
            }
        }
        found.ok_or_else(|| {
            let checked = candidates
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join("\n");
            format!("Missing co-located {arch} TSF/overlay build outputs. Checked:\n{checked}")
        })?
    };

    let overlay_exe = if let Some(explicit_overlay) = overlay_override {
        if !explicit_overlay.is_file() {
            return Err(format!(
                "Missing {arch} overlay build output: {}",
                explicit_overlay.display()
            )
            .into());
        }
        tools::normalize_path(explicit_overlay)?
    } else {
        default_overlay
    };

    if !overlay_exe.is_file() {
        return Err(format!(
            "Missing TSF/overlay build output: {}",
            overlay_exe.display()
        )
        .into());
    }

    let tip_dir = tip_dll
        .parent()
        .ok_or_else(|| format!("Invalid {arch} TSF DLL directory"))?;
    let ov_dir = overlay_exe
        .parent()
        .ok_or_else(|| format!("Invalid {arch} overlay directory"))?;
    if tools::path_key(tip_dir) != tools::path_key(ov_dir) {
        return Err(format!(
            "{arch} TSF DLL and overlay must come from the same build directory: {} ; {}",
            tip_dll.display(),
            overlay_exe.display()
        )
        .into());
    }

    Ok((tip_dll, overlay_exe))
}

fn parse_model_manifest(manifest_path: &Path) -> Result<HashMap<String, String>> {
    let text = read_utf8(manifest_path)?;
    let line_re = Regex::new(r"^([0-9a-f]{64})\t([a-z0-9_.]+)$")?;
    let mut map = HashMap::with_capacity(MODEL_FILES.len());

    for raw_line in text.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let Some(caps) = line_re.captures(line) else {
            return Err(format!("Invalid model resource manifest entry: {line}").into());
        };
        let hash = &caps[1];
        let name = &caps[2];
        if !MODEL_FILES.contains(&name) || map.contains_key(name) {
            return Err(format!("Invalid model resource manifest entry: {line}").into());
        }
        map.insert(name.to_owned(), format!("{hash}-{name}"));
    }
    if map.len() != MODEL_FILES.len() {
        return Err(format!(
            "Incomplete model resource manifest: {}",
            manifest_path.display()
        )
        .into());
    }
    Ok(map)
}

fn stage_lexicon(
    repo: &Path,
    lexicon_source: &Path,
    lexicon_target: &Path,
    bake_lexicon_exe: &Path,
    lexicon_profile: &str,
    prepared_lexicon_dir: Option<&Path>,
) -> Result<()> {
    let target_abs = tools::normalize_path(lexicon_target)?;

    if let Some(prepared) = prepared_lexicon_dir {
        if !prepared.is_dir() {
            return Err(format!(
                "Prepared lexicon directory not found: {}",
                prepared.display()
            )
            .into());
        }
        let prepared_abs = tools::normalize_path(prepared)?;
        if tools::path_key(&prepared_abs) == tools::path_key(&target_abs)
            || tools::is_strictly_within(&target_abs, &prepared_abs)
            || tools::is_strictly_within(&prepared_abs, &target_abs)
        {
            return Err("Prepared lexicon must come from a different package stage".into());
        }
        println!("Reusing prepared lexicon: {}", prepared_abs.display());
        for required in ["lexicon.pack", "cold_lexicon.sqlite"] {
            if !prepared_abs.join(required).is_file() {
                return Err(format!("Missing prepared lexicon file: {required}").into());
            }
        }
        sync_directory_contents(&prepared_abs, &target_abs, &[], &[])?;
        return Ok(());
    }

    sync_directory_contents(lexicon_source, &target_abs, &["translate"], &[])?;
    tools::remove_path_with_retry(&target_abs.join("translate"))?;

    let lexicon_bin = target_abs.join("lexicon.bin");
    let bake_std_args = vec![
        lexicon_source.as_os_str().to_os_string(),
        lexicon_bin.as_os_str().to_os_string(),
        OsString::from("--profile"),
        OsString::from(lexicon_profile),
    ];
    tools::run_command_checked(bake_lexicon_exe, &bake_std_args, repo, None)?;
    if !lexicon_bin.is_file() {
        return Err(format!("Failed to prebake lexicon.bin: {}", lexicon_bin.display()).into());
    }

    let cold_lexicon = target_abs.join("cold_lexicon.sqlite");
    if !cold_lexicon.is_file() {
        return Err(format!(
            "Missing cold exact-pinyin index; rebuild bake_lexicon.exe: {}",
            cold_lexicon.display()
        )
        .into());
    }

    let hot_lexicon_bin = target_abs.join("hot_lexicon.bin");
    let bake_hot_args = vec![
        lexicon_source.as_os_str().to_os_string(),
        hot_lexicon_bin.as_os_str().to_os_string(),
        OsString::from("--profile"),
        OsString::from("hot"),
    ];
    tools::run_command_checked(bake_lexicon_exe, &bake_hot_args, repo, None)?;
    if !hot_lexicon_bin.is_file() {
        return Err(format!(
            "Failed to prebake hot_lexicon.bin: {}",
            hot_lexicon_bin.display()
        )
        .into());
    }

    pack::create(&target_abs)?;
    Ok(())
}

fn stage_rapidocr(source_dir: &Path, target_dir: &Path) -> Result<()> {
    let dll_source = source_dir.join("rapidocrlite.dll");
    let models_source = source_dir.join("models");
    if !dll_source.is_file() {
        return Err(format!("Missing RapidOCRLite native DLL: {}", dll_source.display()).into());
    }
    if !models_source.is_dir() {
        return Err(format!(
            "Missing RapidOCRLite models directory: {}",
            models_source.display()
        )
        .into());
    }

    fs::create_dir_all(target_dir)?;

    let mut allowed: HashSet<String> = ["rapidocrlite.dll", "models"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    for file in RAPIDOCR_ROOT_FILES {
        allowed.insert(file.to_ascii_lowercase());
    }

    for entry in fs::read_dir(target_dir)? {
        let entry = entry?;
        let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if !allowed.contains(&lower) {
            tools::remove_path_with_retry(&entry.path())?;
        }
    }

    copy_file_if_changed(&dll_source, &target_dir.join("rapidocrlite.dll"))?;
    sync_directory_contents(
        &models_source,
        &target_dir.join("models"),
        &[],
        &[".gitkeep"],
    )?;

    for root_file in RAPIDOCR_ROOT_FILES {
        let src = source_dir.join(root_file);
        if src.is_file() {
            copy_file_if_changed(&src, &target_dir.join(root_file))?;
        }
    }
    Ok(())
}

fn copy_file_if_changed(source: &Path, destination: &Path) -> Result<()> {
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    let src_meta = fs::metadata(source)?;
    let src_mtime = src_meta.modified().ok();
    if let Ok(dst_meta) = fs::metadata(destination) {
        if src_meta.len() == dst_meta.len()
            && src_mtime.is_some()
            && src_mtime == dst_meta.modified().ok()
        {
            return Ok(());
        }
    }
    fs::copy(source, destination)?;
    if let Some(mtime) = src_mtime {
        if let Ok(file) = File::options().write(true).open(destination) {
            let _ = file.set_modified(mtime);
        }
    }
    Ok(())
}

fn copy_powershell_utf8_bom(source: &Path, destination: &Path) -> Result<()> {
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = read_utf8(source)?;
    let mut out = Vec::with_capacity(3 + text.len());
    out.extend_from_slice(b"\xef\xbb\xbf");
    out.extend_from_slice(text.as_bytes());
    fs::write(destination, &out)?;
    if let Ok(mtime) = fs::metadata(source).and_then(|meta| meta.modified()) {
        if let Ok(file) = File::options().write(true).open(destination) {
            let _ = file.set_modified(mtime);
        }
    }
    Ok(())
}

fn write_utf8_no_bom(source: &Path, destination: &Path) -> Result<()> {
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = read_utf8(source)?;
    fs::write(destination, text.as_bytes())?;
    Ok(())
}

fn sync_directory_contents(
    source_dir: &Path,
    dest_dir: &Path,
    exclude_names: &[&str],
    exclude_exact_lower: &[&str],
) -> Result<()> {
    fs::create_dir_all(dest_dir)?;

    let excluded: HashSet<String> = exclude_names
        .iter()
        .chain(exclude_exact_lower.iter())
        .map(|s| s.to_ascii_lowercase())
        .collect();

    let mut source_entries = Vec::new();
    let mut source_names = HashSet::new();
    for entry in fs::read_dir(source_dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let lower = name.to_string_lossy().to_ascii_lowercase();
        if excluded.contains(&lower) {
            continue;
        }
        source_names.insert(lower);
        source_entries.push(entry);
    }

    for existing in fs::read_dir(dest_dir)? {
        let existing = existing?;
        let lower = existing.file_name().to_string_lossy().to_ascii_lowercase();
        if !source_names.contains(&lower) {
            tools::remove_path_with_retry(&existing.path())?;
        }
    }

    for entry in source_entries {
        let src_path = entry.path();
        let dst_path = dest_dir.join(entry.file_name());
        let meta = fs::symlink_metadata(&src_path)?;
        if meta.is_dir() {
            sync_directory_contents(&src_path, &dst_path, exclude_names, exclude_exact_lower)?;
        } else if meta.is_file() {
            copy_file_if_changed(&src_path, &dst_path)?;
        }
    }
    Ok(())
}

fn collect_signable_binaries(stage: &Path, runtime: &Path) -> Result<Vec<PathBuf>> {
    let mut root_exes = Vec::new();
    for entry in fs::read_dir(stage)? {
        let path = entry?.path();
        if fs::symlink_metadata(&path)?.is_file()
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        {
            root_exes.push(path);
        }
    }
    root_exes.sort();

    let mut runtime_bins = Vec::new();
    collect_runtime_binaries(runtime, &mut runtime_bins)?;
    runtime_bins.sort();

    root_exes.extend(runtime_bins);
    Ok(root_exes)
}

fn collect_runtime_binaries(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let meta = fs::symlink_metadata(&path)?;
        if meta.is_dir() && !tools::is_reparse_point(&path)? {
            collect_runtime_binaries(&path, out)?;
        } else if meta.is_file()
            && path.extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("dll") || ext.eq_ignore_ascii_case("exe")
            })
        {
            out.push(path);
        }
    }
    Ok(())
}

fn relative_forward(root: &Path, path: &Path) -> Result<String> {
    let rel = path
        .strip_prefix(root)
        .map_err(|_| format!("Path escaped stage root: {}", path.display()))?;
    Ok(rel.to_string_lossy().replace('\\', "/"))
}

fn move_file_clean(source: &Path, destination: &Path) -> Result<()> {
    if let Err(err) = fs::rename(source, destination) {
        if err.kind() == std::io::ErrorKind::CrossesDevices {
            fs::copy(source, destination)?;
            fs::remove_file(source)?;
        } else {
            return Err(format!(
                "Failed to move {} to {}: {err}",
                source.display(),
                destination.display()
            )
            .into());
        }
    }
    Ok(())
}
