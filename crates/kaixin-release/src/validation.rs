use regex::Regex;
use serde_json::{json, Map, Value};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::tools;
use crate::{read_utf8, Result};

pub const PE_MACHINE_X64: u16 = 0x8664;
pub const PE_MACHINE_X86: u16 = 0x014c;

const PE_DOS_MAGIC: u16 = 0x5A4D;
const PE_NT_SIG: u32 = 0x0000_4550;
const PE32_MAGIC: u16 = 0x010B;
const PE32_PLUS_MAGIC: u16 = 0x020B;
const PE_DATA_DIR_IMPORT: usize = 1;
const PE_DATA_DIR_RESOURCE: usize = 2;
const PE_DATA_DIR_DELAY_IMPORT: usize = 13;
const RT_VERSION: u32 = 16;
const VS_FFI_SIGNATURE: u32 = 0xFEEF_04BD;
const MAX_VERSION_RESOURCE_BYTES: usize = 2 * 1024 * 1024;
const MAX_IMPORT_DESCRIPTORS: usize = 4096;
const MAX_IMPORT_NAME_BYTES: usize = 512;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

struct PeSection {
    virtual_size: u32,
    virtual_address: u32,
    size_of_raw_data: u32,
    pointer_to_raw_data: u32,
}

struct PeHeaders {
    opt: Vec<u8>,
    magic: u16,
    dd_start: usize,
    num_rvas: u32,
    sections: Vec<PeSection>,
}

impl PeHeaders {
    fn data_directory(&self, index: usize) -> Option<(u32, u32)> {
        let Ok(idx) = u32::try_from(index) else {
            return None;
        };
        if idx >= self.num_rvas {
            return None;
        }
        let off = self.dd_start.checked_add(index.checked_mul(8)?)?;
        if off.checked_add(8)? > self.opt.len() {
            return None;
        }
        Some((read_u32_le(&self.opt, off), read_u32_le(&self.opt, off + 4)))
    }

    fn image_base_32(&self) -> Option<u32> {
        (self.magic == PE32_MAGIC && self.opt.len() >= 32).then(|| read_u32_le(&self.opt, 28))
    }
}

fn read_pe_headers(file: &mut File, path: &Path) -> Result<PeHeaders> {
    let mut dos = [0u8; 64];
    file.read_exact(&mut dos)
        .map_err(|_| format!("Invalid PE file: {}", path.display()))?;
    if read_u16_le(&dos, 0) != PE_DOS_MAGIC {
        return Err(format!("Invalid PE file: {}", path.display()).into());
    }
    let pe_offset = u64::from(read_u32_le(&dos, 0x3C));
    file.seek(SeekFrom::Start(pe_offset))?;

    let mut coff = [0u8; 24];
    file.read_exact(&mut coff)
        .map_err(|_| format!("Truncated PE COFF header: {}", path.display()))?;
    if read_u32_le(&coff, 0) != PE_NT_SIG {
        return Err(format!("Invalid PE signature: {}", path.display()).into());
    }
    let num_sections = usize::from(read_u16_le(&coff, 6));
    let opt_size = usize::from(read_u16_le(&coff, 20));
    if opt_size < 96 {
        return Err(format!("PE optional header too small: {}", path.display()).into());
    }

    let mut opt = vec![0u8; opt_size];
    file.read_exact(&mut opt)?;
    let magic = read_u16_le(&opt, 0);
    let (rva_count_off, dd_start) = match magic {
        PE32_MAGIC => (92usize, 96usize),
        PE32_PLUS_MAGIC => (108usize, 112usize),
        other => {
            return Err(format!(
                "Unsupported PE optional header magic 0x{other:04x}: {}",
                path.display()
            )
            .into());
        }
    };
    if opt.len() < dd_start {
        return Err(format!("PE optional header too small: {}", path.display()).into());
    }
    let num_rvas = read_u32_le(&opt, rva_count_off);

    let mut sec_buf = vec![0u8; num_sections * 40];
    file.read_exact(&mut sec_buf)?;
    let mut sections = Vec::with_capacity(num_sections);
    for chunk in sec_buf.as_chunks::<40>().0 {
        sections.push(PeSection {
            virtual_size: read_u32_le(chunk, 8),
            virtual_address: read_u32_le(chunk, 12),
            size_of_raw_data: read_u32_le(chunk, 16),
            pointer_to_raw_data: read_u32_le(chunk, 20),
        });
    }

    Ok(PeHeaders {
        opt,
        magic,
        dd_start,
        num_rvas,
        sections,
    })
}

pub fn read_pe_machine(path: &Path) -> Result<u16> {
    let mut file =
        File::open(path).map_err(|err| format!("Failed to open PE {}: {err}", path.display()))?;
    let mut dos = [0u8; 64];
    file.read_exact(&mut dos)
        .map_err(|_| format!("Invalid PE file: {}", path.display()))?;
    if read_u16_le(&dos, 0) != PE_DOS_MAGIC {
        return Err(format!("Invalid PE file: {}", path.display()).into());
    }
    let pe_offset = u64::from(read_u32_le(&dos, 0x3C));
    file.seek(SeekFrom::Start(pe_offset))?;
    let mut pe_head = [0u8; 6];
    file.read_exact(&mut pe_head)
        .map_err(|_| format!("Invalid PE header: {}", path.display()))?;
    if read_u32_le(&pe_head, 0) != PE_NT_SIG {
        return Err(format!("Invalid PE signature: {}", path.display()).into());
    }
    Ok(read_u16_le(&pe_head, 4))
}

pub fn read_pe_imports(path: &Path) -> Result<Vec<String>> {
    let mut file =
        File::open(path).map_err(|err| format!("Failed to open PE {}: {err}", path.display()))?;
    let pe = read_pe_headers(&mut file, path)?;
    let mut name_rvas = Vec::new();

    if let Some((imp_rva, _)) = pe
        .data_directory(PE_DATA_DIR_IMPORT)
        .filter(|&(rva, _)| rva != 0)
    {
        let imp_off = rva_to_file_offset(&pe.sections, imp_rva)
            .ok_or_else(|| format!("Cannot locate PE import table: {}", path.display()))?;
        file.seek(SeekFrom::Start(imp_off))?;
        let mut desc = [0u8; 20];
        let mut terminated = false;
        for _ in 0..MAX_IMPORT_DESCRIPTORS {
            file.read_exact(&mut desc)
                .map_err(|_| format!("Truncated PE import descriptor: {}", path.display()))?;
            if desc.iter().all(|&b| b == 0) {
                terminated = true;
                break;
            }
            let name_rva = read_u32_le(&desc, 12);
            if name_rva != 0 {
                name_rvas.push(name_rva);
            }
        }
        if !terminated {
            return Err(format!(
                "PE import table exceeded {MAX_IMPORT_DESCRIPTORS} descriptors: {}",
                path.display()
            )
            .into());
        }
    }

    if let Some((delay_rva, _)) = pe
        .data_directory(PE_DATA_DIR_DELAY_IMPORT)
        .filter(|&(rva, _)| rva != 0)
    {
        let delay_off = rva_to_file_offset(&pe.sections, delay_rva)
            .ok_or_else(|| format!("Cannot locate PE delay-import table: {}", path.display()))?;
        file.seek(SeekFrom::Start(delay_off))?;
        let mut desc = [0u8; 32];
        let mut terminated = false;
        for _ in 0..MAX_IMPORT_DESCRIPTORS {
            file.read_exact(&mut desc)
                .map_err(|_| format!("Truncated PE delay-import descriptor: {}", path.display()))?;
            if desc.iter().all(|&b| b == 0) {
                terminated = true;
                break;
            }
            let attrs = read_u32_le(&desc, 0);
            let raw_name = read_u32_le(&desc, 4);
            if raw_name == 0 {
                continue;
            }
            let name_rva = if (attrs & 1) != 0 {
                raw_name
            } else if let Some(base) = pe.image_base_32() {
                raw_name.checked_sub(base).ok_or_else(|| {
                    format!(
                        "Invalid legacy delay-import VA 0x{raw_name:08x}: {}",
                        path.display()
                    )
                })?
            } else {
                return Err(format!(
                    "Unsupported non-RVA delay-import descriptor in PE32+: {}",
                    path.display()
                )
                .into());
            };
            name_rvas.push(name_rva);
        }
        if !terminated {
            return Err(format!(
                "PE delay-import table exceeded {MAX_IMPORT_DESCRIPTORS} descriptors: {}",
                path.display()
            )
            .into());
        }
    }

    let mut imports = Vec::with_capacity(name_rvas.len());
    for name_rva in name_rvas {
        imports.push(read_c_string_at_rva(
            &mut file,
            &pe.sections,
            name_rva,
            path,
        )?);
    }
    Ok(imports)
}

pub fn read_pe_product_version(path: &Path) -> Result<String> {
    let mut file =
        File::open(path).map_err(|err| format!("Failed to open PE {}: {err}", path.display()))?;
    let pe = read_pe_headers(&mut file, path)?;
    let (res_rva, res_size) = pe
        .data_directory(PE_DATA_DIR_RESOURCE)
        .ok_or_else(|| format!("PE has no resource directory: {}", path.display()))?;
    if res_rva == 0 || res_size == 0 {
        return Err(format!("PE resource directory is empty: {}", path.display()).into());
    }

    let res_root_off = rva_to_file_offset(&pe.sections, res_rva)
        .ok_or_else(|| format!("Cannot locate PE resource section: {}", path.display()))?;

    let type_entries = read_resource_dir_entries(&mut file, res_root_off, 0)?;
    let version_type = type_entries
        .into_iter()
        .find(|&(id, is_dir, _)| is_dir && id == RT_VERSION)
        .ok_or_else(|| format!("PE has no RT_VERSION resource: {}", path.display()))?;

    let name_entries = read_resource_dir_entries(&mut file, res_root_off, version_type.2)?;
    let version_name = name_entries
        .iter()
        .copied()
        .find(|&(id, is_dir, _)| is_dir && id == 1)
        .or_else(|| name_entries.into_iter().find(|&(_, is_dir, _)| is_dir))
        .ok_or_else(|| format!("PE RT_VERSION has no resource entry: {}", path.display()))?;

    let lang_entries = read_resource_dir_entries(&mut file, res_root_off, version_name.2)?;
    for (_, is_dir, data_entry_off) in lang_entries {
        if is_dir {
            continue;
        }
        file.seek(SeekFrom::Start(res_root_off + u64::from(data_entry_off)))?;
        let mut data_entry = [0u8; 16];
        file.read_exact(&mut data_entry)?;
        let data_rva = read_u32_le(&data_entry, 0);
        let data_size = read_u32_le(&data_entry, 4) as usize;
        if data_size == 0 || data_size > MAX_VERSION_RESOURCE_BYTES {
            continue;
        }
        let Some(data_file_off) = rva_to_file_offset(&pe.sections, data_rva) else {
            continue;
        };
        file.seek(SeekFrom::Start(data_file_off))?;
        let mut blob = vec![0u8; data_size];
        file.read_exact(&mut blob)?;
        if let Some(version) = parse_vs_version_info(&blob) {
            return Ok(version);
        }
    }

    Err(format!(
        "ProductVersion not found in PE version resource: {}",
        path.display()
    )
    .into())
}

pub fn assert_release_payload(stage: &Path, version: &str, include_ocr: bool) -> Result<PathBuf> {
    let stage_abs = tools::normalize_path(stage)?;
    let staged_version = read_utf8(&stage_abs.join("VERSION"))?;
    if staged_version.trim() != version {
        return Err(format!("Staged VERSION mismatch: {}", stage.display()).into());
    }

    let marker = read_utf8(&stage_abs.join("current_runtime_payload.txt"))?;
    let marker = marker.trim();
    let runtime_re = Regex::new(r"^runtime[\\/]pkg-[a-zA-Z0-9-]+$")?;
    if !runtime_re.is_match(marker) {
        return Err(format!("Invalid runtime directory: {marker}").into());
    }
    let runtime = tools::ensure_within(&stage_abs, &stage_abs.join(marker.replace('\\', "/")))?;

    for (arch, machine) in [("x64", PE_MACHINE_X64), ("x86", PE_MACHINE_X86)] {
        for file in ["srf_tsf_tip.dll", "srf_ime_overlay.exe"] {
            let binary = runtime.join(arch).join(file);
            assert_pe_machine(&binary, machine)?;
            assert_no_dynamic_vcrt_imports(&binary)?;
        }
    }

    for file in [
        "LICENSE",
        "LICENSE_SCOPE.md",
        "NOTICE",
        "THIRD_PARTY_NOTICES.md",
        "user_data_manifest.json",
        "lexicon/lexicon.pack",
        "lexicon/cold_lexicon.sqlite",
        "assets/kaixin-input.ico",
    ] {
        let full = stage_abs.join(file);
        let len = fs::metadata(&full)
            .map_err(|_| format!("Missing package file: {file}"))?
            .len();
        if len < 1 {
            return Err(format!("Empty package file: {file}").into());
        }
    }

    for file in [
        "srf_ime_setup.exe",
        "srf_ime_engine.exe",
        "srf_ime_desktop.exe",
        "srf_ime_clipboard_svc.exe",
    ] {
        let binary = stage_abs.join(file);
        assert_pe_machine(&binary, PE_MACHINE_X64)?;
        assert_no_dynamic_vcrt_imports(&binary)?;
    }

    let ocr_dir = stage_abs.join("RapidOCRLite");
    if include_ocr {
        assert_pe_machine(&ocr_dir.join("rapidocrlite.dll"), PE_MACHINE_X64)?;
        for file in [
            "PP-OCRv6_det_medium.onnx",
            "PP-OCRv6_det_small.onnx",
            "PP-OCRv6_rec_medium.onnx",
            "PP-OCRv6_rec_small.onnx",
            "ppocrv6_dict.txt",
        ] {
            let full = ocr_dir.join("models").join(file);
            let len = fs::metadata(&full)
                .map_err(|_| format!("Missing OCR model or dictionary: {file}"))?
                .len();
            if len < 1 {
                return Err(format!("Empty OCR model or dictionary: {file}").into());
            }
        }
    } else if fs::symlink_metadata(&ocr_dir).is_ok() {
        return Err("IME-only package contains OCR files".into());
    }

    let forbidden_re = Regex::new(
        r"(?i)^\.?python.*|\.py[cdow]?$|^(user_dict|clipboard_store|ocr_history|runtime_events)\.(sqlite|kxj)|^engine_capability\.",
    )?;
    let mut bad_entries = Vec::new();
    scan_unexpected_entries(&stage_abs, &forbidden_re, &mut bad_entries)?;
    if !bad_entries.is_empty() {
        return Err(format!("Unexpected runtime files: {}", bad_entries.join(", ")).into());
    }

    Ok(runtime)
}

pub fn test_staged_engine(
    repo: &Path,
    stage: &Path,
    runtime: &Path,
    version: &str,
    work: &Path,
    commit: &str,
    profile: &str,
) -> Result<()> {
    let stage_abs = tools::normalize_path(stage)?;
    let runtime_abs = tools::normalize_path(runtime)?;
    let protocol: i64 = read_utf8(&repo.join("shared/engine_protocol_version.txt"))?
        .trim()
        .parse()
        .map_err(|err| format!("Invalid engine_protocol_version.txt: {err}"))?;

    let probes = [
        (
            "x64",
            repo.join(format!(
                "tsf-tip/build-package/{profile}/srf_release_probe.exe"
            )),
        ),
        (
            "x86",
            repo.join(format!(
                "tsf-tip/build-package-x86/{profile}/srf_release_probe.exe"
            )),
        ),
    ];
    let engine = stage_abs.join("srf_ime_engine.exe");

    let mut components = Map::new();
    let engine_meta_raw = tools::run_capture_checked(
        &engine,
        &[OsString::from("--build-info")],
        &stage_abs,
        None,
        None,
        Duration::from_secs(35),
        None,
    )?;
    let engine_meta: Value = serde_json::from_str(&engine_meta_raw)?;
    components.insert("engine".to_owned(), engine_meta);

    let runtime_rel = runtime_abs
        .strip_prefix(&stage_abs)
        .map_err(|_| format!("Runtime path escaped stage: {}", runtime.display()))?
        .to_path_buf();

    for (arch, probe_path) in &probes {
        let dll = runtime_abs.join(arch).join("srf_tsf_tip.dll");
        let meta_raw = tools::run_capture_checked(
            probe_path,
            &[OsString::from("--metadata"), dll.as_os_str().to_os_string()],
            &stage_abs,
            None,
            None,
            Duration::from_secs(35),
            None,
        )?;
        let meta_val: Value = serde_json::from_str(&meta_raw)?;
        components.insert((*arch).to_owned(), meta_val);
    }

    for (name, metadata) in &components {
        let bits = if name == "x86" { 32i64 } else { 64i64 };
        let kind = if name == "engine" { "engine" } else { "tsf" };
        let ok = metadata.get("schema").and_then(Value::as_i64) == Some(1)
            && metadata.get("component").and_then(Value::as_str) == Some(kind)
            && metadata.get("bits").and_then(Value::as_i64) == Some(bits)
            && metadata.get("version").and_then(Value::as_str) == Some(version)
            && metadata.get("protocol").and_then(Value::as_i64) == Some(protocol)
            && metadata.get("git").and_then(Value::as_str) == Some(commit);
        if !ok {
            return Err(format!(
                "Release metadata mismatch for {name} in {}",
                stage.display()
            )
            .into());
        }
    }

    let stage_leaf = tools::leaf_name(&stage_abs);
    let local = work.join(&stage_leaf);
    let isolated = local.join("Programs/kaixin");
    fs::create_dir_all(&isolated)?;

    let mut sources = vec![
        engine.clone(),
        stage_abs.join("VERSION"),
        stage_abs.join("current_runtime_payload.txt"),
    ];
    collect_files_recursive(&stage_abs.join("lexicon"), &mut sources)?;
    collect_files_shallow(&stage_abs.join("model-data"), &mut sources)?;
    for (arch, _) in &probes {
        sources.push(runtime_abs.join(arch).join("srf_tsf_tip.dll"));
    }

    let mut payload = Map::new();
    for source in &sources {
        let rel = source
            .strip_prefix(&stage_abs)
            .map_err(|_| format!("Smoke payload escaped stage: {}", source.display()))?;
        let target = isolated.join(rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(source, &target)?;
        let src_hash = tools::sha256_file_hex(source)?;
        let dst_hash = tools::sha256_file_hex(&target)?;
        if src_hash != dst_hash {
            return Err(format!("Smoke test payload copy differs: {}", rel.display()).into());
        }
        let rel_forward = rel.to_string_lossy().replace('\\', "/");
        payload.insert(rel_forward, Value::String(src_hash));
    }

    let mut checks = Map::new();
    {
        let mut engine_guard = spawn_isolated_engine(&isolated, &local)?;
        for (arch, probe_path) in &probes {
            let dll = isolated
                .join(&runtime_rel)
                .join(arch)
                .join("srf_tsf_tip.dll");
            let probe_raw = tools::run_capture_checked(
                probe_path,
                &[OsString::from("--probe"), dll.as_os_str().to_os_string()],
                &isolated,
                Some(&local),
                None,
                Duration::from_secs(35),
                None,
            )?;
            let probe_val: Value = serde_json::from_str(&probe_raw)?;
            let ok = probe_val.get("handshake").and_then(Value::as_bool) == Some(true)
                && probe_val.get("input").and_then(Value::as_str) == Some("nihao")
                && probe_val.get("matched").and_then(Value::as_bool) == Some(true);
            if !ok {
                return Err(format!("Invalid {arch} nihao smoke result").into());
            }
            checks.insert((*arch).to_owned(), probe_val);
        }
        if engine_guard.has_exited()? {
            return Err("Staged engine exited during release verification".into());
        }
        engine_guard.stop_and_write_log(&local.join("engine.log"));
    }

    let report = json!({
        "schema": 1,
        "version": version,
        "components": components,
        "probes": checks,
        "payload_sha256": payload,
    });
    let report_path = repo.join(format!("dist/release-validation-{stage_leaf}.json"));
    if let Some(parent) = report_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&report_path, serde_json::to_string_pretty(&report)?)?;
    println!("Staged engine and x64/x86 TSF handshake passed");
    Ok(())
}

pub fn test_staged_ocr(repo: &Path, stage: &Path, version: &str, work: &Path) -> Result<()> {
    let models = [
        ("fast", "small-det+small-rec"),
        ("balanced", "small-det+medium-rec"),
        ("accurate", "medium-det+medium-rec"),
    ];
    let image_path = tools::normalize_path(&repo.join("assets/kaixin-input-icon.png"))?;
    let image_str = image_path.to_string_lossy().into_owned();

    let mut input_lines = Vec::with_capacity(10);
    for (profile, _) in &models {
        input_lines.push(serde_json::to_string(&json!({
            "command": "warmup",
            "profile": profile,
            "lang": "zh",
        }))?);
        input_lines.push(serde_json::to_string(&json!({
            "command": "warmup",
            "profile": profile,
            "lang": "en",
        }))?);
        input_lines.push(serde_json::to_string(&json!({
            "image": image_str,
            "profile": profile,
            "lang": "auto",
            "min_score": 0.5,
        }))?);
    }
    input_lines.push(r#"{"command":"quit"}"#.to_owned());
    let mut input_text = input_lines.join("\n");
    input_text.push('\n');

    let isolated = work.join("ocr-user");
    let args: Vec<OsString> = [
        "--tool=ocr",
        "--ocr-worker",
        "--stdio",
        "--validate-installed",
        "--no-fast-mode",
    ]
    .into_iter()
    .map(OsString::from)
    .collect();

    let raw = tools::run_capture_checked(
        &stage.join("srf_ime_desktop.exe"),
        &args,
        stage,
        Some(&isolated),
        Some(input_text.as_bytes()),
        Duration::from_secs(180),
        None,
    )?;

    let mut responses = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            responses.push(serde_json::from_str::<Value>(trimmed)?);
        }
    }
    if responses.len() != 9 {
        return Err(format!("Incomplete OCR smoke responses: got {}", responses.len()).into());
    }

    let expected_text = "\u{5f00}\u{5fc3}\u{8f93}\u{5165}";
    for (idx, (profile, expected_model)) in models.iter().enumerate() {
        let warm = &responses[idx * 3];
        let alias = &responses[idx * 3 + 1];
        let result = &responses[idx * 3 + 2];

        let text_compact: String = result
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .chars()
            .filter(|ch| !ch.is_whitespace())
            .collect();
        let cached_engines = result.get("cached_engines").and_then(Value::as_u64);
        let auto_retry = result
            .get("auto_language_retry")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let ok = warm.get("ok").and_then(Value::as_bool) == Some(true)
            && alias.get("ok").and_then(Value::as_bool) == Some(true)
            && result.get("ok").and_then(Value::as_bool) == Some(true)
            && warm.get("warmed_detection").and_then(Value::as_bool) == Some(true)
            && warm.get("warmed_recognition").and_then(Value::as_bool) == Some(true)
            && alias.get("already_warm").and_then(Value::as_bool) == Some(true)
            && result.get("model_type").and_then(Value::as_str) == Some(*expected_model)
            && text_compact.contains(expected_text)
            && !auto_retry
            && cached_engines.is_some_and(|count| count <= 2);

        if !ok {
            return Err(format!("OCR smoke check failed: {profile}").into());
        }
    }

    let report = json!({
        "version": version,
        "exit_code": 0,
        "responses": responses,
    });
    let report_path = repo.join("dist/ocr-validation-kaixin-package-ocr.json");
    if let Some(parent) = report_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&report_path, serde_json::to_string_pretty(&report)?)?;
    println!("Staged OCR profiles, warmup, and model cache passed");
    Ok(())
}

pub fn run_input_perf(
    repo: &Path,
    bin_dir: &Path,
    lexicon_dir: &Path,
    work_dir: &Path,
    max_p99: u64,
    max_incremental_p99: u64,
) -> Result<()> {
    let isolated = work_dir.join("input-perf-user");
    for (name, first, third) in [
        ("guide_cases.sqlite", "100", "100"),
        ("input_cases.sqlite", "98", "99.5"),
    ] {
        let cases = repo.join("tests").join(name);
        if fs::metadata(&cases)?.len() == 0 {
            return Err(format!("empty corpus: {name}").into());
        }
        let mut args = vec![
            "--lexicon".into(),
            lexicon_dir.as_os_str().to_os_string(),
            "--cases".into(),
            cases.into_os_string(),
            "--min-top1".into(),
            first.into(),
            "--min-top3".into(),
            third.into(),
        ];
        let eval = bin_dir.join("input_eval.exe");
        tools::run_command_checked(&eval, &args, bin_dir, Some(&isolated))?;
        args.push("--interactive".into());
        tools::run_command_checked(&eval, &args, bin_dir, Some(&isolated))?;
    }
    for (incremental, limit) in [(false, max_p99), (true, max_incremental_p99)] {
        let mut args = vec![
            "--lexicon".into(),
            lexicon_dir.as_os_str().to_os_string(),
            "--cases".into(),
            repo.join("tests/input_cases.sqlite").into_os_string(),
            "--all-cases".into(),
            "--warmup".into(),
            "0".into(),
            "--iterations".into(),
            "1".into(),
            "--max-p99-us".into(),
            limit.to_string().into(),
        ];
        if incremental {
            args.push("--incremental".into());
        }
        tools::run_command_checked(
            &bin_dir.join("input_perf.exe"),
            &args,
            bin_dir,
            Some(&isolated),
        )?;
    }
    Ok(())
}

pub fn run_runtime_hot_cold_perf(
    bin_dir: &Path,
    lexicon_dir: &Path,
    work_dir: &Path,
) -> Result<()> {
    let perf = bin_dir.join("input_perf.exe");
    let isolated = work_dir.join("perf-user");
    let args = vec![
        OsString::from("--engine-profile"),
        OsString::from("runtime-hot-cold"),
        OsString::from("--lexicon"),
        lexicon_dir.as_os_str().to_os_string(),
        OsString::from("--workload-size"),
        OsString::from("240"),
        OsString::from("--warmup"),
        OsString::from("1"),
        OsString::from("--iterations"),
        OsString::from("1"),
    ];
    tools::run_command_checked(&perf, &args, bin_dir, Some(&isolated))
}

struct EngineProcessGuard {
    child: Child,
    stdout_handle: Option<JoinHandle<Vec<u8>>>,
    stderr_handle: Option<JoinHandle<Vec<u8>>>,
    log_path: PathBuf,
    stopped: bool,
}

impl EngineProcessGuard {
    fn has_exited(&mut self) -> Result<bool> {
        Ok(self.child.try_wait()?.is_some())
    }

    fn stop_and_write_log(&mut self, log_path: &Path) {
        if self.stopped {
            return;
        }
        self.stopped = true;
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
        let mut combined = Vec::new();
        if let Some(handle) = self.stdout_handle.take() {
            if let Ok(bytes) = handle.join() {
                combined.extend_from_slice(&bytes);
            }
        }
        if let Some(handle) = self.stderr_handle.take() {
            if let Ok(bytes) = handle.join() {
                combined.extend_from_slice(&bytes);
            }
        }
        let _ = fs::write(log_path, &combined);
    }
}

impl Drop for EngineProcessGuard {
    fn drop(&mut self) {
        let log_path = self.log_path.clone();
        self.stop_and_write_log(&log_path);
    }
}

fn spawn_isolated_engine(isolated_dir: &Path, local_dir: &Path) -> Result<EngineProcessGuard> {
    let mut cmd = Command::new(isolated_dir.join("srf_ime_engine.exe"));
    cmd.arg("--no-warmup")
        .current_dir(isolated_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    tools::apply_isolated_env(&mut cmd, local_dir)?;
    let mut child = cmd
        .spawn()
        .map_err(|err| format!("Failed to start staged srf_ime_engine.exe: {err}"))?;
    drop(child.stdin.take());

    let stdout = child
        .stdout
        .take()
        .ok_or("Engine stdout pipe unavailable")?;
    let stderr = child
        .stderr
        .take()
        .ok_or("Engine stderr pipe unavailable")?;

    let stdout_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        let mut reader = stdout;
        let _ = reader.read_to_end(&mut buf);
        buf
    });
    let stderr_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        let mut reader = stderr;
        let _ = reader.read_to_end(&mut buf);
        buf
    });

    Ok(EngineProcessGuard {
        child,
        stdout_handle: Some(stdout_handle),
        stderr_handle: Some(stderr_handle),
        log_path: local_dir.join("engine.log"),
        stopped: false,
    })
}

fn assert_pe_machine(path: &Path, expected: u16) -> Result<()> {
    let actual = read_pe_machine(path)?;
    if actual != expected {
        return Err(format!(
            "Wrong PE architecture: {} (expected 0x{expected:04x}, got 0x{actual:04x})",
            path.display()
        )
        .into());
    }
    Ok(())
}

fn is_forbidden_dynamic_vcrt_dll(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    let leaf = lower.rsplit(['\\', '/']).next().unwrap_or(lower.as_str());
    leaf.starts_with("vcruntime140")
        || leaf.starts_with("msvcp140")
        || leaf.starts_with("concrt140")
}

fn assert_no_dynamic_vcrt_imports(path: &Path) -> Result<()> {
    let imports = read_pe_imports(path)?;
    let mut forbidden: Vec<String> = imports
        .into_iter()
        .filter(|dll| is_forbidden_dynamic_vcrt_dll(dll))
        .collect();
    if !forbidden.is_empty() {
        forbidden.sort();
        forbidden.dedup();
        return Err(format!(
            "Forbidden dynamic MSVC runtime import(s) in {}: {} (binaries must link static CRT)",
            path.display(),
            forbidden.join(", ")
        )
        .into());
    }
    Ok(())
}

fn read_c_string_at_rva(
    file: &mut File,
    sections: &[PeSection],
    rva: u32,
    path: &Path,
) -> Result<String> {
    let off = rva_to_file_offset(sections, rva)
        .ok_or_else(|| format!("Invalid PE import name RVA 0x{rva:08x}: {}", path.display()))?;
    file.seek(SeekFrom::Start(off))?;
    let mut buf = [0u8; MAX_IMPORT_NAME_BYTES];
    let mut filled = 0usize;
    while filled < buf.len() {
        let n = file.read(&mut buf[filled..])?;
        if n == 0 {
            break;
        }
        if let Some(nul) = buf[filled..filled + n].iter().position(|&b| b == 0) {
            return Ok(String::from_utf8_lossy(&buf[..filled + nul]).into_owned());
        }
        filled += n;
    }
    Err(format!(
        "Unterminated PE import DLL name at RVA 0x{rva:08x}: {}",
        path.display()
    )
    .into())
}

fn scan_unexpected_entries(dir: &Path, forbidden: &Regex, out: &mut Vec<String>) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_reparse = tools::is_reparse_point(&path)?;
        if forbidden.is_match(&name) || is_reparse {
            out.push(name);
            continue;
        }
        if fs::symlink_metadata(&path)?.is_dir() {
            scan_unexpected_entries(&path, forbidden, out)?;
        }
    }
    Ok(())
}

fn collect_files_recursive(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)? {
        entries.push(entry?.path());
    }
    entries.sort();
    for path in entries {
        let meta = fs::symlink_metadata(&path)?;
        if meta.is_dir() && !tools::is_reparse_point(&path)? {
            collect_files_recursive(&path, out)?;
        } else if meta.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

fn collect_files_shallow(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if fs::symlink_metadata(&path)?.is_file() {
            entries.push(path);
        }
    }
    entries.sort();
    out.extend(entries);
    Ok(())
}

fn rva_to_file_offset(sections: &[PeSection], rva: u32) -> Option<u64> {
    for sec in sections {
        let span = sec.virtual_size.max(sec.size_of_raw_data);
        if rva >= sec.virtual_address && rva < sec.virtual_address.saturating_add(span) {
            let delta = rva - sec.virtual_address;
            if delta < sec.size_of_raw_data {
                return Some(u64::from(sec.pointer_to_raw_data) + u64::from(delta));
            }
        }
    }
    None
}

fn read_resource_dir_entries(
    file: &mut File,
    res_root_off: u64,
    dir_rel_off: u32,
) -> Result<Vec<(u32, bool, u32)>> {
    file.seek(SeekFrom::Start(res_root_off + u64::from(dir_rel_off)))?;
    let mut header = [0u8; 16];
    file.read_exact(&mut header)?;
    let named_count = usize::from(read_u16_le(&header, 12));
    let id_count = usize::from(read_u16_le(&header, 14));
    let total = named_count + id_count;

    let mut raw = vec![0u8; total * 8];
    file.read_exact(&mut raw)?;
    let mut entries = Vec::with_capacity(total);
    for chunk in raw.as_chunks::<8>().0 {
        let name_or_id = read_u32_le(chunk, 0);
        let offset_to_data = read_u32_le(chunk, 4);
        let is_dir = (offset_to_data & 0x8000_0000) != 0;
        let rel_off = offset_to_data & 0x7FFF_FFFF;
        entries.push((name_or_id, is_dir, rel_off));
    }
    Ok(entries)
}

struct VersionNode<'a> {
    key: String,
    value: &'a [u8],
    children: &'a [u8],
}

fn parse_version_node(slice: &[u8]) -> Option<(VersionNode<'_>, usize)> {
    if slice.len() < 6 {
        return None;
    }
    let w_length = usize::from(read_u16_le(slice, 0));
    let w_value_length = usize::from(read_u16_le(slice, 2));
    let w_type = read_u16_le(slice, 4);
    if w_length < 6 {
        return None;
    }
    let node_end = w_length.min(slice.len());
    let node_slice = &slice[..node_end];

    let mut pos = 6;
    let mut key_units = Vec::new();
    while pos + 2 <= node_slice.len() {
        let unit = read_u16_le(node_slice, pos);
        pos += 2;
        if unit == 0 {
            break;
        }
        key_units.push(unit);
    }
    let key = String::from_utf16_lossy(&key_units);

    let val_start = align4(pos).min(node_slice.len());
    let val_byte_len = if w_type == 1 {
        w_value_length.saturating_mul(2)
    } else {
        w_value_length
    };
    let val_end = val_start.saturating_add(val_byte_len).min(node_slice.len());
    let value = &node_slice[val_start..val_end];
    let children_start = align4(val_end).min(node_slice.len());
    let children = &node_slice[children_start..node_slice.len()];

    Some((
        VersionNode {
            key,
            value,
            children,
        },
        align4(w_length).min(slice.len()),
    ))
}

fn parse_vs_version_info(blob: &[u8]) -> Option<String> {
    let (root, _) = parse_version_node(blob)?;

    let mut fixed_fallback = None;
    if root.value.len() >= 52 && read_u32_le(root.value, 0) == VS_FFI_SIGNATURE {
        let ms = read_u32_le(root.value, 16);
        let ls = read_u32_le(root.value, 20);
        fixed_fallback = Some(format!(
            "{}.{}.{}.{}",
            ms >> 16,
            ms & 0xFFFF,
            ls >> 16,
            ls & 0xFFFF
        ));
    }

    let mut offset = 0;
    while offset + 6 <= root.children.len() {
        let Some((child, advance)) = parse_version_node(&root.children[offset..]) else {
            break;
        };
        if child.key.eq_ignore_ascii_case("StringFileInfo") {
            if let Some(version) = find_product_version_in_sfi(child.children) {
                return Some(version);
            }
        }
        if advance == 0 {
            break;
        }
        offset += advance;
    }

    fixed_fallback
}

fn find_product_version_in_sfi(sfi_children: &[u8]) -> Option<String> {
    let mut table_off = 0;
    while table_off + 6 <= sfi_children.len() {
        let Some((table, table_adv)) = parse_version_node(&sfi_children[table_off..]) else {
            break;
        };
        let mut entry_off = 0;
        while entry_off + 6 <= table.children.len() {
            let Some((entry, entry_adv)) = parse_version_node(&table.children[entry_off..]) else {
                break;
            };
            if entry.key.eq_ignore_ascii_case("ProductVersion") {
                let text = decode_utf16_nul_trimmed(entry.value);
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_owned());
                }
            }
            if entry_adv == 0 {
                break;
            }
            entry_off += entry_adv;
        }
        if table_adv == 0 {
            break;
        }
        table_off += table_adv;
    }
    None
}

fn decode_utf16_nul_trimmed(bytes: &[u8]) -> String {
    let mut units = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        let unit = u16::from_le_bytes(*pair);
        if unit == 0 {
            break;
        }
        units.push(unit);
    }
    String::from_utf16_lossy(&units)
}

fn align4(value: usize) -> usize {
    (value + 3) & !3
}

fn read_u16_le(slice: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([slice[offset], slice[offset + 1]])
}

fn read_u32_le(slice: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        slice[offset],
        slice[offset + 1],
        slice[offset + 2],
        slice[offset + 3],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn make_temp_file(label: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "kaixin-pe-test-{label}-{}-{id}.exe",
            std::process::id()
        ))
    }

    fn encode_utf16_nul(text: &str) -> Vec<u8> {
        let mut out = Vec::new();
        for unit in text.encode_utf16() {
            out.extend_from_slice(&unit.to_le_bytes());
        }
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    fn build_version_node(key: &str, w_type: u16, value: &[u8], children: &[u8]) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(&0u16.to_le_bytes()); // wLength placeholder
        let w_value_len: u16 = if w_type == 1 {
            (value.len() / 2) as u16
        } else {
            value.len() as u16
        };
        buf.extend_from_slice(&w_value_len.to_le_bytes());
        buf.extend_from_slice(&w_type.to_le_bytes());
        buf.extend_from_slice(&encode_utf16_nul(key));
        while buf.len() % 4 != 0 {
            buf.push(0);
        }
        buf.extend_from_slice(value);
        if !children.is_empty() {
            while buf.len() % 4 != 0 {
                buf.push(0);
            }
            buf.extend_from_slice(children);
        }
        let total_len = buf.len() as u16;
        buf[0..2].copy_from_slice(&total_len.to_le_bytes());
        buf
    }

    fn build_synthetic_pe(is_pe64: bool, version_blob: &[u8]) -> Vec<u8> {
        let pe_offset: usize = 0x80;
        let opt_size: usize = if is_pe64 { 240 } else { 224 };
        let rsrc_rva: u32 = 0x2000;
        let rsrc_raw_off: usize = 0x400;

        // Build minimal 3-level .rsrc section:
        // 0x00: Level 1 dir (16) + 1 entry (8) = 24 bytes
        // 0x18: Level 2 dir (16) + 1 entry (8) = 24 bytes
        // 0x30: Level 3 dir (16) + 1 entry (8) = 24 bytes
        // 0x48: IMAGE_RESOURCE_DATA_ENTRY (16 bytes)
        // 0x58: version_blob
        let mut rsrc = vec![0u8; 0x58];
        // Level 1: 1 ID entry (RT_VERSION = 16 -> subdir at 0x18)
        rsrc[14..16].copy_from_slice(&1u16.to_le_bytes());
        rsrc[16..20].copy_from_slice(&RT_VERSION.to_le_bytes());
        rsrc[20..24].copy_from_slice(&(0x8000_0000u32 | 0x18).to_le_bytes());
        // Level 2: 1 ID entry (1 -> subdir at 0x30)
        rsrc[0x18 + 14..0x18 + 16].copy_from_slice(&1u16.to_le_bytes());
        rsrc[0x18 + 16..0x18 + 20].copy_from_slice(&1u32.to_le_bytes());
        rsrc[0x18 + 20..0x18 + 24].copy_from_slice(&(0x8000_0000u32 | 0x30).to_le_bytes());
        // Level 3: 1 ID entry (0x0409 -> data entry at 0x48)
        rsrc[0x30 + 14..0x30 + 16].copy_from_slice(&1u16.to_le_bytes());
        rsrc[0x30 + 16..0x30 + 20].copy_from_slice(&0x0409u32.to_le_bytes());
        rsrc[0x30 + 20..0x30 + 24].copy_from_slice(&0x48u32.to_le_bytes());
        // Data entry
        rsrc[0x48..0x4C].copy_from_slice(&(rsrc_rva + 0x58).to_le_bytes());
        rsrc[0x4C..0x50].copy_from_slice(&(version_blob.len() as u32).to_le_bytes());
        rsrc.extend_from_slice(version_blob);

        let mut image = vec![0u8; rsrc_raw_off + rsrc.len()];
        // DOS header
        image[0..2].copy_from_slice(&PE_DOS_MAGIC.to_le_bytes());
        image[0x3C..0x40].copy_from_slice(&(pe_offset as u32).to_le_bytes());
        // PE + COFF header
        image[pe_offset..pe_offset + 4].copy_from_slice(&PE_NT_SIG.to_le_bytes());
        let machine = if is_pe64 {
            PE_MACHINE_X64
        } else {
            PE_MACHINE_X86
        };
        image[pe_offset + 4..pe_offset + 6].copy_from_slice(&machine.to_le_bytes());
        image[pe_offset + 6..pe_offset + 8].copy_from_slice(&1u16.to_le_bytes()); // 1 section
        image[pe_offset + 20..pe_offset + 22].copy_from_slice(&(opt_size as u16).to_le_bytes());

        // Optional header
        let opt_off = pe_offset + 24;
        let magic = if is_pe64 { PE32_PLUS_MAGIC } else { PE32_MAGIC };
        image[opt_off..opt_off + 2].copy_from_slice(&magic.to_le_bytes());
        let (rva_count_off, dd_start) = if is_pe64 { (108, 112) } else { (92, 96) };
        image[opt_off + rva_count_off..opt_off + rva_count_off + 4]
            .copy_from_slice(&16u32.to_le_bytes());
        image[opt_off + dd_start + 16..opt_off + dd_start + 20]
            .copy_from_slice(&rsrc_rva.to_le_bytes());
        image[opt_off + dd_start + 20..opt_off + dd_start + 24]
            .copy_from_slice(&(rsrc.len() as u32).to_le_bytes());

        // Section header (.rsrc)
        let sec_off = opt_off + opt_size;
        image[sec_off..sec_off + 5].copy_from_slice(b".rsrc");
        image[sec_off + 8..sec_off + 12].copy_from_slice(&(rsrc.len() as u32).to_le_bytes());
        image[sec_off + 12..sec_off + 16].copy_from_slice(&rsrc_rva.to_le_bytes());
        image[sec_off + 16..sec_off + 20].copy_from_slice(&(rsrc.len() as u32).to_le_bytes());
        image[sec_off + 20..sec_off + 24].copy_from_slice(&(rsrc_raw_off as u32).to_le_bytes());

        // Section data
        image[rsrc_raw_off..rsrc_raw_off + rsrc.len()].copy_from_slice(&rsrc);
        image
    }

    #[test]
    fn parses_pe32_and_pe32_plus_product_version() {
        let mut ffi = vec![0u8; 52];
        ffi[0..4].copy_from_slice(&VS_FFI_SIGNATURE.to_le_bytes());
        ffi[16..20].copy_from_slice(&((2026u32 << 16) | 1203).to_le_bytes());
        ffi[20..24].copy_from_slice(&(1234u32 << 16).to_le_bytes());

        let prod_entry = build_version_node(
            "ProductVersion",
            1,
            &encode_utf16_nul("2026.1203.1234"),
            &[],
        );
        let string_table = build_version_node("080404b0", 1, &[], &prod_entry);
        let sfi = build_version_node("StringFileInfo", 1, &[], &string_table);
        let vs_with_sfi = build_version_node("VS_VERSION_INFO", 0, &ffi, &sfi);

        // PE32 (Inno Setup style) with StringFileInfo
        let pe32_path = make_temp_file("pe32");
        fs::write(&pe32_path, build_synthetic_pe(false, &vs_with_sfi)).unwrap();
        assert_eq!(read_pe_machine(&pe32_path).unwrap(), PE_MACHINE_X86);
        assert_eq!(
            read_pe_product_version(&pe32_path).unwrap(),
            "2026.1203.1234"
        );
        let _ = fs::remove_file(&pe32_path);

        // PE32+ (x64 style) with StringFileInfo
        let pe64_path = make_temp_file("pe64");
        fs::write(&pe64_path, build_synthetic_pe(true, &vs_with_sfi)).unwrap();
        assert_eq!(read_pe_machine(&pe64_path).unwrap(), PE_MACHINE_X64);
        assert_eq!(
            read_pe_product_version(&pe64_path).unwrap(),
            "2026.1203.1234"
        );
        let _ = fs::remove_file(&pe64_path);

        // Fallback to VS_FIXEDFILEINFO when StringFileInfo is absent
        let vs_ffi_only = build_version_node("VS_VERSION_INFO", 0, &ffi, &[]);
        let ffi_path = make_temp_file("ffi");
        fs::write(&ffi_path, build_synthetic_pe(true, &vs_ffi_only)).unwrap();
        assert_eq!(
            read_pe_product_version(&ffi_path).unwrap(),
            "2026.1203.1234.0"
        );
        let _ = fs::remove_file(&ffi_path);
    }

    fn build_synthetic_pe_with_imports(
        is_pe64: bool,
        imports: &[&str],
        delay_imports: &[&str],
    ) -> Vec<u8> {
        let pe_offset: usize = 0x80;
        let opt_size: usize = if is_pe64 { 240 } else { 224 };
        let idata_rva: u32 = 0x2000;
        let idata_raw_off: usize = 0x400;

        let mut idata = Vec::new();
        let imp_table_off = (!imports.is_empty()).then(|| {
            let off = idata.len();
            idata.resize(off + (imports.len() + 1) * 20, 0);
            off
        });
        let delay_table_off = (!delay_imports.is_empty()).then(|| {
            let off = idata.len();
            idata.resize(off + (delay_imports.len() + 1) * 32, 0);
            off
        });

        if let Some(table_off) = imp_table_off {
            for (idx, dll) in imports.iter().enumerate() {
                let name_rva = idata_rva + idata.len() as u32;
                idata.extend_from_slice(dll.as_bytes());
                idata.push(0);
                let desc_off = table_off + idx * 20;
                idata[desc_off + 12..desc_off + 16].copy_from_slice(&name_rva.to_le_bytes());
            }
        }
        if let Some(table_off) = delay_table_off {
            for (idx, dll) in delay_imports.iter().enumerate() {
                let name_rva = idata_rva + idata.len() as u32;
                idata.extend_from_slice(dll.as_bytes());
                idata.push(0);
                let desc_off = table_off + idx * 32;
                idata[desc_off..desc_off + 4].copy_from_slice(&1u32.to_le_bytes());
                idata[desc_off + 4..desc_off + 8].copy_from_slice(&name_rva.to_le_bytes());
            }
        }
        if idata.is_empty() {
            idata.resize(16, 0);
        }

        let mut image = vec![0u8; idata_raw_off + idata.len()];
        image[0..2].copy_from_slice(&PE_DOS_MAGIC.to_le_bytes());
        image[0x3C..0x40].copy_from_slice(&(pe_offset as u32).to_le_bytes());
        image[pe_offset..pe_offset + 4].copy_from_slice(&PE_NT_SIG.to_le_bytes());
        let machine = if is_pe64 {
            PE_MACHINE_X64
        } else {
            PE_MACHINE_X86
        };
        image[pe_offset + 4..pe_offset + 6].copy_from_slice(&machine.to_le_bytes());
        image[pe_offset + 6..pe_offset + 8].copy_from_slice(&1u16.to_le_bytes());
        image[pe_offset + 20..pe_offset + 22].copy_from_slice(&(opt_size as u16).to_le_bytes());

        let opt_off = pe_offset + 24;
        let magic = if is_pe64 { PE32_PLUS_MAGIC } else { PE32_MAGIC };
        image[opt_off..opt_off + 2].copy_from_slice(&magic.to_le_bytes());
        let (rva_count_off, dd_start) = if is_pe64 { (108, 112) } else { (92, 96) };
        image[opt_off + rva_count_off..opt_off + rva_count_off + 4]
            .copy_from_slice(&16u32.to_le_bytes());
        if let Some(table_off) = imp_table_off {
            let off = opt_off + dd_start + PE_DATA_DIR_IMPORT * 8;
            image[off..off + 4].copy_from_slice(&(idata_rva + table_off as u32).to_le_bytes());
            image[off + 4..off + 8]
                .copy_from_slice(&(((imports.len() + 1) * 20) as u32).to_le_bytes());
        }
        if let Some(table_off) = delay_table_off {
            let off = opt_off + dd_start + PE_DATA_DIR_DELAY_IMPORT * 8;
            image[off..off + 4].copy_from_slice(&(idata_rva + table_off as u32).to_le_bytes());
            image[off + 4..off + 8]
                .copy_from_slice(&(((delay_imports.len() + 1) * 32) as u32).to_le_bytes());
        }

        let sec_off = opt_off + opt_size;
        image[sec_off..sec_off + 6].copy_from_slice(b".idata");
        image[sec_off + 8..sec_off + 12].copy_from_slice(&(idata.len() as u32).to_le_bytes());
        image[sec_off + 12..sec_off + 16].copy_from_slice(&idata_rva.to_le_bytes());
        image[sec_off + 16..sec_off + 20].copy_from_slice(&(idata.len() as u32).to_le_bytes());
        image[sec_off + 20..sec_off + 24].copy_from_slice(&(idata_raw_off as u32).to_le_bytes());
        image[idata_raw_off..idata_raw_off + idata.len()].copy_from_slice(&idata);
        image
    }

    #[test]
    fn parses_pe_imports_and_rejects_dynamic_vcrt() {
        let clean_x64 = make_temp_file("imports-clean-x64");
        fs::write(
            &clean_x64,
            build_synthetic_pe_with_imports(
                true,
                &["KERNEL32.dll", "USER32.dll"],
                &["d2d1.dll", "DWrite.dll"],
            ),
        )
        .unwrap();
        assert_eq!(
            read_pe_imports(&clean_x64).unwrap(),
            vec!["KERNEL32.dll", "USER32.dll", "d2d1.dll", "DWrite.dll"]
        );
        assert_no_dynamic_vcrt_imports(&clean_x64).unwrap();
        let _ = fs::remove_file(&clean_x64);

        let no_imports = make_temp_file("imports-empty");
        fs::write(&no_imports, build_synthetic_pe_with_imports(true, &[], &[])).unwrap();
        assert!(read_pe_imports(&no_imports).unwrap().is_empty());
        assert_no_dynamic_vcrt_imports(&no_imports).unwrap();
        let _ = fs::remove_file(&no_imports);

        let bad_x64 = make_temp_file("imports-vcrt-x64");
        fs::write(
            &bad_x64,
            build_synthetic_pe_with_imports(true, &["KERNEL32.dll", "VCRUNTIME140.dll"], &[]),
        )
        .unwrap();
        let err = assert_no_dynamic_vcrt_imports(&bad_x64)
            .unwrap_err()
            .to_string();
        assert!(err.contains("VCRUNTIME140.dll"), "unexpected error: {err}");
        let _ = fs::remove_file(&bad_x64);

        let bad_x86 = make_temp_file("imports-vcrt-x86");
        fs::write(
            &bad_x86,
            build_synthetic_pe_with_imports(
                false,
                &["KERNEL32.dll", "vcruntime140_1.dll", "MSVCP140.dll"],
                &[],
            ),
        )
        .unwrap();
        let err = assert_no_dynamic_vcrt_imports(&bad_x86)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("vcruntime140_1.dll"),
            "unexpected error: {err}"
        );
        assert!(err.contains("MSVCP140.dll"), "unexpected error: {err}");
        let _ = fs::remove_file(&bad_x86);

        let bad_delay = make_temp_file("imports-delay-vcrt");
        fs::write(
            &bad_delay,
            build_synthetic_pe_with_imports(true, &["KERNEL32.dll"], &["VCRUNTIME140.dll"]),
        )
        .unwrap();
        assert!(assert_no_dynamic_vcrt_imports(&bad_delay).is_err());
        let _ = fs::remove_file(&bad_delay);
    }
}
