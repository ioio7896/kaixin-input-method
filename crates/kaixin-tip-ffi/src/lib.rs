//! C FFI static library backing the Windows TSF TIP (`tsf-tip`).
//!
//! Every exported `extern "C"` symbol matches `tsf-tip/include/kaixin_tip_ffi.h`
//! and is wrapped in `ffi_guard` so panics never unwind across the FFI boundary.

#[cfg(panic = "abort")]
compile_error!("kaixin-tip-ffi requires panic=unwind to protect the TSF host");

pub mod capability;
pub mod ini;
pub mod ipc_wire;
mod key_policy;
pub mod lookup_cache;
pub mod skin;
pub mod translation;

use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;

pub type KxUtf16Sink = Option<unsafe extern "C" fn(ctx: *mut c_void, data: *const u16, len: usize)>;
pub type KxBytesSink = Option<unsafe extern "C" fn(ctx: *mut c_void, data: *const u8, len: usize)>;
pub type KxU32SliceSink =
    Option<unsafe extern "C" fn(ctx: *mut c_void, data: *const u32, len: usize)>;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct KxUtf16Slice {
    pub data: *const u16,
    pub len: usize,
}

impl KxUtf16Slice {
    pub(crate) fn from_slice(slice: &[u16]) -> Self {
        Self {
            data: slice.as_ptr(),
            len: slice.len(),
        }
    }
}

pub(crate) fn ffi_guard<T>(default: T, f: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(default)
}

/// Safely borrows a raw pointer/length pair as a slice.
/// Accepts `(null, 0)` cleanly as `&[]`; rejects `(null, len > 0)` or overflowing sizes.
pub(crate) unsafe fn slice_from_raw<'a, T>(ptr: *const T, len: usize) -> Option<&'a [T]> {
    if len == 0 {
        return Some(&[]);
    }
    if ptr.is_null() {
        return None;
    }
    let byte_len = len.checked_mul(std::mem::size_of::<T>())?;
    if byte_len > isize::MAX as usize {
        return None;
    }
    Some(unsafe { std::slice::from_raw_parts(ptr, len) })
}

pub(crate) fn emit_utf16_units(sink: KxUtf16Sink, ctx: *mut c_void, units: &[u16]) {
    if let Some(cb) = sink {
        unsafe {
            cb(ctx, units.as_ptr(), units.len());
        }
    }
}

pub(crate) fn emit_utf16_str(sink: KxUtf16Sink, ctx: *mut c_void, text: &str) {
    if let Some(cb) = sink {
        let units: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            cb(ctx, units.as_ptr(), units.len());
        }
    }
}

pub(crate) fn emit_bytes(sink: KxBytesSink, ctx: *mut c_void, bytes: &[u8]) {
    if let Some(cb) = sink {
        unsafe {
            cb(ctx, bytes.as_ptr(), bytes.len());
        }
    }
}

pub(crate) fn emit_u32_slice(sink: KxU32SliceSink, ctx: *mut c_void, values: &[u32]) {
    if let Some(cb) = sink {
        unsafe {
            cb(ctx, values.as_ptr(), values.len());
        }
    }
}

pub(crate) fn path_from_utf16(units: &[u16]) -> PathBuf {
    #[cfg(windows)]
    {
        use std::ffi::OsString;
        use std::os::windows::ffi::OsStringExt;
        PathBuf::from(OsString::from_wide(units))
    }
    #[cfg(not(windows))]
    {
        PathBuf::from(String::from_utf16_lossy(units))
    }
}

// ---------------------------------------------------------------------------
// 1. Candidate style rules (replaces candidate_style_ffi.rs)
// ---------------------------------------------------------------------------

/// # Safety
/// `data` must be valid for `len` bytes when `len > 0`.
#[no_mangle]
pub unsafe extern "C" fn srf_candidate_page_size(data: *const u8, len: usize) -> u32 {
    ffi_guard(9, || {
        let text = unsafe { slice_from_raw(data, len) }
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .unwrap_or_default();
        kaixin_common::candidate_style::page_size(text) as u32
    })
}

/// # Safety
/// `data` must be valid for `len` bytes when `len > 0`.
#[no_mangle]
pub unsafe extern "C" fn srf_candidate_horizontal(data: *const u8, len: usize) -> bool {
    ffi_guard(true, || {
        let text = unsafe { slice_from_raw(data, len) }
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .unwrap_or_default();
        kaixin_common::candidate_style::horizontal(text)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panic_returns_fallback_and_next_ffi_call_succeeds() {
        extern "C" fn probe(fail: bool) -> i32 {
            ffi_guard(-1, || {
                assert!(!fail, "simulated decoder failure");
                42
            })
        }
        assert_eq!(probe(true), -1);
        assert_eq!(probe(false), 42);
    }

    #[test]
    fn candidate_style_ffi_handles_null_empty_and_values() {
        unsafe {
            assert_eq!(srf_candidate_page_size(std::ptr::null(), 0), 9);
            assert_eq!(srf_candidate_page_size(std::ptr::null(), 5), 9);
            assert_eq!(srf_candidate_page_size(b"5".as_ptr(), 1), 5);
            assert_eq!(srf_candidate_page_size(b"2".as_ptr(), 1), 3);
            assert_eq!(srf_candidate_page_size(b"20".as_ptr(), 2), 9);

            assert!(srf_candidate_horizontal(std::ptr::null(), 0));
            assert!(srf_candidate_horizontal(std::ptr::null(), 5));
            assert!(!srf_candidate_horizontal(b"false".as_ptr(), 5));
            assert!(!srf_candidate_horizontal(b"0".as_ptr(), 1));
            assert!(srf_candidate_horizontal(b"1".as_ptr(), 1));
        }
    }
}
