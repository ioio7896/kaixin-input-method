use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::Result;

const DEFAULT_TIMESTAMP_URL: &str = "http://timestamp.digicert.com";

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Default)]
pub struct SigningConfig {
    pub enabled: bool,
    pub signtool: Option<PathBuf>,
    pub cert_sha1: Option<String>,
    pub pfx_path: Option<PathBuf>,
    pub pfx_password: Option<String>,
    pub timestamp_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CaptureResult {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

pub fn find_on_path(name: &str) -> Option<PathBuf> {
    let direct = Path::new(name);
    if direct.components().count() > 1 && direct.is_file() {
        return Some(direct.to_path_buf());
    }

    let path_var = env::var_os("PATH")?;
    let has_ext = Path::new(name).extension().is_some();

    #[cfg(windows)]
    let exts: Vec<String> = if has_ext {
        Vec::new()
    } else {
        env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_owned())
            .split(';')
            .filter(|ext| !ext.is_empty())
            .map(str::to_owned)
            .collect()
    };

    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
        #[cfg(windows)]
        if !has_ext {
            for ext in &exts {
                let with_ext = dir.join(format!("{name}{ext}"));
                if with_ext.is_file() {
                    return Some(with_ext);
                }
            }
        }
    }
    None
}

pub fn find_tool(name: &str, extra_candidates: &[PathBuf]) -> Result<PathBuf> {
    if let Some(found) = find_on_path(name) {
        return Ok(found);
    }
    for candidate in extra_candidates {
        if candidate.is_file() {
            return Ok(candidate.clone());
        }
    }
    Err(format!("Required release tool not found: {name}").into())
}

pub fn find_cmake() -> Result<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(program_files_x86) = env::var_os("ProgramFiles(x86)") {
        let vswhere =
            PathBuf::from(program_files_x86).join("Microsoft Visual Studio/Installer/vswhere.exe");
        if vswhere.is_file() {
            let args: Vec<OsString> = [
                "-products",
                "*",
                "-requires",
                "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
                "-property",
                "installationPath",
            ]
            .into_iter()
            .map(OsString::from)
            .collect();
            let cwd = vswhere.parent().unwrap_or_else(|| Path::new("."));
            if let Ok(result) = run_capture(
                &vswhere,
                &args,
                cwd,
                None,
                None,
                Duration::from_secs(30),
                None,
            ) {
                if result.exit_code == 0 {
                    for line in result.stdout.lines() {
                        let trimmed = line.trim();
                        if !trimmed.is_empty() {
                            candidates.push(PathBuf::from(trimmed).join(
                                "Common7/IDE/CommonExtensions/Microsoft/CMake/CMake/bin/cmake.exe",
                            ));
                        }
                    }
                }
            }
        }
    }
    find_tool("cmake.exe", &candidates)
}

pub fn find_ctest(cmake: &Path) -> Result<PathBuf> {
    let parent = cmake
        .parent()
        .ok_or_else(|| format!("Invalid cmake path: {}", cmake.display()))?;
    let ctest = parent.join("ctest.exe");
    if !ctest.is_file() {
        return Err(format!("Required release tool not found: {}", ctest.display()).into());
    }
    Ok(ctest)
}

pub fn find_iscc() -> Result<PathBuf> {
    let mut candidates = Vec::new();
    for root in unique_program_files_roots() {
        for version in ["7", "6"] {
            candidates.push(root.join(format!("Inno Setup {version}/ISCC.exe")));
        }
    }
    find_tool("ISCC.exe", &candidates)
}

pub fn resolve_signing(requested: bool, required: bool) -> Result<SigningConfig> {
    let cert_sha1 = env::var("KX_SIGN_CERT_SHA1")
        .ok()
        .filter(|value| !value.is_empty());
    let pfx_str = env::var("KX_SIGN_PFX")
        .ok()
        .filter(|value| !value.is_empty());
    if !(requested || required || cert_sha1.is_some() || pfx_str.is_some()) {
        return Ok(SigningConfig::default());
    }

    let kx_signtool = env::var("KX_SIGNTOOL")
        .ok()
        .filter(|value| !value.is_empty());
    let mut candidates = Vec::new();
    if let Some(ref tool_path) = kx_signtool {
        candidates.push(PathBuf::from(tool_path));
    }
    candidates.extend(discover_windows_kits_signtools());

    let resolve_result = (|| -> Result<PathBuf> {
        let tool = if let Some(ref explicit) = kx_signtool {
            let explicit_path = Path::new(explicit);
            if explicit_path.is_file() {
                normalize_path(explicit_path)?
            } else {
                find_tool("signtool.exe", &candidates)?
            }
        } else {
            find_tool("signtool.exe", &candidates)?
        };
        if cert_sha1.is_none() && pfx_str.is_none() {
            return Err("Set KX_SIGN_CERT_SHA1 or KX_SIGN_PFX".into());
        }
        Ok(tool)
    })();

    let signtool = match resolve_result {
        Ok(tool) => tool,
        Err(err) => {
            if required {
                return Err(err);
            }
            eprintln!("WARNING: Signing skipped: {err}");
            return Ok(SigningConfig::default());
        }
    };

    let timestamp_url = match env::var("KX_SIGN_TIMESTAMP_URL") {
        Err(_) => Some(DEFAULT_TIMESTAMP_URL.to_owned()),
        Ok(value) if value.is_empty() => None,
        Ok(value) => Some(value),
    };
    let pfx_password = env::var("KX_SIGN_PFX_PASSWORD")
        .ok()
        .filter(|value| !value.is_empty());

    Ok(SigningConfig {
        enabled: true,
        signtool: Some(signtool),
        cert_sha1,
        pfx_path: pfx_str.map(PathBuf::from),
        pfx_password,
        timestamp_url,
    })
}

pub fn sign_file(signing: &SigningConfig, path: &Path) -> Result<()> {
    if !signing.enabled {
        return Ok(());
    }
    let signtool = signing
        .signtool
        .as_ref()
        .ok_or("Signing enabled without signtool.exe path")?;

    let mut args: Vec<OsString> = vec![
        OsString::from("sign"),
        OsString::from("/fd"),
        OsString::from("SHA256"),
    ];
    if let Some(ref ts) = signing.timestamp_url {
        if !ts.is_empty() {
            args.push(OsString::from("/tr"));
            args.push(OsString::from(ts));
            args.push(OsString::from("/td"));
            args.push(OsString::from("SHA256"));
        }
    }
    if let Some(ref sha1) = signing.cert_sha1 {
        args.push(OsString::from("/sha1"));
        args.push(OsString::from(sha1));
    } else if let Some(ref pfx) = signing.pfx_path {
        args.push(OsString::from("/f"));
        args.push(pfx.as_os_str().to_os_string());
        if let Some(ref password) = signing.pfx_password {
            args.push(OsString::from("/p"));
            args.push(OsString::from(password));
        }
    } else {
        return Err("Set KX_SIGN_CERT_SHA1 or KX_SIGN_PFX".into());
    }
    args.push(path.as_os_str().to_os_string());

    let cwd = path.parent().unwrap_or_else(|| Path::new("."));
    let sensitive = signing.pfx_password.as_deref();
    let result = run_capture(
        signtool,
        &args,
        cwd,
        None,
        None,
        Duration::from_secs(120),
        sensitive,
    )?;

    if result.exit_code != 0 {
        let detail = if !result.stderr.trim().is_empty() {
            redact_sensitive(&result.stderr, sensitive)
        } else {
            redact_sensitive(&result.stdout, sensitive)
        };
        return Err(format!(
            "{} exited with code {}: {detail}",
            leaf_name(signtool),
            result.exit_code
        )
        .into());
    }
    Ok(())
}

pub fn apply_isolated_env(cmd: &mut Command, user_dir: &Path) -> Result<()> {
    fs::create_dir_all(user_dir)?;
    for (key, _) in env::vars_os() {
        let upper = key.to_string_lossy().to_ascii_uppercase();
        if upper.starts_with("SRF_") {
            cmd.env_remove(&key);
        }
    }
    cmd.env_remove("LOCALAPPDATA");
    cmd.env_remove("APPDATA");
    cmd.env_remove("SRF_USER_DICT_PATH");
    cmd.env_remove("SRF_IME_LOG_LEVEL");

    cmd.env("LOCALAPPDATA", user_dir);
    cmd.env("APPDATA", user_dir);
    cmd.env("SRF_USER_DICT_PATH", user_dir.join("user_dict.kxj"));
    cmd.env("SRF_IME_LOG_LEVEL", "error");
    Ok(())
}

pub fn run_capture(
    program: &Path,
    args: &[OsString],
    cwd: &Path,
    env_setup: Option<&Path>,
    stdin_data: Option<&[u8]>,
    timeout: Duration,
    sensitive: Option<&str>,
) -> Result<CaptureResult> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    if let Some(user_dir) = env_setup {
        apply_isolated_env(&mut cmd, user_dir)?;
    }

    let mut child = cmd.spawn().map_err(|err| {
        let msg = redact_sensitive(&err.to_string(), sensitive);
        format!("Failed to start {}: {msg}", leaf_name(program))
    })?;

    let stdout_pipe = child
        .stdout
        .take()
        .ok_or("Child process stdout pipe unavailable")?;
    let stderr_pipe = child
        .stderr
        .take()
        .ok_or("Child process stderr pipe unavailable")?;

    let stdout_handle = thread::spawn(move || read_pipe_to_end(stdout_pipe));
    let stderr_handle = thread::spawn(move || read_pipe_to_end(stderr_pipe));

    let stdin_handle = if let Some(data) = stdin_data {
        let owned = data.to_vec();
        let mut stdin_pipe = child
            .stdin
            .take()
            .ok_or("Child process stdin pipe unavailable")?;
        Some(thread::spawn(move || {
            let _ = stdin_pipe.write_all(&owned);
            let _ = stdin_pipe.flush();
            drop(stdin_pipe);
        }))
    } else {
        drop(child.stdin.take());
        None
    };

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = stdout_handle.join();
                    let _ = stderr_handle.join();
                    if let Some(handle) = stdin_handle {
                        let _ = handle.join();
                    }
                    return Err(format!("Timed out running {}", leaf_name(program)).into());
                }
                thread::sleep(Duration::from_millis(15));
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = stdout_handle.join();
                let _ = stderr_handle.join();
                if let Some(handle) = stdin_handle {
                    let _ = handle.join();
                }
                return Err(format!("Failed waiting for {}: {err}", leaf_name(program)).into());
            }
        }
    };

    if let Some(handle) = stdin_handle {
        let _ = handle.join();
    }
    let stdout_bytes = stdout_handle
        .join()
        .map_err(|_| "stdout reader thread panicked")?
        .map_err(|err| format!("Failed reading stdout of {}: {err}", leaf_name(program)))?;
    let stderr_bytes = stderr_handle
        .join()
        .map_err(|_| "stderr reader thread panicked")?
        .map_err(|err| format!("Failed reading stderr of {}: {err}", leaf_name(program)))?;

    let stdout = redact_sensitive(&String::from_utf8_lossy(&stdout_bytes), sensitive);
    let stderr = redact_sensitive(&String::from_utf8_lossy(&stderr_bytes), sensitive);

    Ok(CaptureResult {
        exit_code: status.code().unwrap_or(-1),
        stdout,
        stderr,
    })
}

pub(crate) fn run_capture_checked(
    program: &Path,
    args: &[OsString],
    cwd: &Path,
    env_setup: Option<&Path>,
    stdin_data: Option<&[u8]>,
    timeout: Duration,
    sensitive: Option<&str>,
) -> Result<String> {
    let result = run_capture(
        program, args, cwd, env_setup, stdin_data, timeout, sensitive,
    )?;
    if result.exit_code != 0 {
        let message = redact_sensitive(&result.stderr, sensitive);
        return Err(format!(
            "{} exited with code {}: {message}",
            leaf_name(program),
            result.exit_code
        )
        .into());
    }
    Ok(result.stdout)
}

pub(crate) fn run_command_checked(
    program: &Path,
    args: &[OsString],
    cwd: &Path,
    env_setup: Option<&Path>,
) -> Result<()> {
    let rendered_args = args
        .iter()
        .map(|arg| arg.to_string_lossy())
        .collect::<Vec<_>>()
        .join(" ");
    println!("+ {} {rendered_args}", leaf_name(program));

    let mut cmd = Command::new(program);
    cmd.args(args).current_dir(cwd);
    if let Some(user_dir) = env_setup {
        apply_isolated_env(&mut cmd, user_dir)?;
    }

    let status = cmd
        .status()
        .map_err(|err| format!("Failed to start {}: {err}", leaf_name(program)))?;
    if !status.success() {
        let code = status.code().unwrap_or(-1);
        return Err(format!("{} exited with code {code}", leaf_name(program)).into());
    }
    Ok(())
}

pub fn sha256_file_hex(path: &Path) -> Result<String> {
    let mut file =
        File::open(path).map_err(|err| format!("Failed to open {}: {err}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

pub fn sha256_bytes_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

pub fn is_reparse_point(path: &Path) -> Result<bool> {
    let meta = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        Ok((meta.file_attributes() & 0x0400) != 0)
    }
    #[cfg(not(windows))]
    {
        Ok(meta.file_type().is_symlink())
    }
}

pub fn ensure_within(root: &Path, candidate: &Path) -> Result<PathBuf> {
    let root_abs = normalize_path(root)?;
    let joined = if candidate.is_relative() {
        root_abs.join(candidate)
    } else {
        candidate.to_path_buf()
    };
    let cand_abs = normalize_path(&joined)?;

    if !is_strictly_within(&root_abs, &cand_abs) {
        return Err(format!(
            "Path escaped root directory ({}): {}",
            root_abs.display(),
            candidate.display()
        )
        .into());
    }
    Ok(cand_abs)
}

pub(crate) fn normalize_path(path: &Path) -> Result<PathBuf> {
    let abs = std::path::absolute(path)?;
    let mut normalized = PathBuf::new();
    for component in abs.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !normalized.pop() {
                    return Err(format!("Invalid path traversal: {}", path.display()).into());
                }
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    Ok(normalized)
}

pub(crate) fn path_key(path: &Path) -> String {
    let text = path.to_string_lossy();
    let trimmed = text.trim_end_matches(['\\', '/']);
    #[cfg(windows)]
    {
        trimmed.replace('/', "\\").to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        trimmed.to_owned()
    }
}

pub(crate) fn is_strictly_within(root_abs: &Path, cand_abs: &Path) -> bool {
    let root_key = path_key(root_abs);
    let cand_key = path_key(cand_abs);
    let sep = if cfg!(windows) { '\\' } else { '/' };
    cand_key.len() > root_key.len()
        && cand_key.starts_with(&root_key)
        && cand_key.as_bytes()[root_key.len()] == sep as u8
}

pub(crate) fn remove_path_with_retry(path: &Path) -> Result<()> {
    let attempts = 5;
    let delay = Duration::from_millis(400);
    for attempt in 1..=attempts {
        let meta = match fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err.into()),
        };

        let result = if meta.is_dir() && !is_reparse_point(path)? {
            remove_dir_all_clearing_readonly(path)
        } else {
            clear_readonly_if_needed(path);
            fs::remove_file(path).or_else(|_| fs::remove_dir(path))
        };

        match result {
            Ok(()) => return Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) if attempt < attempts => {
                let _ = err;
                thread::sleep(delay);
            }
            Err(err) => {
                return Err(format!("Failed to remove {}: {err}", path.display()).into());
            }
        }
    }
    Ok(())
}

pub(crate) fn redact_sensitive(text: &str, sensitive: Option<&str>) -> String {
    match sensitive {
        Some(secret) if !secret.is_empty() => text.replace(secret, "[redacted]"),
        _ => text.to_owned(),
    }
}

pub(crate) fn leaf_name(path: &Path) -> String {
    path.file_name()
        .map(OsStr::to_string_lossy)
        .map(|s| s.into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

fn read_pipe_to_end<R: Read>(mut reader: R) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    reader.read_to_end(&mut out)?;
    Ok(out)
}

fn unique_program_files_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut seen = HashSet::new();
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(val) = env::var_os(var) {
            if !val.is_empty() {
                let path = PathBuf::from(val);
                let key = path_key(&path);
                if seen.insert(key) {
                    roots.push(path);
                }
            }
        }
    }
    roots
}

fn discover_windows_kits_signtools() -> Vec<PathBuf> {
    let mut found = Vec::new();
    for root in unique_program_files_roots() {
        let bin_dir = root.join("Windows Kits/10/bin");
        let Ok(entries) = fs::read_dir(&bin_dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let candidate = entry.path().join("x64/signtool.exe");
            if candidate.is_file() {
                found.push(candidate);
            }
        }
    }
    found.sort_by_key(|a| std::cmp::Reverse(path_key(a)));
    found
}

#[cfg(windows)]
#[allow(clippy::permissions_set_readonly_false)]
fn clear_readonly_if_needed(path: &Path) {
    if let Ok(meta) = fs::symlink_metadata(path) {
        let mut perms = meta.permissions();
        if perms.readonly() {
            perms.set_readonly(false);
            let _ = fs::set_permissions(path, perms);
        }
    }
}

#[cfg(not(windows))]
fn clear_readonly_if_needed(_path: &Path) {}

fn remove_dir_all_clearing_readonly(dir: &Path) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        let is_reparse = {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                (meta.file_attributes() & 0x0400) != 0
            }
            #[cfg(not(windows))]
            {
                meta.file_type().is_symlink()
            }
        };
        if meta.is_dir() && !is_reparse {
            remove_dir_all_clearing_readonly(&path)?;
        } else {
            clear_readonly_if_needed(&path);
            fs::remove_file(&path).or_else(|_| fs::remove_dir(&path))?;
        }
    }
    clear_readonly_if_needed(dir);
    fs::remove_dir(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ensure_within_rejects_traversal_and_accepts_children() {
        let root = std::env::temp_dir().join("kaixin-root-check");
        let child = ensure_within(&root, Path::new("sub/file.txt")).unwrap();
        assert!(is_strictly_within(&normalize_path(&root).unwrap(), &child));
        assert!(ensure_within(&root, Path::new("../outside.txt")).is_err());
        assert!(ensure_within(&root, Path::new(".")).is_err());
    }

    #[test]
    fn sha256_bytes_matches_known_vector() {
        assert_eq!(
            sha256_bytes_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_bytes_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn redact_sensitive_replaces_secret() {
        assert_eq!(
            redact_sensitive("error with mySecret123 here", Some("mySecret123")),
            "error with [redacted] here"
        );
        assert_eq!(redact_sensitive("plain error", None), "plain error");
        assert_eq!(redact_sensitive("plain error", Some("")), "plain error");
    }
}
