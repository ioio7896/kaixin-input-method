use super::*;
use crate::shuangpin::{builtin, Layout, ROWS};

// Internal route bit. Distinguishes canonical queries from user typing in
// the existing short/final caches. It is never sent over the TSF protocol.
pub(super) const DECODED: u32 = 1 << 31;
#[derive(Clone, Debug)]
pub(crate) struct DoublePinyin {
    pub(super) layout: Layout,
    pub(super) preview: bool,
    full: bool,
    abbrev: bool,
    free: bool,
    correction: bool,
    scope: String,
}

impl DoublePinyin {
    pub(crate) fn parse(text: &str) -> Self {
        let mut input = false;
        let mut fields = HashMap::new();
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                input = line.eq_ignore_ascii_case("[input]");
            } else if input {
                if let Some((key, value)) = line.split_once('=') {
                    if let Some(k) = key.trim().strip_prefix("double_pinyin_") {
                        fields.insert(k, value.trim());
                    }
                }
            }
        }
        let get = |key: &str| fields.get(key).copied().unwrap_or_default();
        let enabled = |key: &str| !matches!(get(key), "0" | "off" | "false");
        let id = get("schema");
        let layout = Layout::new(id, get("custom")).unwrap_or_else(|_| builtin().clone());
        let compatible = get("mode") != "strict";
        // Selection feedback stays scoped to the keyboard. Dictionary learning
        // uses the ordinary full reading, shared across all keyboards.
        let mut scope = String::from("sp");
        let mut hash = layout
            .name
            .bytes()
            .chain(layout.parts.values().map(|&ch| ch as u8))
            .chain([layout.zero as u8])
            .fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619));
        for _ in 0..7 {
            scope.push((b'a' + (hash % 26) as u8) as char);
            hash /= 26;
        }
        Self {
            layout,
            scope,
            full: compatible && enabled("full"),
            abbrev: compatible && enabled("abbrev"),
            free: get("mode") == "free",
            correction: enabled("correction"),
            preview: enabled("preview"),
        }
    }
}

#[derive(Clone, Default)]
struct Route {
    syllables: Vec<String>,
    ends: Vec<usize>,
    tail: bool,
    mixed: bool,
    pairs: usize,
    cost: usize,
}
impl Route {
    fn exact(layout: &Layout, raw: &str) -> Option<Self> {
        let (mut syllables, tail) = layout.split(raw)?;
        let pairs = syllables.len();
        let mut ends = Vec::new();
        let mut n = 0;
        for (i, key) in raw.bytes().enumerate() {
            if key.is_ascii_alphabetic() || key == b';' {
                n += 1;
            }
            if n > 0 && n % 2 == 0 {
                if ends.len() < n / 2 {
                    ends.push(i + 1);
                } else {
                    *ends.last_mut()? = i + 1;
                }
            }
        }
        let incomplete = tail.is_some();
        if let Some(last) = tail {
            syllables.push(last);
            ends.push(raw.len());
        }
        Some(Self {
            syllables,
            ends,
            tail: incomplete,
            pairs,
            ..Self::default()
        })
    }
}

impl PinyinEngine {
    pub(crate) fn lookup_full_detailed_with_request_id(
        &mut self,
        buffer: &str,
        request_id: u64,
    ) -> (Vec<RankedCandidate>, Option<String>) {
        let (mut rows, error) = self.lookup_routed(buffer, request_id);
        if self.mode_flags & (MODE_DOUBLE_PINYIN | double_pinyin::DECODED) == 0 {
            self.enforce_correction_policy(buffer.trim(), &mut rows);
        }
        // Page layout and explicit promotions take precedence over model scores.
        // Lift promoted rows to the score of the best row below them, only
        // after caching and feedback so model scores remain intact internally.
        let mut floor = f64::NEG_INFINITY;
        for row in rows.iter_mut().rev() {
            floor = floor.max(row.score);
            row.score = floor;
        }
        (rows, error)
    }

    fn lookup_routed(
        &mut self,
        buffer: &str,
        request_id: u64,
    ) -> (Vec<RankedCandidate>, Option<String>) {
        let flags = self.mode_flags;
        let raw = buffer.trim();
        if flags & MODE_DOUBLE_PINYIN == 0
            || raw.is_empty()
            || !raw
                .bytes()
                .all(|k| k.is_ascii_lowercase() || matches!(k, b';' | b'\'' | b' '))
        {
            return self.lookup_plain(buffer, request_id);
        }
        publish_latest_lookup_request_id(request_id);
        let config = crate::runtime_config::snapshot();
        let cfg = &config.double_pinyin;
        let direct = Route::exact(&cfg.layout, raw);
        let special = crate::custom_shortcuts::lookup_detailed(raw).is_some()
            || (flags & MODE_V_ASSIST != 0 && raw.starts_with("vv"))
            || (flags & MODE_DATE_AUTO_FORMAT != 0 && crate::v_mode::is_direct_input_shortcut(raw));
        let base = flags
            & !(MODE_DOUBLE_PINYIN
                | MODE_JIANPIN
                | MODE_MIXED_PINYIN
                | MODE_MIXED_PINYIN_AGGRESSIVE
                | MODE_ENGLISH_WORD_INPUT
                | MODE_U_MODE
                | MODE_V_ASSIST
                | MODE_DATE_AUTO_FORMAT);
        let mut results = Vec::new();
        let mut seen = HashSet::new();
        let mut feedback = cfg.scope.clone();
        for b in raw.bytes() {
            if b.is_ascii_lowercase() {
                feedback.push(b as char);
            } else if b == b';' {
                feedback.push('v');
                feedback.push('v');
            }
        }
        let mut routes = Vec::new();
        let complete = direct.as_ref().is_some_and(|r| !r.tail);
        if let Some(route) = direct.filter(|r| !r.tail || cfg.preview) {
            routes.push((route, false));
        }
        if cfg.free && (cfg.full || cfg.abbrev) {
            if let Some(route) = self.mixed_double_route(cfg, raw) {
                routes.push((route, false));
            }
        }
        if routes.is_empty()
            && !complete
            && cfg.correction
            && !lookup_request_superseded(request_id)
        {
            if let Some(route) = self.correct_double_route(cfg, raw) {
                routes.push((route, true));
            }
        }
        for (route, corrected) in routes {
            if lookup_request_superseded(request_id) {
                break;
            }
            let reading = route.syllables.join(" ");
            let mut last = 0;
            let widths: String = route
                .ends
                .iter()
                .map(|&end| {
                    let width = end - last;
                    last = end;
                    char::from_digit(width as u32, 10).unwrap_or('0')
                })
                .collect();
            self.mode_flags = base
                | DECODED
                | if route.mixed {
                    MODE_MIXED_PINYIN | MODE_JIANPIN
                } else {
                    0
                };
            let query = if route.mixed {
                route.syllables.concat()
            } else {
                reading.clone()
            };
            let (mut pool, _) = self.lookup_plain(&query, request_id);
            self.mode_flags = flags;
            pool.retain(|row| {
                row.phrase.chars().any(is_cjk_unified)
                    && row.meta.source != CandidateSource::Correction
            });
            if self.apply_selection_feedback(&compact_lookup_key(&feedback), &mut pool) {
                pool.sort_by(|a, b| {
                    b.meta
                        .pinned
                        .cmp(&a.meta.pinned)
                        .then_with(|| b.score.total_cmp(&a.score))
                });
            }
            let mut rows = Vec::new();
            for mut row in pool {
                if !seen.insert(row.phrase.clone()) {
                    continue;
                }
                let count = phrase_char_count(&row.phrase);
                let cut = if corrected {
                    raw.len()
                } else {
                    route
                        .ends
                        .get(count.saturating_sub(1))
                        .copied()
                        .unwrap_or(raw.len())
                };
                let meta = row.meta.display.get_or_insert_with(String::new);
                if corrected {
                    meta.push_str("\t纠错");
                }
                // Reuse the optional reading slot in the v6 protocol. The
                // bridge removes this tag before any correction processing.
                meta.push_str(&format!(
                    "\tdouble_reading=sp:{cut},{widths}:{feedback}:{reading}"
                ));
                rows.push(row);
            }
            if results.is_empty() {
                results = rows;
            } else {
                let more = rows.split_off(rows.len().min(2));
                results.splice(results.len().min(3)..results.len().min(3), rows);
                results.extend(more);
            }
        }
        let raw_compatible = !raw.contains(';') && (cfg.full || cfg.abbrev);
        let radical = flags & MODE_U_MODE != 0 && raw.starts_with('u') && !complete;
        if (special || raw_compatible || radical) && !lookup_request_superseded(request_id) {
            self.mode_flags = base
                | (flags & (MODE_DATE_AUTO_FORMAT | MODE_V_ASSIST))
                | if radical { MODE_U_MODE } else { 0 }
                | if cfg.abbrev { MODE_JIANPIN } else { 0 }
                | if cfg.free && cfg.abbrev && cfg.full {
                    MODE_MIXED_PINYIN
                } else {
                    0
                };
            let (mut more, _) = self.lookup_plain(raw, request_id);
            self.mode_flags = flags;
            more.retain(|row| {
                if !cfg.correction
                    && (row.meta.source == CandidateSource::Correction
                        || row.meta.match_kind == CandidateMatchKind::Correction)
                {
                    return false;
                }
                if row.phrase == raw && !results.is_empty() {
                    return false;
                }
                let abbrev = matches!(
                    row.meta.source,
                    CandidateSource::Abbrev | CandidateSource::Mixed
                ) || matches!(
                    row.meta.match_kind,
                    CandidateMatchKind::ShortAbbrev | CandidateMatchKind::MixedPrefix
                );
                let allowed = if matches!(
                    row.meta.source,
                    CandidateSource::Direct
                        | CandidateSource::Shortcut
                        | CandidateSource::UMode
                        | CandidateSource::DateTime
                ) {
                    true
                } else if abbrev {
                    cfg.abbrev
                } else {
                    cfg.full
                };
                allowed && seen.insert(row.phrase.clone())
            });
            let rest = more.split_off(more.len().min(if special { 3 } else { 2 }));
            let at = results.len().min(if special {
                1
            } else if cfg.free {
                2
            } else {
                4
            });
            results.splice(at..at, more);
            results.extend(rest);
        }
        if lookup_request_superseded(request_id) {
            return (Vec::new(), Some("lookup superseded".into()));
        }
        results.truncate(LOOKUP_FULL_MAX_CANDIDATES);
        (results, None)
    }

    fn double_frequency(&self, route: &Route) -> u64 {
        let key = route.syllables.concat();
        self.phrase_lexicon
            .as_ref()
            .and_then(|lex| {
                if route.mixed {
                    lex.lookup_mixed_hot(&key)
                } else {
                    lex.lookup_pinyin_hot(&key)
                }
            })
            .and_then(|rows| {
                rows.iter()
                    .take(6)
                    .filter(|r| phrase_char_count(&r.phrase) == route.syllables.len())
                    .map(|r| r.freq)
                    .max()
            })
            .unwrap_or_default()
    }

    // A small bounded beam avoids enumerating all interleavings. Keep actual
    // input offsets for continuation even when the expanded syllables differ.
    fn mixed_double_route(&self, cfg: &DoublePinyin, raw: &str) -> Option<Route> {
        if !(3..=32).contains(&raw.len()) || raw.contains([' ', '\'']) {
            return None;
        }
        let mut paths = vec![Vec::<Route>::new(); raw.len() + 1];
        paths[0].push(Route::default());
        for pos in 0..raw.len() {
            let mut current = std::mem::take(&mut paths[pos]);
            current.sort_by_key(|r| r.cost);
            current.truncate(8);
            for end in pos + 1..=(pos + 6).min(raw.len()) {
                let fragment = &raw[pos..end];
                let pair = if end == pos + 2 {
                    cfg.layout
                        .pair(raw.as_bytes()[pos], raw.as_bytes()[pos + 1])
                } else {
                    None
                };
                let full = cfg.full && self.syllables.contains(fragment);
                let initial =
                    cfg.abbrev && fragment.len() == 1 && "bpmfdtnlgkhjqxrzcswy".contains(fragment);
                for (py, cost) in [
                    (pair, 0),
                    (full.then_some(fragment), 1),
                    (initial.then_some(fragment), 3),
                ] {
                    let Some(py) = py else { continue };
                    if cost == 1 && pair == Some(py) {
                        continue;
                    }
                    for path in &current {
                        let mut next = path.clone();
                        next.cost += cost;
                        next.pairs += usize::from(cost == 0);
                        next.mixed |= cost == 3;
                        next.syllables.push(py.to_owned());
                        next.ends.push(end);
                        paths[end].push(next);
                    }
                }
            }
        }
        paths
            .pop()?
            .into_iter()
            .filter(|r| r.cost != 0 && r.pairs > 0)
            .max_by_key(|r| (self.double_frequency(r), std::cmp::Reverse(r.cost)))
    }

    // Try one edit only. Retain the best attested complete word and decode
    // once, rather than running the sentence decoder per keyboard neighbour.
    fn correct_double_route(&self, cfg: &DoublePinyin, raw: &str) -> Option<Route> {
        if !(4..=16).contains(&raw.len()) || raw.contains([' ', '\'']) {
            return None;
        }
        let mut best = None;
        let mut score = 0;
        let mut consider = |keys: &str| {
            let Some(r) = Route::exact(&cfg.layout, keys) else {
                return;
            };
            let freq = self.double_frequency(&r);
            if freq > score {
                score = freq;
                best = Some(r);
            }
        };
        let keys = raw.as_bytes();
        for i in 0..raw.len() {
            if raw.len() % 2 == 0 {
                if i + 1 < raw.len() {
                    let mut swapped = keys.to_vec();
                    swapped.swap(i, i + 1);
                    consider(std::str::from_utf8(&swapped).ok()?);
                }
                let (r, c) = ROWS
                    .iter()
                    .enumerate()
                    .find_map(|(r, row)| row.find(keys[i] as char).map(|c| (r, c)))?;
                for (y, row) in ROWS.iter().enumerate() {
                    if r.abs_diff(y) > 1 {
                        continue;
                    }
                    for (x, k) in row.chars().enumerate() {
                        if c.abs_diff(x) > 1 || k == keys[i] as char {
                            continue;
                        }
                        let mut edited = raw.to_owned();
                        edited.replace_range(i..i + 1, &k.to_string());
                        consider(&edited);
                    }
                }
            } else {
                let mut shorter = raw.to_owned();
                shorter.remove(i);
                consider(&shorter);
                for k in ROWS.iter().flat_map(|row| row.chars()) {
                    let mut longer = raw.to_owned();
                    longer.insert(i, k);
                    consider(&longer);
                }
            }
        }
        best
    }
}
