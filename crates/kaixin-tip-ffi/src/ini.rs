use std::collections::HashMap;
use std::ffi::c_void;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::{emit_utf16_units, ffi_guard, path_from_utf16, slice_from_raw, KxUtf16Sink};

const MAX_CONFIG_FILE_BYTES: u64 = 4 * 1024 * 1024;
const OVERSIZED_CONFIG_PREFIX_BYTES: usize = 64 * 1024;
const MAX_CONFIG_LINE_CHARS: usize = 4 * 1024;

struct IniSection {
    name: Vec<u16>,
    lowered_name: String,
    values: HashMap<String, Vec<u16>>,
}

/// Opaque INI document returned across FFI.
pub struct KxIniDoc {
    sections: Vec<IniSection>,
}

fn trim_ini_ws(value: &str) -> &str {
    value.trim_matches([' ', '\t', '\r', '\n'])
}

fn strip_bom_then_trim(value: &str) -> &str {
    let without_bom = value.strip_prefix('\u{FEFF}').unwrap_or(value);
    trim_ini_ws(without_bom)
}

fn decode_utf16_le(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u16::from_le_bytes(pair))
        .collect();
    String::from_utf16_lossy(&units)
}

fn decode_utf16_be(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u16::from_be_bytes(pair))
        .collect();
    String::from_utf16_lossy(&units)
}

fn try_decode_utf8(bytes: &[u8], truncated_prefix: bool) -> Option<String> {
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text.to_owned()),
        Err(err) if truncated_prefix && err.error_len().is_none() => {
            // An oversized UTF-8 file cut at 64 KiB may split the final multi-byte character.
            std::str::from_utf8(&bytes[..err.valid_up_to()])
                .ok()
                .map(str::to_owned)
        }
        Err(_) => None,
    }
}

/// Decoding order: UTF-8 BOM / strict UTF-8 -> UTF-16LE BOM -> UTF-16BE BOM -> GBK fallback.
pub(crate) fn decode_ini_bytes(bytes: &[u8], truncated_prefix: bool) -> String {
    if bytes.is_empty() {
        return String::new();
    }

    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        if let Some(text) = try_decode_utf8(rest, truncated_prefix) {
            return text;
        }
        let (decoded, _) = encoding_rs::GBK.decode_without_bom_handling(rest);
        return decoded.into_owned();
    }

    if let Some(text) = try_decode_utf8(bytes, truncated_prefix) {
        return text;
    }

    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return decode_utf16_le(rest);
    }

    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return decode_utf16_be(rest);
    }

    let (decoded, _) = encoding_rs::GBK.decode_without_bom_handling(bytes);
    decoded.into_owned()
}

fn split_lines_crlf(text: &str) -> impl Iterator<Item = &str> {
    struct LineIter<'a> {
        rest: &'a str,
        done: bool,
    }

    impl<'a> Iterator for LineIter<'a> {
        type Item = &'a str;

        fn next(&mut self) -> Option<Self::Item> {
            if self.done {
                return None;
            }
            if let Some(pos) = self.rest.find(['\r', '\n']) {
                let line = &self.rest[..pos];
                let bytes = self.rest.as_bytes();
                let advance = if bytes[pos] == b'\r' && bytes.get(pos + 1) == Some(&b'\n') {
                    pos + 2
                } else {
                    pos + 1
                };
                self.rest = &self.rest[advance..];
                Some(line)
            } else {
                self.done = true;
                Some(self.rest)
            }
        }
    }

    LineIter {
        rest: text,
        done: false,
    }
}

impl KxIniDoc {
    pub(crate) fn parse_text(text: &str) -> Self {
        let mut sections: Vec<IniSection> = Vec::new();
        let mut current_idx: Option<usize> = None;

        for line in split_lines_crlf(text) {
            if line.chars().count() > MAX_CONFIG_LINE_CHARS {
                continue;
            }
            let trimmed = strip_bom_then_trim(line);
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
                continue;
            }
            if trimmed.len() >= 2 && trimmed.starts_with('[') && trimmed.ends_with(']') {
                let inner = trim_ini_ws(&trimmed[1..trimmed.len() - 1]);
                let lowered = inner.to_lowercase();
                let idx = if let Some(existing) =
                    sections.iter().position(|sec| sec.lowered_name == lowered)
                {
                    existing
                } else {
                    sections.push(IniSection {
                        name: inner.encode_utf16().collect(),
                        lowered_name: lowered,
                        values: HashMap::new(),
                    });
                    sections.len() - 1
                };
                current_idx = Some(idx);
                continue;
            }
            let Some(sec_idx) = current_idx else {
                continue;
            };
            let Some((raw_key, raw_val)) = trimmed.split_once('=') else {
                continue;
            };
            let key = trim_ini_ws(raw_key).to_lowercase();
            if key.is_empty() {
                continue;
            }
            let value = trim_ini_ws(raw_val);
            sections[sec_idx]
                .values
                .insert(key, value.encode_utf16().collect());
        }

        Self { sections }
    }

    pub(crate) fn parse_bytes(bytes: &[u8]) -> Self {
        let (slice, truncated) = if (bytes.len() as u64) > MAX_CONFIG_FILE_BYTES {
            (&bytes[..OVERSIZED_CONFIG_PREFIX_BYTES], true)
        } else {
            (bytes, false)
        };
        let text = decode_ini_bytes(slice, truncated);
        Self::parse_text(&text)
    }

    pub(crate) fn load_file(path: &Path) -> Option<Self> {
        let file = File::open(path).ok()?;
        let meta_size = file.metadata().ok().map(|m| m.len());
        if meta_size.is_some_and(|size| size > MAX_CONFIG_FILE_BYTES) {
            let mut prefix = Vec::with_capacity(OVERSIZED_CONFIG_PREFIX_BYTES);
            file.take(OVERSIZED_CONFIG_PREFIX_BYTES as u64)
                .read_to_end(&mut prefix)
                .ok()?;
            let text = decode_ini_bytes(&prefix, true);
            return Some(Self::parse_text(&text));
        }

        let mut bytes = Vec::new();
        file.take(MAX_CONFIG_FILE_BYTES + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if (bytes.len() as u64) > MAX_CONFIG_FILE_BYTES {
            bytes.truncate(OVERSIZED_CONFIG_PREFIX_BYTES);
            let text = decode_ini_bytes(&bytes, true);
            return Some(Self::parse_text(&text));
        }
        let text = decode_ini_bytes(&bytes, false);
        Some(Self::parse_text(&text))
    }

    pub(crate) fn get(&self, section: &[u16], key: &[u16]) -> Option<&[u16]> {
        let section_lower = String::from_utf16_lossy(section).to_lowercase();
        let key_lower = String::from_utf16_lossy(key).to_lowercase();
        let sec = self
            .sections
            .iter()
            .find(|item| item.lowered_name == section_lower)?;
        sec.values.get(&key_lower).map(Vec::as_slice)
    }

    pub(crate) fn section_count(&self) -> usize {
        self.sections.len()
    }

    pub(crate) fn section_name(&self, index: usize) -> Option<&[u16]> {
        self.sections.get(index).map(|sec| sec.name.as_slice())
    }
}

/// # Safety
/// `path` must be valid for `path_len` `u16` code units when `path_len > 0`.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_ini_load(path: *const u16, path_len: usize) -> *mut KxIniDoc {
    ffi_guard(std::ptr::null_mut(), || {
        let Some(units) = (unsafe { slice_from_raw(path, path_len) }) else {
            return std::ptr::null_mut();
        };
        if units.is_empty() {
            return std::ptr::null_mut();
        }
        let path_buf = path_from_utf16(units);
        match KxIniDoc::load_file(&path_buf) {
            Some(doc) => Box::into_raw(Box::new(doc)),
            None => std::ptr::null_mut(),
        }
    })
}

/// # Safety
/// `bytes` must be valid for `len` bytes when `len > 0`.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_ini_parse_bytes(bytes: *const u8, len: usize) -> *mut KxIniDoc {
    ffi_guard(std::ptr::null_mut(), || {
        let Some(slice) = (unsafe { slice_from_raw(bytes, len) }) else {
            return std::ptr::null_mut();
        };
        Box::into_raw(Box::new(KxIniDoc::parse_bytes(slice)))
    })
}

/// # Safety
/// `doc` must be null or a pointer previously returned by `kx_tip_ini_load` or `kx_tip_ini_parse_bytes` and not yet freed.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_ini_free(doc: *mut KxIniDoc) {
    ffi_guard((), || {
        if !doc.is_null() {
            drop(unsafe { Box::from_raw(doc) });
        }
    });
}

/// # Safety
/// `doc` must be null or a live `KxIniDoc`; pointer/length pairs must be valid for their lengths; `sink` must accept `ctx`.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_ini_get(
    doc: *const KxIniDoc,
    section: *const u16,
    section_len: usize,
    key: *const u16,
    key_len: usize,
    sink: KxUtf16Sink,
    ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        if doc.is_null() {
            return false;
        }
        let Some(sec_units) = (unsafe { slice_from_raw(section, section_len) }) else {
            return false;
        };
        let Some(key_units) = (unsafe { slice_from_raw(key, key_len) }) else {
            return false;
        };
        let doc_ref = unsafe { &*doc };
        let Some(value) = doc_ref.get(sec_units, key_units) else {
            return false;
        };
        emit_utf16_units(sink, ctx, value);
        true
    })
}

/// # Safety
/// `doc` must be null or a live `KxIniDoc`.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_ini_section_count(doc: *const KxIniDoc) -> usize {
    ffi_guard(0, || {
        if doc.is_null() {
            return 0;
        }
        unsafe { &*doc }.section_count()
    })
}

/// # Safety
/// `doc` must be null or a live `KxIniDoc`; `sink` must accept `ctx`.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_ini_section_name(
    doc: *const KxIniDoc,
    index: usize,
    sink: KxUtf16Sink,
    ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        if doc.is_null() {
            return false;
        }
        let doc_ref = unsafe { &*doc };
        let Some(name) = doc_ref.section_name(index) else {
            return false;
        };
        emit_utf16_units(sink, ctx, name);
        true
    })
}

/// # Safety
/// All pointer/length pairs must be valid for their lengths; `sink` must accept `ctx`.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn kx_tip_ini_read_value_from_file(
    path: *const u16,
    path_len: usize,
    section: *const u16,
    section_len: usize,
    key: *const u16,
    key_len: usize,
    sink: KxUtf16Sink,
    ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        let Some(path_units) = (unsafe { slice_from_raw(path, path_len) }) else {
            return false;
        };
        if path_units.is_empty() {
            return false;
        }
        let Some(sec_units) = (unsafe { slice_from_raw(section, section_len) }) else {
            return false;
        };
        let Some(key_units) = (unsafe { slice_from_raw(key, key_len) }) else {
            return false;
        };
        let path_buf = path_from_utf16(path_units);
        let Some(doc) = KxIniDoc::load_file(&path_buf) else {
            return false;
        };
        let Some(value) = doc.get(sec_units, key_units) else {
            return false;
        };
        emit_utf16_units(sink, ctx, value);
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u16s(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    fn from_u16(s: &[u16]) -> String {
        String::from_utf16_lossy(s)
    }

    #[test]
    fn parses_sections_case_insensitively_and_preserves_first_casing() {
        let raw = "\u{FEFF}; comment\r\n# hash\r\nignored=before_section\r\n\
                   [Style]\r\nTheme = Dark\r\ntheme = Light\r\n\
                   [style]\r\nFont_Size=18\r\n\
                   [App:MyGame.EXE]\r\ngame_profile = compact = extra\r\n";
        let doc = KxIniDoc::parse_bytes(raw.as_bytes());
        assert_eq!(doc.section_count(), 2);
        assert_eq!(from_u16(doc.section_name(0).unwrap()), "Style");
        assert_eq!(from_u16(doc.section_name(1).unwrap()), "App:MyGame.EXE");
        assert_eq!(
            from_u16(doc.get(&u16s("STYLE"), &u16s("THEME")).unwrap()),
            "Light"
        );
        assert_eq!(
            from_u16(doc.get(&u16s("style"), &u16s("font_size")).unwrap()),
            "18"
        );
        assert_eq!(
            from_u16(
                doc.get(&u16s("app:mygame.exe"), &u16s("game_profile"))
                    .unwrap()
            ),
            "compact = extra"
        );
    }

    #[test]
    fn decodes_utf16le_utf16be_and_gbk_fallback() {
        let text = "[样式]\n名称=开心输入法\n";
        let mut le = vec![0xFFu8, 0xFEu8];
        for unit in text.encode_utf16() {
            le.extend_from_slice(&unit.to_le_bytes());
        }
        let doc_le = KxIniDoc::parse_bytes(&le);
        assert_eq!(
            from_u16(doc_le.get(&u16s("样式"), &u16s("名称")).unwrap()),
            "开心输入法"
        );

        let mut be = vec![0xFEu8, 0xFFu8];
        for unit in text.encode_utf16() {
            be.extend_from_slice(&unit.to_be_bytes());
        }
        let doc_be = KxIniDoc::parse_bytes(&be);
        assert_eq!(
            from_u16(doc_be.get(&u16s("样式"), &u16s("名称")).unwrap()),
            "开心输入法"
        );

        let (gbk, _, had_err) = encoding_rs::GBK.encode(text);
        assert!(!had_err);
        let doc_gbk = KxIniDoc::parse_bytes(&gbk);
        assert_eq!(
            from_u16(doc_gbk.get(&u16s("样式"), &u16s("名称")).unwrap()),
            "开心输入法"
        );
    }

    #[test]
    fn skips_overlong_lines_and_handles_oversized_files() {
        let long_line = format!("huge={}\n", "a".repeat(MAX_CONFIG_LINE_CHARS + 10));
        let content = format!("[general]\n{long_line}kept=yes\n");
        let doc = KxIniDoc::parse_bytes(content.as_bytes());
        assert!(doc.get(&u16s("general"), &u16s("huge")).is_none());
        assert_eq!(
            from_u16(doc.get(&u16s("general"), &u16s("kept")).unwrap()),
            "yes"
        );

        // Oversized (> 4 MiB) keeps only first 64 KiB prefix.
        let mut big = Vec::from(b"[general]\nfirst=ok\n".as_slice());
        big.resize(MAX_CONFIG_FILE_BYTES as usize + 64, b' ');
        big.extend_from_slice(b"\nlater=dropped\n");
        let big_doc = KxIniDoc::parse_bytes(&big);
        assert_eq!(
            from_u16(big_doc.get(&u16s("general"), &u16s("first")).unwrap()),
            "ok"
        );
        assert!(big_doc.get(&u16s("general"), &u16s("later")).is_none());
    }

    #[test]
    fn ffi_ini_file_and_null_safety() {
        unsafe extern "C" fn collect(ctx: *mut c_void, data: *const u16, len: usize) {
            let out = unsafe { &mut *ctx.cast::<Vec<u16>>() };
            out.clear();
            out.extend_from_slice(unsafe { std::slice::from_raw_parts(data, len) });
        }

        unsafe {
            assert!(kx_tip_ini_load(std::ptr::null(), 0).is_null());
            assert!(kx_tip_ini_load(std::ptr::null(), 4).is_null());
            assert!(kx_tip_ini_parse_bytes(std::ptr::null(), 4).is_null());
            assert_eq!(kx_tip_ini_section_count(std::ptr::null()), 0);
            assert!(!kx_tip_ini_section_name(
                std::ptr::null(),
                0,
                None,
                std::ptr::null_mut()
            ));
            kx_tip_ini_free(std::ptr::null_mut());

            let empty_doc = kx_tip_ini_parse_bytes(std::ptr::null(), 0);
            assert!(!empty_doc.is_null());
            assert_eq!(kx_tip_ini_section_count(empty_doc), 0);
            kx_tip_ini_free(empty_doc);
        }

        let tmp =
            std::env::temp_dir().join(format!("kaixin_ini_ffi_test_{}.ini", std::process::id()));
        std::fs::write(&tmp, "[Input]\r\nMode=pinyin\r\n").unwrap();
        let path_u = u16s(&tmp.to_string_lossy());
        let sec_u = u16s("input");
        let key_u = u16s("MODE");
        let mut out = Vec::new();
        let found = unsafe {
            kx_tip_ini_read_value_from_file(
                path_u.as_ptr(),
                path_u.len(),
                sec_u.as_ptr(),
                sec_u.len(),
                key_u.as_ptr(),
                key_u.len(),
                Some(collect),
                (&mut out as *mut Vec<u16>).cast(),
            )
        };
        assert!(found);
        assert_eq!(from_u16(&out), "pinyin");

        let doc = unsafe { kx_tip_ini_load(path_u.as_ptr(), path_u.len()) };
        assert!(!doc.is_null());
        assert_eq!(unsafe { kx_tip_ini_section_count(doc) }, 1);
        assert!(unsafe {
            kx_tip_ini_section_name(doc, 0, Some(collect), (&mut out as *mut Vec<u16>).cast())
        });
        assert_eq!(from_u16(&out), "Input");
        unsafe { kx_tip_ini_free(doc) };
        let _ = std::fs::remove_file(&tmp);
    }
}
