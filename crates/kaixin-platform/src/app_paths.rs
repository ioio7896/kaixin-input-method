use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const APP_DISPLAY_NAME: &str = "\u{5f00}\u{5fc3}\u{8f93}\u{5165}\u{6cd5}";
pub use crate::shared_rules::{APP_PATH_NAME, CONFIG_FILE_NAME, LOG_DIR_NAME};

fn non_empty_env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

#[cfg(windows)]
fn known_local_app_data_dir() -> Option<PathBuf> {
    use std::ffi::{c_void, OsString};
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

    let sh_proc = unsafe { GetProcAddress(shell32.0, c"SHGetKnownFolderPath".as_ptr().cast()) }?;
    let free_proc = unsafe { GetProcAddress(ole32.0, c"CoTaskMemFree".as_ptr().cast()) }?;
    let sh_get_known_folder_path =
        unsafe { std::mem::transmute::<RawProcFn, ShGetKnownFolderPathFn>(sh_proc) };
    let co_task_mem_free = unsafe { std::mem::transmute::<RawProcFn, CoTaskMemFreeFn>(free_proc) };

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
}

#[cfg(not(windows))]
fn known_local_app_data_dir() -> Option<PathBuf> {
    None
}

fn local_data_root() -> Option<PathBuf> {
    non_empty_env_path("LOCALAPPDATA")
        .or_else(known_local_app_data_dir)
        .or_else(|| non_empty_env_path("USERPROFILE").map(|dir| dir.join("AppData").join("Local")))
        .or_else(|| non_empty_env_path("TEMP"))
        .or_else(|| non_empty_env_path("TMP"))
        .or_else(|| Some(std::env::temp_dir()))
}

pub fn local_data_dir() -> Option<PathBuf> {
    local_data_root().map(|dir| dir.join(APP_PATH_NAME))
}

pub fn config_ini_path() -> Option<PathBuf> {
    local_data_dir().map(|dir| dir.join(CONFIG_FILE_NAME))
}

pub fn log_dir() -> Option<PathBuf> {
    local_data_dir().map(|dir| dir.join(LOG_DIR_NAME))
}

pub fn log_file(name: &str) -> Option<PathBuf> {
    log_dir().map(|dir| dir.join(name))
}

/// Reads user-authored configuration text without assuming the legacy file is
/// UTF-8.  Settings written by this application are UTF-8, but older/manual
/// INI files on Chinese Windows are commonly ANSI/GBK or UTF-16LE.  Treating
/// those bytes as UTF-8 used to make a configured Chinese screenshot folder
/// disappear or turn into mojibake when the configuration was saved again.
pub fn read_config_text(path: impl AsRef<Path>) -> io::Result<String> {
    let bytes = fs::read(path)?;
    if let Ok(text) = String::from_utf8(bytes.clone()) {
        return Ok(text.trim_start_matches('\u{feff}').to_string());
    }
    if bytes.starts_with(&[0xff, 0xfe]) {
        return Ok(String::from_utf16_lossy(&utf16_units(&bytes[2..], true)));
    }
    if bytes.starts_with(&[0xfe, 0xff]) {
        return Ok(String::from_utf16_lossy(&utf16_units(&bytes[2..], false)));
    }

    // GBK is the ANSI code page used by Simplified-Chinese Windows.  The
    // decoder also preserves ASCII-only files, so this is a safe final
    // fallback for a non-UTF-8 legacy INI.
    let (text, _, _) = encoding_rs::GBK.decode(&bytes);
    Ok(text.into_owned())
}

fn utf16_units(bytes: &[u8], little_endian: bool) -> Vec<u16> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            if little_endian {
                u16::from_le_bytes([pair[0], pair[1]])
            } else {
                u16::from_be_bytes([pair[0], pair[1]])
            }
        })
        .collect()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn known_folder_local_app_data_resolves_existing_directory() {
        let dir = known_local_app_data_dir().expect("SHGetKnownFolderPath(LocalAppData)");
        assert!(!dir.as_os_str().is_empty());
        assert!(dir.is_dir(), "resolved LocalAppData must exist: {dir:?}");
    }
}
