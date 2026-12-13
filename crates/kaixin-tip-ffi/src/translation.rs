use std::ffi::c_void;
use std::fmt;

use serde::de::{self, DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::Serialize;

use crate::{emit_bytes, ffi_guard, slice_from_raw, KxBytesSink};

const PROTOCOL_VERSION: u32 = 2;
const MAX_REQUEST_BYTES: usize = 1024 * 1024;
const MAX_SKIP_DEPTH: usize = 16;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct KxTranslationRequestParams {
    pub request_id: *const u16,
    pub request_id_len: usize,
    pub text: *const u16,
    pub text_len: usize,
    pub target: *const u16,
    pub target_len: usize,
    pub origin: *const u16,
    pub origin_len: usize,
    pub result_action: *const u16,
    pub result_action_len: usize,
    pub target_hwnd: u64,
    pub target_process_id: u32,
    pub focus_generation: u64,
    pub ephemeral: bool,
    pub has_caret_rect: bool,
    pub caret_left: i32,
    pub caret_top: i32,
    pub caret_right: i32,
    pub caret_bottom: i32,
}

struct BoundedSkip(usize);

impl<'de> DeserializeSeed<'de> for BoundedSkip {
    type Value = ();

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        if self.0 > MAX_SKIP_DEPTH {
            return Err(de::Error::custom("nesting depth exceeded"));
        }
        deserializer.deserialize_any(BoundedSkipVisitor(self.0))
    }
}

struct BoundedSkipVisitor(usize);

impl<'de> Visitor<'de> for BoundedSkipVisitor {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("any bounded JSON value")
    }

    fn visit_bool<E>(self, _v: bool) -> Result<Self::Value, E> {
        Ok(())
    }

    fn visit_i64<E>(self, _v: i64) -> Result<Self::Value, E> {
        Ok(())
    }

    fn visit_u64<E>(self, _v: u64) -> Result<Self::Value, E> {
        Ok(())
    }

    fn visit_f64<E>(self, _v: f64) -> Result<Self::Value, E> {
        Ok(())
    }

    fn visit_str<E>(self, _v: &str) -> Result<Self::Value, E> {
        Ok(())
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(())
    }

    fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        while seq.next_element_seed(BoundedSkip(self.0 + 1))?.is_some() {}
        Ok(())
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        while map.next_key::<IgnoredAny>()?.is_some() {
            map.next_value_seed(BoundedSkip(self.0 + 1))?;
        }
        Ok(())
    }
}

struct AckFields {
    ok: Option<bool>,
    request_id: Option<String>,
    provider: Option<String>,
}

struct AckVisitor;

impl<'de> Visitor<'de> for AckVisitor {
    type Value = AckFields;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a top-level JSON acknowledgement object")
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut ok: Option<bool> = None;
        let mut request_id: Option<String> = None;
        let mut provider: Option<String> = None;

        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "ok" => {
                    if ok.is_some() {
                        return Err(de::Error::custom("duplicate ok"));
                    }
                    ok = Some(map.next_value::<bool>()?);
                }
                "request_id" => {
                    if request_id.is_some() {
                        return Err(de::Error::custom("duplicate request_id"));
                    }
                    request_id = Some(map.next_value::<String>()?);
                }
                "provider" => {
                    if provider.is_some() {
                        return Err(de::Error::custom("duplicate provider"));
                    }
                    provider = Some(map.next_value::<String>()?);
                }
                _ => {
                    map.next_value_seed(BoundedSkip(0))?;
                }
            }
        }

        Ok(AckFields {
            ok,
            request_id,
            provider,
        })
    }
}

pub(crate) fn translation_response_accepted(
    resp: &[u8],
    expected_id: &[u8],
    require_hy_mt: bool,
) -> bool {
    let Ok(expected) = std::str::from_utf8(expected_id) else {
        return false;
    };
    let mut deserializer = serde_json::Deserializer::from_slice(resp);
    let Ok(fields) = deserializer.deserialize_map(AckVisitor) else {
        return false;
    };
    if deserializer.end().is_err() {
        return false;
    }

    fields.ok == Some(true)
        && fields.request_id.as_deref() == Some(expected)
        && (!require_hy_mt || fields.provider.as_deref() == Some("hy-mt2"))
}

#[derive(Serialize)]
struct TranslationRequestPayload<'a> {
    protocol_version: u32,
    request_id: &'a str,
    action: &'static str,
    text: &'a str,
    source: &'static str,
    target: &'a str,
    origin: &'a str,
    target_hwnd: u64,
    target_process_id: u32,
    result_action: &'a str,
    interactive: bool,
    presentation: &'static str,
    delivery: &'static str,
    focus_generation: u64,
    replace_selection: bool,
    ephemeral: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    caret_rect: Option<[i32; 4]>,
}

fn build_translation_request_json(params: &KxTranslationRequestParams) -> Option<Vec<u8>> {
    let request_id_units = unsafe { slice_from_raw(params.request_id, params.request_id_len) }?;
    let text_units = unsafe { slice_from_raw(params.text, params.text_len) }?;
    let target_units = unsafe { slice_from_raw(params.target, params.target_len) }?;
    let origin_units = unsafe { slice_from_raw(params.origin, params.origin_len) }?;
    let result_action_units =
        unsafe { slice_from_raw(params.result_action, params.result_action_len) }?;

    let request_id = String::from_utf16(request_id_units).ok()?;
    let text = String::from_utf16(text_units).ok()?;
    let target = String::from_utf16(target_units).ok()?;
    let origin = String::from_utf16(origin_units).ok()?;
    let result_action = String::from_utf16(result_action_units).ok()?;

    let payload = TranslationRequestPayload {
        protocol_version: PROTOCOL_VERSION,
        request_id: &request_id,
        action: "translate",
        text: &text,
        source: "auto",
        target: &target,
        origin: &origin,
        target_hwnd: params.target_hwnd,
        target_process_id: params.target_process_id,
        result_action: &result_action,
        interactive: true,
        presentation: "compact",
        delivery: "show",
        focus_generation: params.focus_generation,
        replace_selection: false,
        ephemeral: params.ephemeral,
        caret_rect: params.has_caret_rect.then_some([
            params.caret_left,
            params.caret_top,
            params.caret_right,
            params.caret_bottom,
        ]),
    };

    let mut bytes = serde_json::to_vec(&payload).ok()?;
    if bytes.len() + 1 > MAX_REQUEST_BYTES {
        return None;
    }
    bytes.push(b'\n');
    Some(bytes)
}

/// # Safety
/// `resp` and `expected_id` must be valid for their respective byte lengths when non-zero.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_translation_response_accepted(
    resp: *const u8,
    resp_len: usize,
    expected_id: *const u8,
    expected_id_len: usize,
    require_hy_mt: bool,
) -> bool {
    ffi_guard(false, || {
        let Some(resp_slice) = (unsafe { slice_from_raw(resp, resp_len) }) else {
            return false;
        };
        let Some(id_slice) = (unsafe { slice_from_raw(expected_id, expected_id_len) }) else {
            return false;
        };
        if resp_slice.is_empty() {
            return false;
        }
        translation_response_accepted(resp_slice, id_slice, require_hy_mt)
    })
}

/// # Safety
/// `params` must be null or point to a valid `KxTranslationRequestParams` whose slices are live; `sink` must accept `ctx`.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_build_translation_request_json(
    params: *const KxTranslationRequestParams,
    sink: KxBytesSink,
    ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
        if params.is_null() {
            return false;
        }
        let params_ref = unsafe { &*params };
        let Some(bytes) = build_translation_request_json(params_ref) else {
            return false;
        };
        emit_bytes(sink, ctx, &bytes);
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_security_io_test_cases() {
        assert!(translation_response_accepted(
            br#"{"ok":true,"request_id":"abc","provider":"hy-mt2","queued":2}"#,
            b"abc",
            true
        ));
        assert!(!translation_response_accepted(
            br#"{"ok":false,"request_id":"abc","message":"\"ok\":true"}"#,
            b"abc",
            false
        ));
        assert!(!translation_response_accepted(
            br#"{"ok":true,"request_id":"other"}"#,
            b"abc",
            false
        ));
        assert!(!translation_response_accepted(
            br#"{"ok":true,"request_id":"abc","provider":"other"}"#,
            b"abc",
            true
        ));
        assert!(!translation_response_accepted(
            br#"{"ok":true,"ok":false,"request_id":"abc"}"#,
            b"abc",
            false
        ));
        assert!(!translation_response_accepted(
            br#"{"ok":true,"ok":true,"request_id":"abc"}"#,
            b"abc",
            false
        ));
        assert!(!translation_response_accepted(
            br#"{"ok":true,"request_id":"abc","request_id":"abc"}"#,
            b"abc",
            false
        ));
        assert!(!translation_response_accepted(
            br#"{"ok":true,"request_id":"abc","provider":"hy-mt2","provider":"hy-mt2"}"#,
            b"abc",
            true
        ));
        assert!(!translation_response_accepted(
            br#"{"ok":true,"request_id":"abc"} garbage"#,
            b"abc",
            false
        ));
    }

    #[test]
    fn enforces_skip_nesting_depth_limit() {
        // 16 nested arrays around a scalar reaches depth 16 (allowed).
        let ok_nested = format!(
            r#"{{"ok":true,"request_id":"abc","x":{}1{}}}"#,
            "[".repeat(16),
            "]".repeat(16)
        );
        assert!(translation_response_accepted(
            ok_nested.as_bytes(),
            b"abc",
            false
        ));

        // 17 nested arrays around a scalar reaches depth 17 (rejected).
        let too_deep = format!(
            r#"{{"ok":true,"request_id":"abc","x":{}1{}}}"#,
            "[".repeat(17),
            "]".repeat(17)
        );
        assert!(!translation_response_accepted(
            too_deep.as_bytes(),
            b"abc",
            false
        ));
    }

    #[test]
    fn builds_request_json_and_rejects_unpaired_surrogates() {
        let req_id: Vec<u16> = "1-2-3".encode_utf16().collect();
        let text: Vec<u16> = "你好 \"世界\"\n".encode_utf16().collect();
        let target: Vec<u16> = "auto-opposite".encode_utf16().collect();
        let origin: Vec<u16> = "kaixin-ime-candidate".encode_utf16().collect();
        let action: Vec<u16> = "show".encode_utf16().collect();

        let params = KxTranslationRequestParams {
            request_id: req_id.as_ptr(),
            request_id_len: req_id.len(),
            text: text.as_ptr(),
            text_len: text.len(),
            target: target.as_ptr(),
            target_len: target.len(),
            origin: origin.as_ptr(),
            origin_len: origin.len(),
            result_action: action.as_ptr(),
            result_action_len: action.len(),
            target_hwnd: 0x1234,
            target_process_id: 5678,
            focus_generation: 99,
            ephemeral: true,
            has_caret_rect: true,
            caret_left: 10,
            caret_top: 20,
            caret_right: 30,
            caret_bottom: 40,
        };
        let bytes = build_translation_request_json(&params).expect("valid request");
        assert!(bytes.ends_with(b"\n"));
        let parsed: serde_json::Value =
            serde_json::from_slice(&bytes[..bytes.len() - 1]).expect("valid json");
        assert_eq!(parsed["protocol_version"], 2);
        assert_eq!(parsed["action"], "translate");
        assert_eq!(parsed["source"], "auto");
        assert_eq!(parsed["interactive"], true);
        assert_eq!(parsed["presentation"], "compact");
        assert_eq!(parsed["delivery"], "show");
        assert_eq!(parsed["replace_selection"], false);
        assert_eq!(parsed["ephemeral"], true);
        assert_eq!(parsed["caret_rect"], serde_json::json!([10, 20, 30, 40]));

        // Unpaired high surrogate must be rejected.
        let bad_text = [0xD800u16];
        let bad_params = KxTranslationRequestParams {
            text: bad_text.as_ptr(),
            text_len: bad_text.len(),
            ..params
        };
        assert!(build_translation_request_json(&bad_params).is_none());
    }
}

#[cfg(windows)]
mod inline {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    #[no_mangle]
    pub extern "C" fn kx_inline_new() -> *mut AtomicBool {
        Box::into_raw(Box::new(AtomicBool::new(false)))
    }
    // The owning C++ shared pointer holds the token through the worker callback.
    #[no_mangle]
    pub unsafe extern "C" fn kx_inline_cancel(p: *const AtomicBool) {
        if let Some(stop) = unsafe { p.as_ref() } {
            stop.store(true, Ordering::Release);
        }
    }
    #[no_mangle]
    pub unsafe extern "C" fn kx_inline_free(p: *mut AtomicBool) {
        if !p.is_null() {
            drop(unsafe { Box::from_raw(p) });
        }
    }
    #[no_mangle]
    pub unsafe extern "C" fn kx_inline_translate(
        p: *const AtomicBool,
        text: *const u16,
        len: usize,
        hwnd: isize,
        lang: *const u16,
        lang_len: usize,
        sink: crate::KxUtf16Sink,
        ctx: *mut c_void,
    ) {
        ffi_guard((), || {
            let Some(stop) = (unsafe { p.as_ref() }) else {
                return;
            };
            let Some(src) = (unsafe { slice_from_raw(text, len) }) else {
                return;
            };
            let Some(language) = (unsafe { slice_from_raw(lang, lang_len) }) else {
                return;
            };
            if let Some(value) = kaixin_translate::external_translation::inline_translation(
                String::from_utf16_lossy(src),
                hwnd,
                String::from_utf16_lossy(language),
                stop,
            ) {
                crate::emit_utf16_str(sink, ctx, &value);
            }
        })
    }
}
