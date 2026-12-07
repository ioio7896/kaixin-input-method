use serde::Deserialize;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::contracts::OrderedMap;
use crate::{checks, contracts, read_utf8, version, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VerifyStage {
    Source,
    Rust,
    Native,
    #[default]
    All,
}

#[derive(Debug, Clone, Default)]
pub struct VerifyOptions {
    pub stage: VerifyStage,
    pub architecture: Option<String>,
    pub build_dir: Option<PathBuf>,
}

#[derive(Deserialize)]
struct VerificationPlan {
    rust_profiles: OrderedMap<Vec<String>>,
    native_architectures: Vec<String>,
    native_target: String,
}

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn load_plan(repo: &Path) -> Result<VerificationPlan> {
    let raw = read_utf8(&repo.join("shared/verification.json"))?;
    Ok(serde_json::from_str(&raw)?)
}

fn run_command(command: &mut Command) -> Result<()> {
    println!("+ {command:?}");
    let status = command.status()?;
    if !status.success() {
        return Err(format!(
            "{} exited with {status}",
            command.get_program().to_string_lossy()
        )
        .into());
    }
    Ok(())
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    let has_ext = Path::new(name).extension().is_some();
    for dir in env::split_paths(&path_var) {
        let direct = dir.join(name);
        if direct.is_file() {
            return Some(direct);
        }
        if cfg!(windows) && !has_ext {
            let with_exe = dir.join(format!("{name}.exe"));
            if with_exe.is_file() {
                return Some(with_exe);
            }
        }
    }
    None
}

fn find_vs_cmake_tool(tool_exe: &str) -> Option<PathBuf> {
    if let Some(pf86) = env::var_os("ProgramFiles(x86)") {
        let vswhere = PathBuf::from(pf86)
            .join("Microsoft Visual Studio")
            .join("Installer")
            .join("vswhere.exe");
        if vswhere.is_file() {
            if let Ok(output) = Command::new(&vswhere)
                .args([
                    "-products",
                    "*",
                    "-requires",
                    "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
                    "-property",
                    "installationPath",
                ])
                .output()
            {
                if output.status.success() {
                    let stdout = String::from_utf8_lossy(&output.stdout);
                    for line in stdout.lines().map(str::trim).filter(|l| !l.is_empty()) {
                        let candidate = PathBuf::from(line)
                            .join("Common7/IDE/CommonExtensions/Microsoft/CMake/CMake/bin")
                            .join(tool_exe);
                        if candidate.is_file() {
                            return Some(candidate);
                        }
                    }
                }
            }
        }
    }

    let pf = env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    let vs_root = pf.join("Microsoft Visual Studio");
    if !vs_root.is_dir() {
        return None;
    }
    let mut candidates = Vec::new();
    if let Ok(years) = fs::read_dir(&vs_root) {
        for year in years.flatten() {
            let year_path = year.path();
            if !year_path.is_dir() {
                continue;
            }
            if let Ok(editions) = fs::read_dir(&year_path) {
                for edition in editions.flatten() {
                    let candidate = edition
                        .path()
                        .join("Common7/IDE/CommonExtensions/Microsoft/CMake/CMake/bin")
                        .join(tool_exe);
                    if candidate.is_file() {
                        candidates.push(candidate);
                    }
                }
            }
        }
    }
    candidates.sort();
    candidates.pop()
}

fn find_cmake() -> Result<PathBuf> {
    if let Some(found) = find_in_path("cmake") {
        return Ok(found);
    }
    if let Some(found) = find_vs_cmake_tool("cmake.exe") {
        return Ok(found);
    }
    Err(
        "Required tool 'cmake' not found; install Visual Studio CMake tools or add cmake to PATH"
            .into(),
    )
}

fn find_ctest(cmake_path: &Path) -> Result<PathBuf> {
    if let Some(parent) = cmake_path.parent() {
        for candidate_name in ["ctest.exe", "ctest"] {
            let sibling = parent.join(candidate_name);
            if sibling.is_file() {
                return Ok(sibling);
            }
        }
    }
    if let Some(found) = find_in_path("ctest") {
        return Ok(found);
    }
    if let Some(found) = find_vs_cmake_tool("ctest.exe") {
        return Ok(found);
    }
    Err(
        "Required tool 'ctest' not found; install Visual Studio CMake tools or add ctest to PATH"
            .into(),
    )
}

fn collect_cpp_format_targets(repo: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for subdir in ["tsf-tip/src", "tsf-tip/include", "tsf-tip/tests"] {
        let dir = repo.join(subdir);
        if dir.is_dir() {
            collect_cpp_recursive(&dir, &mut files);
        }
    }
    files.sort();
    files
}

fn collect_cpp_recursive(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_cpp_recursive(&path, out);
            continue;
        }
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        if name.ends_with(".generated.h") || name == "config_schema.h" {
            continue;
        }
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if matches!(ext.as_str(), "c" | "cpp" | "h" | "hpp" | "ipp") {
            out.push(path);
        }
    }
}

fn run_optional_external_source_linters(repo: &Path) -> Result<()> {
    // Optional ruff check (when bundled under dist/dev-tools or installed on PATH)
    let bundled_ruff = repo.join("dist/dev-tools/python/bin/ruff.exe");
    let ruff = if bundled_ruff.is_file() {
        Some(bundled_ruff)
    } else {
        find_in_path("ruff")
    };
    if let Some(ruff_path) = ruff {
        let mut fmt_cmd = Command::new(&ruff_path);
        fmt_cmd.current_dir(repo).args(["format", "--check", "."]);
        run_command(&mut fmt_cmd)?;

        let mut lint_cmd = Command::new(&ruff_path);
        lint_cmd.current_dir(repo).args(["check", "."]);
        run_command(&mut lint_cmd)?;
    }

    // Optional clang-format 20.1.8 check
    let bundled_cf = repo.join("dist/dev-tools/python/clang_format/data/bin/clang-format.exe");
    let (clang_format, from_bundle) = if bundled_cf.is_file() {
        (Some(bundled_cf), true)
    } else {
        (find_in_path("clang-format"), false)
    };
    if let Some(cf_path) = clang_format {
        let version_out = Command::new(&cf_path)
            .arg("--version")
            .current_dir(repo)
            .output()?;
        let version_text = String::from_utf8_lossy(&version_out.stdout);
        let is_expected_version = version_text.contains("version 20.1.8");
        if from_bundle && !is_expected_version {
            return Err(format!(
                "Expected clang-format 20.1.8, found {}",
                version_text.trim()
            )
            .into());
        }
        if is_expected_version {
            let targets = collect_cpp_format_targets(repo);
            if !targets.is_empty() {
                let mut cmd = Command::new(&cf_path);
                cmd.current_dir(repo)
                    .args(["--dry-run", "--Werror", "--style=file"])
                    .args(&targets);
                run_command(&mut cmd)?;
                println!("clang-format check passed: {} C++ file(s)", targets.len());
            }
        }
    }

    // Optional PSScriptAnalyzer check when bundled
    let psa_module = repo.join("dist/dev-tools/PSScriptAnalyzer/1.24.0/PSScriptAnalyzer.psd1");
    let psa_script = repo.join("scripts/check_powershell.ps1");
    if psa_module.is_file() && psa_script.is_file() {
        let mut cmd = Command::new("powershell");
        cmd.current_dir(repo).args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
            "scripts/check_powershell.ps1",
        ]);
        run_command(&mut cmd)?;
    }

    Ok(())
}

pub fn run_source_verification(repo: &Path) -> Result<()> {
    let mut fmt_cmd = Command::new("cargo");
    fmt_cmd
        .current_dir(repo)
        .args(["fmt", "--all", "--", "--check"]);
    run_command(&mut fmt_cmd)?;

    contracts::check(repo)?;
    version::check_version_consistency(repo)?;
    checks::check_utf8_sources(repo)?;
    checks::check_shared_rules(repo)?;
    checks::check_architecture(repo)?;
    checks::check_installer_sources(repo)?;
    run_optional_external_source_linters(repo)?;

    Ok(())
}

fn isolated_cargo_command(repo: &Path, work_dir: &Path) -> Command {
    let mut command = Command::new("cargo");
    command.current_dir(repo);

    for (key, _) in env::vars_os() {
        let upper = key.to_string_lossy().to_ascii_uppercase();
        if upper.starts_with("SRF_") || upper == "LOCALAPPDATA" || upper == "APPDATA" {
            command.env_remove(&key);
        }
    }

    command
        .env("LOCALAPPDATA", work_dir)
        .env("APPDATA", work_dir)
        .env("SRF_USER_DICT_PATH", work_dir.join("user_dict.kxj"))
        .env("SRF_IME_LOG_LEVEL", "error");
    command
}

pub fn run_rust_verification(repo: &Path, work_dir: &Path) -> Result<()> {
    let plan = load_plan(repo)?;
    fs::create_dir_all(work_dir)?;

    for (profile_name, features) in plan.rust_profiles.iter() {
        println!("Rust profile: {profile_name}");

        let mut clippy = isolated_cargo_command(repo, work_dir);
        clippy
            .args(["clippy", "--workspace", "--all-targets", "--locked"])
            .args(features)
            .args(["--", "-D", "warnings"]);
        run_command(&mut clippy)?;

        let mut test = isolated_cargo_command(repo, work_dir);
        test.args(["test", "--workspace", "--all-targets", "--locked"])
            .args(features);
        run_command(&mut test)?;
    }

    Ok(())
}

pub fn run_native_verification(
    repo: &Path,
    architecture: Option<&str>,
    build_dir: Option<&Path>,
) -> Result<()> {
    if build_dir.is_some() && architecture.is_none() {
        return Err(
            "--build-dir requires --architecture so CMake caches cannot mix architectures".into(),
        );
    }

    let plan = load_plan(repo)?;
    let architectures: Vec<String> = match architecture {
        Some(arch) => {
            if !plan.native_architectures.iter().any(|item| item == arch) {
                return Err(format!(
                    "Unsupported native architecture '{arch}'; expected one of: {}",
                    plan.native_architectures.join(", ")
                )
                .into());
            }
            vec![arch.to_owned()]
        }
        None => plan.native_architectures.clone(),
    };

    let cmake = find_cmake()?;
    let ctest = find_ctest(&cmake)?;

    for arch in architectures {
        let dir = build_dir
            .map(Path::to_path_buf)
            .unwrap_or_else(|| repo.join("dist").join(format!("verify-tsf-{arch}")));

        let mut configure = Command::new(&cmake);
        configure
            .current_dir(repo)
            .args(["-S", "tsf-tip", "-B"])
            .arg(&dir)
            .args(["-A", &arch, "-DBUILD_TESTING=ON"]);
        run_command(&mut configure)?;

        let mut build = Command::new(&cmake);
        build.current_dir(repo).arg("--build").arg(&dir).args([
            "--config",
            "Release",
            "--parallel",
            "1",
            "--target",
            &plan.native_target,
            "--",
            "/nodeReuse:false",
        ]);
        run_command(&mut build)?;

        let mut test = Command::new(&ctest);
        test.current_dir(repo).arg("--test-dir").arg(&dir).args([
            "-C",
            "Release",
            "--output-on-failure",
        ]);
        run_command(&mut test)?;
    }

    Ok(())
}

pub fn run_verify(repo: &Path, opts: &VerifyOptions) -> Result<()> {
    if opts.build_dir.is_some() && opts.architecture.is_none() {
        return Err(
            "--build-dir requires --architecture so CMake caches cannot mix architectures".into(),
        );
    }

    let plan = load_plan(repo)?;
    if let Some(arch) = opts.architecture.as_deref() {
        if !plan.native_architectures.iter().any(|item| item == arch) {
            return Err(format!(
                "Unsupported native architecture '{arch}'; expected one of: {}",
                plan.native_architectures.join(", ")
            )
            .into());
        }
    }

    if matches!(opts.stage, VerifyStage::Source | VerifyStage::All) {
        run_source_verification(repo)?;
    }

    if matches!(opts.stage, VerifyStage::Rust | VerifyStage::All) {
        let parent = repo.join("dist/verification-data");
        fs::create_dir_all(&parent)?;
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let work_dir = parent.join(format!("rust-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&work_dir)?;
        let _guard = TempDirGuard(work_dir.clone());
        run_rust_verification(repo, &work_dir)?;
    }

    if matches!(opts.stage, VerifyStage::Native | VerifyStage::All) {
        run_native_verification(
            repo,
            opts.architecture.as_deref(),
            opts.build_dir.as_deref(),
        )?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_root() -> PathBuf {
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        manifest
            .parent()
            .and_then(Path::parent)
            .expect("workspace root")
            .to_path_buf()
    }

    #[test]
    fn loads_verification_plan_preserving_profile_order() {
        let plan = load_plan(&repo_root()).expect("load shared/verification.json");
        let names: Vec<&str> = plan.rust_profiles.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(names, vec!["headless", "desktop"]);
        assert_eq!(plan.native_architectures, vec!["x64", "Win32"]);
        assert_eq!(plan.native_target, "kaixin_check_targets");
    }

    #[test]
    fn build_dir_without_architecture_is_rejected() {
        let opts = VerifyOptions {
            stage: VerifyStage::Native,
            architecture: None,
            build_dir: Some(PathBuf::from("dist/custom-build")),
        };
        assert!(run_verify(&repo_root(), &opts).is_err());
    }
}
