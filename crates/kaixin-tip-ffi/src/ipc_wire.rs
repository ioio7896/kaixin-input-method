use std::ffi::c_void;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use kaixin_common::engine_contract::{
    LOOKUP_FULL_MAX_CANDIDATES, ROW_ANNOTATION, ROW_CLIPBOARD_FILTER, ROW_CLIPBOARD_ID,
    ROW_CLIPBOARD_PAGE, ROW_CLIPBOARD_PAGES, ROW_CLIPBOARD_PINNED, ROW_CLIPBOARD_QUICK,
    ROW_CLIPBOARD_SOURCE, ROW_CLIPBOARD_TIME, ROW_CLIPBOARD_TYPE, ROW_CORRECTED_READING,
    ROW_CORRECTION, ROW_DISPLAY, ROW_EXT, ROW_MAX_FIELD_UNITS, ROW_NO_LEARN, ROW_PARTIAL,
    ROW_PINNED, ROW_PLACEHOLDER, ROW_USER_COMMON, ROW_USER_FRESH, ROW_USER_MIXED,
    ROW_USER_OBSERVED, ROW_VERTICAL,
};
use kaixin_common::engine_wire::{PROTOCOL_MAGIC, PROTOCOL_VERSION};
use kaixin_common::shared_rules;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::{
    capability, emit_bytes, emit_u32_slice, emit_utf16_str, emit_utf16_units, ffi_guard,
    path_from_utf16, slice_from_raw, KxBytesSink, KxU32SliceSink, KxUtf16Sink, KxUtf16Slice,
};

const MAX_LEARN_PHRASE_UNITS: usize = 512;
const MAX_SELECTION_FEEDBACK_SKIPPED: usize = 64;

pub const KX_META_NO_LEARN: u32 = 1 << 0;
pub const KX_META_CLIPBOARD_QUICK: u32 = 1 << 1;
pub const KX_META_PARTIAL_RESULT: u32 = 1 << 2;
pub const KX_META_CORRECTION: u32 = 1 << 3;
pub const KX_META_PINNED_EXACT: u32 = 1 << 4;
pub const KX_META_EXT_CANDIDATE: u32 = 1 << 5;
pub const KX_META_FORCE_VERTICAL: u32 = 1 << 6;
pub const KX_META_CLIPBOARD_PINNED: u32 = 1 << 7;
pub const KX_META_PREFIX_PLACEHOLDER: u32 = 1 << 8;
pub const KX_META_USER_CANDIDATE: u32 = 1 << 9;

const KNOWN_ROW_FLAGS: u32 = ROW_NO_LEARN
    | ROW_CLIPBOARD_QUICK
    | ROW_PARTIAL
    | ROW_CORRECTION
    | ROW_PINNED
    | ROW_EXT
    | ROW_VERTICAL
    | ROW_CLIPBOARD_PINNED
    | ROW_USER_COMMON
    | ROW_USER_FRESH
    | ROW_USER_MIXED
    | ROW_USER_OBSERVED
    | ROW_DISPLAY
    | ROW_ANNOTATION
    | ROW_CORRECTED_READING
    | ROW_CLIPBOARD_ID
    | ROW_CLIPBOARD_SOURCE
    | ROW_CLIPBOARD_TIME
    | ROW_CLIPBOARD_TYPE
    | ROW_CLIPBOARD_FILTER
    | ROW_CLIPBOARD_PAGE
    | ROW_CLIPBOARD_PAGES
    | ROW_PLACEHOLDER;

// UTF-16 constants for user source labels:
// "用户常用", "用户生词", "混拼记忆", "观察中"
const LABEL_USER_COMMON: &[u16] = &[0x7528, 0x6237, 0x5E38, 0x7528];
const LABEL_USER_FRESH: &[u16] = &[0x7528, 0x6237, 0x751F, 0x8BCD];
const LABEL_USER_MIXED: &[u16] = &[0x6DF7, 0x62FC, 0x8BB0, 0x5FC6];
const LABEL_USER_OBSERVED: &[u16] = &[0x89C2, 0x5BDF, 0x4E2D];

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct KxCandidateRowView {
    pub text: KxUtf16Slice,
    pub score: KxUtf16Slice,
    pub display: KxUtf16Slice,
    pub annotation: KxUtf16Slice,
    pub corrected_reading: KxUtf16Slice,
    pub user_source_label: KxUtf16Slice,
    pub clipboard_id: KxUtf16Slice,
    pub clipboard_source: KxUtf16Slice,
    pub clipboard_time: KxUtf16Slice,
    pub clipboard_type: KxUtf16Slice,
    pub clipboard_filter: KxUtf16Slice,
    pub clipboard_page: u32,
    pub clipboard_pages: u32,
    pub meta_flags: u32,
}

pub type KxCandidateRowSink =
    Option<unsafe extern "C" fn(ctx: *mut c_void, row: *const KxCandidateRowView)>;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct KxHealthView {
    pub proto_ver: u32,
    pub loaded: u32,
    pub full_in_flight: u32,
    pub build_id: KxUtf16Slice,
    pub helper_exe: KxUtf16Slice,
    pub install_root: KxUtf16Slice,
    pub loaded_lexicon: KxUtf16Slice,
    pub pipe_name: KxUtf16Slice,
    pub mutex_name: KxUtf16Slice,
    pub lexicon_state: KxUtf16Slice,
    pub target_lexicon: KxUtf16Slice,
    pub model_hash: KxUtf16Slice,
    pub cache_signature: KxUtf16Slice,
}

pub type KxHealthSink = Option<unsafe extern "C" fn(ctx: *mut c_void, health: *const KxHealthView)>;

fn append_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn append_u64(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn append_utf16_raw(out: &mut Vec<u8>, units: &[u16]) {
    for &unit in units {
        out.extend_from_slice(&unit.to_le_bytes());
    }
}

fn append_utf16_prefixed(out: &mut Vec<u8>, units: &[u16]) -> bool {
    let Ok(len) = u32::try_from(units.len()) else {
        return false;
    };
    append_u32(out, len);
    append_utf16_raw(out, units);
    true
}

fn append_capability_to_buf(
    out: &mut Zeroizing<Vec<u8>>,
    is_app_container: bool,
) -> Result<(), &'static str> {
    if is_app_container {
        append_u32(out, 0);
        return Ok(());
    }
    let token = capability::load_or_create_default_token()
        .map_err(|_| "engine capability token unavailable")?;
    if !capability::looks_like_capability_token(&token) {
        return Err("engine capability token unavailable");
    }
    let units = Zeroizing::new(token.encode_utf16().collect::<Vec<u16>>());
    if !append_utf16_prefixed(out, &units) {
        return Err("engine capability token unavailable");
    }
    Ok(())
}

struct Cursor<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.offset)
    }

    fn read_u8(&mut self) -> Option<u8> {
        let value = *self.bytes.get(self.offset)?;
        self.offset += 1;
        Some(value)
    }

    fn read_u16(&mut self) -> Option<u16> {
        let end = self.offset.checked_add(2)?;
        let slice = self.bytes.get(self.offset..end)?;
        self.offset = end;
        Some(u16::from_le_bytes([slice[0], slice[1]]))
    }

    fn read_u32(&mut self) -> Option<u32> {
        let end = self.offset.checked_add(4)?;
        let slice = self.bytes.get(self.offset..end)?;
        self.offset = end;
        Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
    }

    fn read_utf16_units(&mut self, units: usize, max_units: Option<usize>) -> Option<Vec<u16>> {
        if let Some(limit) = max_units {
            if units > limit {
                return None;
            }
        }
        let byte_len = units.checked_mul(2)?;
        let end = self.offset.checked_add(byte_len)?;
        let raw = self.bytes.get(self.offset..end)?;
        self.offset = end;

        let mut out = Vec::with_capacity(units);
        for &chunk in raw.as_chunks::<2>().0 {
            let unit = u16::from_le_bytes(chunk);
            if unit == 0 {
                break;
            }
            out.push(unit);
        }
        Some(out)
    }

    fn read_utf16_u16_bounded(&mut self, max_units: usize) -> Option<Vec<u16>> {
        let units = self.read_u16()? as usize;
        self.read_utf16_units(units, Some(max_units))
    }

    fn read_utf16_u32(&mut self) -> Option<Vec<u16>> {
        let units = self.read_u32()? as usize;
        self.read_utf16_units(units, None)
    }
}

fn format_score_utf16(raw_score: u32) -> Vec<u16> {
    let score = raw_score as i32 as i64;
    let magnitude = score.unsigned_abs();
    let text = if score < 0 {
        format!("-{}.{:02}", magnitude / 100, magnitude % 100)
    } else {
        format!("{}.{:02}", magnitude / 100, magnitude % 100)
    };
    text.encode_utf16().collect()
}

struct DecodedRow {
    text: Vec<u16>,
    score: Vec<u16>,
    display: Vec<u16>,
    annotation: Vec<u16>,
    corrected_reading: Vec<u16>,
    user_source_label: &'static [u16],
    clipboard_id: Vec<u16>,
    clipboard_source: Vec<u16>,
    clipboard_time: Vec<u16>,
    clipboard_type: Vec<u16>,
    clipboard_filter: Vec<u16>,
    clipboard_page: u32,
    clipboard_pages: u32,
    meta_flags: u32,
}

fn parse_lookup_frame(payload: &[u8]) -> Result<(bool, Vec<DecodedRow>), &'static str> {
    let mut cursor = Cursor::new(payload);
    let raw_count = cursor
        .read_u16()
        .ok_or("invalid shared engine lookup frame header")?;
    let has_more_byte = cursor
        .read_u8()
        .ok_or("invalid shared engine lookup frame header")?;
    if has_more_byte > 1 || (raw_count as usize) > LOOKUP_FULL_MAX_CANDIDATES {
        return Err("invalid shared engine lookup frame header");
    }
    let has_more = has_more_byte != 0;

    let mut rows = Vec::with_capacity(raw_count as usize);
    for _ in 0..raw_count {
        let flags = cursor
            .read_u32()
            .ok_or("invalid shared engine lookup row")?;
        if (flags & !KNOWN_ROW_FLAGS) != 0 {
            return Err("invalid shared engine lookup row");
        }
        let raw_score = cursor
            .read_u32()
            .ok_or("invalid shared engine lookup row")?;
        let text = cursor
            .read_utf16_u16_bounded(ROW_MAX_FIELD_UNITS as usize)
            .ok_or("invalid shared engine lookup row")?;

        let mut meta_flags = 0u32;
        if (flags & ROW_NO_LEARN) != 0 {
            meta_flags |= KX_META_NO_LEARN;
        }
        if (flags & ROW_CLIPBOARD_QUICK) != 0 {
            meta_flags |= KX_META_CLIPBOARD_QUICK;
        }
        if (flags & ROW_PARTIAL) != 0 {
            meta_flags |= KX_META_PARTIAL_RESULT;
        }
        if (flags & ROW_CORRECTION) != 0 {
            meta_flags |= KX_META_CORRECTION;
        }
        if (flags & ROW_PINNED) != 0 {
            meta_flags |= KX_META_PINNED_EXACT;
        }
        if (flags & ROW_EXT) != 0 {
            meta_flags |= KX_META_EXT_CANDIDATE;
        }
        if (flags & ROW_VERTICAL) != 0 {
            meta_flags |= KX_META_FORCE_VERTICAL;
        }
        if (flags & ROW_CLIPBOARD_PINNED) != 0 {
            meta_flags |= KX_META_CLIPBOARD_PINNED;
        }
        if (flags & ROW_PLACEHOLDER) != 0 {
            meta_flags |= KX_META_PREFIX_PLACEHOLDER;
        }

        let mut user_source_label: &'static [u16] = &[];
        if (flags & ROW_USER_COMMON) != 0 {
            user_source_label = LABEL_USER_COMMON;
        }
        if (flags & ROW_USER_FRESH) != 0 {
            user_source_label = LABEL_USER_FRESH;
        }
        if (flags & ROW_USER_MIXED) != 0 {
            user_source_label = LABEL_USER_MIXED;
        }
        if (flags & ROW_USER_OBSERVED) != 0 {
            user_source_label = LABEL_USER_OBSERVED;
        }
        if (flags & ROW_PINNED) != 0 || !user_source_label.is_empty() {
            meta_flags |= KX_META_USER_CANDIDATE;
        }

        let read_opt_text = |cursor: &mut Cursor<'_>, bit: u32| -> Result<Vec<u16>, &'static str> {
            if (flags & bit) != 0 {
                cursor
                    .read_utf16_u16_bounded(ROW_MAX_FIELD_UNITS as usize)
                    .ok_or("invalid shared engine lookup text field")
            } else {
                Ok(Vec::new())
            }
        };

        let display = read_opt_text(&mut cursor, ROW_DISPLAY)?;
        let annotation = read_opt_text(&mut cursor, ROW_ANNOTATION)?;
        let corrected_reading = read_opt_text(&mut cursor, ROW_CORRECTED_READING)?;
        let clipboard_id = read_opt_text(&mut cursor, ROW_CLIPBOARD_ID)?;
        let clipboard_source = read_opt_text(&mut cursor, ROW_CLIPBOARD_SOURCE)?;
        let clipboard_time = read_opt_text(&mut cursor, ROW_CLIPBOARD_TIME)?;
        let clipboard_type = read_opt_text(&mut cursor, ROW_CLIPBOARD_TYPE)?;
        let clipboard_filter = read_opt_text(&mut cursor, ROW_CLIPBOARD_FILTER)?;

        let clipboard_page = if (flags & ROW_CLIPBOARD_PAGE) != 0 {
            cursor
                .read_u32()
                .ok_or("invalid shared engine lookup clipboard page")?
        } else {
            1
        };
        let clipboard_pages = if (flags & ROW_CLIPBOARD_PAGES) != 0 {
            cursor
                .read_u32()
                .ok_or("invalid shared engine lookup clipboard page")?
        } else {
            1
        };

        rows.push(DecodedRow {
            text,
            score: format_score_utf16(raw_score),
            display,
            annotation,
            corrected_reading,
            user_source_label,
            clipboard_id,
            clipboard_source,
            clipboard_time,
            clipboard_type,
            clipboard_filter,
            clipboard_page,
            clipboard_pages,
            meta_flags,
        });
    }

    if cursor.remaining() != 0 {
        return Err("shared engine lookup frame has trailing bytes");
    }

    Ok((has_more, rows))
}

/// Validates a compact v6 lookup frame for local caching:
/// must be structurally valid, contain at least 1 candidate, and have no ROW_PARTIAL rows.
pub(crate) fn validate_cacheable_lookup_frame(payload: &[u8]) -> bool {
    let mut cursor = Cursor::new(payload);
    let Some(raw_count) = cursor.read_u16() else {
        return false;
    };
    let Some(has_more_byte) = cursor.read_u8() else {
        return false;
    };
    if raw_count == 0 || has_more_byte > 1 || (raw_count as usize) > LOOKUP_FULL_MAX_CANDIDATES {
        return false;
    }

    const TEXT_FLAGS: [u32; 8] = [
        ROW_DISPLAY,
        ROW_ANNOTATION,
        ROW_CORRECTED_READING,
        ROW_CLIPBOARD_ID,
        ROW_CLIPBOARD_SOURCE,
        ROW_CLIPBOARD_TIME,
        ROW_CLIPBOARD_TYPE,
        ROW_CLIPBOARD_FILTER,
    ];

    for _ in 0..raw_count {
        let Some(flags) = cursor.read_u32() else {
            return false;
        };
        if (flags & !KNOWN_ROW_FLAGS) != 0 || (flags & ROW_PARTIAL) != 0 {
            return false;
        }
        if cursor.read_u32().is_none() {
            return false;
        }
        // Skip phrase text
        let Some(units) = cursor.read_u16() else {
            return false;
        };
        if units as u32 > ROW_MAX_FIELD_UNITS {
            return false;
        }
        let Some(skip_bytes) = (units as usize).checked_mul(2) else {
            return false;
        };
        if cursor.remaining() < skip_bytes {
            return false;
        }
        cursor.offset += skip_bytes;

        for &bit in &TEXT_FLAGS {
            if (flags & bit) != 0 {
                let Some(u) = cursor.read_u16() else {
                    return false;
                };
                if u as u32 > ROW_MAX_FIELD_UNITS {
                    return false;
                }
                let Some(bytes) = (u as usize).checked_mul(2) else {
                    return false;
                };
                if cursor.remaining() < bytes {
                    return false;
                }
                cursor.offset += bytes;
            }
        }
        if (flags & ROW_CLIPBOARD_PAGE) != 0 && cursor.read_u32().is_none() {
            return false;
        }
        if (flags & ROW_CLIPBOARD_PAGES) != 0 && cursor.read_u32().is_none() {
            return false;
        }
    }

    cursor.remaining() == 0
}

pub(crate) unsafe fn decode_lookup_response_to_sink(
    payload: &[u8],
    out_has_more: *mut bool,
    out_count: *mut u32,
    row_sink: KxCandidateRowSink,
    row_ctx: *mut c_void,
    err_sink: KxUtf16Sink,
    err_ctx: *mut c_void,
) -> bool {
    if !out_has_more.is_null() {
        unsafe {
            *out_has_more = false;
        }
    }
    if !out_count.is_null() {
        unsafe {
            *out_count = 0;
        }
    }

    let (has_more, rows) = match parse_lookup_frame(payload) {
        Ok(parsed) => parsed,
        Err(message) => {
            emit_utf16_str(err_sink, err_ctx, message);
            return false;
        }
    };

    if !out_has_more.is_null() {
        unsafe {
            *out_has_more = has_more;
        }
    }
    if !out_count.is_null() {
        unsafe {
            *out_count = rows.len() as u32;
        }
    }

    if let Some(cb) = row_sink {
        for row in &rows {
            let view = KxCandidateRowView {
                text: KxUtf16Slice::from_slice(&row.text),
                score: KxUtf16Slice::from_slice(&row.score),
                display: KxUtf16Slice::from_slice(&row.display),
                annotation: KxUtf16Slice::from_slice(&row.annotation),
                corrected_reading: KxUtf16Slice::from_slice(&row.corrected_reading),
                user_source_label: KxUtf16Slice::from_slice(row.user_source_label),
                clipboard_id: KxUtf16Slice::from_slice(&row.clipboard_id),
                clipboard_source: KxUtf16Slice::from_slice(&row.clipboard_source),
                clipboard_time: KxUtf16Slice::from_slice(&row.clipboard_time),
                clipboard_type: KxUtf16Slice::from_slice(&row.clipboard_type),
                clipboard_filter: KxUtf16Slice::from_slice(&row.clipboard_filter),
                clipboard_page: row.clipboard_page,
                clipboard_pages: row.clipboard_pages,
                meta_flags: row.meta_flags,
            };
            unsafe {
                cb(row_ctx, &view);
            }
        }
    }

    true
}

// ---------------------------------------------------------------------------
// Naming & SHA-256 exports
// ---------------------------------------------------------------------------

/// # Safety
/// `path` must be valid for `path_len` `u16` code units when `path_len > 0`.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_stable_path_hash(path: *const u16, path_len: usize) -> u64 {
    ffi_guard(0, || {
        let Some(units) = (unsafe { slice_from_raw(path, path_len) }) else {
            return 0;
        };
        if units.is_empty() {
            return shared_rules::stable_path_hash(Path::new(""));
        }
        let path_buf = path_from_utf16(units);
        let normalized = shared_rules::normalize_install_root(&path_buf);
        shared_rules::stable_path_hash(&normalized)
    })
}

/// # Safety
/// `install_root` must be valid for `install_root_len` `u16` code units when non-zero; `sink` must accept `ctx`.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_engine_pipe_name(
    install_root: *const u16,
    install_root_len: usize,
    is_app_container: bool,
    sink: KxUtf16Sink,
    ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        let Some(units) = (unsafe { slice_from_raw(install_root, install_root_len) }) else {
            return false;
        };
        let mut name = if units.is_empty() {
            shared_rules::engine_pipe_name_for_suffix("")
        } else {
            let path_buf = path_from_utf16(units);
            let normalized = shared_rules::normalize_install_root(&path_buf);
            shared_rules::engine_pipe_name_for_install_root(&normalized)
        };
        if is_app_container {
            name = shared_rules::sandbox_engine_pipe_name(&name);
        }
        emit_utf16_str(sink, ctx, &name);
        true
    })
}

/// # Safety
/// `install_root` must be valid for `install_root_len` `u16` code units when non-zero; `sink` must accept `ctx`.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_engine_mutex_name(
    install_root: *const u16,
    install_root_len: usize,
    sink: KxUtf16Sink,
    ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        let Some(units) = (unsafe { slice_from_raw(install_root, install_root_len) }) else {
            return false;
        };
        let name = if units.is_empty() {
            shared_rules::engine_mutex_name_for_suffix("")
        } else {
            let path_buf = path_from_utf16(units);
            let normalized = shared_rules::normalize_install_root(&path_buf);
            shared_rules::engine_mutex_name_for_install_root(&normalized)
        };
        emit_utf16_str(sink, ctx, &name);
        true
    })
}

/// # Safety
/// `path` must be valid for `path_len` `u16` code units when non-zero; sinks must accept their contexts.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_sha256_file_hex(
    path: *const u16,
    path_len: usize,
    sink: KxUtf16Sink,
    ctx: *mut c_void,
    err_sink: KxUtf16Sink,
    err_ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        let Some(units) = (unsafe { slice_from_raw(path, path_len) }) else {
            emit_utf16_str(err_sink, err_ctx, "invalid path pointer");
            return false;
        };
        if units.is_empty() {
            emit_utf16_str(
                err_sink,
                err_ctx,
                "cannot open file for hashing: empty path",
            );
            return false;
        }
        let path_buf = path_from_utf16(units);
        let mut file = match File::open(&path_buf) {
            Ok(f) => f,
            Err(err) => {
                emit_utf16_str(
                    err_sink,
                    err_ctx,
                    &format!(
                        "cannot open file for hashing: {} ({err})",
                        path_buf.display()
                    ),
                );
                return false;
            }
        };

        let mut hasher = Sha256::new();
        let mut buf = [0u8; 64 * 1024];
        loop {
            match file.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => hasher.update(&buf[..n]),
                Err(err) => {
                    emit_utf16_str(
                        err_sink,
                        err_ctx,
                        &format!(
                            "failed while reading file for hashing: {} ({err})",
                            path_buf.display()
                        ),
                    );
                    return false;
                }
            }
        }

        let digest = hasher.finalize();
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut hex = String::with_capacity(64);
        for &byte in &digest {
            hex.push(HEX[(byte >> 4) as usize] as char);
            hex.push(HEX[(byte & 0x0F) as usize] as char);
        }
        emit_utf16_str(sink, ctx, &hex);
        true
    })
}

// ---------------------------------------------------------------------------
// Wire framing header helpers
// ---------------------------------------------------------------------------

/// # Safety
/// `out_header` must be null or writable for 12 bytes.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_wire_encode_request_header(
    command: u16,
    payload_len: u32,
    out_header: *mut u8,
) {
    ffi_guard((), || {
        if out_header.is_null() {
            return;
        }
        let mut header = [0u8; 12];
        header[0..4].copy_from_slice(&PROTOCOL_MAGIC.to_le_bytes());
        header[4..6].copy_from_slice(&PROTOCOL_VERSION.to_le_bytes());
        header[6..8].copy_from_slice(&command.to_le_bytes());
        header[8..12].copy_from_slice(&payload_len.to_le_bytes());
        unsafe {
            std::ptr::copy_nonoverlapping(header.as_ptr(), out_header, 12);
        }
    });
}

/// # Safety
/// `header` must be null or readable for 16 bytes; output pointers must be null or writable; `err_sink` must accept `err_ctx`.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn kx_tip_wire_decode_response_header(
    header: *const u8,
    expected_command: u16,
    max_payload_bytes: u32,
    out_status: *mut i32,
    out_payload_len: *mut u32,
    err_sink: KxUtf16Sink,
    err_ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        if header.is_null() {
            emit_utf16_str(
                err_sink,
                err_ctx,
                "shared engine pipe returned an invalid response header",
            );
            return false;
        }
        let raw = unsafe { std::slice::from_raw_parts(header, 16) };
        let magic = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
        let version = u16::from_le_bytes([raw[4], raw[5]]);
        let echoed_command = u16::from_le_bytes([raw[6], raw[7]]);
        let status = i32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]);
        let payload_len = u32::from_le_bytes([raw[12], raw[13], raw[14], raw[15]]);

        if magic != PROTOCOL_MAGIC
            || version != PROTOCOL_VERSION
            || echoed_command != expected_command
        {
            emit_utf16_str(
                err_sink,
                err_ctx,
                "shared engine pipe returned an invalid response header",
            );
            return false;
        }
        if payload_len > max_payload_bytes {
            emit_utf16_str(
                err_sink,
                err_ctx,
                "shared engine pipe returned an oversized response payload",
            );
            return false;
        }
        if !out_status.is_null() {
            unsafe {
                *out_status = status;
            }
        }
        if !out_payload_len.is_null() {
            unsafe {
                *out_payload_len = payload_len;
            }
        }
        true
    })
}

/// # Safety
/// `payload` must be valid for `payload_len` bytes when non-zero; `sink` must accept `ctx`.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_wire_decode_error_payload(
    payload: *const u8,
    payload_len: usize,
    sink: KxUtf16Sink,
    ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        let Some(bytes) = (unsafe { slice_from_raw(payload, payload_len) }) else {
            return false;
        };
        let mut cursor = Cursor::new(bytes);
        let Some(units) = cursor.read_u32() else {
            return false;
        };
        if units == 0 {
            return false;
        }
        let Some(text) = cursor.read_utf16_units(units as usize, None) else {
            return false;
        };
        if text.is_empty() {
            return false;
        }
        emit_utf16_units(sink, ctx, &text);
        true
    })
}

// ---------------------------------------------------------------------------
// Wire request payload encoders (all 13)
// ---------------------------------------------------------------------------

/// # Safety
/// `lexicon_dir` must be valid for `lexicon_dir_len` `u16` code units when non-zero; `sink` must accept `ctx`.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_wire_encode_init(
    lexicon_dir: *const u16,
    lexicon_dir_len: usize,
    sink: KxBytesSink,
    ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        let Some(units) = (unsafe { slice_from_raw(lexicon_dir, lexicon_dir_len) }) else {
            return false;
        };
        let mut payload = Vec::with_capacity(4 + units.len().saturating_mul(2));
        if !append_utf16_prefixed(&mut payload, units) {
            return false;
        }
        emit_bytes(sink, ctx, &payload);
        true
    })
}

/// # Safety
/// `reading` must be valid for `reading_len` `u16` code units when non-zero; sinks must accept their contexts.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn kx_tip_wire_encode_lookup(
    is_app_container: bool,
    mode_flags: u32,
    reading: *const u16,
    reading_len: usize,
    request_id: u64,
    full_result: bool,
    sink: KxBytesSink,
    ctx: *mut c_void,
    err_sink: KxUtf16Sink,
    err_ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        let Some(reading_units) = (unsafe { slice_from_raw(reading, reading_len) }) else {
            return false;
        };
        let mut payload = Zeroizing::new(Vec::with_capacity(
            160 + reading_units.len().saturating_mul(2),
        ));
        if let Err(err) = append_capability_to_buf(&mut payload, is_app_container) {
            emit_utf16_str(err_sink, err_ctx, err);
            return false;
        }
        append_u32(&mut payload, mode_flags);
        if !append_utf16_prefixed(&mut payload, reading_units) {
            return false;
        }
        append_u64(&mut payload, request_id);
        append_u32(&mut payload, u32::from(full_result));
        emit_bytes(sink, ctx, &payload);
        true
    })
}

/// # Safety
/// UTF-16 pointer/length pairs must be valid for their lengths; sinks must accept their contexts.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn kx_tip_wire_encode_learn(
    is_app_container: bool,
    reading: *const u16,
    reading_len: usize,
    committed: *const u16,
    committed_len: usize,
    flags: u32,
    sink: KxBytesSink,
    ctx: *mut c_void,
    err_sink: KxUtf16Sink,
    err_ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        let Some(reading_units) = (unsafe { slice_from_raw(reading, reading_len) }) else {
            return false;
        };
        let Some(committed_units) = (unsafe { slice_from_raw(committed, committed_len) }) else {
            return false;
        };
        let (Ok(r_len), Ok(c_len)) = (
            u32::try_from(reading_units.len()),
            u32::try_from(committed_units.len()),
        ) else {
            return false;
        };
        let mut payload = Zeroizing::new(Vec::with_capacity(
            160 + (reading_units.len() + committed_units.len()).saturating_mul(2),
        ));
        if let Err(err) = append_capability_to_buf(&mut payload, is_app_container) {
            emit_utf16_str(err_sink, err_ctx, err);
            return false;
        }
        append_u32(&mut payload, r_len);
        append_u32(&mut payload, c_len);
        append_utf16_raw(&mut payload, reading_units);
        append_utf16_raw(&mut payload, committed_units);
        if flags != 0 {
            append_u32(&mut payload, flags);
        }
        emit_bytes(sink, ctx, &payload);
        true
    })
}

/// # Safety
/// `text` must be valid for `text_len` `u16` code units when non-zero; `sink` must accept `ctx`.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_wire_encode_syllable_bounds(
    text: *const u16,
    text_len: usize,
    sink: KxBytesSink,
    ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        let Some(units) = (unsafe { slice_from_raw(text, text_len) }) else {
            return false;
        };
        let mut payload = Vec::with_capacity(4 + units.len().saturating_mul(2));
        if !append_utf16_prefixed(&mut payload, units) {
            return false;
        }
        emit_bytes(sink, ctx, &payload);
        true
    })
}

/// # Safety
/// `text` must be valid for `text_len` `u16` code units when non-zero; sinks must accept their contexts.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_wire_encode_record_clipboard(
    is_app_container: bool,
    text: *const u16,
    text_len: usize,
    sink: KxBytesSink,
    ctx: *mut c_void,
    err_sink: KxUtf16Sink,
    err_ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        let Some(units) = (unsafe { slice_from_raw(text, text_len) }) else {
            return false;
        };
        let mut payload = Zeroizing::new(Vec::with_capacity(160 + units.len().saturating_mul(2)));
        if let Err(err) = append_capability_to_buf(&mut payload, is_app_container) {
            emit_utf16_str(err_sink, err_ctx, err);
            return false;
        }
        if !append_utf16_prefixed(&mut payload, units) {
            return false;
        }
        emit_bytes(sink, ctx, &payload);
        true
    })
}

/// # Safety
/// UTF-16 pointer/length pairs must be valid for their lengths; sinks must accept their contexts.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn kx_tip_wire_encode_set_pin(
    is_app_container: bool,
    pinned: bool,
    reading: *const u16,
    reading_len: usize,
    committed: *const u16,
    committed_len: usize,
    sink: KxBytesSink,
    ctx: *mut c_void,
    err_sink: KxUtf16Sink,
    err_ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        let Some(reading_units) = (unsafe { slice_from_raw(reading, reading_len) }) else {
            return false;
        };
        let Some(committed_units) = (unsafe { slice_from_raw(committed, committed_len) }) else {
            return false;
        };
        let (Ok(r_len), Ok(c_len)) = (
            u32::try_from(reading_units.len()),
            u32::try_from(committed_units.len()),
        ) else {
            return false;
        };
        let mut payload = Zeroizing::new(Vec::with_capacity(
            160 + (reading_units.len() + committed_units.len()).saturating_mul(2),
        ));
        if let Err(err) = append_capability_to_buf(&mut payload, is_app_container) {
            emit_utf16_str(err_sink, err_ctx, err);
            return false;
        }
        append_u32(&mut payload, u32::from(pinned));
        append_u32(&mut payload, r_len);
        append_u32(&mut payload, c_len);
        append_utf16_raw(&mut payload, reading_units);
        append_utf16_raw(&mut payload, committed_units);
        emit_bytes(sink, ctx, &payload);
        true
    })
}

/// # Safety
/// `id` must be valid for `id_len` `u16` code units when non-zero; sinks must accept their contexts.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_wire_encode_resolve_clipboard(
    is_app_container: bool,
    id: *const u16,
    id_len: usize,
    sink: KxBytesSink,
    ctx: *mut c_void,
    err_sink: KxUtf16Sink,
    err_ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        let Some(id_units) = (unsafe { slice_from_raw(id, id_len) }) else {
            return false;
        };
        let mut payload =
            Zeroizing::new(Vec::with_capacity(160 + id_units.len().saturating_mul(2)));
        if let Err(err) = append_capability_to_buf(&mut payload, is_app_container) {
            emit_utf16_str(err_sink, err_ctx, err);
            return false;
        }
        if !append_utf16_prefixed(&mut payload, id_units) {
            return false;
        }
        emit_bytes(sink, ctx, &payload);
        true
    })
}

/// # Safety
/// Sinks must accept their corresponding context pointers.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_wire_encode_cap_only(
    is_app_container: bool,
    sink: KxBytesSink,
    ctx: *mut c_void,
    err_sink: KxUtf16Sink,
    err_ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        let mut payload = Zeroizing::new(Vec::with_capacity(160));
        if let Err(err) = append_capability_to_buf(&mut payload, is_app_container) {
            emit_utf16_str(err_sink, err_ctx, err);
            return false;
        }
        emit_bytes(sink, ctx, &payload);
        true
    })
}

/// # Safety
/// UTF-16 pointer/length pairs must be valid for their lengths; sinks must accept their contexts.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn kx_tip_wire_encode_learn_correction(
    is_app_container: bool,
    raw: *const u16,
    raw_len: usize,
    corrected: *const u16,
    corrected_len: usize,
    committed: *const u16,
    committed_len: usize,
    sink: KxBytesSink,
    ctx: *mut c_void,
    err_sink: KxUtf16Sink,
    err_ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        let Some(raw_units) = (unsafe { slice_from_raw(raw, raw_len) }) else {
            return false;
        };
        let Some(corrected_units) = (unsafe { slice_from_raw(corrected, corrected_len) }) else {
            return false;
        };
        let Some(committed_units) = (unsafe { slice_from_raw(committed, committed_len) }) else {
            return false;
        };
        let (Ok(raw_l), Ok(corr_l), Ok(comm_l)) = (
            u32::try_from(raw_units.len()),
            u32::try_from(corrected_units.len()),
            u32::try_from(committed_units.len()),
        ) else {
            return false;
        };
        let mut payload = Zeroizing::new(Vec::with_capacity(
            160 + (raw_units.len() + corrected_units.len() + committed_units.len())
                .saturating_mul(2),
        ));
        if let Err(err) = append_capability_to_buf(&mut payload, is_app_container) {
            emit_utf16_str(err_sink, err_ctx, err);
            return false;
        }
        append_u32(&mut payload, raw_l);
        append_u32(&mut payload, corr_l);
        append_u32(&mut payload, comm_l);
        append_utf16_raw(&mut payload, raw_units);
        append_utf16_raw(&mut payload, corrected_units);
        append_utf16_raw(&mut payload, committed_units);
        emit_bytes(sink, ctx, &payload);
        true
    })
}

/// # Safety
/// All UTF-16 pointer/length pairs and `skipped[0..skipped_count]` elements must be valid; sinks must accept their contexts.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn kx_tip_wire_encode_learn_selection_feedback(
    is_app_container: bool,
    reading: *const u16,
    reading_len: usize,
    committed: *const u16,
    committed_len: usize,
    selected_idx: u32,
    page: u32,
    skipped: *const KxUtf16Slice,
    skipped_count: usize,
    sink: KxBytesSink,
    ctx: *mut c_void,
    err_sink: KxUtf16Sink,
    err_ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        let Some(reading_units) = (unsafe { slice_from_raw(reading, reading_len) }) else {
            return false;
        };
        let Some(committed_units) = (unsafe { slice_from_raw(committed, committed_len) }) else {
            return false;
        };
        let Some(skipped_items) = (unsafe { slice_from_raw(skipped, skipped_count) }) else {
            return false;
        };
        let (Ok(r_len), Ok(c_len)) = (
            u32::try_from(reading_units.len()),
            u32::try_from(committed_units.len()),
        ) else {
            return false;
        };

        let mut filtered_skipped: Vec<&[u16]> =
            Vec::with_capacity(skipped_items.len().min(MAX_SELECTION_FEEDBACK_SKIPPED));
        for item in skipped_items {
            let Some(cand) = (unsafe { slice_from_raw(item.data, item.len) }) else {
                return false;
            };
            if cand.is_empty() || cand == committed_units || cand.len() > MAX_LEARN_PHRASE_UNITS {
                continue;
            }
            filtered_skipped.push(cand);
            if filtered_skipped.len() >= MAX_SELECTION_FEEDBACK_SKIPPED {
                break;
            }
        }

        let mut payload = Zeroizing::new(Vec::with_capacity(
            180 + (reading_units.len() + committed_units.len()).saturating_mul(2),
        ));
        if let Err(err) = append_capability_to_buf(&mut payload, is_app_container) {
            emit_utf16_str(err_sink, err_ctx, err);
            return false;
        }
        append_u32(&mut payload, r_len);
        append_u32(&mut payload, c_len);
        append_u32(&mut payload, selected_idx);
        append_u32(&mut payload, page);
        append_utf16_raw(&mut payload, reading_units);
        append_utf16_raw(&mut payload, committed_units);
        append_u32(&mut payload, filtered_skipped.len() as u32);
        for cand in filtered_skipped {
            if !append_utf16_prefixed(&mut payload, cand) {
                return false;
            }
        }
        emit_bytes(sink, ctx, &payload);
        true
    })
}

/// # Safety
/// UTF-16 pointer/length pairs must be valid for their lengths; sinks must accept their contexts.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn kx_tip_wire_encode_candidate_action(
    is_app_container: bool,
    action: u32,
    reading: *const u16,
    reading_len: usize,
    phrase: *const u16,
    phrase_len: usize,
    sink: KxBytesSink,
    ctx: *mut c_void,
    err_sink: KxUtf16Sink,
    err_ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        let Some(reading_units) = (unsafe { slice_from_raw(reading, reading_len) }) else {
            return false;
        };
        let Some(phrase_units) = (unsafe { slice_from_raw(phrase, phrase_len) }) else {
            return false;
        };
        let (Ok(r_len), Ok(p_len)) = (
            u32::try_from(reading_units.len()),
            u32::try_from(phrase_units.len()),
        ) else {
            return false;
        };
        let mut payload = Zeroizing::new(Vec::with_capacity(
            160 + (reading_units.len() + phrase_units.len()).saturating_mul(2),
        ));
        if let Err(err) = append_capability_to_buf(&mut payload, is_app_container) {
            emit_utf16_str(err_sink, err_ctx, err);
            return false;
        }
        append_u32(&mut payload, action);
        append_u32(&mut payload, r_len);
        append_u32(&mut payload, p_len);
        append_utf16_raw(&mut payload, reading_units);
        append_utf16_raw(&mut payload, phrase_units);
        emit_bytes(sink, ctx, &payload);
        true
    })
}

/// # Safety
/// `sink` must accept `ctx`.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_wire_encode_cancel_lookup(
    request_id: u64,
    sink: KxBytesSink,
    ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        let bytes = request_id.to_le_bytes();
        emit_bytes(sink, ctx, &bytes);
        true
    })
}

/// # Safety
/// Sinks must accept their corresponding context pointers.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_wire_encode_learn_status(
    is_app_container: bool,
    completion_id: u64,
    sink: KxBytesSink,
    ctx: *mut c_void,
    err_sink: KxUtf16Sink,
    err_ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        let mut payload = Zeroizing::new(Vec::with_capacity(168));
        if let Err(err) = append_capability_to_buf(&mut payload, is_app_container) {
            emit_utf16_str(err_sink, err_ctx, err);
            return false;
        }
        append_u64(&mut payload, completion_id);
        emit_bytes(sink, ctx, &payload);
        true
    })
}

// ---------------------------------------------------------------------------
// Wire response decoders (all 5)
// ---------------------------------------------------------------------------

/// # Safety
/// `payload` must be valid for `payload_len` bytes when non-zero; output pointers must be null or writable; sinks must accept their contexts.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn kx_tip_wire_decode_lookup_response(
    payload: *const u8,
    payload_len: usize,
    out_has_more: *mut bool,
    out_count: *mut u32,
    row_sink: KxCandidateRowSink,
    row_ctx: *mut c_void,
    err_sink: KxUtf16Sink,
    err_ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        let Some(bytes) = (unsafe { slice_from_raw(payload, payload_len) }) else {
            emit_utf16_str(
                err_sink,
                err_ctx,
                "invalid shared engine lookup frame header",
            );
            return false;
        };
        unsafe {
            decode_lookup_response_to_sink(
                bytes,
                out_has_more,
                out_count,
                row_sink,
                row_ctx,
                err_sink,
                err_ctx,
            )
        }
    })
}

/// # Safety
/// `payload` must be valid for `payload_len` bytes when non-zero; `sink` must accept `ctx`.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_wire_decode_health_response(
    payload: *const u8,
    payload_len: usize,
    sink: KxHealthSink,
    ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        let Some(bytes) = (unsafe { slice_from_raw(payload, payload_len) }) else {
            return false;
        };
        let mut cursor = Cursor::new(bytes);

        let Some(proto_ver) = cursor.read_u32() else {
            return false;
        };
        let Some(build_id) = cursor.read_utf16_u32() else {
            return false;
        };
        let Some(helper_exe) = cursor.read_utf16_u32() else {
            return false;
        };
        let Some(install_root) = cursor.read_utf16_u32() else {
            return false;
        };
        let Some(loaded_lexicon) = cursor.read_utf16_u32() else {
            return false;
        };
        let Some(pipe_name) = cursor.read_utf16_u32() else {
            return false;
        };
        let Some(mutex_name) = cursor.read_utf16_u32() else {
            return false;
        };
        let Some(loaded) = cursor.read_u32() else {
            return false;
        };

        let mut lexicon_state = Vec::new();
        let mut target_lexicon = Vec::new();
        let mut full_in_flight = 0u32;
        let mut model_hash = Vec::new();
        let mut cache_signature = Vec::new();

        if cursor.remaining() > 0 {
            let Some(ls) = cursor.read_utf16_u32() else {
                return false;
            };
            let Some(tl) = cursor.read_utf16_u32() else {
                return false;
            };
            let Some(fif) = cursor.read_u32() else {
                return false;
            };
            let Some(mh) = cursor.read_utf16_u32() else {
                return false;
            };
            let Some(cs) = cursor.read_utf16_u32() else {
                return false;
            };
            lexicon_state = ls;
            target_lexicon = tl;
            full_in_flight = fif;
            model_hash = mh;
            cache_signature = cs;
        }

        if let Some(cb) = sink {
            let view = KxHealthView {
                proto_ver,
                loaded,
                full_in_flight,
                build_id: KxUtf16Slice::from_slice(&build_id),
                helper_exe: KxUtf16Slice::from_slice(&helper_exe),
                install_root: KxUtf16Slice::from_slice(&install_root),
                loaded_lexicon: KxUtf16Slice::from_slice(&loaded_lexicon),
                pipe_name: KxUtf16Slice::from_slice(&pipe_name),
                mutex_name: KxUtf16Slice::from_slice(&mutex_name),
                lexicon_state: KxUtf16Slice::from_slice(&lexicon_state),
                target_lexicon: KxUtf16Slice::from_slice(&target_lexicon),
                model_hash: KxUtf16Slice::from_slice(&model_hash),
                cache_signature: KxUtf16Slice::from_slice(&cache_signature),
            };
            unsafe {
                cb(ctx, &view);
            }
        }

        true
    })
}

/// # Safety
/// `payload` must be valid for `payload_len` bytes when non-zero; `sink` must accept `ctx`.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_wire_decode_syllable_bounds(
    payload: *const u8,
    payload_len: usize,
    sink: KxU32SliceSink,
    ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        let Some(bytes) = (unsafe { slice_from_raw(payload, payload_len) }) else {
            return false;
        };
        let mut cursor = Cursor::new(bytes);
        let Some(count) = cursor.read_u32() else {
            return false;
        };
        let Some(expected_bytes) = (count as usize).checked_mul(4) else {
            return false;
        };
        if cursor.remaining() != expected_bytes {
            return false;
        }
        let mut bounds = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let Some(val) = cursor.read_u32() else {
                return false;
            };
            bounds.push(val);
        }
        emit_u32_slice(sink, ctx, &bounds);
        true
    })
}

/// # Safety
/// `payload` must be valid for `payload_len` bytes when non-zero; `out_value` must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_wire_decode_u64(
    payload: *const u8,
    payload_len: usize,
    out_value: *mut u64,
) -> bool {
    ffi_guard(false, || {
        if out_value.is_null() {
            return false;
        }
        let Some(bytes) = (unsafe { slice_from_raw(payload, payload_len) }) else {
            return false;
        };
        if bytes.len() != 8 {
            return false;
        }
        let value = u64::from_le_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]);
        unsafe {
            *out_value = value;
        }
        true
    })
}

/// # Safety
/// `payload` must be valid for `payload_len` bytes when non-zero; `sink` must accept `ctx`.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_wire_decode_string(
    payload: *const u8,
    payload_len: usize,
    sink: KxUtf16Sink,
    ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        let Some(bytes) = (unsafe { slice_from_raw(payload, payload_len) }) else {
            return false;
        };
        let mut cursor = Cursor::new(bytes);
        let Some(text) = cursor.read_utf16_u32() else {
            return false;
        };
        if cursor.remaining() != 0 {
            return false;
        }
        emit_utf16_units(sink, ctx, &text);
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" fn collect_bytes(ctx: *mut c_void, data: *const u8, len: usize) {
        let buf = unsafe { &mut *ctx.cast::<Vec<u8>>() };
        let slice = unsafe { std::slice::from_raw_parts(data, len) };
        buf.extend_from_slice(slice);
    }

    unsafe extern "C" fn collect_u16(ctx: *mut c_void, data: *const u16, len: usize) {
        let buf = unsafe { &mut *ctx.cast::<Vec<u16>>() };
        let slice = unsafe { std::slice::from_raw_parts(data, len) };
        buf.extend_from_slice(slice);
    }

    fn u16s(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    fn append_u16_str(out: &mut Vec<u8>, s: &str) {
        let units = u16s(s);
        out.extend_from_slice(&(units.len() as u16).to_le_bytes());
        for u in units {
            out.extend_from_slice(&u.to_le_bytes());
        }
    }

    #[test]
    fn encodes_and_decodes_wire_headers() {
        let mut req = [0u8; 12];
        unsafe {
            kx_tip_wire_encode_request_header(2, 123, req.as_mut_ptr());
        }
        assert_eq!(
            u32::from_le_bytes(req[0..4].try_into().unwrap()),
            PROTOCOL_MAGIC
        );
        assert_eq!(
            u16::from_le_bytes(req[4..6].try_into().unwrap()),
            PROTOCOL_VERSION
        );
        assert_eq!(u16::from_le_bytes(req[6..8].try_into().unwrap()), 2);
        assert_eq!(u32::from_le_bytes(req[8..12].try_into().unwrap()), 123);

        let mut resp = [0u8; 16];
        resp[0..4].copy_from_slice(&PROTOCOL_MAGIC.to_le_bytes());
        resp[4..6].copy_from_slice(&PROTOCOL_VERSION.to_le_bytes());
        resp[6..8].copy_from_slice(&2u16.to_le_bytes());
        resp[8..12].copy_from_slice(&(-7i32).to_le_bytes());
        resp[12..16].copy_from_slice(&64u32.to_le_bytes());

        let mut status = 0i32;
        let mut plen = 0u32;
        let ok = unsafe {
            kx_tip_wire_decode_response_header(
                resp.as_ptr(),
                2,
                1024,
                &mut status,
                &mut plen,
                None,
                std::ptr::null_mut(),
            )
        };
        assert!(ok);
        assert_eq!(status, -7);
        assert_eq!(plen, 64);

        // Oversized rejected.
        let ok_oversize = unsafe {
            kx_tip_wire_decode_response_header(
                resp.as_ptr(),
                2,
                32,
                &mut status,
                &mut plen,
                None,
                std::ptr::null_mut(),
            )
        };
        assert!(!ok_oversize);
    }

    #[test]
    fn encodes_split_format_commands_and_optional_learn_flags() {
        let reading = u16s("nihao");
        let committed = u16s("你好");

        // Learn with flags == 0 omits trailing flags u32.
        let mut buf0 = Vec::new();
        let ok0 = unsafe {
            kx_tip_wire_encode_learn(
                true,
                reading.as_ptr(),
                reading.len(),
                committed.as_ptr(),
                committed.len(),
                0,
                Some(collect_bytes),
                (&mut buf0 as *mut Vec<u8>).cast(),
                None,
                std::ptr::null_mut(),
            )
        };
        assert!(ok0);
        // cap(4) + r_len(4) + c_len(4) + reading(10) + committed(4) = 26 bytes
        assert_eq!(buf0.len(), 4 + 4 + 4 + 10 + 4);

        // Learn with flags != 0 appends trailing u32.
        let mut buf1 = Vec::new();
        let ok1 = unsafe {
            kx_tip_wire_encode_learn(
                true,
                reading.as_ptr(),
                reading.len(),
                committed.as_ptr(),
                committed.len(),
                8,
                Some(collect_bytes),
                (&mut buf1 as *mut Vec<u8>).cast(),
                None,
                std::ptr::null_mut(),
            )
        };
        assert!(ok1);
        assert_eq!(buf1.len(), buf0.len() + 4);
        assert_eq!(
            u32::from_le_bytes(buf1[buf1.len() - 4..].try_into().unwrap()),
            8
        );

        // LearnSelectionFeedback writes u32 skipped_count + skipped strings.
        let s1 = u16s("泥嚎");
        let skipped = [KxUtf16Slice::from_slice(&s1)];
        let mut fb = Vec::new();
        let ok_fb = unsafe {
            kx_tip_wire_encode_learn_selection_feedback(
                true,
                reading.as_ptr(),
                reading.len(),
                committed.as_ptr(),
                committed.len(),
                2,
                1,
                skipped.as_ptr(),
                skipped.len(),
                Some(collect_bytes),
                (&mut fb as *mut Vec<u8>).cast(),
                None,
                std::ptr::null_mut(),
            )
        };
        assert!(ok_fb);
        // cap(4) + r_len(4) + c_len(4) + sel(4) + page(4) + r(10) + c(4) + sk_cnt(4) + sk1_len(4) + sk1(4) = 46
        assert_eq!(fb.len(), 46);
    }

    #[test]
    fn decodes_compact_lookup_response_with_all_meta_fields() {
        let mut payload = Vec::new();
        payload.extend_from_slice(&1u16.to_le_bytes()); // count = 1
        payload.push(1u8); // has_more = true

        let flags = ROW_PINNED
            | ROW_USER_COMMON
            | ROW_USER_FRESH
            | ROW_DISPLAY
            | ROW_ANNOTATION
            | ROW_CLIPBOARD_PAGE
            | ROW_CLIPBOARD_PAGES;
        payload.extend_from_slice(&flags.to_le_bytes());
        payload.extend_from_slice(&(-1205i32).to_le_bytes()); // score = "-12.05"
        append_u16_str(&mut payload, "开心");
        append_u16_str(&mut payload, "开心(显示)");
        append_u16_str(&mut payload, "注记");
        payload.extend_from_slice(&2u32.to_le_bytes());
        payload.extend_from_slice(&5u32.to_le_bytes());

        let (has_more, rows) = parse_lookup_frame(&payload).expect("valid lookup frame");
        assert!(has_more);
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(String::from_utf16_lossy(&row.text), "开心");
        assert_eq!(String::from_utf16_lossy(&row.score), "-12.05");
        assert_eq!(String::from_utf16_lossy(&row.display), "开心(显示)");
        assert_eq!(String::from_utf16_lossy(&row.annotation), "注记");
        // ROW_USER_FRESH overwrites ROW_USER_COMMON in bit order
        assert_eq!(String::from_utf16_lossy(row.user_source_label), "用户生词");
        assert_ne!(row.meta_flags & KX_META_PINNED_EXACT, 0);
        assert_ne!(row.meta_flags & KX_META_USER_CANDIDATE, 0);
        assert_eq!(row.clipboard_page, 2);
        assert_eq!(row.clipboard_pages, 5);
        assert!(validate_cacheable_lookup_frame(&payload));

        // Unknown flag rejected
        let mut bad = payload.clone();
        bad[3..7].copy_from_slice(&(1u32 << 31).to_le_bytes());
        assert!(parse_lookup_frame(&bad).is_err());

        // Trailing bytes rejected
        let mut trailing = payload.clone();
        trailing.push(0);
        assert!(parse_lookup_frame(&trailing).is_err());
    }

    #[test]
    fn decodes_health_response_base_and_extended() {
        let mut payload = Vec::new();
        append_u32(&mut payload, PROTOCOL_VERSION as u32);
        for s in [
            "kaixin-1+git.abc",
            "srf_ime_engine.exe",
            r"C:\k",
            r"C:\k\lex",
            "pipe",
            "mutex",
        ] {
            append_utf16_prefixed(&mut payload, &u16s(s));
        }
        append_u32(&mut payload, 1);

        struct Captured {
            proto: u32,
            loaded: u32,
            full_in_flight: u32,
            build_id: String,
            cache_sig: String,
        }
        unsafe extern "C" fn on_health(ctx: *mut c_void, h: *const KxHealthView) {
            let out = unsafe { &mut *ctx.cast::<Captured>() };
            let h = unsafe { &*h };
            out.proto = h.proto_ver;
            out.loaded = h.loaded;
            out.full_in_flight = h.full_in_flight;
            out.build_id = String::from_utf16_lossy(unsafe {
                std::slice::from_raw_parts(h.build_id.data, h.build_id.len)
            });
            out.cache_sig = String::from_utf16_lossy(unsafe {
                std::slice::from_raw_parts(h.cache_signature.data, h.cache_signature.len)
            });
        }

        let mut cap = Captured {
            proto: 0,
            loaded: 0,
            full_in_flight: 99,
            build_id: String::new(),
            cache_sig: String::new(),
        };
        assert!(unsafe {
            kx_tip_wire_decode_health_response(
                payload.as_ptr(),
                payload.len(),
                Some(on_health),
                (&mut cap as *mut Captured).cast(),
            )
        });
        assert_eq!(cap.proto, PROTOCOL_VERSION as u32);
        assert_eq!(cap.loaded, 1);
        assert_eq!(cap.full_in_flight, 0);
        assert_eq!(cap.build_id, "kaixin-1+git.abc");
        assert!(cap.cache_sig.is_empty());

        // Now append the 5 extended fields.
        append_utf16_prefixed(&mut payload, &u16s("hot"));
        append_utf16_prefixed(&mut payload, &u16s("target"));
        append_u32(&mut payload, 1);
        append_utf16_prefixed(&mut payload, &u16s("hash123"));
        append_utf16_prefixed(&mut payload, &u16s("build=kaixin-1+git.abc"));

        assert!(unsafe {
            kx_tip_wire_decode_health_response(
                payload.as_ptr(),
                payload.len(),
                Some(on_health),
                (&mut cap as *mut Captured).cast(),
            )
        });
        assert_eq!(cap.full_in_flight, 1);
        assert_eq!(cap.cache_sig, "build=kaixin-1+git.abc");
    }

    #[test]
    fn computes_pipe_mutex_and_sha256() {
        let mut pipe = Vec::new();
        assert!(unsafe {
            kx_tip_engine_pipe_name(
                std::ptr::null(),
                0,
                true,
                Some(collect_u16),
                (&mut pipe as *mut Vec<u16>).cast(),
            )
        });
        let pipe_str = String::from_utf16_lossy(&pipe);
        assert!(pipe_str.starts_with(r"\\.\pipe\KaixinInput_Engine_V6_"));
        assert!(pipe_str.ends_with("_Sandbox"));

        let tmp = std::env::temp_dir().join(format!("kaixin_sha256_{}.bin", std::process::id()));
        std::fs::write(&tmp, b"abc").unwrap();
        let tmp_u16 = u16s(&tmp.to_string_lossy());
        let mut digest = Vec::new();
        assert!(unsafe {
            kx_tip_sha256_file_hex(
                tmp_u16.as_ptr(),
                tmp_u16.len(),
                Some(collect_u16),
                (&mut digest as *mut Vec<u16>).cast(),
                None,
                std::ptr::null_mut(),
            )
        });
        assert_eq!(
            String::from_utf16_lossy(&digest),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn covers_remaining_encoders_and_decoders() {
        let r = u16s("ni");
        let c = u16s("你");
        let corr = u16s("ni");
        let mut buf = Vec::new();

        unsafe {
            assert!(kx_tip_wire_encode_init(
                r.as_ptr(),
                r.len(),
                Some(collect_bytes),
                (&mut buf as *mut Vec<u8>).cast()
            ));
            assert_eq!(buf.len(), 4 + 4);

            buf.clear();
            assert!(kx_tip_wire_encode_lookup(
                true,
                0x55,
                r.as_ptr(),
                r.len(),
                42,
                true,
                Some(collect_bytes),
                (&mut buf as *mut Vec<u8>).cast(),
                None,
                std::ptr::null_mut(),
            ));
            // cap(4) + mode(4) + str(4+4) + req_id(8) + full(4) = 28
            assert_eq!(buf.len(), 28);

            buf.clear();
            assert!(kx_tip_wire_encode_syllable_bounds(
                r.as_ptr(),
                r.len(),
                Some(collect_bytes),
                (&mut buf as *mut Vec<u8>).cast(),
            ));
            assert_eq!(buf.len(), 8);

            buf.clear();
            assert!(kx_tip_wire_encode_record_clipboard(
                true,
                c.as_ptr(),
                c.len(),
                Some(collect_bytes),
                (&mut buf as *mut Vec<u8>).cast(),
                None,
                std::ptr::null_mut(),
            ));
            assert_eq!(buf.len(), 4 + 4 + 2);

            buf.clear();
            assert!(kx_tip_wire_encode_set_pin(
                true,
                true,
                r.as_ptr(),
                r.len(),
                c.as_ptr(),
                c.len(),
                Some(collect_bytes),
                (&mut buf as *mut Vec<u8>).cast(),
                None,
                std::ptr::null_mut(),
            ));
            // cap(4) + pinned(4) + r_len(4) + c_len(4) + r(4) + c(2) = 22
            assert_eq!(buf.len(), 22);

            buf.clear();
            assert!(kx_tip_wire_encode_resolve_clipboard(
                true,
                r.as_ptr(),
                r.len(),
                Some(collect_bytes),
                (&mut buf as *mut Vec<u8>).cast(),
                None,
                std::ptr::null_mut(),
            ));
            assert_eq!(buf.len(), 4 + 4 + 4);

            buf.clear();
            assert!(kx_tip_wire_encode_cap_only(
                true,
                Some(collect_bytes),
                (&mut buf as *mut Vec<u8>).cast(),
                None,
                std::ptr::null_mut(),
            ));
            assert_eq!(buf.len(), 4);

            buf.clear();
            assert!(kx_tip_wire_encode_learn_correction(
                true,
                r.as_ptr(),
                r.len(),
                corr.as_ptr(),
                corr.len(),
                c.as_ptr(),
                c.len(),
                Some(collect_bytes),
                (&mut buf as *mut Vec<u8>).cast(),
                None,
                std::ptr::null_mut(),
            ));
            // cap(4) + 3*len(12) + r(4) + corr(4) + c(2) = 26
            assert_eq!(buf.len(), 26);

            buf.clear();
            assert!(kx_tip_wire_encode_candidate_action(
                true,
                2,
                r.as_ptr(),
                r.len(),
                c.as_ptr(),
                c.len(),
                Some(collect_bytes),
                (&mut buf as *mut Vec<u8>).cast(),
                None,
                std::ptr::null_mut(),
            ));
            // cap(4) + action(4) + r_len(4) + p_len(4) + r(4) + p(2) = 22
            assert_eq!(buf.len(), 22);

            buf.clear();
            assert!(kx_tip_wire_encode_cancel_lookup(
                999,
                Some(collect_bytes),
                (&mut buf as *mut Vec<u8>).cast(),
            ));
            assert_eq!(buf, 999u64.to_le_bytes());

            buf.clear();
            assert!(kx_tip_wire_encode_learn_status(
                true,
                777,
                Some(collect_bytes),
                (&mut buf as *mut Vec<u8>).cast(),
                None,
                std::ptr::null_mut(),
            ));
            assert_eq!(buf.len(), 4 + 8);
            assert_eq!(u64::from_le_bytes(buf[4..12].try_into().unwrap()), 777);

            // Decode u64
            let mut decoded_u64 = 0u64;
            assert!(kx_tip_wire_decode_u64(
                buf[4..12].as_ptr(),
                8,
                &mut decoded_u64
            ));
            assert_eq!(decoded_u64, 777);
            assert!(!kx_tip_wire_decode_u64(buf.as_ptr(), 7, &mut decoded_u64));

            // Decode string & error payload
            let mut str_payload = Vec::new();
            append_utf16_prefixed(&mut str_payload, &u16s("hello"));
            let mut decoded_str = Vec::new();
            assert!(kx_tip_wire_decode_string(
                str_payload.as_ptr(),
                str_payload.len(),
                Some(collect_u16),
                (&mut decoded_str as *mut Vec<u16>).cast(),
            ));
            assert_eq!(String::from_utf16_lossy(&decoded_str), "hello");

            decoded_str.clear();
            assert!(kx_tip_wire_decode_error_payload(
                str_payload.as_ptr(),
                str_payload.len(),
                Some(collect_u16),
                (&mut decoded_str as *mut Vec<u16>).cast(),
            ));
            assert_eq!(String::from_utf16_lossy(&decoded_str), "hello");

            // Decode syllable bounds
            let mut syl_payload = Vec::new();
            append_u32(&mut syl_payload, 2);
            append_u32(&mut syl_payload, 2);
            append_u32(&mut syl_payload, 5);
            let mut bounds: Vec<u32> = Vec::new();
            unsafe extern "C" fn collect_u32(ctx: *mut c_void, data: *const u32, len: usize) {
                let out = unsafe { &mut *ctx.cast::<Vec<u32>>() };
                out.extend_from_slice(unsafe { std::slice::from_raw_parts(data, len) });
            }
            assert!(kx_tip_wire_decode_syllable_bounds(
                syl_payload.as_ptr(),
                syl_payload.len(),
                Some(collect_u32),
                (&mut bounds as *mut Vec<u32>).cast(),
            ));
            assert_eq!(bounds, vec![2, 5]);
        }
    }
}
