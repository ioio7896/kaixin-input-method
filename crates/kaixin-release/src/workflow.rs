use chrono::{FixedOffset, Utc};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::env;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::options::{Options, Variant};
use crate::{
    checks, contracts, corpus, lexicon_checks, publish, read_utf8, stage, tools, validation,
    verify, version, Result,
};

const HEADLESS: &[&str] = &[
    "srf_ime_engine",
    "srf_ime_setup",
    "srf_ime_clipboard_svc",
    "bake_lexicon",
];
const DESKTOP: &[&str] = &["srf_ime_desktop", "input_perf", "input_eval"];
const NATIVE_DIRS: [&str; 2] = ["tsf-tip/build-package", "tsf-tip/build-package-x86"];

struct Build<'a> {
    options: &'a Options,
    repo: PathBuf,
    target: PathBuf,
    profile: &'static str,
    rust_flags: Option<String>,
}

pub fn run(options: &Options) -> Result<()> {
    let repo = env::current_dir()?;
    if options.dry_run {
        println!("{}", describe(options));
        return Ok(());
    }
    if !cfg!(windows) {
        return Err("the build requires Windows MSVC".into());
    }
    let dist = repo.join("dist");
    fs::create_dir_all(&dist)?;
    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dist.join(".release.lock"))?;
    lock.try_lock()
        .map_err(|error| format!("cannot lock the build directory: {error}"))?;

    let build = Build {
        options,
        target: repo.join("pinyin-ime/target"),
        profile: if options.debug { "Debug" } else { "Release" },
        rust_flags: (!options.debug).then(|| release_rustflags(&repo)),
        repo,
    };
    build.execute(&dist)
}

fn describe(options: &Options) -> String {
    if options.check {
        return "Check source encoding, contracts, installer sources, corpus and lexicons".into();
    }
    let profile = if options.debug { "Debug" } else { "Release" };
    let rust = if options.skip_cargo {
        "reuse Rust"
    } else {
        "build Rust"
    };
    let native = if options.skip_cmake {
        "reuse x64/x86 TSF"
    } else {
        "build x64/x86 TSF"
    };
    let variants = options
        .variants
        .iter()
        .map(|v| v.name())
        .collect::<Vec<_>>()
        .join(", ");
    let mut steps = format!(
        "{profile}: prepare model resources and lexicons; {rust}; {native}; stage {variants}"
    );
    if options.verify {
        steps.push_str("; run source, Rust and native checks");
    }
    if options.smoke {
        steps.push_str("; validate staged runtime");
    }
    if options.perf {
        steps.push_str("; enforce both input P99 limits");
    }
    if options.release {
        steps.push_str("; publish timestamped installers and a source ZIP");
    }
    steps
}

impl Build<'_> {
    fn execute(&self, dist: &Path) -> Result<()> {
        let git_prefix = capture(self.command("git").args(["rev-parse", "--show-prefix"]))?;
        if !git_prefix.trim().is_empty() {
            return Err("run cargo xtask from the repository root".into());
        }
        let commit = capture(
            self.command("git")
                .args(["rev-parse", "--short=12", "HEAD"]),
        )?;
        let commit = commit.trim();
        self.check_toolchain()?;

        if self.options.verify {
            self.run(self.cargo().args(["fmt", "--all", "--", "--check"]))?;
            checks::check_release_source_encoding(&self.repo)?;
            checks::check_installer_sources(&self.repo)?;
            contracts::check(&self.repo)?;
            checks::check_shared_rules(&self.repo)?;
            checks::check_architecture(&self.repo)?;
        }

        let signing = if !self.options.check {
            if !self.options.skip_cmake {
                tools::find_cmake()?;
            }
            if self.options.release {
                tools::find_iscc()?;
                tools::resolve_signing(self.options.sign, self.options.sign_required)?
            } else {
                tools::resolve_signing(self.options.sign, self.options.sign_required)?
            }
        } else {
            tools::SigningConfig {
                enabled: false,
                signtool: None,
                cert_sha1: None,
                pfx_path: None,
                pfx_password: None,
                timestamp_url: None,
            }
        };

        let shanghai = Utc::now().with_timezone(&FixedOffset::east_opt(8 * 3600).unwrap());
        let stamp = shanghai.format("%Y%m%d-%H%M%S").to_string();
        let release_ver = if self.options.release {
            let ver = format!(
                "{}.{}.{}",
                shanghai.format("%Y"),
                shanghai.format("%m%d").to_string().parse::<u32>()?,
                shanghai.format("%H%M").to_string().parse::<u32>()?
            );
            if self.repo.join(format!("kaixin-source-{ver}.zip")).exists()
                || dist.join(format!("release-{ver}.json")).exists()
            {
                return Err(format!(
                    "version {ver} was already published; retry in the next minute"
                )
                .into());
            }
            version::set_release_version(&self.repo, &ver)?;
            println!("Release version {ver}");
            ver
        } else {
            read_utf8(&self.repo.join("VERSION"))?.trim().to_owned()
        };

        if self.options.clean {
            self.clean()?;
        }
        if self.options.regenerate_lexicons {
            self.regenerate_lexicons()?;
        }
        if self.options.rebuild_corpus {
            remove_file(&self.repo.join("pinyin-ime/data/corpus.txt"))?;
        }
        corpus::build(&self.repo)?;
        if self.options.verify || !self.options.release {
            lexicon_checks::check(&self.repo)?;
        }
        if self.options.check {
            println!("Source and lexicon preparation passed");
            return Ok(());
        }

        self.prepare_model_resources()?;

        let work = dist.join(format!(".release-work-{stamp}-{}", std::process::id()));
        fs::create_dir(&work)?;
        let result = self.execute_build_stages(dist, &work, commit, &release_ver, &stamp, &signing);
        let cleanup_res = self.remove_build_directory(&work);
        result?;
        cleanup_res
    }

    fn execute_build_stages(
        &self,
        dist: &Path,
        work: &Path,
        commit: &str,
        release_ver: &str,
        stamp: &str,
        signing: &tools::SigningConfig,
    ) -> Result<()> {
        if self.options.verify {
            verify::run_rust_verification(&self.repo, work)?;
        }
        self.rust_artifacts(commit)?;
        self.native_artifacts(commit)?;
        if self.options.check_skins && !self.options.release {
            checks::check_skins(&self.repo)?;
        }

        let tip_x64 = self
            .repo
            .join("tsf-tip/build-package")
            .join(self.profile)
            .join("srf_tsf_tip.dll");
        let tip_x86 = self
            .repo
            .join("tsf-tip/build-package-x86")
            .join(self.profile)
            .join("srf_tsf_tip.dll");

        let mut prepared_variant: Option<&'static str> = None;
        for variant in &self.options.variants {
            let output_root = dist.join(format!("kaixin-package-{}", variant.name()));
            let prepared_lexicon_dir =
                prepared_variant.map(|prev| dist.join(format!("kaixin-package-{prev}/lexicon")));
            let runtime_profile = self.options.release && self.options.smoke;
            stage::stage_package(&stage::StageOptions {
                repo: &self.repo,
                output_root: &output_root,
                include_ocr: *variant == Variant::Ocr,
                profile: self.profile,
                lexicon_profile: "standard",
                tip_dll_x64: &tip_x64,
                tip_dll_x86: &tip_x86,
                prepared_lexicon_dir: prepared_lexicon_dir.as_deref(),
                version: release_ver,
                stamp,
                commit,
                variant_name: variant.name(),
                work_dir: work,
                smoke: self.options.smoke,
                runtime_profile,
                portable: self.options.portable,
                signing,
            })?;
            prepared_variant = Some(variant.name());
        }

        if self.options.perf {
            let perf_variant = prepared_variant
                .ok_or("cannot run --perf-smoke without at least one staged package variant")?;
            let bin_dir = self.target.join(self.profile.to_ascii_lowercase());
            let lexicon_dir = dist.join(format!("kaixin-package-{perf_variant}/lexicon"));
            let max_p99 = u64::from(self.options.perf_max_p99.unwrap_or(40000));
            let max_incremental_p99 =
                u64::from(self.options.perf_max_incremental_p99.unwrap_or(10000));
            validation::run_input_perf(
                &self.repo,
                &bin_dir,
                &lexicon_dir,
                work,
                max_p99,
                max_incremental_p99,
            )?;
        }

        if self.options.collect_logs {
            checks::collect_logs(&self.repo)?;
        }

        if self.options.release {
            let verification = if self.options.verify && self.options.smoke {
                "passed"
            } else {
                "skipped_by_request"
            };
            publish::publish_release(
                &self.repo,
                work,
                release_ver,
                stamp,
                verification,
                signing,
                &self.options.variants,
            )?;
        }
        Ok(())
    }

    fn regenerate_lexicons(&self) -> Result<()> {
        let core_dir = self.repo.join("lexicon/core");
        let zh_ext_dir = self.repo.join("lexicon/zh-ext");
        fs::create_dir_all(&core_dir)?;
        for name in [
            "kaixin_explicit.txt",
            "kaixin_polyphone.txt",
            "kaixin_pronunciation_aliases.txt",
        ] {
            let src = zh_ext_dir.join(name);
            let dst = core_dir.join(name);
            if src.exists() {
                if dst.exists() {
                    fs::remove_file(&dst)?;
                }
                fs::rename(&src, &dst)?;
            }
        }
        let mut build_ai = self.cargo();
        build_ai.current_dir(self.repo.join("pinyin-ime")).args([
            "run",
            "--locked",
            "--offline",
            "--features",
            "dev-tools",
            "--bin",
            "build_ai_lexicons",
        ]);
        self.run(&mut build_ai)?;

        let python = tools::find_tool("python.exe", &[])?;
        for script in [
            "scripts/optimize_lexicons.py",
            "scripts/build_short_hot_lexicons.py",
        ] {
            let mut cmd = Command::new(&python);
            cmd.current_dir(&self.repo).arg(self.repo.join(script));
            self.run(&mut cmd)?;
        }
        Ok(())
    }

    fn check_toolchain(&self) -> Result<()> {
        let requirements: Value =
            serde_json::from_str(&read_utf8(&self.repo.join("release-toolchain.json"))?)?;
        for name in ["cargo", "rustc"] {
            let installed = capture(self.command(name).arg("--version"))?;
            if installed.split_whitespace().nth(1) != requirements[name].as_str() {
                return Err(format!(
                    "expected {name} {}; found {}",
                    requirements[name],
                    installed.trim()
                )
                .into());
            }
        }
        let host = capture(self.command("rustc").arg("-vV"))?;
        if !host
            .lines()
            .any(|line| line == "host: x86_64-pc-windows-msvc")
        {
            return Err("the build requires x64 Windows MSVC Rust".into());
        }
        Ok(())
    }

    fn prepare_model_resources(&self) -> Result<()> {
        let output = self.target.join("model-data");
        if self.options.skip_cargo {
            let generator = self
                .target
                .join(self.profile.to_ascii_lowercase())
                .join("bake_model.exe");
            return self.run(
                self.command(
                    generator
                        .to_str()
                        .ok_or("model generator path is not Unicode")?,
                )
                .arg(&self.repo)
                .arg(&output),
            );
        }
        let mut command = self.cargo();
        command.args([
            "run",
            "--locked",
            "-p",
            "kaixin-pinyin",
            "--bin",
            "bake_model",
        ]);
        if !self.options.debug {
            command.arg("--release");
        }
        if let Some(flags) = &self.rust_flags {
            command.env("CARGO_ENCODED_RUSTFLAGS", flags);
        }
        self.run(command.arg("--").arg(&self.repo).arg(&output))
    }

    fn rust_artifacts(&self, commit: &str) -> Result<()> {
        if !self.options.skip_cargo {
            self.compile_rust(HEADLESS, true)?;
            self.compile_rust(DESKTOP, false)?;
        }
        let bin = self.target.join(self.profile.to_ascii_lowercase());
        let base = HEADLESS
            .iter()
            .chain(DESKTOP)
            .map(|name| bin.join(format!("{name}.exe")));
        self.artifact_stamp("rust", commit, base, self.options.skip_cargo)
    }

    fn native_artifacts(&self, commit: &str) -> Result<()> {
        if !self.options.skip_cmake {
            publish::build_native_tsf(&self.repo, self.profile, self.options.verify)?;
        }
        let artifacts = NATIVE_DIRS.into_iter().flat_map(|directory| {
            [
                "srf_tsf_tip.dll",
                "srf_ime_overlay.exe",
                "srf_release_probe.exe",
            ]
            .map(|name| self.repo.join(directory).join(self.profile).join(name))
        });
        self.artifact_stamp("native", commit, artifacts, self.options.skip_cmake)
    }

    fn artifact_stamp(
        &self,
        component: &str,
        commit: &str,
        artifacts: impl IntoIterator<Item = PathBuf>,
        reuse: bool,
    ) -> Result<()> {
        let mut inputs = if component == "native" {
            vec![
                "Cargo.toml",
                "Cargo.lock",
                "crates/kaixin-tip-ffi",
                "crates/kaixin-common",
                "tsf-tip/CMakeLists.txt",
                "tsf-tip/build_tip_ffi.cmake",
                "tsf-tip/src",
                "tsf-tip/include",
                "tsf-tip/srf_tsf_tip.def",
                "tsf-tip/tests/release_probe.cpp",
                "shared",
            ]
        } else {
            vec![
                "Cargo.toml",
                "Cargo.lock",
                ".cargo/config.toml",
                "pinyin-ime",
                "crates/kaixin-core",
                "crates/kaixin-pinyin",
                "crates/kaixin-platform",
                "crates/kaixin-clipboard",
                "crates/kaixin-capture",
                "crates/kaixin-translate",
                "crates/kaixin-common",
                "shared",
                "lexicon",
                "assets",
                "icons",
            ]
        };
        inputs.extend(["VERSION", "release-toolchain.json"]);
        let listed = capture(
            self.command("git")
                .args([
                    "ls-files",
                    "-z",
                    "--cached",
                    "--others",
                    "--exclude-standard",
                    "--",
                ])
                .args(inputs),
        )?;
        let mut paths = listed
            .split_terminator('\0')
            .map(|path| self.repo.join(path))
            .filter(|path| path.is_file())
            .collect::<Vec<_>>();
        if component != "native" {
            let external_model_inputs = [
                "pinyin-ime/data/corpus.txt",
                "pinyin-ime/data/pinyin_supported_chars.txt",
                "pinyin-ime/data/syllables.txt",
                "pinyin-ime/data/s2t_chars.sqlite",
                "pinyin-ime/data/symbol_catalog.tsv",
            ];
            paths.retain(|path| {
                !external_model_inputs
                    .iter()
                    .any(|input| path == &self.repo.join(input))
            });
        }
        paths.sort_unstable();
        paths.dedup();
        let mut hash = Sha256::new();
        hash.update(commit.as_bytes());
        if component != "native" {
            hash.update(self.rust_flags.as_deref().unwrap_or("").as_bytes());
            if self.rust_flags.is_none() {
                for name in ["CARGO_ENCODED_RUSTFLAGS", "RUSTFLAGS"] {
                    hash.update(env::var(name).unwrap_or_default());
                    hash.update([0]);
                }
            }
        }
        for path in paths.into_iter().chain(artifacts) {
            hash.update(
                path.strip_prefix(&self.repo)?
                    .as_os_str()
                    .as_encoded_bytes(),
            );
            hash.update([0]);
            let mut file_hash = Sha256::new();
            let mut file =
                File::open(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            io::copy(&mut file, &mut file_hash)?;
            hash.update(file_hash.finalize());
        }
        let fingerprint = format!("{:x}\n", hash.finalize());
        let stamp = self
            .repo
            .join(format!("dist/.build-{component}-{}.sha256", self.profile));
        if reuse {
            if fs::read_to_string(&stamp).ok().as_deref() != Some(&fingerprint) {
                return Err(format!("missing or stale {component} artifacts for {}; build that component before reusing it", self.profile).into());
            }
        } else {
            fs::write(stamp, fingerprint)?;
        }
        Ok(())
    }

    fn compile_rust(&self, binaries: &[&str], headless: bool) -> Result<()> {
        let mut command = self.cargo();
        command.args([
            "build",
            "--locked",
            "-p",
            "pinyin-ime",
            "--features",
            "dev-tools",
        ]);
        if !self.options.debug {
            command.arg("--release");
        }
        if headless {
            command.arg("--no-default-features");
        }
        for binary in binaries {
            command.args(["--bin", binary]);
        }
        if let Some(flags) = &self.rust_flags {
            command.env("CARGO_ENCODED_RUSTFLAGS", flags);
        }
        self.run(&mut command)
    }

    fn clean(&self) -> Result<()> {
        self.remove_build_directory(&self.target)?;
        for directory in NATIVE_DIRS {
            self.remove_build_directory(&self.repo.join(directory))?;
        }
        Ok(())
    }

    fn remove_build_directory(&self, path: &Path) -> Result<()> {
        let resolved = match path.canonicalize() {
            Ok(path) => path,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        let root = self.repo.canonicalize()?;
        if resolved == root || !resolved.starts_with(root) {
            return Err(
                format!("build directory escaped the repository: {}", path.display()).into(),
            );
        }
        fs::remove_dir_all(path)?;
        Ok(())
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command.current_dir(&self.repo);
        command
    }

    fn cargo(&self) -> Command {
        let mut command = self.command("cargo");
        command.env("CARGO_TARGET_DIR", &self.target);
        command
    }

    fn run(&self, command: &mut Command) -> Result<()> {
        if !self.options.quiet {
            println!("+ {command:?}");
        }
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
}

fn capture(command: &mut Command) -> Result<String> {
    let Output {
        status,
        stdout,
        stderr,
    } = command.output()?;
    if !status.success() {
        return Err(format!(
            "{} exited with {status}: {}",
            command.get_program().to_string_lossy(),
            String::from_utf8_lossy(&stderr)
        )
        .into());
    }
    Ok(String::from_utf8(stdout)?)
}

fn remove_file(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn release_rustflags(repo: &Path) -> String {
    let user = env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_default();
    let cargo = env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| user.join(".cargo"));
    let rustup = env::var_os("RUSTUP_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| user.join(".rustup"));
    let plain = env::var("RUSTFLAGS").unwrap_or_default();
    rustflags(
        env::var("CARGO_ENCODED_RUSTFLAGS").ok().as_deref(),
        &plain,
        [
            (user.as_path(), "/build/user"),
            (repo, "/build/kaixin"),
            (cargo.as_path(), "/build/cargo"),
            (rustup.as_path(), "/build/rustup"),
        ],
    )
}

fn has_static_crt_flag(flags: &[String]) -> bool {
    let mut enabled = false;
    let mut iter = flags.iter();
    while let Some(flag) = iter.next() {
        let spec = if flag == "-C" || flag == "--codegen" {
            iter.next().map(String::as_str)
        } else if let Some(rest) = flag.strip_prefix("-C") {
            Some(rest)
        } else {
            flag.strip_prefix("--codegen=")
        };
        if let Some(features) = spec.and_then(|s| s.strip_prefix("target-feature=")) {
            for feature in features.split(',') {
                match feature {
                    "+crt-static" => enabled = true,
                    "-crt-static" => enabled = false,
                    _ => {}
                }
            }
        }
    }
    enabled
}

fn rustflags<'a>(
    encoded: Option<&str>,
    plain: &str,
    mappings: impl IntoIterator<Item = (&'a Path, &'a str)>,
) -> String {
    let mut flags = match encoded {
        Some(encoded) => encoded
            .split('\x1f')
            .filter(|flag| !flag.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>(),
        None => plain.split_whitespace().map(str::to_owned).collect(),
    };
    if !has_static_crt_flag(&flags) {
        flags.push("-C".to_owned());
        flags.push("target-feature=+crt-static".to_owned());
    }
    for (path, replacement) in mappings {
        let native = path.to_string_lossy();
        if native.is_empty() {
            continue;
        }
        flags.push(format!("--remap-path-prefix={native}={replacement}"));
        let slash = native.replace('\\', "/");
        if slash != native {
            flags.push(format!("--remap-path-prefix={slash}={replacement}"));
        }
    }
    flags.join("\x1f")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoded_rustflags_preserve_precedence_and_paths_with_spaces() {
        let flags = rustflags(
            Some("--cfg\x1fexample=\"two words\""),
            "--cfg ignored",
            [(Path::new("G:\\workspace with spaces"), "/build/kaixin")],
        );
        assert_eq!(
            flags.split('\x1f').collect::<Vec<_>>(),
            [
                "--cfg",
                "example=\"two words\"",
                "-C",
                "target-feature=+crt-static",
                "--remap-path-prefix=G:\\workspace with spaces=/build/kaixin",
                "--remap-path-prefix=G:/workspace with spaces=/build/kaixin",
            ]
        );
        assert_eq!(
            rustflags(Some(""), "--cfg ignored", []),
            "-C\x1ftarget-feature=+crt-static"
        );
        assert_eq!(
            rustflags(None, "-C debuginfo=1", []),
            "-C\x1fdebuginfo=1\x1f-C\x1ftarget-feature=+crt-static"
        );
    }

    #[test]
    fn release_rustflags_enables_static_crt_without_duplicates() {
        assert_eq!(
            rustflags(Some("-C\x1ftarget-feature=+crt-static"), "", []),
            "-C\x1ftarget-feature=+crt-static"
        );
        assert_eq!(
            rustflags(None, "-Ctarget-feature=+crt-static", []),
            "-Ctarget-feature=+crt-static"
        );
        assert_eq!(
            rustflags(None, "-C target-feature=+sse4.2,+crt-static", []),
            "-C\x1ftarget-feature=+sse4.2,+crt-static"
        );
        assert_eq!(
            rustflags(None, "--codegen=target-feature=+crt-static", []),
            "--codegen=target-feature=+crt-static"
        );
        assert_eq!(
            rustflags(None, "-C target-feature=-crt-static", []),
            "-C\x1ftarget-feature=-crt-static\x1f-C\x1ftarget-feature=+crt-static"
        );

        let flags = release_rustflags(Path::new("G:\\workspace"));
        let tokens: Vec<String> = flags.split('\x1f').map(str::to_owned).collect();
        assert!(has_static_crt_flag(&tokens));
        if env::var_os("CARGO_ENCODED_RUSTFLAGS").is_none() && env::var_os("RUSTFLAGS").is_none() {
            assert!(tokens
                .windows(2)
                .any(|pair| pair[0] == "-C" && pair[1] == "target-feature=+crt-static"));
        }
    }
}
