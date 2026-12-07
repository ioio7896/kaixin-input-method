use std::ffi::c_void;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use kaixin_common::engine_wire::{CAPABILITY_FILE_NAME, CAPABILITY_MAGIC};
use kaixin_common::shared_rules::APP_PATH_NAME;
use zeroize::{Zeroize, Zeroizing};

use crate::{
    emit_utf16_str, emit_utf16_units, ffi_guard, path_from_utf16, slice_from_raw, KxUtf16Sink,
};

const MAX_CAPABILITY_FILE_BYTES: u64 = 1024 * 1024;
const TOKEN_MIN_LEN: usize = 32;
const TOKEN_MAX_LEN: usize = 128;

struct CachedCapability {
    path: PathBuf,
    mtime: SystemTime,
    len: u64,
    token: Zeroizing<String>,
}

static CAPABILITY_CACHE: OnceLock<Mutex<Option<CachedCapability>>> = OnceLock::new();

fn capability_cache_lock() -> &'static Mutex<Option<CachedCapability>> {
    CAPABILITY_CACHE.get_or_init(|| Mutex::new(None))
}

pub(crate) fn looks_like_capability_token(token: &str) -> bool {
    let len = token.len();
    (TOKEN_MIN_LEN..=TOKEN_MAX_LEN).contains(&len)
        && token.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn trim_ascii_ws(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\r', '\n'])
}

#[cfg(windows)]
fn generate_random_token() -> Result<Zeroizing<String>, String> {
    use windows_sys::Win32::Security::Cryptography::{
        BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
    };

    let mut random_bytes = Zeroizing::new([0u8; 32]);
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            random_bytes.as_mut_ptr(),
            random_bytes.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status != 0 {
        return Err(format!(
            "BCryptGenRandom failed: status=0x{:08x}",
            status as u32
        ));
    }

    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = Zeroizing::new(String::with_capacity(64));
    for &byte in random_bytes.iter() {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0F) as usize] as char);
    }
    Ok(out)
}

#[cfg(not(windows))]
fn generate_random_token() -> Result<Zeroizing<String>, String> {
    Err("capability token generation requires Windows".to_owned())
}

#[cfg(windows)]
fn dpapi_protect(plain: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let Ok(cb_data) = u32::try_from(plain.len()) else {
        return Err("capability plaintext too large".to_owned());
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: cb_data,
        pbData: plain.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &input,
            null(),
            null(),
            null(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return Err(format!(
            "CryptProtectData failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    if output.pbData.is_null() {
        return Err("CryptProtectData returned null buffer".to_owned());
    }
    let copied = unsafe {
        let slice = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let vec = Zeroizing::new(slice.to_vec());
        slice.zeroize();
        let _ = LocalFree(output.pbData.cast());
        vec
    };
    Ok(copied)
}

#[cfg(not(windows))]
fn dpapi_protect(plain: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
    Ok(Zeroizing::new(plain.to_vec()))
}

#[cfg(windows)]
fn dpapi_unprotect(cipher: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    if cipher.is_empty() {
        return Err("empty DPAPI payload".to_owned());
    }
    let Ok(cb_data) = u32::try_from(cipher.len()) else {
        return Err("DPAPI payload too large".to_owned());
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: cb_data,
        pbData: cipher.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            null_mut(),
            null(),
            null(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return Err(format!(
            "CryptUnprotectData failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    if output.pbData.is_null() {
        return Err("CryptUnprotectData returned null buffer".to_owned());
    }
    let copied = unsafe {
        let slice = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let vec = Zeroizing::new(slice.to_vec());
        slice.zeroize();
        let _ = LocalFree(output.pbData.cast());
        vec
    };
    Ok(copied)
}

#[cfg(not(windows))]
fn dpapi_unprotect(cipher: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
    Ok(Zeroizing::new(cipher.to_vec()))
}

#[cfg(windows)]
fn current_user_sid_string() -> Result<String, String> {
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, HANDLE};
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows_sys::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    let mut token: HANDLE = 0;
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(format!(
            "OpenProcessToken failed: {}",
            std::io::Error::last_os_error()
        ));
    }

    struct HandleGuard(HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if self.0 != 0 {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }
    let _guard = HandleGuard(token);

    let mut needed = 0u32;
    unsafe {
        GetTokenInformation(token, TokenUser, null_mut(), 0, &mut needed);
    }
    if needed == 0 {
        return Err(format!(
            "GetTokenInformation size failed: {}",
            std::io::Error::last_os_error()
        ));
    }

    let words = (needed as usize).div_ceil(std::mem::size_of::<usize>());
    let mut buffer = Zeroizing::new(vec![0usize; words]);
    if unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            needed,
            &mut needed,
        )
    } == 0
    {
        return Err(format!(
            "GetTokenInformation failed: {}",
            std::io::Error::last_os_error()
        ));
    }

    let token_user = unsafe { &*buffer.as_ptr().cast::<TOKEN_USER>() };
    let mut sid_ptr: *mut u16 = null_mut();
    if unsafe { ConvertSidToStringSidW(token_user.User.Sid, &mut sid_ptr) } == 0
        || sid_ptr.is_null()
    {
        return Err(format!(
            "ConvertSidToStringSidW failed: {}",
            std::io::Error::last_os_error()
        ));
    }

    let sid = unsafe {
        let mut len = 0usize;
        while *sid_ptr.add(len) != 0 {
            len += 1;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(sid_ptr, len));
        let _ = LocalFree(sid_ptr.cast());
        s
    };
    if sid.is_empty() {
        return Err("empty current user SID".to_owned());
    }
    Ok(sid)
}

#[cfg(windows)]
fn restrict_file_to_current_user(path: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{LocalFree, ERROR_SUCCESS};
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SetNamedSecurityInfoW,
        SDDL_REVISION_1, SE_FILE_OBJECT,
    };
    use windows_sys::Win32::Security::{
        GetSecurityDescriptorDacl, ACL, DACL_SECURITY_INFORMATION,
        PROTECTED_DACL_SECURITY_INFORMATION,
    };

    struct LocalFreeGuard(*mut c_void);
    impl Drop for LocalFreeGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = LocalFree(self.0);
                }
            }
        }
    }

    let sid = current_user_sid_string()?;
    let sddl_text = format!("D:P(D;;GA;;;NU)(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;{sid})");
    let sddl_wide: Vec<u16> = sddl_text.encode_utf16().chain(std::iter::once(0)).collect();
    let mut descriptor = null_mut();
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl_wide.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        )
    } == 0
        || descriptor.is_null()
    {
        return Err(format!(
            "ConvertStringSecurityDescriptorToSecurityDescriptorW failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    let descriptor = LocalFreeGuard(descriptor);

    let mut dacl_present = 0;
    let mut dacl: *mut ACL = null_mut();
    let mut dacl_defaulted = 0;
    if unsafe {
        GetSecurityDescriptorDacl(
            descriptor.0,
            &mut dacl_present,
            &mut dacl,
            &mut dacl_defaulted,
        )
    } == 0
        || dacl_present == 0
        || dacl.is_null()
    {
        return Err(format!(
            "GetSecurityDescriptorDacl failed: {}",
            std::io::Error::last_os_error()
        ));
    }

    let wide_path: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let status = unsafe {
        SetNamedSecurityInfoW(
            wide_path.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            dacl,
            null(),
        )
    };
    if status != ERROR_SUCCESS {
        return Err(format!(
            "SetNamedSecurityInfoW failed: {}",
            std::io::Error::from_raw_os_error(status as i32)
        ));
    }
    Ok(())
}

#[cfg(not(windows))]
fn restrict_file_to_current_user(_path: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(windows)]
fn fallback_local_app_data_dir() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::core::{GUID, HRESULT, PWSTR};
    use windows_sys::Win32::Foundation::{FreeLibrary, HANDLE, HMODULE, S_OK};
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };
    use windows_sys::Win32::UI::Shell::FOLDERID_LocalAppData;

    struct LibraryGuard(HMODULE);
    impl Drop for LibraryGuard {
        fn drop(&mut self) {
            if self.0 != 0 {
                unsafe {
                    let _ = FreeLibrary(self.0);
                }
            }
        }
    }

    type RawProcFn = unsafe extern "system" fn() -> isize;
    type ShGetKnownFolderPathFn =
        unsafe extern "system" fn(*const GUID, u32, HANDLE, *mut PWSTR) -> HRESULT;
    type CoTaskMemFreeFn = unsafe extern "system" fn(*const c_void);

    let known_folder = (|| {
        let shell32_name: Vec<u16> = "shell32.dll\0".encode_utf16().collect();
        let ole32_name: Vec<u16> = "ole32.dll\0".encode_utf16().collect();
        let shell32 = LibraryGuard(unsafe {
            LoadLibraryExW(shell32_name.as_ptr(), 0, LOAD_LIBRARY_SEARCH_SYSTEM32)
        });
        if shell32.0 == 0 {
            return None;
        }
        let ole32 = LibraryGuard(unsafe {
            LoadLibraryExW(ole32_name.as_ptr(), 0, LOAD_LIBRARY_SEARCH_SYSTEM32)
        });
        if ole32.0 == 0 {
            return None;
        }

        let sh_proc =
            unsafe { GetProcAddress(shell32.0, c"SHGetKnownFolderPath".as_ptr().cast()) }?;
        let free_proc = unsafe { GetProcAddress(ole32.0, c"CoTaskMemFree".as_ptr().cast()) }?;
        let sh_get_known_folder_path =
            unsafe { std::mem::transmute::<RawProcFn, ShGetKnownFolderPathFn>(sh_proc) };
        let co_task_mem_free =
            unsafe { std::mem::transmute::<RawProcFn, CoTaskMemFreeFn>(free_proc) };

        let mut raw_path: PWSTR = std::ptr::null_mut();
        let hr = unsafe { sh_get_known_folder_path(&FOLDERID_LocalAppData, 0, 0, &mut raw_path) };
        if raw_path.is_null() {
            return None;
        }
        let resolved = if hr == S_OK {
            let mut len = 0usize;
            while unsafe { *raw_path.add(len) } != 0 {
                len += 1;
            }
            let os = OsString::from_wide(unsafe { std::slice::from_raw_parts(raw_path, len) });
            (!os.is_empty()).then(|| PathBuf::from(os))
        } else {
            None
        };
        unsafe {
            co_task_mem_free(raw_path.cast());
        }
        resolved
    })();

    known_folder.or_else(|| {
        std::env::var_os("USERPROFILE")
            .filter(|value| !value.is_empty())
            .map(|dir| PathBuf::from(dir).join("AppData").join("Local"))
    })
}

#[cfg(not(windows))]
fn fallback_local_app_data_dir() -> Option<PathBuf> {
    None
}

fn generate_temp_suffix() -> String {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Security::Cryptography::{
            BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        };

        let mut bytes = [0u8; 8];
        let status = unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                bytes.as_mut_ptr(),
                bytes.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        if status == 0 {
            const HEX: &[u8; 16] = b"0123456789abcdef";
            let mut out = String::with_capacity(16);
            for byte in bytes {
                out.push(HEX[(byte >> 4) as usize] as char);
                out.push(HEX[(byte & 0x0F) as usize] as char);
            }
            return out;
        }
    }
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("{nanos:x}")
}

fn decode_capability_bytes(raw: &[u8]) -> Option<Zeroizing<String>> {
    if raw.is_empty() {
        return None;
    }
    let plain: Zeroizing<Vec<u8>> = if let Some(cipher) = raw.strip_prefix(CAPABILITY_MAGIC) {
        dpapi_unprotect(cipher).ok()?
    } else {
        Zeroizing::new(raw.to_vec())
    };
    let text = std::str::from_utf8(&plain).ok()?;
    let trimmed = trim_ascii_ws(text);
    if !looks_like_capability_token(trimmed) {
        return None;
    }
    Some(Zeroizing::new(trimmed.to_owned()))
}

fn resolve_capability_path(local_app_data: Option<&Path>) -> Result<PathBuf, String> {
    let base = match local_app_data {
        Some(path) if !path.as_os_str().is_empty() => path.to_path_buf(),
        _ => std::env::var_os("LOCALAPPDATA")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(fallback_local_app_data_dir)
            .ok_or_else(|| {
                "LOCALAPPDATA environment variable and KnownFolder fallback are unavailable"
                    .to_owned()
            })?,
    };
    Ok(base.join(APP_PATH_NAME).join(CAPABILITY_FILE_NAME))
}

enum ReadCapabilityOutcome {
    Valid {
        mtime: SystemTime,
        len: u64,
        token: Zeroizing<String>,
    },
    NotFound,
    PermissionDenied(String),
    SharingViolation(String),
    Corrupt,
    OtherIo(String),
}

fn classify_io_error(err: io::Error) -> ReadCapabilityOutcome {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION};
        if matches!(
            err.raw_os_error(),
            Some(code)
                if code == ERROR_SHARING_VIOLATION as i32
                    || code == ERROR_LOCK_VIOLATION as i32
        ) {
            return ReadCapabilityOutcome::SharingViolation(err.to_string());
        }
    }
    match err.kind() {
        io::ErrorKind::NotFound => ReadCapabilityOutcome::NotFound,
        io::ErrorKind::PermissionDenied => ReadCapabilityOutcome::PermissionDenied(err.to_string()),
        _ => ReadCapabilityOutcome::OtherIo(err.to_string()),
    }
}

fn read_existing_capability_once(path: &Path) -> ReadCapabilityOutcome {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) => return classify_io_error(err),
    };
    let meta = match file.metadata() {
        Ok(meta) => meta,
        Err(err) => return classify_io_error(err),
    };
    if meta.len() > MAX_CAPABILITY_FILE_BYTES {
        return ReadCapabilityOutcome::Corrupt;
    }
    let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    let len = meta.len();

    let mut raw = Zeroizing::new(Vec::new());
    if let Err(err) = file
        .take(MAX_CAPABILITY_FILE_BYTES + 1)
        .read_to_end(&mut raw)
    {
        return classify_io_error(err);
    }
    if (raw.len() as u64) > MAX_CAPABILITY_FILE_BYTES {
        return ReadCapabilityOutcome::Corrupt;
    }
    match decode_capability_bytes(&raw) {
        Some(token) => ReadCapabilityOutcome::Valid { mtime, len, token },
        None => ReadCapabilityOutcome::Corrupt,
    }
}

fn read_existing_capability_with_retry(path: &Path) -> ReadCapabilityOutcome {
    const BACKOFF_MS: [u64; 3] = [10, 20, 30];
    for attempt in 0..=BACKOFF_MS.len() {
        match read_existing_capability_once(path) {
            ReadCapabilityOutcome::SharingViolation(err) => {
                if let Some(&delay_ms) = BACKOFF_MS.get(attempt) {
                    std::thread::sleep(Duration::from_millis(delay_ms));
                    continue;
                }
                return ReadCapabilityOutcome::SharingViolation(err);
            }
            outcome => return outcome,
        }
    }
    ReadCapabilityOutcome::SharingViolation("capability file busy".to_owned())
}

fn publish_temp_capability_file(
    temp_path: &Path,
    dest_path: &Path,
    replace_existing: bool,
) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{
            MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        };

        let temp_wide: Vec<u16> = temp_path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let dest_wide: Vec<u16> = dest_path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let flags = if replace_existing {
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH
        } else {
            MOVEFILE_WRITE_THROUGH
        };
        if unsafe { MoveFileExW(temp_wide.as_ptr(), dest_wide.as_ptr(), flags) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        if replace_existing {
            fs::rename(temp_path, dest_path)
        } else {
            fs::hard_link(temp_path, dest_path)?;
            let _ = fs::remove_file(temp_path);
            Ok(())
        }
    }
}

struct TempFileGuard {
    path: PathBuf,
    active: bool,
}

impl TempFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, active: true }
    }

    fn disarm(&mut self) {
        self.active = false;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = fs::remove_file(&self.path);
        }
    }
}

pub(crate) fn load_or_create_capability_token(
    local_app_data: Option<&Path>,
) -> Result<Zeroizing<String>, String> {
    let path = resolve_capability_path(local_app_data)?;
    let mut cache_guard = capability_cache_lock()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());

    // Fast path: check (path, mtime, len) cache.
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() <= MAX_CAPABILITY_FILE_BYTES {
            let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let len = meta.len();
            if let Some(cached) = cache_guard.as_ref() {
                if cached.path == path && cached.mtime == mtime && cached.len == len {
                    return Ok(cached.token.clone());
                }
            }
        }
    }

    // Try reading and decoding existing file, healing legacy TokenLogonSid ACLs
    // on PermissionDenied without clobbering transient sharing locks.
    let replace_existing = match read_existing_capability_with_retry(&path) {
        ReadCapabilityOutcome::Valid { mtime, len, token } => {
            *cache_guard = Some(CachedCapability {
                path,
                mtime,
                len,
                token: token.clone(),
            });
            return Ok(token);
        }
        ReadCapabilityOutcome::NotFound => false,
        ReadCapabilityOutcome::Corrupt => {
            let _ = restrict_file_to_current_user(&path);
            true
        }
        ReadCapabilityOutcome::PermissionDenied(_) => {
            let _ = restrict_file_to_current_user(&path);
            match read_existing_capability_with_retry(&path) {
                ReadCapabilityOutcome::Valid { mtime, len, token } => {
                    *cache_guard = Some(CachedCapability {
                        path,
                        mtime,
                        len,
                        token: token.clone(),
                    });
                    return Ok(token);
                }
                ReadCapabilityOutcome::NotFound => false,
                ReadCapabilityOutcome::Corrupt => true,
                ReadCapabilityOutcome::PermissionDenied(err) => {
                    return Err(format!(
                        "capability file permission denied after ACL repair: {err}"
                    ));
                }
                ReadCapabilityOutcome::SharingViolation(err) => {
                    return Err(format!("capability file busy after ACL repair: {err}"));
                }
                ReadCapabilityOutcome::OtherIo(err) => {
                    return Err(format!(
                        "failed to read capability file after ACL repair: {err}"
                    ));
                }
            }
        }
        ReadCapabilityOutcome::SharingViolation(err) => {
            return Err(format!("capability file busy: {err}"));
        }
        ReadCapabilityOutcome::OtherIo(err) => {
            return Err(format!("failed to read capability file: {err}"));
        }
    };

    // Create a new capability token, DPAPI-protect it, write to a unique
    // CREATE_NEW temp file, lock its DACL, and publish atomically.
    let token = generate_random_token()?;
    if !looks_like_capability_token(&token) {
        return Err("generated capability token failed validation".to_owned());
    }
    let protected = dpapi_protect(token.as_bytes())?;
    let mut file_bytes =
        Zeroizing::new(Vec::with_capacity(CAPABILITY_MAGIC.len() + protected.len()));
    file_bytes.extend_from_slice(CAPABILITY_MAGIC);
    file_bytes.extend_from_slice(&protected);

    let parent = path
        .parent()
        .ok_or_else(|| "capability file path has no parent directory".to_owned())?;
    fs::create_dir_all(parent)
        .map_err(|err| format!("failed to create capability directory: {err}"))?;

    let temp_path = parent.join(format!(
        "engine_capability.{}.{}.tmp",
        std::process::id(),
        generate_temp_suffix()
    ));
    let mut temp_guard = TempFileGuard::new(temp_path.clone());
    {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(0);
        }
        let mut file = options
            .open(&temp_path)
            .map_err(|err| format!("failed to create capability temp file: {err}"))?;
        file.write_all(&file_bytes)
            .and_then(|()| file.flush())
            .map_err(|err| format!("failed to write capability temp file: {err}"))?;
    }
    restrict_file_to_current_user(&temp_path)?;

    match publish_temp_capability_file(&temp_path, &path, replace_existing) {
        Ok(()) => {
            temp_guard.disarm();
            if let Ok(meta) = fs::metadata(&path) {
                let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                let len = meta.len();
                *cache_guard = Some(CachedCapability {
                    path,
                    mtime,
                    len,
                    token: token.clone(),
                });
            }
            Ok(token)
        }
        Err(move_err) => {
            if replace_existing {
                let _ = fs::remove_file(&path);
                if publish_temp_capability_file(&temp_path, &path, true).is_ok() {
                    temp_guard.disarm();
                    if let Ok(meta) = fs::metadata(&path) {
                        let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                        let len = meta.len();
                        *cache_guard = Some(CachedCapability {
                            path,
                            mtime,
                            len,
                            token: token.clone(),
                        });
                    }
                    return Ok(token);
                }
            }
            drop(temp_guard);
            if !replace_existing {
                // Another process likely published a valid capability concurrently.
                match read_existing_capability_with_retry(&path) {
                    ReadCapabilityOutcome::Valid {
                        mtime,
                        len,
                        token: winner,
                    } => {
                        *cache_guard = Some(CachedCapability {
                            path,
                            mtime,
                            len,
                            token: winner.clone(),
                        });
                        return Ok(winner);
                    }
                    ReadCapabilityOutcome::PermissionDenied(_) => {
                        let _ = restrict_file_to_current_user(&path);
                        if let ReadCapabilityOutcome::Valid {
                            mtime,
                            len,
                            token: winner,
                        } = read_existing_capability_with_retry(&path)
                        {
                            *cache_guard = Some(CachedCapability {
                                path,
                                mtime,
                                len,
                                token: winner.clone(),
                            });
                            return Ok(winner);
                        }
                    }
                    _ => {}
                }
            }
            Err(format!("failed to publish capability file: {move_err}"))
        }
    }
}

pub(crate) fn load_or_create_default_token() -> Result<Zeroizing<String>, String> {
    load_or_create_capability_token(None)
}

/// # Safety
/// `local_app_data` must be valid for `local_app_data_len` `u16` code units when non-zero; sinks must accept their contexts.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_capability_load_or_create(
    local_app_data: *const u16,
    local_app_data_len: usize,
    sink: KxUtf16Sink,
    ctx: *mut c_void,
    err_sink: KxUtf16Sink,
    err_ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        let Some(units) = (unsafe { slice_from_raw(local_app_data, local_app_data_len) }) else {
            emit_utf16_str(err_sink, err_ctx, "invalid local_app_data pointer");
            return false;
        };
        let path_opt = (!units.is_empty()).then(|| path_from_utf16(units));
        match load_or_create_capability_token(path_opt.as_deref()) {
            Ok(token) => {
                let encoded = Zeroizing::new(token.encode_utf16().collect::<Vec<u16>>());
                emit_utf16_units(sink, ctx, &encoded);
                true
            }
            Err(err) => {
                emit_utf16_str(err_sink, err_ctx, &err);
                false
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kaixin_cap_test_{label}_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn creates_dpapi_protected_token_and_reuses_it() {
        let root = unique_temp_dir("roundtrip");
        let first = load_or_create_capability_token(Some(&root)).expect("create token");
        assert_eq!(first.len(), 64);
        assert!(looks_like_capability_token(&first));

        let cap_path = root.join(APP_PATH_NAME).join(CAPABILITY_FILE_NAME);
        let raw = fs::read(&cap_path).expect("read written capability");
        assert!(raw.starts_with(CAPABILITY_MAGIC));

        let second = load_or_create_capability_token(Some(&root)).expect("load cached token");
        assert_eq!(&*first, &*second);

        // Drop cache and verify disk DPAPI unprotect matches.
        {
            let mut guard = capability_cache_lock().lock().unwrap();
            *guard = None;
        }
        let third = load_or_create_capability_token(Some(&root)).expect("unprotect from disk");
        assert_eq!(&*first, &*third);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn supports_legacy_plaintext_capability_fallback() {
        let root = unique_temp_dir("legacy");
        let cap_dir = root.join(APP_PATH_NAME);
        fs::create_dir_all(&cap_dir).unwrap();
        let legacy_token = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        fs::write(
            cap_dir.join(CAPABILITY_FILE_NAME),
            format!("  {legacy_token}\r\n"),
        )
        .unwrap();

        let loaded = load_or_create_capability_token(Some(&root)).expect("read legacy plaintext");
        assert_eq!(&*loaded, legacy_token);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn replaces_corrupt_capability_file_atomically_without_leaving_temp_files() {
        let root = unique_temp_dir("corrupt");
        let cap_dir = root.join(APP_PATH_NAME);
        fs::create_dir_all(&cap_dir).unwrap();
        let cap_path = cap_dir.join(CAPABILITY_FILE_NAME);
        fs::write(&cap_path, b"not-a-valid-capability-token").unwrap();

        let created = load_or_create_capability_token(Some(&root)).expect("replace corrupt token");
        assert_eq!(created.len(), 64);
        assert!(looks_like_capability_token(&created));

        let raw = fs::read(&cap_path).expect("read atomically replaced file");
        assert!(raw.starts_with(CAPABILITY_MAGIC));

        let leftover_temps: Vec<_> = fs::read_dir(&cap_dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(
            leftover_temps.is_empty(),
            "atomic publish must not leave temp files behind: {leftover_temps:?}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn heals_permission_denied_capability_file_without_rotating_token() {
        use std::os::windows::ffi::OsStrExt;
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::Foundation::{LocalFree, ERROR_SUCCESS};
        use windows_sys::Win32::Security::Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, SetNamedSecurityInfoW,
            SDDL_REVISION_1, SE_FILE_OBJECT,
        };
        use windows_sys::Win32::Security::{
            GetSecurityDescriptorDacl, ACL, DACL_SECURITY_INFORMATION,
            PROTECTED_DACL_SECURITY_INFORMATION,
        };

        struct HealTestCleanup {
            root: PathBuf,
            cap_path: PathBuf,
        }
        impl Drop for HealTestCleanup {
            fn drop(&mut self) {
                let _ = restrict_file_to_current_user(&self.cap_path);
                let _ = fs::remove_dir_all(&self.root);
            }
        }

        let root = unique_temp_dir("heal_acl");
        let cap_path = root.join(APP_PATH_NAME).join(CAPABILITY_FILE_NAME);
        let _cleanup = HealTestCleanup {
            root: root.clone(),
            cap_path: cap_path.clone(),
        };
        let original = load_or_create_capability_token(Some(&root)).expect("create initial token");

        // Drop in-memory cache so the next call must hit disk.
        {
            let mut guard = capability_cache_lock().lock().unwrap();
            *guard = None;
        }

        // Simulate a stale per-boot TokenLogonSid DACL that denies read access.
        let sddl_wide: Vec<u16> = "D:P(A;;GA;;;S-1-5-5-0-999999)\0".encode_utf16().collect();
        let mut descriptor = null_mut();
        assert_ne!(
            unsafe {
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    sddl_wide.as_ptr(),
                    SDDL_REVISION_1,
                    &mut descriptor,
                    null_mut(),
                )
            },
            0
        );
        let mut dacl_present = 0;
        let mut dacl: *mut ACL = null_mut();
        let mut dacl_defaulted = 0;
        assert_ne!(
            unsafe {
                GetSecurityDescriptorDacl(
                    descriptor,
                    &mut dacl_present,
                    &mut dacl,
                    &mut dacl_defaulted,
                )
            },
            0
        );
        let wide_path: Vec<u16> = cap_path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let status = unsafe {
            SetNamedSecurityInfoW(
                wide_path.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                dacl,
                null(),
            )
        };
        unsafe {
            let _ = LocalFree(descriptor);
        }
        assert_eq!(status, ERROR_SUCCESS);

        let denied = File::open(&cap_path).expect_err("stale logon SID DACL should deny open");
        assert_eq!(denied.kind(), io::ErrorKind::PermissionDenied);

        let healed = load_or_create_capability_token(Some(&root))
            .expect("PermissionDenied capability file should heal via owner WRITE_DAC");
        assert_eq!(
            &*healed, &*original,
            "healing ACL must preserve the existing capability token"
        );
    }

    #[cfg(windows)]
    #[test]
    fn known_folder_fallback_resolves_local_app_data() {
        let dir = fallback_local_app_data_dir().expect("KnownFolder LocalAppData fallback");
        assert!(!dir.as_os_str().is_empty());
        assert!(dir.is_dir(), "resolved LocalAppData must exist: {dir:?}");
    }
}
