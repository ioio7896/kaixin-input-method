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
// Cache only complete pairs. Never cache candidates, context or a partial initial.
#[derive(Default)]
struct Prefix {
    scope: String,
    keys: String,
    route: Route,
}
impl Prefix {
    fn decode(&mut self, cfg: &DoublePinyin, raw: &str) -> Option<Route> {
        if raw.len() > 96 || raw.contains([' ', '\'']) {
            return Route::exact(&cfg.layout, raw);
        }
        if self.scope != cfg.scope {
            self.scope.clone_from(&cfg.scope);
            self.keys.clear();
        }
        let shared = self
            .keys
            .bytes()
            .zip(raw.bytes())
            .take_while(|(a, b)| a == b)
            .count()
            / 2;
        self.keys.truncate(shared * 2);
        self.route.syllables.truncate(shared);
        self.route.ends.truncate(shared);
        self.route.pairs = shared;
        for pair in raw.as_bytes()[shared * 2..].chunks_exact(2) {
            let py = cfg.layout.pair(pair[0], pair[1])?;
            self.keys.push(pair[0] as char);
            self.keys.push(pair[1] as char);
            self.route.syllables.push(py.to_owned());
            self.route.ends.push(self.keys.len());
            self.route.pairs += 1;
        }
        let mut r = self.route.clone();
        if raw.len() % 2 == 1 {
            r.tail = true;
            r.syllables
                .push(cfg.layout.initial(raw.as_bytes()[raw.len() - 1] as char)?);
            r.ends.push(raw.len());
        }
        Some(r)
    }
}
thread_local! {
    static PREFIX: std::cell::RefCell<Prefix> = Default::default();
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
        let direct = PREFIX.with(|p| p.borrow_mut().decode(cfg, raw));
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
        let strong = complete
            && routes
                .first()
                .is_some_and(|(r, _)| r.pairs == 1 || self.double_frequency(r) > 0);
        let feedback_key = compact_lookup_key(&feedback);
        self.expire_context();
        let recent = self.recent_text();
        let mut ranked = Vec::new();
        if !special
            && (cfg.free || !strong)
            && (cfg.full || cfg.abbrev)
            && !lookup_request_superseded(request_id)
        {
            for r in self.mixed_double_routes(cfg, raw) {
                if cfg.free || self.double_frequency(&r) > 0 {
                    routes.push((r, false));
                }
            }
        }
        if !special
            && !strong
            && (cfg.preview
                || raw.len().is_multiple_of(2)
                || routes.is_empty() && cfg.layout.split(raw).is_none())
            && cfg.correction
            && !lookup_request_superseded(request_id)
        {
            if let Some(route) = self.correct_double_route(cfg, raw, request_id) {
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
            if self.apply_selection_feedback(&feedback_key, &mut pool) {
                pool.sort_by(|a, b| {
                    b.meta
                        .pinned
                        .cmp(&a.meta.pinned)
                        .then_with(|| b.score.total_cmp(&a.score))
                });
            }
            // Compare complete sentence paths within this reading, keeping the
            // language model scale local to the same syllable count.
            let now = self.user_lexicon.current_clock();
            let mut reference = None;
            for (position, mut row) in pool.into_iter().enumerate() {
                let count = phrase_char_count(&row.phrase);
                let whole = count == route.syllables.len();
                if corrected && !whole {
                    continue;
                }
                let exact = route.cost == 0 && !corrected;
                // Fuse by rank because the underlying scorers use different scales.
                let base_rank = if corrected {
                    44
                } else if exact {
                    100
                } else {
                    78 - route.cost.min(16) as i32
                };
                let context = conversation::context_weight(&recent, &row.phrase).clamp(0., 4.);
                let sequence = if whole && (4..=24).contains(&count) && position < 6 && !corrected {
                    let score = self.rerank_sentence(&row.phrase, now);
                    (score - *reference.get_or_insert(score)).clamp(-8., 8.) as i32
                } else {
                    0
                };
                let priority =
                    base_rank + sequence + if whole { 18 } else { 0 } + (context * 3.) as i32
                        - (position as i32) * 7;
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
                ranked.push((priority, row));
            }
        }
        let raw_compatible = !raw.contains(';') && (cfg.full || cfg.abbrev);
        let radical = flags & MODE_U_MODE != 0 && raw.starts_with('u') && !complete;
        if (special
            || (raw_compatible
                && !(strong
                    && !cfg.free
                    && raw.len() >= 6
                    && ranked
                        .iter()
                        .any(|(_, r)| phrase_char_count(&r.phrase) * 2 == raw.len())))
            || radical)
            && !lookup_request_superseded(request_id)
        {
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
                if row.phrase == raw && !ranked.is_empty() {
                    return false;
                }
                let abbrev = matches!(
                    row.meta.source,
                    CandidateSource::Abbrev | CandidateSource::Mixed
                ) || matches!(
                    row.meta.match_kind,
                    CandidateMatchKind::ShortAbbrev | CandidateMatchKind::MixedPrefix
                );
                if matches!(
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
                }
            });
            for (pos, row) in more.into_iter().enumerate() {
                let weight = if matches!(
                    row.meta.source,
                    CandidateSource::Shortcut | CandidateSource::UMode | CandidateSource::DateTime
                ) {
                    106
                } else if row.meta.source == CandidateSource::Correction {
                    36
                } else if cfg.free {
                    82
                } else {
                    62
                };
                ranked.push((weight - 7 * pos as i32, row));
            }
        }
        ranked.sort_by(|(a, x), (b, y)| y.meta.pinned.cmp(&x.meta.pinned).then_with(|| b.cmp(a)));
        for (_, row) in ranked {
            if seen.insert(row.phrase.clone()) {
                results.push(row);
            }
            if results.len() == LOOKUP_FULL_MAX_CANDIDATES {
                break;
            }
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
    fn mixed_double_routes(&self, cfg: &DoublePinyin, raw: &str) -> Vec<Route> {
        if !(3..=48).contains(&raw.len()) || raw.contains([' ', '\'']) {
            return vec![];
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
                let initial = (cfg.abbrev && fragment.len() == 1)
                    .then(|| cfg.layout.initial(fragment.as_bytes()[0] as char))
                    .flatten()
                    .filter(|s| !matches!(s.as_str(), "a" | "o" | "e"));
                for (py, cost) in [
                    (pair, 0),
                    (full.then_some(fragment), 1),
                    (initial.as_deref(), 3),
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
        let mut finals = paths.pop().unwrap_or_default();
        finals.retain(|r| r.cost > 0 && r.pairs > 0);
        finals.sort_by_cached_key(|r| (std::cmp::Reverse(self.double_frequency(r)), r.cost));
        let mut distinct = HashSet::new();
        finals.retain(|r| distinct.insert((r.syllables.clone(), r.mixed)));
        finals.truncate(3);
        finals
    }

    // Try one edit only. Retain the best attested complete word and decode
    // once, rather than running the sentence decoder per keyboard neighbour.
    fn correct_double_route(
        &self,
        cfg: &DoublePinyin,
        raw: &str,
        request_id: u64,
    ) -> Option<Route> {
        if !(3..=24).contains(&raw.len()) || raw.contains([' ', '\'']) {
            return None;
        }
        let mut best = None;
        let mut score = 0;
        let lex = self.phrase_lexicon.as_ref()?;
        let mut reading = String::with_capacity(raw.len() * 3);
        let mut consider = |keys: &str| {
            reading.clear();
            for pair in keys.as_bytes().chunks_exact(2) {
                let Some(py) = cfg.layout.pair(pair[0], pair[1]) else {
                    return;
                };
                reading.push_str(py);
            }
            let Some(rows) = lex.lookup_pinyin_hot(&reading) else {
                return;
            };
            let freq = rows
                .iter()
                .take(6)
                .filter(|r| phrase_char_count(&r.phrase) == keys.len() / 2)
                .map(|r| r.freq)
                .max()
                .unwrap_or_default();
            if freq > score {
                score = freq;
                best = Route::exact(&cfg.layout, keys);
            }
        };
        let keys = raw.as_bytes();
        for i in 0..=raw.len() {
            if lookup_request_superseded(request_id) {
                return None;
            }
            if i == raw.len() && raw.len().is_multiple_of(2) {
                break;
            }
            if raw.len().is_multiple_of(2) {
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
                if i < raw.len() {
                    let mut shorter = raw.to_owned();
                    shorter.remove(i);
                    consider(&shorter);
                }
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

#[cfg(test)]
mod double_tests {
    use super::*;
    use crate::shuangpin::{template, SCHEMES};
    #[test]
    fn all_keyboards_round_trip_and_reuse_prefix() {
        let mut cache = Prefix::default();
        for &(name, _) in SCHEMES {
            let custom = template("xiaohe");
            let cfg = DoublePinyin::parse(&format!(
                "[input]\ndouble_pinyin_schema={name}\ndouble_pinyin_custom={custom}"
            ));
            let layout = Layout::new(name, &custom).unwrap();
            assert_eq!(cfg.layout.name, layout.name);
            for py in [
                "ni", "hao", "zhong", "chi", "shi", "ying", "guo", "an", "a", "er", "lv",
            ] {
                let code = layout.encode(py).unwrap();
                assert_eq!(
                    layout.pair(code.as_bytes()[0], code.as_bytes()[1]),
                    Some(py),
                    "{name} {py}"
                );
                let keys = format!("ni{code}");
                for raw in [
                    &keys[..3],
                    &keys,
                    &keys[..2],
                    &keys,
                    "ni'hao",
                    "ni;;",
                    "n",
                    ";",
                ] {
                    let actual = cache.decode(&cfg, raw);
                    let expected = Route::exact(&layout, raw);
                    let summary = |r: Route| (r.syllables, r.ends, r.tail, r.pairs);
                    assert_eq!(actual.map(summary), expected.map(summary), "{name} {raw}");
                }
            }
        }
    }

    #[test]
    fn special_initials_and_custom_conflicts() {
        for &(name, _) in SCHEMES {
            let layout = Layout::new(name, &template("xiaohe")).unwrap();
            for py in ["zh", "ch", "sh"] {
                assert_eq!(layout.initial(layout.parts[py]).as_deref(), Some(py));
            }
        }
        let spec = template("xiaohe").replace("zh=v", "zh=i");
        assert!(Layout::new("custom", &spec).is_err());
    }

    #[test]
    fn correct_valid_pair_and_missing_final_and_parse_retroflex() {
        let cfg =
            DoublePinyin::parse("[input]\ndouble_pinyin_schema=xiaohe\ndouble_pinyin_mode=free");
        let mut engine = PinyinEngine::with_phrase_dir(None);
        let mut lexicon = AbbrevLexicon::default();
        assert!(lexicon.insert_parsed_with_layer(
            ThuoclEntry {
                phrase: "你好".into(),
                code: Some("ni hao".into()),
                freq: 8000,
                pronunciation_kind: Default::default()
            },
            LexiconLayer::Base
        ));
        engine.phrase_lexicon = Some(Arc::new(lexicon));
        assert!(Route::exact(&cfg.layout, "nihx").is_some());
        for raw in ["nihx", "nih", "nihcc", "nich"] {
            let r = engine
                .correct_double_route(&cfg, raw, 0)
                .unwrap_or_else(|| panic!("{raw}"));
            assert_eq!(r.syllables, ["ni", "hao"]);
        }
        for (key, py) in [("v", "zh"), ("i", "ch"), ("u", "sh")] {
            let routes = engine.mixed_double_routes(&cfg, &format!("{key}hc"));
            assert!(routes
                .iter()
                .any(|r| r.syllables == [py, "hao"] && r.ends == [1, 3]));
        }
    }
}
