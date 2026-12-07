//! Small Windows process-hardening helpers shared by installed executables.

use std::sync::OnceLock;

pub fn constant_time_eq(left: &str, right: &str) -> bool {
    let left = left.as_bytes();
    let right = right.as_bytes();
    let mut difference = left.len() ^ right.len();
    for index in 0..left.len().max(right.len()) {
        difference |= (left.get(index).copied().unwrap_or(0)
            ^ right.get(index).copied().unwrap_or(0)) as usize;
    }
    difference == 0
}

#[cfg(windows)]
pub fn generate_capability_token() -> std::io::Result<String> {
    use windows_sys::Win32::Security::Cryptography::{
        BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
    };
    let mut bytes = [0u8; 32];
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status != 0 {
        return Err(std::io::Error::from_raw_os_error(status));
    }
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(windows)]
struct LocalFreeGuard(*mut std::ffi::c_void);

#[cfg(windows)]
impl Drop for LocalFreeGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::LocalFree(self.0);
            }
        }
    }
}

#[cfg(windows)]
fn current_process_token() -> std::io::Result<crate::win_handle::OwnedWinHandle> {
    use crate::win_handle::OwnedWinHandle;
    use windows_sys::Win32::Security::TOKEN_QUERY;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    let mut raw_token = 0;
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw_token) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    unsafe { OwnedWinHandle::from_raw(raw_token) }
}

#[cfg(windows)]
fn token_information(
    token: windows_sys::Win32::Foundation::HANDLE,
    class: windows_sys::Win32::Security::TOKEN_INFORMATION_CLASS,
) -> std::io::Result<Vec<usize>> {
    use windows_sys::Win32::Security::GetTokenInformation;

    let mut needed = 0;
    unsafe { GetTokenInformation(token, class, std::ptr::null_mut(), 0, &mut needed) };
    if needed == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut buffer = vec![0usize; (needed as usize).div_ceil(std::mem::size_of::<usize>())];
    if unsafe {
        GetTokenInformation(
            token,
            class,
            buffer.as_mut_ptr().cast(),
            needed,
            &mut needed,
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error());
    }
    Ok(buffer)
}

#[cfg(windows)]
fn sid_to_string(sid: windows_sys::Win32::Foundation::PSID) -> std::io::Result<String> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;

    let mut sid_text = std::ptr::null_mut();
    if unsafe { ConvertSidToStringSidW(sid, &mut sid_text) } == 0 || sid_text.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    let value = unsafe {
        let mut len = 0;
        while *sid_text.add(len) != 0 {
            len += 1;
        }
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(sid_text, len));
        let _ = LocalFree(sid_text.cast());
        text
    };
    if value.is_empty() {
        return Err(std::io::Error::other("converted SID string is empty"));
    }
    Ok(value)
}

#[cfg(windows)]
fn current_user_sid_string() -> std::io::Result<String> {
    use windows_sys::Win32::Security::{TokenUser, TOKEN_USER};

    let token = current_process_token()?;
    let buffer = token_information(token.as_raw(), TokenUser)?;
    let token_user = unsafe { &*buffer.as_ptr().cast::<TOKEN_USER>() };
    sid_to_string(token_user.User.Sid)
}

#[cfg(windows)]
fn current_logon_sid_string() -> std::io::Result<String> {
    use windows_sys::Win32::Security::{TokenLogonSid, TOKEN_GROUPS};

    let token = current_process_token()?;
    let buffer = token_information(token.as_raw(), TokenLogonSid)?;
    let groups = unsafe { &*buffer.as_ptr().cast::<TOKEN_GROUPS>() };
    if groups.GroupCount == 0 {
        return Err(std::io::Error::other("current token has no logon SID"));
    }
    sid_to_string(groups.Groups[0].Sid)
}

#[cfg(windows)]
fn security_descriptor_from_sddl(sddl_text: &str) -> std::io::Result<*mut std::ffi::c_void> {
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };

    let sddl: Vec<u16> = sddl_text.encode_utf16().chain(std::iter::once(0)).collect();
    let mut descriptor = std::ptr::null_mut();
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            std::ptr::null_mut(),
        )
    } == 0
        || descriptor.is_null()
    {
        return Err(std::io::Error::last_os_error());
    }
    Ok(descriptor)
}

#[cfg(windows)]
fn current_user_file_sddl() -> std::io::Result<String> {
    let user_sid = current_user_sid_string()?;
    Ok(format!(
        "D:P(D;;GA;;;NU)(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;{user_sid})S:(ML;;NW;;;ME)"
    ))
}

#[cfg(windows)]
fn local_user_mutex_sddl() -> std::io::Result<String> {
    let user_sid = current_user_sid_string()?;
    Ok(format!(
        "D:P(D;;GA;;;NU)(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;{user_sid})S:(ML;;NW;;;LW)"
    ))
}

/// Persistent file security descriptor keyed to the current `TokenUser` SID
/// (rather than an ephemeral per-boot `TokenLogonSid`).
#[cfg(windows)]
pub struct CurrentUserFileSecurity {
    attrs: windows_sys::Win32::Security::SECURITY_ATTRIBUTES,
    descriptor: *mut std::ffi::c_void,
}

#[cfg(windows)]
impl CurrentUserFileSecurity {
    pub fn new() -> std::io::Result<Self> {
        use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;

        let sddl_text = current_user_file_sddl()?;
        let descriptor = security_descriptor_from_sddl(&sddl_text)?;
        Ok(Self {
            attrs: SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: 0,
            },
            descriptor,
        })
    }

    pub fn as_ptr(&self) -> *const windows_sys::Win32::Security::SECURITY_ATTRIBUTES {
        &self.attrs
    }
}

#[cfg(windows)]
impl Drop for CurrentUserFileSecurity {
    fn drop(&mut self) {
        if !self.descriptor.is_null() {
            unsafe { windows_sys::Win32::Foundation::LocalFree(self.descriptor) };
        }
    }
}

/// Mutex security descriptor granting SYSTEM, Builtin Administrators, and the
/// current `TokenUser` SID full access with a Low-IL mandatory label so an
/// elevated first-launch instance remains accessible to Medium/Low-IL peers.
#[cfg(windows)]
pub struct LocalUserMutexSecurity {
    attrs: windows_sys::Win32::Security::SECURITY_ATTRIBUTES,
    descriptor: *mut std::ffi::c_void,
}

#[cfg(windows)]
impl LocalUserMutexSecurity {
    pub fn new() -> std::io::Result<Self> {
        use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;

        let sddl_text = local_user_mutex_sddl()?;
        let descriptor = security_descriptor_from_sddl(&sddl_text)?;
        Ok(Self {
            attrs: SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: 0,
            },
            descriptor,
        })
    }

    pub fn as_ptr(&self) -> *const windows_sys::Win32::Security::SECURITY_ATTRIBUTES {
        &self.attrs
    }
}

#[cfg(windows)]
impl Drop for LocalUserMutexSecurity {
    fn drop(&mut self) {
        if !self.descriptor.is_null() {
            unsafe { windows_sys::Win32::Foundation::LocalFree(self.descriptor) };
        }
    }
}

/// Replaces a file's protected DACL with persistent `TokenUser` permissions so
/// files previously locked to a stale `TokenLogonSid` can be healed by their
/// owner (who implicitly holds `WRITE_DAC`).
#[cfg(windows)]
pub fn repair_file_dacl_to_current_user(path: &std::path::Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::Security::Authorization::{SetNamedSecurityInfoW, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::{
        GetSecurityDescriptorDacl, ACL, DACL_SECURITY_INFORMATION,
        PROTECTED_DACL_SECURITY_INFORMATION,
    };

    let user_sid = current_user_sid_string()?;
    let sddl_text = format!("D:P(D;;GA;;;NU)(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;{user_sid})");
    let descriptor = LocalFreeGuard(security_descriptor_from_sddl(&sddl_text)?);

    let mut dacl_present = 0;
    let mut dacl: *mut ACL = std::ptr::null_mut();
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
        return Err(std::io::Error::last_os_error());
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
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            dacl,
            std::ptr::null(),
        )
    };
    if status != ERROR_SUCCESS {
        return Err(std::io::Error::from_raw_os_error(status as i32));
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn repair_file_dacl_to_current_user(_path: &std::path::Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(windows)]
pub struct LocalLogonPipeSecurity {
    attrs: windows_sys::Win32::Security::SECURITY_ATTRIBUTES,
    descriptor: *mut std::ffi::c_void,
}

#[cfg(windows)]
#[derive(Clone, Copy)]
enum PipeSecurityMode {
    MediumDesktop,
    LowIntegrityDesktop,
    SandboxReadOnly,
}

#[cfg(windows)]
impl LocalLogonPipeSecurity {
    pub fn new() -> std::io::Result<Self> {
        Self::with_mode(PipeSecurityMode::MediumDesktop)
    }

    /// Only the authenticated IME engine accepts low-integrity desktop TIPs.
    /// Do not apply this policy to clipboard/translation/control pipes.
    pub fn for_ime_engine() -> std::io::Result<Self> {
        Self::with_mode(PipeSecurityMode::LowIntegrityDesktop)
    }

    /// Read-only lookup pipe for AppContainer hosts (Windows Start Menu,
    /// SearchApp/SearchUI, UWP apps). The listener enforces a strict read-only
    /// command whitelist and disables clipboard access on every request.
    pub fn for_ime_engine_sandbox() -> std::io::Result<Self> {
        Self::with_mode(PipeSecurityMode::SandboxReadOnly)
    }

    fn with_mode(mode: PipeSecurityMode) -> std::io::Result<Self> {
        use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;

        let sid = current_logon_sid_string()?;
        let sddl_text = match mode {
            PipeSecurityMode::LowIntegrityDesktop => {
                let user_sid = current_user_sid_string()?;
                // No Everyone / ALL APPLICATION PACKAGES grant: full engine
                // commands (learning, clipboard, shutdown) remain outside
                // AppContainer boundaries. Including `TokenUser` allows
                // same-user UAC split-token clients (verified via
                // TokenLinkedToken on every request) while denying network
                // logons.
                format!(
                    "D:P(D;;GA;;;NU)(A;;GA;;;SY)(A;;GRGW;;;{sid})(A;;GRGW;;;{user_sid})S:(ML;;NW;;;LW)"
                )
            }
            PipeSecurityMode::SandboxReadOnly => {
                let user_sid = current_user_sid_string()?;
                // Dedicated read-only query pipe for AppContainer hosts such as
                // Win10 Start Menu / SearchApp / UWP. Network logons stay denied
                // and every request is further confined to the same user session.
                format!(
                    "D:P(D;;GA;;;NU)(A;;GA;;;SY)(A;;GRGW;;;{sid})(A;;GRGW;;;{user_sid})(A;;GRGW;;;S-1-15-2-1)(A;;GRGW;;;S-1-15-2-2)S:(ML;;NW;;;LW)"
                )
            }
            PipeSecurityMode::MediumDesktop => {
                format!("D:P(D;;GA;;;NU)(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;{sid})S:(ML;;NW;;;ME)")
            }
        };
        let descriptor = security_descriptor_from_sddl(&sddl_text)?;
        Ok(Self {
            attrs: SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: 0,
            },
            descriptor,
        })
    }

    pub fn as_ptr(&self) -> *const windows_sys::Win32::Security::SECURITY_ATTRIBUTES {
        &self.attrs
    }
}

/// Verify the security context of the last message read from the engine pipe.
/// Identification-level impersonation is sufficient; never perform I/O while
/// impersonating. Failure is closed, and reverting is mandatory on every path.
#[cfg(windows)]
pub fn verify_ime_pipe_client(pipe: windows_sys::Win32::Foundation::HANDLE) -> std::io::Result<()> {
    verify_ime_pipe_client_inner(pipe, false)
}

/// Verify the security context of a client connected to the read-only
/// AppContainer sandbox pipe: requires the same interactive user and logon
/// session, while permitting `TokenIsAppContainer != 0`.
#[cfg(windows)]
pub fn verify_ime_sandbox_pipe_client(
    pipe: windows_sys::Win32::Foundation::HANDLE,
) -> std::io::Result<()> {
    verify_ime_pipe_client_inner(pipe, true)
}

#[cfg(windows)]
fn query_linked_token(
    token: windows_sys::Win32::Foundation::HANDLE,
) -> Option<crate::win_handle::OwnedWinHandle> {
    use crate::win_handle::OwnedWinHandle;
    use windows_sys::Win32::Security::{GetTokenInformation, TokenLinkedToken, TOKEN_LINKED_TOKEN};

    let mut linked = TOKEN_LINKED_TOKEN { LinkedToken: 0 };
    let mut needed = 0u32;
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenLinkedToken,
            (&mut linked as *mut TOKEN_LINKED_TOKEN).cast(),
            std::mem::size_of::<TOKEN_LINKED_TOKEN>() as u32,
            &mut needed,
        )
    };
    if ok == 0 || linked.LinkedToken == 0 {
        return None;
    }
    unsafe { OwnedWinHandle::from_raw(linked.LinkedToken) }.ok()
}

#[cfg(windows)]
fn tokens_match_auth_id(
    left: windows_sys::Win32::Foundation::HANDLE,
    right: windows_sys::Win32::Foundation::HANDLE,
) -> bool {
    use windows_sys::Win32::Security::{TokenStatistics, TOKEN_STATISTICS};

    let (Ok(left_stats), Ok(right_stats)) = (
        token_information(left, TokenStatistics),
        token_information(right, TokenStatistics),
    ) else {
        return false;
    };
    let left_id = unsafe { (*left_stats.as_ptr().cast::<TOKEN_STATISTICS>()).AuthenticationId };
    let right_id = unsafe { (*right_stats.as_ptr().cast::<TOKEN_STATISTICS>()).AuthenticationId };
    left_id.HighPart == right_id.HighPart && left_id.LowPart == right_id.LowPart
}

#[cfg(windows)]
fn tokens_match_logon_or_auth_id(
    left: windows_sys::Win32::Foundation::HANDLE,
    right: windows_sys::Win32::Foundation::HANDLE,
) -> bool {
    use windows_sys::Win32::Security::{EqualSid, TokenLogonSid, TOKEN_GROUPS};

    if let (Ok(left_sid), Ok(right_sid)) = (
        token_information(left, TokenLogonSid),
        token_information(right, TokenLogonSid),
    ) {
        let left_groups = unsafe { &*left_sid.as_ptr().cast::<TOKEN_GROUPS>() };
        let right_groups = unsafe { &*right_sid.as_ptr().cast::<TOKEN_GROUPS>() };
        if left_groups.GroupCount != 0 && right_groups.GroupCount != 0 {
            return unsafe { EqualSid(left_groups.Groups[0].Sid, right_groups.Groups[0].Sid) != 0 };
        }
    }
    tokens_match_auth_id(left, right)
}

#[cfg(windows)]
fn verify_ime_pipe_client_inner(
    pipe: windows_sys::Win32::Foundation::HANDLE,
    allow_app_container: bool,
) -> std::io::Result<()> {
    use crate::win_handle::OwnedWinHandle;
    use windows_sys::Win32::Security::{
        EqualSid, RevertToSelf, TokenIsAppContainer, TokenLogonSid, TokenSessionId, TokenUser,
        TOKEN_GROUPS, TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::System::Pipes::ImpersonateNamedPipeClient;
    use windows_sys::Win32::System::Threading::{GetCurrentThread, OpenThreadToken};

    struct Revert;
    impl Drop for Revert {
        fn drop(&mut self) {
            if unsafe { RevertToSelf() } == 0 {
                // Continuing under an untrusted token is not safe.
                std::process::abort();
            }
        }
    }

    let server = current_process_token()?;
    let server_sid = token_information(server.as_raw(), TokenLogonSid)?;
    let server_user = token_information(server.as_raw(), TokenUser)?;
    let server_session = token_information(server.as_raw(), TokenSessionId)?;

    let client = {
        if unsafe { ImpersonateNamedPipeClient(pipe) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let _revert = Revert;
        let mut raw = 0;
        if unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut raw) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        unsafe { OwnedWinHandle::from_raw(raw) }?
    };

    let client_sid = token_information(client.as_raw(), TokenLogonSid).ok();
    let client_user = token_information(client.as_raw(), TokenUser)?;
    let client_session = token_information(client.as_raw(), TokenSessionId)?;
    let app_container = token_information(client.as_raw(), TokenIsAppContainer)?;
    let server_groups = unsafe { &*server_sid.as_ptr().cast::<TOKEN_GROUPS>() };
    let server_token_user = unsafe { &*server_user.as_ptr().cast::<TOKEN_USER>() };
    let client_token_user = unsafe { &*client_user.as_ptr().cast::<TOKEN_USER>() };
    let same_user =
        unsafe { EqualSid(server_token_user.User.Sid, client_token_user.User.Sid) != 0 };
    // These information classes return a DWORD (not a pointer-sized value).
    let session = |value: &[usize]| unsafe { *value.as_ptr().cast::<u32>() };
    let same_session = session(&server_session) == session(&client_session);
    let is_app_container = session(&app_container) != 0;
    let client_groups = client_sid
        .as_ref()
        .map(|sid| unsafe { &*sid.as_ptr().cast::<TOKEN_GROUPS>() });
    let mut same_logon = match client_groups {
        Some(groups) if server_groups.GroupCount != 0 && groups.GroupCount != 0 => unsafe {
            EqualSid(server_groups.Groups[0].Sid, groups.Groups[0].Sid) != 0
        },
        _ if allow_app_container && is_app_container => {
            // Identify the logon session even when the sandbox token omits the logon SID.
            tokens_match_auth_id(server.as_raw(), client.as_raw())
        }
        _ => false,
    };
    if same_user && same_session && !same_logon {
        // Allow same-user UAC split-token clients (e.g. Medium-IL engine
        // serving an elevated High-IL app, or vice versa) when either token's
        // linked UAC sibling matches the peer's logon SID / AuthenticationId.
        let server_linked_matches = query_linked_token(server.as_raw())
            .is_some_and(|linked| tokens_match_logon_or_auth_id(linked.as_raw(), client.as_raw()));
        let client_linked_matches = !server_linked_matches
            && query_linked_token(client.as_raw()).is_some_and(|linked| {
                tokens_match_logon_or_auth_id(linked.as_raw(), server.as_raw())
            });
        same_logon = server_linked_matches || client_linked_matches;
    }
    if !same_user || !same_logon || !same_session || (!allow_app_container && is_app_container) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "engine client identity denied",
        ));
    }
    Ok(())
}

#[cfg(windows)]
impl Drop for LocalLogonPipeSecurity {
    fn drop(&mut self) {
        if !self.descriptor.is_null() {
            unsafe { windows_sys::Win32::Foundation::LocalFree(self.descriptor) };
        }
    }
}

static PROCESS_HARDENING: OnceLock<()> = OnceLock::new();

pub fn apply_process_hardening() {
    PROCESS_HARDENING.get_or_init(|| {
        #[cfg(windows)]
        {
            let _ = apply_windows_process_hardening();
        }
    });
}

pub fn dpapi_protect_with_magic(magic: &[u8], data: &[u8]) -> std::io::Result<Vec<u8>> {
    if cfg!(windows) {
        dpapi_protect_platform(magic, data)
    } else {
        Ok(data.to_vec())
    }
}

pub fn dpapi_unprotect_with_magic(magic: &[u8], data: &[u8]) -> std::io::Result<Vec<u8>> {
    if cfg!(windows) && data.starts_with(magic) {
        dpapi_unprotect_platform(magic, data)
    } else {
        Ok(data.to_vec())
    }
}

pub fn dpapi_blob_has_magic(magic: &[u8], data: &[u8]) -> bool {
    data.starts_with(magic)
}

fn zeroize_bytes(bytes: &mut [u8]) {
    for byte in bytes {
        unsafe {
            std::ptr::write_volatile(byte, 0);
        }
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

#[cfg(windows)]
fn dpapi_protect_platform(magic: &[u8], data: &[u8]) -> std::io::Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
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
        return Err(std::io::Error::last_os_error());
    }
    let protected = unsafe {
        let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
        let copied = slice.to_vec();
        let _ = LocalFree(output.pbData.cast());
        copied
    };
    let mut out = Vec::with_capacity(magic.len() + protected.len());
    out.extend_from_slice(magic);
    out.extend_from_slice(&protected);
    Ok(out)
}

#[cfg(not(windows))]
fn dpapi_protect_platform(_magic: &[u8], data: &[u8]) -> std::io::Result<Vec<u8>> {
    Ok(data.to_vec())
}

#[cfg(windows)]
fn dpapi_unprotect_platform(magic: &[u8], data: &[u8]) -> std::io::Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let payload = data.strip_prefix(magic).ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidData, "missing DPAPI header")
    })?;
    let input = CRYPT_INTEGER_BLOB {
        cbData: payload.len() as u32,
        pbData: payload.as_ptr() as *mut u8,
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
        return Err(std::io::Error::last_os_error());
    }
    let unprotected = unsafe {
        let slice = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let copied = slice.to_vec();
        zeroize_bytes(slice);
        let _ = LocalFree(output.pbData.cast());
        copied
    };
    Ok(unprotected)
}

#[cfg(not(windows))]
fn dpapi_unprotect_platform(_magic: &[u8], data: &[u8]) -> std::io::Result<Vec<u8>> {
    Ok(data.to_vec())
}

#[cfg(windows)]
fn apply_windows_process_hardening() -> std::io::Result<()> {
    use std::io;
    use windows_sys::Win32::System::LibraryLoader::{
        SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
    };
    use windows_sys::Win32::System::Threading::{
        ProcessExtensionPointDisablePolicy, ProcessImageLoadPolicy, ProcessStrictHandleCheckPolicy,
        SetProcessMitigationPolicy,
    };

    let ok = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_DEFAULT_DIRS) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }

    // These policy structures are one DWORD bitfield in the Windows ABI.
    // Apply them before GUI/runtime initialization loads optional components.
    let strict_handles: u32 = 0x1 | 0x2; // raise + permanently enable
    let disable_extensions: u32 = 0x1;
    let image_load: u32 = 0x1 | 0x2 | 0x4; // no remote, no low-IL, prefer System32
    unsafe {
        let _ = SetProcessMitigationPolicy(
            ProcessStrictHandleCheckPolicy,
            (&strict_handles as *const u32).cast(),
            std::mem::size_of_val(&strict_handles),
        );
        let _ = SetProcessMitigationPolicy(
            ProcessExtensionPointDisablePolicy,
            (&disable_extensions as *const u32).cast(),
            std::mem::size_of_val(&disable_extensions),
        );
        let _ = SetProcessMitigationPolicy(
            ProcessImageLoadPolicy,
            (&image_load as *const u32).cast(),
            std::mem::size_of_val(&image_load),
        );
    }
    Ok(())
}

#[cfg(all(test, windows))]
mod pipe_tests {
    use super::*;
    use crate::win_handle::OwnedWinHandle;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{
        GetLastError, LocalFree, GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Security::Authorization::ConvertStringSidToSidW;
    use windows_sys::Win32::Security::{
        DuplicateTokenEx, RevertToSelf, SecurityImpersonation, SetTokenInformation,
        TokenImpersonation, TokenIntegrityLevel, TOKEN_ALL_ACCESS, TOKEN_DUPLICATE,
        TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, ReadFile, WriteFile, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
        SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentProcessId, OpenProcessToken, SetThreadToken,
    };

    struct Revert;
    impl Drop for Revert {
        fn drop(&mut self) {
            assert_ne!(unsafe { RevertToSelf() }, 0);
        }
    }
    fn low_token() -> OwnedWinHandle {
        let mut original = 0;
        assert_ne!(
            unsafe {
                OpenProcessToken(
                    GetCurrentProcess(),
                    TOKEN_QUERY | TOKEN_DUPLICATE,
                    &mut original,
                )
            },
            0
        );
        let original = unsafe { OwnedWinHandle::from_raw(original) }.unwrap();
        let mut duplicate = 0;
        assert_ne!(
            unsafe {
                DuplicateTokenEx(
                    original.as_raw(),
                    TOKEN_ALL_ACCESS,
                    null(),
                    SecurityImpersonation,
                    TokenImpersonation,
                    &mut duplicate,
                )
            },
            0
        );
        let duplicate = unsafe { OwnedWinHandle::from_raw(duplicate) }.unwrap();
        let sid_text: Vec<u16> = "S-1-16-4096\0".encode_utf16().collect();
        let mut sid = null_mut();
        assert_ne!(
            unsafe { ConvertStringSidToSidW(sid_text.as_ptr(), &mut sid) },
            0
        );
        let label = TOKEN_MANDATORY_LABEL {
            Label: windows_sys::Win32::Security::SID_AND_ATTRIBUTES {
                Sid: sid,
                Attributes: 0x20, // SE_GROUP_INTEGRITY
            },
        };
        let result = unsafe {
            SetTokenInformation(
                duplicate.as_raw(),
                TokenIntegrityLevel,
                (&label as *const TOKEN_MANDATORY_LABEL).cast(),
                std::mem::size_of_val(&label) as u32,
            )
        };
        unsafe { LocalFree(sid) };
        assert_ne!(result, 0);
        duplicate
    }
    #[test]
    fn low_integrity_engine_transport_keeps_other_pipes_protected() {
        let token = low_token();
        for (number, engine) in [false, true].into_iter().enumerate() {
            let security = if engine {
                LocalLogonPipeSecurity::for_ime_engine()
            } else {
                LocalLogonPipeSecurity::new()
            }
            .unwrap();
            let name: Vec<u16> = format!(
                "\\\\.\\pipe\\KaixinLowIntegrityTest-{}-{number}\0",
                unsafe { GetCurrentProcessId() }
            )
            .encode_utf16()
            .collect();
            let server = unsafe {
                CreateNamedPipeW(
                    name.as_ptr(),
                    PIPE_ACCESS_DUPLEX,
                    PIPE_TYPE_BYTE | PIPE_REJECT_REMOTE_CLIENTS,
                    1,
                    1024,
                    1024,
                    0,
                    security.as_ptr(),
                )
            };
            assert_ne!(server, INVALID_HANDLE_VALUE);
            let server = unsafe { OwnedWinHandle::from_raw(server) }.unwrap();
            assert_ne!(unsafe { SetThreadToken(null(), token.as_raw()) }, 0);
            let revert = Revert;
            let raw = unsafe {
                CreateFileW(
                    name.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    null(),
                    OPEN_EXISTING,
                    SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                    0,
                )
            };
            let error = unsafe { GetLastError() };
            if !engine {
                drop(revert);
                assert_eq!(
                    raw, INVALID_HANDLE_VALUE,
                    "ordinary control pipe must reject low-integrity clients"
                );
                assert_eq!(error, 5, "MIC denies write-up");
                continue;
            }
            assert_ne!(
                raw, INVALID_HANDLE_VALUE,
                "low-integrity TIP must connect, error={error}"
            );
            let client = unsafe { OwnedWinHandle::from_raw(raw) }.unwrap();
            let mut count = 0;
            assert_ne!(
                unsafe { WriteFile(client.as_raw(), b"x".as_ptr(), 1, &mut count, null_mut()) },
                0
            );
            drop(revert);
            let connected = unsafe { ConnectNamedPipe(server.as_raw(), null_mut()) };
            assert!(connected != 0 || unsafe { GetLastError() } == 535);
            let mut byte = 0u8;
            assert_ne!(
                unsafe { ReadFile(server.as_raw(), &mut byte, 1, &mut count, null_mut()) },
                0
            );
            assert_eq!(byte, b'x');
            verify_ime_pipe_client(server.as_raw())
                .expect("same logon low-integrity identity accepted");
        }
    }
    #[test]
    fn sandbox_engine_pipe_accepts_low_integrity_same_session_client() {
        let token = low_token();
        let security = LocalLogonPipeSecurity::for_ime_engine_sandbox().unwrap();
        let name: Vec<u16> = format!("\\\\.\\pipe\\KaixinSandboxTest-{}\0", unsafe {
            GetCurrentProcessId()
        })
        .encode_utf16()
        .collect();
        let server = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                1024,
                1024,
                0,
                security.as_ptr(),
            )
        };
        assert_ne!(server, INVALID_HANDLE_VALUE);
        let server = unsafe { OwnedWinHandle::from_raw(server) }.unwrap();
        assert_ne!(unsafe { SetThreadToken(null(), token.as_raw()) }, 0);
        let revert = Revert;
        let raw = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                null(),
                OPEN_EXISTING,
                SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                0,
            )
        };
        assert_ne!(raw, INVALID_HANDLE_VALUE);
        let client = unsafe { OwnedWinHandle::from_raw(raw) }.unwrap();
        let mut count = 0;
        assert_ne!(
            unsafe { WriteFile(client.as_raw(), b"x".as_ptr(), 1, &mut count, null_mut()) },
            0
        );
        drop(revert);
        let connected = unsafe { ConnectNamedPipe(server.as_raw(), null_mut()) };
        assert!(connected != 0 || unsafe { GetLastError() } == 535);
        let mut byte = 0u8;
        assert_ne!(
            unsafe { ReadFile(server.as_raw(), &mut byte, 1, &mut count, null_mut()) },
            0
        );
        assert_eq!(byte, b'x');
        verify_ime_sandbox_pipe_client(server.as_raw())
            .expect("same-user same-session sandbox client accepted");
    }
    #[test]
    fn capability_comparison_remains_required_and_exact() {
        let capability = generate_capability_token().unwrap();
        assert!(constant_time_eq(&capability, &capability));
        assert!(!constant_time_eq(&capability, ""));
        assert!(!constant_time_eq(&capability, &format!("{capability}0")));
        let mut wrong = capability.clone().into_bytes();
        wrong[0] = if wrong[0] == b'0' { b'1' } else { b'0' };
        assert!(!constant_time_eq(
            &capability,
            std::str::from_utf8(&wrong).unwrap()
        ));
    }

    #[test]
    fn current_user_file_and_mutex_security_use_token_user_not_logon_sid() {
        let user_sid = current_user_sid_string().expect("current TokenUser SID");
        let logon_sid = current_logon_sid_string().expect("current TokenLogonSid");
        assert_ne!(user_sid, logon_sid);

        let file_sddl = current_user_file_sddl().expect("file SDDL");
        assert!(
            file_sddl.contains(&format!("(A;;GA;;;{user_sid})")),
            "file SDDL must grant TokenUser: {file_sddl}"
        );
        assert!(
            !file_sddl.contains(&logon_sid) && !file_sddl.contains("S-1-5-5-"),
            "file SDDL must not depend on ephemeral TokenLogonSid: {file_sddl}"
        );
        assert!(file_sddl.contains("(D;;GA;;;NU)"));
        assert!(file_sddl.ends_with("S:(ML;;NW;;;ME)"));
        let _file_security = CurrentUserFileSecurity::new().expect("CurrentUserFileSecurity");

        let mutex_sddl = local_user_mutex_sddl().expect("mutex SDDL");
        assert!(mutex_sddl.contains(&format!("(A;;GA;;;{user_sid})")));
        assert!(!mutex_sddl.contains(&logon_sid));
        assert!(mutex_sddl.ends_with("S:(ML;;NW;;;LW)"));
        let _mutex_security = LocalUserMutexSecurity::new().expect("LocalUserMutexSecurity");
    }

    #[test]
    fn repair_file_dacl_to_current_user_heals_stale_logon_sid_file() {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::ERROR_SUCCESS;
        use windows_sys::Win32::Security::Authorization::{SetNamedSecurityInfoW, SE_FILE_OBJECT};
        use windows_sys::Win32::Security::{
            GetSecurityDescriptorDacl, ACL, DACL_SECURITY_INFORMATION,
            PROTECTED_DACL_SECURITY_INFORMATION,
        };

        struct TempFileCleanup(std::path::PathBuf);
        impl Drop for TempFileCleanup {
            fn drop(&mut self) {
                let _ = repair_file_dacl_to_current_user(&self.0);
                let _ = std::fs::remove_file(&self.0);
            }
        }

        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "kaixin_dacl_repair_{}_{}.dat",
            std::process::id(),
            stamp
        ));
        let _cleanup = TempFileCleanup(path.clone());
        std::fs::write(&path, b"persistent-capability-payload").unwrap();

        // Simulate a stale per-boot TokenLogonSid DACL that locks out the current logon session.
        let stale_descriptor =
            LocalFreeGuard(security_descriptor_from_sddl("D:P(A;;GA;;;S-1-5-5-0-999999)").unwrap());
        let mut dacl_present = 0;
        let mut dacl: *mut ACL = null_mut();
        let mut dacl_defaulted = 0;
        assert_ne!(
            unsafe {
                GetSecurityDescriptorDacl(
                    stale_descriptor.0,
                    &mut dacl_present,
                    &mut dacl,
                    &mut dacl_defaulted,
                )
            },
            0
        );
        assert_ne!(dacl_present, 0);
        assert!(!dacl.is_null());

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
        assert_eq!(status, ERROR_SUCCESS);

        let err = std::fs::read(&path).expect_err("stale logon SID DACL should deny read");
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);

        repair_file_dacl_to_current_user(&path).expect("owner WRITE_DAC should repair file");
        let restored = std::fs::read(&path).expect("repaired file must be readable again");
        assert_eq!(restored, b"persistent-capability-payload");
    }
}
