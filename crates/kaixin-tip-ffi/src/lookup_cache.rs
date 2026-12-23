use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::{Arc, Mutex, OnceLock};

use crate::ipc_wire::{
    decode_lookup_response_to_sink, validate_cacheable_lookup_frame, KxCandidateRowSink,
};
use crate::{emit_utf16_units, ffi_guard, slice_from_raw, KxUtf16Sink};

const MAX_ENTRIES: usize = 512;
const MAX_TOTAL_BYTES: usize = 8 * 1024 * 1024;
const MAX_SINGLE_ENTRY_BYTES: usize = 2 * 1024 * 1024;
const MAX_SINGLE_LETTER_ENTRY_BYTES: usize = 128 * 1024;

const MAIN_FRESH_TTL_MS: u64 = 60_000;
const MAIN_STALE_TTL_MS: u64 = 300_000;
const SINGLE_LETTER_FRESH_TTL_MS: u64 = 300_000;
const SINGLE_LETTER_STALE_TTL_MS: u64 = 600_000;

const HOT_PREWARM_SEEDS: [&str; 32] = [
    "ni", "wo", "shi", "de", "le", "bu", "zai", "you", "hao", "ma", "yao", "dao", "shuo", "kan",
    "lai", "qu", "hui", "neng", "mei", "yi", "ge", "he", "ta", "men", "zhong", "guo", "ren",
    "shang", "xia", "jin", "tian", "ming",
];

fn default_expected_build_prefix() -> String {
    format!(
        "build=kaixin-{}+git.",
        include_str!("../../../VERSION").trim()
    )
}

struct HotPrewarmTable {
    ordered_utf16: Vec<Vec<u16>>,
    set: HashSet<String>,
}

fn hot_prewarm_table() -> &'static HotPrewarmTable {
    static TABLE: OnceLock<HotPrewarmTable> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut ordered = Vec::new();
        let mut set = HashSet::new();
        let mut append_unique = |reading: &str| {
            if reading.len() < 2 || !set.insert(reading.to_owned()) {
                return;
            }
            ordered.push(reading.encode_utf16().collect());
        };
        for seed in HOT_PREWARM_SEEDS {
            let prefix_limit = seed.len().min(4);
            for len in 2..=prefix_limit {
                append_unique(&seed[..len]);
            }
            if seed.len() > prefix_limit {
                append_unique(seed);
            }
        }
        HotPrewarmTable {
            ordered_utf16: ordered,
            set,
        }
    })
}

fn lower_ascii_utf16_to_string(units: &[u16]) -> Option<String> {
    let mut out = String::with_capacity(units.len());
    for &unit in units {
        if unit > 0x7F {
            return None;
        }
        let ch = (unit as u8 as char).to_ascii_lowercase();
        out.push(ch);
    }
    Some(out)
}

fn lower_ascii_lossy_for_invalidate(units: &[u16]) -> String {
    let mut text = String::from_utf16_lossy(units);
    text.make_ascii_lowercase();
    text
}

fn single_letter_index(lower_reading: &str) -> Option<usize> {
    let bytes = lower_reading.as_bytes();
    if bytes.len() == 1 && bytes[0].is_ascii_lowercase() {
        Some((bytes[0] - b'a') as usize)
    } else {
        None
    }
}

fn is_dynamic_direct_reading(lower: &str) -> bool {
    matches!(
        lower,
        "rq" | "jr" | "date" | "sj" | "time" | "xq" | "week" | "zhou"
    )
}

pub(crate) fn is_cacheable_reading_units(units: &[u16]) -> Option<String> {
    if units.is_empty() || units.len() > 16 {
        return None;
    }
    let lower = lower_ascii_utf16_to_string(units)?;
    if lower.starts_with("vv") || is_dynamic_direct_reading(&lower) {
        return None;
    }
    if !lower.bytes().all(|b| b.is_ascii_lowercase() || b == b'\'') {
        return None;
    }
    Some(lower)
}

fn is_hot_reading(lower: &str) -> bool {
    single_letter_index(lower).is_some() || hot_prewarm_table().set.contains(lower)
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct CacheKey {
    reading: String,
    mode_flags: u32,
    signature: String,
    full_result: bool,
}

#[derive(Clone)]
struct CacheEntry {
    key: CacheKey,
    frame: Arc<[u8]>,
    tick: u64,
}

struct LocalLookupCache {
    expected_build_prefix: String,
    signature: String,
    map: HashMap<CacheKey, CacheEntry>,
    single_letter: [Option<CacheEntry>; 26],
    total_bytes: usize,
}

impl LocalLookupCache {
    fn new() -> Self {
        Self {
            expected_build_prefix: default_expected_build_prefix(),
            signature: String::new(),
            map: HashMap::new(),
            single_letter: std::array::from_fn(|_| None),
            total_bytes: 0,
        }
    }

    fn signature_matches_expected(&self) -> bool {
        !self.signature.is_empty()
            && !self.expected_build_prefix.is_empty()
            && self.signature.contains(&self.expected_build_prefix)
    }

    fn clear_entries(&mut self) {
        self.map.clear();
        self.single_letter = std::array::from_fn(|_| None);
        self.total_bytes = 0;
    }

    fn prune_preserving_hot(&mut self) {
        self.map.retain(|key, _| is_hot_reading(&key.reading));
        self.total_bytes = self.map.values().map(|e| e.frame.len()).sum();
    }

    fn invalidate_reading(&mut self, lower: &str) {
        if lower.is_empty() {
            return;
        }
        if let Some(idx) = single_letter_index(lower) {
            self.single_letter[idx] = None;
        }
        self.map.retain(|key, _| key.reading != lower);
        self.total_bytes = self.map.values().map(|e| e.frame.len()).sum();
    }

    fn set_signature(&mut self, sig: String) {
        if self.signature == sig {
            return;
        }
        self.signature = sig;
        self.clear_entries();
    }

    fn set_expected_build_prefix(&mut self, prefix: String) {
        if self.expected_build_prefix == prefix {
            return;
        }
        self.expected_build_prefix = prefix;
        if !self.signature_matches_expected() {
            self.signature.clear();
            self.clear_entries();
        }
    }

    fn put_frame(
        &mut self,
        lower_reading: String,
        mode_flags: u32,
        full_result: bool,
        now_ms: u64,
        frame: &[u8],
    ) -> bool {
        if frame.len() > MAX_SINGLE_ENTRY_BYTES {
            return false;
        }
        if !self.signature_matches_expected() {
            self.signature.clear();
            self.clear_entries();
            return false;
        }

        let key = CacheKey {
            reading: lower_reading,
            mode_flags,
            signature: self.signature.clone(),
            full_result,
        };
        let entry = CacheEntry {
            key: key.clone(),
            frame: Arc::from(frame),
            tick: now_ms,
        };

        if let Some(idx) = single_letter_index(&key.reading) {
            if frame.len() <= MAX_SINGLE_LETTER_ENTRY_BYTES {
                self.single_letter[idx] = Some(entry.clone());
            }
        }

        if let Some(old) = self.map.insert(key, entry) {
            self.total_bytes = self.total_bytes.saturating_sub(old.frame.len());
        }
        self.total_bytes = self.total_bytes.saturating_add(frame.len());

        while self.map.len() > MAX_ENTRIES || self.total_bytes > MAX_TOTAL_BYTES {
            let oldest_key = self
                .map
                .iter()
                .min_by_key(|(_, entry)| entry.tick)
                .map(|(k, _)| k.clone());
            let Some(evict_key) = oldest_key else {
                break;
            };
            if let Some(removed) = self.map.remove(&evict_key) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.frame.len());
            }
        }
        true
    }

    fn get_frame(
        &mut self,
        lower_reading: String,
        mode_flags: u32,
        full_result: bool,
        allow_expired: bool,
        now_ms: u64,
    ) -> Option<Arc<[u8]>> {
        if !self.signature_matches_expected() {
            self.signature.clear();
            self.clear_entries();
            return None;
        }

        let key = CacheKey {
            reading: lower_reading,
            mode_flags,
            signature: self.signature.clone(),
            full_result,
        };

        // Fast single-letter array lookup first.
        if let Some(idx) = single_letter_index(&key.reading) {
            let mut evict_slot = false;
            if let Some(slot) = self.single_letter[idx].as_mut() {
                let age = now_ms.saturating_sub(slot.tick);
                let expired = age > SINGLE_LETTER_FRESH_TTL_MS;
                let stale_allowed = expired && allow_expired && age <= SINGLE_LETTER_STALE_TTL_MS;
                if (!expired || stale_allowed) && slot.key == key && !slot.frame.is_empty() {
                    if !expired {
                        slot.tick = now_ms;
                    }
                    return Some(slot.frame.clone());
                }
                if expired && !stale_allowed {
                    evict_slot = true;
                }
            }
            if evict_slot {
                self.single_letter[idx] = None;
            }
        }

        // Main map fallback (also handles single-letter mode_flags/full_result mismatches).
        let mut should_remove = false;
        let mut hit: Option<Arc<[u8]>> = None;
        if let Some(entry) = self.map.get_mut(&key) {
            let age = now_ms.saturating_sub(entry.tick);
            let expired = age > MAIN_FRESH_TTL_MS;
            let stale_allowed = expired && allow_expired && age <= MAIN_STALE_TTL_MS;
            if expired && !stale_allowed {
                should_remove = true;
            } else {
                if !expired {
                    entry.tick = now_ms;
                }
                hit = Some(entry.frame.clone());
            }
        }
        if should_remove {
            if let Some(removed) = self.map.remove(&key) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.frame.len());
            }
            return None;
        }
        hit
    }
}

static GLOBAL_CACHE: OnceLock<Mutex<LocalLookupCache>> = OnceLock::new();

fn global_cache() -> &'static Mutex<LocalLookupCache> {
    GLOBAL_CACHE.get_or_init(|| Mutex::new(LocalLookupCache::new()))
}

/// # Safety
/// `prefix` must be valid for `prefix_len` `u16` code units when non-zero.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_cache_set_expected_build_prefix(
    prefix: *const u16,
    prefix_len: usize,
) {
    ffi_guard((), || {
        let Some(units) = (unsafe { slice_from_raw(prefix, prefix_len) }) else {
            return;
        };
        let value = String::from_utf16_lossy(units);
        let mut cache = global_cache()
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        cache.set_expected_build_prefix(value);
    });
}

/// # Safety
/// Safe to invoke from any thread; exported as `unsafe extern "C"` for uniform FFI contract.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_cache_clear() {
    ffi_guard((), || {
        let mut cache = global_cache()
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        cache.clear_entries();
    });
}

/// # Safety
/// Safe to invoke from any thread; exported as `unsafe extern "C"` for uniform FFI contract.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_cache_prune_preserving_hot() {
    ffi_guard((), || {
        let mut cache = global_cache()
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        cache.prune_preserving_hot();
    });
}

/// # Safety
/// `reading` must be valid for `reading_len` `u16` code units when non-zero.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_cache_invalidate_reading(reading: *const u16, reading_len: usize) {
    ffi_guard((), || {
        let Some(units) = (unsafe { slice_from_raw(reading, reading_len) }) else {
            return;
        };
        let lower = lower_ascii_lossy_for_invalidate(units);
        if lower.is_empty() {
            return;
        }
        let mut cache = global_cache()
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        cache.invalidate_reading(&lower);
    });
}

/// # Safety
/// `signature` must be valid for `signature_len` `u16` code units when non-zero.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_cache_set_signature(signature: *const u16, signature_len: usize) {
    ffi_guard((), || {
        let Some(units) = (unsafe { slice_from_raw(signature, signature_len) }) else {
            return;
        };
        let sig = String::from_utf16_lossy(units);
        let mut cache = global_cache()
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        cache.set_signature(sig);
    });
}

/// # Safety
/// `reading` must be valid for `reading_len` `u16` code units when non-zero.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_cache_is_cacheable(
    reading: *const u16,
    reading_len: usize,
) -> bool {
    ffi_guard(false, || {
        let Some(units) = (unsafe { slice_from_raw(reading, reading_len) }) else {
            return false;
        };
        is_cacheable_reading_units(units).is_some()
    })
}

/// # Safety
/// `reading` and `frame` must be valid for their respective lengths when non-zero.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn kx_tip_cache_put_frame(
    reading: *const u16,
    reading_len: usize,
    mode_flags: u32,
    full_result: bool,
    now_ms: u64,
    frame: *const u8,
    frame_len: usize,
) -> bool {
    ffi_guard(false, || {
        let Some(reading_units) = (unsafe { slice_from_raw(reading, reading_len) }) else {
            return false;
        };
        let Some(lower) = is_cacheable_reading_units(reading_units) else {
            return false;
        };
        let Some(frame_bytes) = (unsafe { slice_from_raw(frame, frame_len) }) else {
            return false;
        };
        if frame_bytes.len() > MAX_SINGLE_ENTRY_BYTES
            || !validate_cacheable_lookup_frame(frame_bytes)
        {
            return false;
        }
        let mut cache = global_cache()
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        cache.put_frame(lower, mode_flags, full_result, now_ms, frame_bytes)
    })
}

/// # Safety
/// `reading` must be valid for `reading_len` `u16` code units when non-zero; output pointers must be null or writable; `row_sink` must accept `row_ctx`.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn kx_tip_cache_get(
    reading: *const u16,
    reading_len: usize,
    mode_flags: u32,
    full_result: bool,
    allow_expired: bool,
    now_ms: u64,
    out_has_more: *mut bool,
    out_count: *mut u32,
    row_sink: KxCandidateRowSink,
    row_ctx: *mut c_void,
) -> bool {
    ffi_guard(false, || {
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
        let Some(reading_units) = (unsafe { slice_from_raw(reading, reading_len) }) else {
            return false;
        };
        let Some(lower) = is_cacheable_reading_units(reading_units) else {
            return false;
        };

        let frame = {
            let mut cache = global_cache()
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            cache.get_frame(lower, mode_flags, full_result, allow_expired, now_ms)
        };
        let Some(frame_bytes) = frame else {
            return false;
        };

        unsafe {
            decode_lookup_response_to_sink(
                &frame_bytes,
                out_has_more,
                out_count,
                row_sink,
                row_ctx,
                None,
                std::ptr::null_mut(),
            )
        }
    })
}

/// # Safety
/// `sink` must accept `ctx`.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_cache_hot_prewarm_readings(sink: KxUtf16Sink, ctx: *mut c_void) {
    ffi_guard((), || {
        for units in &hot_prewarm_table().ordered_utf16 {
            emit_utf16_units(sink, ctx, units);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaixin_common::engine_contract::ROW_PARTIAL;

    fn make_frame(phrase: &str, flags: u32) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&1u16.to_le_bytes());
        out.push(0u8);
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&1000i32.to_le_bytes());
        let units: Vec<u16> = phrase.encode_utf16().collect();
        out.extend_from_slice(&(units.len() as u16).to_le_bytes());
        for u in units {
            out.extend_from_slice(&u.to_le_bytes());
        }
        out
    }

    #[test]
    fn validates_cacheable_readings() {
        let ok =
            |s: &str| is_cacheable_reading_units(&s.encode_utf16().collect::<Vec<_>>()).is_some();
        assert!(ok("ni"));
        assert!(ok("NI'HAO"));
        assert!(ok("a"));
        assert!(!ok(""));
        assert!(!ok("aaaaaaaaaaaaaaaaa")); // 17 chars > 16
        assert!(!ok("vv"));
        assert!(!ok("VVtr"));
        for dyn_word in ["rq", "jr", "date", "sj", "time", "xq", "week", "zhou"] {
            assert!(!ok(dyn_word));
        }
        assert!(!ok("ni1"));
        assert!(!ok("你好"));
    }

    #[test]
    fn hits_share_storage_and_survive_cache_clear() {
        for reading in ["a", "nihao"] {
            let mut cache = LocalLookupCache::new();
            cache.set_signature(format!("{}abcdef;model=1", default_expected_build_prefix()));
            let frame = make_frame("test", 0);
            assert!(cache.put_frame(reading.into(), 0, false, 1, &frame));
            let first = cache.get_frame(reading.into(), 0, false, false, 2).unwrap();
            let next = cache.get_frame(reading.into(), 0, false, false, 3).unwrap();
            assert!(std::sync::Arc::ptr_eq(&first, &next));
            cache.clear_entries();
            assert_eq!(first.as_ref(), frame.as_slice());
        }
    }

    #[test]
    fn enforces_ttls_partial_rejection_and_hot_prune() {
        let mut cache = LocalLookupCache::new();
        let sig = format!("{}abcdef;model=1", default_expected_build_prefix());
        cache.set_signature(sig);

        let frame = make_frame("你好", 0);
        let partial_frame = make_frame("你好", ROW_PARTIAL);
        assert!(validate_cacheable_lookup_frame(&frame));
        assert!(!validate_cacheable_lookup_frame(&partial_frame));

        assert!(cache.put_frame("nihao".to_owned(), 0, false, 1_000, &frame));
        assert!(cache.put_frame("zhong".to_owned(), 0, false, 1_000, &frame));
        assert!(cache.put_frame("a".to_owned(), 0, false, 1_000, &frame));
        // Mode-flags mismatch on single-letter falls back to main map.
        assert!(cache.put_frame("a".to_owned(), 7, true, 1_000, &frame));

        // Fresh hit at t = 61_000 (age = 60_000 <= 60_000) refreshes tick.
        assert!(cache
            .get_frame("nihao".to_owned(), 0, false, false, 61_000)
            .is_some());
        // Still fresh at t = 121_000 because previous hit refreshed tick to 61_000.
        assert!(cache
            .get_frame("nihao".to_owned(), 0, false, false, 121_000)
            .is_some());
        // Stale hit at t = 200_000 (age = 79_000 > 60_000, <= 300_000) does NOT refresh tick.
        assert!(cache
            .get_frame("nihao".to_owned(), 0, false, true, 200_000)
            .is_some());
        // Still stale at t = 200_001 with allow_expired=false -> removed!
        assert!(cache
            .get_frame("nihao".to_owned(), 0, false, false, 200_001)
            .is_none());

        // Single-letter entry "a" mode=7 (in fast slot) stays fresh up to 300_000 ms,
        // and mode=0 (in main map) is found via fallback even though fast slot holds mode=7.
        assert!(cache
            .get_frame("a".to_owned(), 0, false, false, 50_000)
            .is_some());
        assert!(cache
            .get_frame("a".to_owned(), 7, true, false, 300_000)
            .is_some());

        // Prune preserving hot keeps "zhong" and "a", drops non-hot "xyz".
        assert!(cache.put_frame("xyz".to_owned(), 0, false, 300_000, &frame));
        cache.prune_preserving_hot();
        assert!(cache
            .get_frame("xyz".to_owned(), 0, false, true, 300_001)
            .is_none());
        assert!(cache
            .get_frame("zhong".to_owned(), 0, false, true, 300_001)
            .is_some());
        assert!(cache
            .get_frame("a".to_owned(), 7, true, false, 300_001)
            .is_some());
    }

    #[test]
    fn generates_expected_hot_prewarm_prefixes() {
        let list: Vec<String> = hot_prewarm_table()
            .ordered_utf16
            .iter()
            .map(|u| String::from_utf16_lossy(u))
            .collect();
        assert_eq!(list[0], "ni");
        assert_eq!(list[1], "wo");
        assert!(list.contains(&"zh".to_owned()));
        assert!(list.contains(&"zho".to_owned()));
        assert!(list.contains(&"zhon".to_owned()));
        assert!(list.contains(&"zhong".to_owned()));
        // No duplicates
        let unique: HashSet<&String> = list.iter().collect();
        assert_eq!(unique.len(), list.len());
    }

    #[test]
    fn evicts_oldest_entries_beyond_capacity_and_byte_budget() {
        let mut cache = LocalLookupCache::new();
        let sig = format!("{}deadbeef", default_expected_build_prefix());
        cache.set_signature(sig);
        let frame = make_frame("测", 0);

        for i in 0..600u32 {
            // Distinct 4-letter lowercase readings
            let r = format!(
                "{}{}{}{}",
                (b'a' + ((i / (26 * 26)) % 26) as u8) as char,
                (b'a' + ((i / 26) % 26) as u8) as char,
                (b'a' + (i % 26) as u8) as char,
                'z'
            );
            assert!(cache.put_frame(r, 0, false, 10_000 + u64::from(i), &frame));
        }
        assert!(cache.map.len() <= MAX_ENTRIES);
        // Very first entry (tick 10_000) must have been evicted; last entry (tick 10_599) kept.
        assert!(cache
            .get_frame("aaaz".to_owned(), 0, false, true, 11_000)
            .is_none());
        let last_i = 599u32;
        let last_r = format!(
            "{}{}{}{}",
            (b'a' + ((last_i / (26 * 26)) % 26) as u8) as char,
            (b'a' + ((last_i / 26) % 26) as u8) as char,
            (b'a' + (last_i % 26) as u8) as char,
            'z'
        );
        assert!(cache.get_frame(last_r, 0, false, false, 11_000).is_some());

        // Single entry > 2 MiB rejected.
        let huge = vec![0u8; MAX_SINGLE_ENTRY_BYTES + 1];
        assert!(!cache.put_frame("big".to_owned(), 0, false, 20_000, &huge));

        // Signature mismatch clears cache and returns false.
        cache.set_expected_build_prefix("build=other-version".to_owned());
        assert!(cache.map.is_empty());
        assert!(!cache.put_frame("abc".to_owned(), 0, false, 20_000, &frame));
    }
}
