use std::env;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

mod checks;
mod contracts;
mod corpus;
mod lexicon_checks;
mod manifest;
mod options;
mod pack;
mod publish;
mod stage;
mod tools;
mod validation;
mod verify;
mod version;
mod workflow;
mod zip_util;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn read_utf8(path: &Path) -> Result<String> {
    let data = fs::read(path)?;
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&data);
    Ok(std::str::from_utf8(data)
        .map_err(|error| format!("{}: {error}", path.display()))?
        .to_owned())
}

fn text_files(root: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_dir() {
            files.extend(text_files(&path)?);
        } else if kind.is_file()
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("txt"))
        {
            files.push(path);
        }
    }
    files.sort_unstable();
    Ok(files)
}

fn is_han(ch: char) -> bool {
    matches!(ch as u32, 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff | 0x20000..=0x2ebef)
}

fn run_contracts(repo: &Path, args: &[String]) -> Result<()> {
    match args {
        [] => contracts::generate(repo),
        [flag] if flag == "--check" => contracts::check(repo),
        _ => Err("usage: cargo xtask contracts [--check]".into()),
    }
}

fn run_check_sources(repo: &Path, args: &[String]) -> Result<()> {
    let mut utf8 = false;
    let mut shared_rules = false;
    let mut architecture = false;
    let mut privacy = false;
    let mut open_source = false;
    let mut release_mode = false;
    let mut toolchain = false;
    let mut check_version = false;
    let mut installer_sources = false;
    let mut package_manifest = false;
    let mut ai_data = false;
    let mut all = false;
    let mut any_selected = false;

    for arg in args {
        match arg.as_str() {
            "--utf8" => {
                utf8 = true;
                any_selected = true;
            }
            "--shared-rules" => {
                shared_rules = true;
                any_selected = true;
            }
            "--architecture" => {
                architecture = true;
                any_selected = true;
            }
            "--privacy" => {
                privacy = true;
                any_selected = true;
            }
            "--open-source" => {
                open_source = true;
                any_selected = true;
            }
            "--release" => {
                release_mode = true;
            }
            "--toolchain" => {
                toolchain = true;
                any_selected = true;
            }
            "--version" => {
                check_version = true;
                any_selected = true;
            }
            "--installer-sources" => {
                installer_sources = true;
                any_selected = true;
            }
            "--package-manifest" => {
                package_manifest = true;
                any_selected = true;
            }
            "--ai-data" => {
                ai_data = true;
                any_selected = true;
            }
            "--all" => {
                all = true;
                any_selected = true;
            }
            other => return Err(format!("unknown check-sources option: {other}").into()),
        }
    }

    if !any_selected {
        utf8 = true;
        shared_rules = true;
        architecture = true;
        installer_sources = true;
        check_version = true;
    }

    if all {
        contracts::check(repo)?;
        checks::check_utf8_sources(repo)?;
        checks::check_shared_rules(repo)?;
        checks::check_architecture(repo)?;
        checks::check_installer_sources(repo)?;
        version::check_version_consistency(repo)?;
        checks::check_release_toolchain(repo)?;
        checks::check_public_privacy(repo)?;
        checks::check_open_source_readiness(repo, release_mode)?;
        checks::check_package_manifests(repo)?;
        return Ok(());
    }

    if utf8 {
        checks::check_utf8_sources(repo)?;
    }
    if shared_rules {
        checks::check_shared_rules(repo)?;
    }
    if architecture {
        checks::check_architecture(repo)?;
    }
    if installer_sources {
        checks::check_installer_sources(repo)?;
    }
    if check_version {
        version::check_version_consistency(repo)?;
    }
    if toolchain {
        checks::check_release_toolchain(repo)?;
    }
    if privacy {
        checks::check_public_privacy(repo)?;
    }
    if open_source {
        checks::check_open_source_readiness(repo, release_mode)?;
    }
    if ai_data {
        checks::verify_ai_generated_data(repo)?;
    }
    if package_manifest {
        checks::check_package_manifests(repo)?;
    }
    Ok(())
}

fn run_verify_cli(repo: &Path, args: &[String]) -> Result<()> {
    let mut stage = verify::VerifyStage::All;
    let mut stage_set = false;
    let mut architecture: Option<String> = None;
    let mut build_dir: Option<PathBuf> = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let (name, value) = arg.split_once('=').unwrap_or((arg, ""));
        let mut flag_value = || {
            if !value.is_empty() {
                return Ok(value.to_owned());
            }
            iter.next()
                .cloned()
                .ok_or_else(|| format!("{name} requires a value"))
        };
        match name {
            "source" if !stage_set => {
                stage = verify::VerifyStage::Source;
                stage_set = true;
            }
            "rust" if !stage_set => {
                stage = verify::VerifyStage::Rust;
                stage_set = true;
            }
            "native" if !stage_set => {
                stage = verify::VerifyStage::Native;
                stage_set = true;
            }
            "all" if !stage_set => {
                stage = verify::VerifyStage::All;
                stage_set = true;
            }
            "--architecture" => {
                architecture = Some(flag_value()?);
            }
            "--build-dir" => {
                build_dir = Some(PathBuf::from(flag_value()?));
            }
            other => return Err(format!("unknown verify argument: {other}").into()),
        }
    }
    verify::run_verify(
        repo,
        &verify::VerifyOptions {
            stage,
            architecture,
            build_dir,
        },
    )
}

fn run_stage_cli(repo: &Path, args: &[String]) -> Result<()> {
    let mut output_root: Option<PathBuf> = None;
    let mut include_ocr = false;
    let mut profile = String::from("Release");
    let mut lexicon_profile = String::from("standard");
    let mut tip_dll_x64: Option<PathBuf> = None;
    let mut overlay_exe_x64: Option<PathBuf> = None;
    let mut tip_dll_x86: Option<PathBuf> = None;
    let mut overlay_exe_x86: Option<PathBuf> = None;
    let mut prepared_lexicon_dir: Option<PathBuf> = None;
    let mut zip = false;

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let (name, value) = arg.split_once('=').unwrap_or((arg, ""));
        let mut flag_value = || {
            if !value.is_empty() {
                return Ok(value.to_owned());
            }
            iter.next()
                .cloned()
                .ok_or_else(|| format!("{name} requires a value"))
        };
        match name {
            "--output-root" => output_root = Some(PathBuf::from(flag_value()?)),
            "--include-ocr" => {
                let raw = flag_value()?;
                include_ocr = matches!(raw.as_str(), "1" | "true" | "TRUE" | "yes");
            }
            "--profile" => profile = flag_value()?,
            "--lexicon-profile" => lexicon_profile = flag_value()?,
            "--tip-dll-x64" => tip_dll_x64 = Some(PathBuf::from(flag_value()?)),
            "--overlay-exe-x64" => overlay_exe_x64 = Some(PathBuf::from(flag_value()?)),
            "--tip-dll-x86" => tip_dll_x86 = Some(PathBuf::from(flag_value()?)),
            "--overlay-exe-x86" => overlay_exe_x86 = Some(PathBuf::from(flag_value()?)),
            "--prepared-lexicon-dir" => prepared_lexicon_dir = Some(PathBuf::from(flag_value()?)),
            "--zip" => zip = true,
            other => return Err(format!("unknown stage argument: {other}").into()),
        }
    }

    let staged = stage::stage_only(&stage::StageOnlyOptions {
        repo,
        output_root: output_root.as_deref(),
        include_ocr,
        profile: &profile,
        lexicon_profile: &lexicon_profile,
        tip_dll_x64: tip_dll_x64.as_deref(),
        overlay_exe_x64: overlay_exe_x64.as_deref(),
        tip_dll_x86: tip_dll_x86.as_deref(),
        overlay_exe_x86: overlay_exe_x86.as_deref(),
        prepared_lexicon_dir: prepared_lexicon_dir.as_deref(),
        zip,
    })?;
    println!("Staged package: {}", staged.display());
    Ok(())
}

fn run_version_cli(repo: &Path, args: &[String]) -> Result<()> {
    match args {
        [] => {
            let ver = version::timestamp_version_now();
            version::set_release_version(repo, &ver)?;
            println!("Updated release version: {ver}");
            Ok(())
        }
        [flag] if flag == "--check" => {
            version::check_version_consistency(repo)?;
            println!("Release version consistent");
            Ok(())
        }
        [ver] => {
            version::set_release_version(repo, ver)?;
            println!("Updated release version: {ver}");
            Ok(())
        }
        _ => Err("usage: cargo xtask set-version [--check | <version>]".into()),
    }
}

fn run() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let repo = env::current_dir()?;
    match args.as_slice() {
        [command, path] if command == "corpus" => corpus::build(Path::new(path)),
        [command, path] if command == "check-lexicons" => lexicon_checks::check(Path::new(path)),
        [command, path] if command == "pack-lexicons" => pack::create(Path::new(path)),
        [command, rest @ ..] if command == "contracts" => run_contracts(&repo, rest),
        [command, rest @ ..] if command == "check-sources" => run_check_sources(&repo, rest),
        [command, rest @ ..] if command == "verify" => run_verify_cli(&repo, rest),
        [command, rest @ ..] if command == "stage" => run_stage_cli(&repo, rest),
        [command] if command == "check-skins" => checks::check_skins(&repo),
        [command] if command == "collect-logs" => checks::collect_logs(&repo),
        [command, rest @ ..] if command == "set-version" => run_version_cli(&repo, rest),
        [command, path] if command == "verify-manifests" => {
            manifest::assert_stage_manifests(Path::new(path))
        }
        [command, path] if command == "write-manifests" => {
            manifest::write_stage_manifests(Path::new(path))
        }
        [command, args @ ..] if matches!(command.as_str(), "build" | "release" | "check") => {
            let options = options::parse(command, args)?;
            if options.help {
                print!("{}", options::HELP);
                Ok(())
            } else {
                workflow::run(&options)
            }
        }
        [] => workflow::run(&options::parse("release", &[])?),
        [help] if help == "--help" || help == "-h" => {
            print!("{}", options::HELP);
            Ok(())
        }
        _ => Err("usage: cargo xtask --help".into()),
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("kaixin-release: {error}");
        std::process::exit(1);
    }
}
