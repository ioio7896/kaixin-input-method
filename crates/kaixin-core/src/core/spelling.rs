use super::*;

struct SpellingMatch {
    phrase: String,
    target: String,
    freq: u64,
    kind: &'static str,
}

impl PinyinEngine {
    pub(super) fn correction_settings(&self) -> CorrectionPrefs {
        self.trial_correction
            .unwrap_or_else(crate::correction_prefs::get_correction_prefs)
    }

    /// Settings uses a dedicated decoder without a user dictionary or commit operations.
    pub fn correction_trial(dir: &std::path::Path) -> Result<Self, String> {
        let mut engine = Self::with_hot_phrase_dir(Some(dir));
        if engine.phrase_lexicon.is_none() {
            return Err("无法加载拼音词库".into());
        }
        engine.clear_user_lexicon_for_eval();
        engine.trial_correction = Some(CorrectionPrefs::default());
        engine.mode_flags &= !(MODE_V_ASSIST | MODE_U_MODE);
        Ok(engine)
    }

    pub fn trial_lookup(
        &mut self,
        raw: &str,
        prefs: CorrectionPrefs,
    ) -> Result<Vec<(String, f64, CandidateMeta)>, String> {
        if self.trial_correction.is_none() {
            return Err("仅限试输入引擎".into());
        }
        if self.trial_correction != Some(prefs) {
            self.trial_correction = Some(prefs);
            self.clear_lookup_caches();
            self.last_lookup = None;
        }
        let (rows, error) = self.lookup_full_explain(raw);
        if let Some(error) = error.filter(|_| rows.is_empty()) {
            return Err(error);
        }
        Ok(rows)
    }

    pub(super) fn enforce_correction_policy(&self, raw: &str, rows: &mut Vec<RankedCandidate>) {
        let prefs = self.correction_settings();
        let is_typo = |row: &RankedCandidate| correction_style_kind(&row.meta).is_some();
        if !rows.iter().any(is_typo) {
            return;
        }
        let code = raw
            .bytes()
            .any(|ch| !ch.is_ascii_alphabetic() && !matches!(ch, b'\'' | b' '));
        if !prefs.enabled
            || (prefs.protect_english
                && (code
                    || looks_like_camel_or_code_case(raw)
                    || crate::english_words::contains_lowercase(&raw.to_ascii_lowercase())))
        {
            rows.retain(|row| !is_typo(row));
        } else if !prefs.allow_first && rows.first().is_some_and(is_typo) {
            if let Some(i) = rows.iter().position(|row| !is_typo(row)) {
                rows[..=i].rotate_right(1);
            } else {
                rows.insert(
                    0,
                    RankedCandidate {
                        phrase: raw.into(),
                        score: rows[0].score,
                        meta: CandidateMeta::legacy(ASCII_DIRECT_META),
                    },
                );
                rows.truncate(LOOKUP_FULL_MAX_CANDIDATES);
            }
        }
    }

    // Only fold a complete pinyin reading. Keep identifiers, English words,
    // explicit shortcuts and incomplete spellings in the original case.
    pub(super) fn fold_pinyin_case(&self, raw: &str) -> Option<String> {
        if self.mode_flags & (MODE_DOUBLE_PINYIN | double_pinyin::DECODED) != 0
            || !raw.bytes().any(|b| b.is_ascii_uppercase())
            || !raw.bytes().all(|b| b.is_ascii_alphabetic())
        {
            return None;
        }
        let lower = raw.to_ascii_lowercase();
        let (parts, tail) =
            split_syllables_with_tail_mode(&lower, &self.syllables, ParseOptions::default())
                .ok()?;
        if tail.is_some()
            || parts.is_empty()
            || parts.concat() != lower
            || (looks_like_camel_or_code_case(raw)
                && crate::english_words::contains_lowercase(&lower))
        {
            return None;
        }
        Some(lower)
    }

    // The general typo search can be skipped when an accidental syllable
    // split fills the first page. Check a bounded set of whole-word keys here
    // so first batches, completed queries and cached pages agree.
    pub(super) fn promote_keyboard_correction(
        &self,
        raw: &str,
        key: &str,
        ranked: &mut Vec<RankedCandidate>,
        prefs: CorrectionPrefs,
    ) {
        if !prefs.enabled
            || prefs.level == CorrectionLevel::Light
            || self.mode_flags & (MODE_DOUBLE_PINYIN | double_pinyin::DECODED) != 0
            || raw != key
            || !(4..=LONG_INPUT_COMPACT_CHAR_LIMIT).contains(&key.len())
            || !key.bytes().all(|b| b.is_ascii_lowercase())
            || self.syllables.contains(key)
            || key.starts_with("vv")
            || self.user_lexicon.lookup_input(key).is_some()
            || (prefs.remember && self.user_lexicon.lookup_correction_pairs(key).is_some())
            || self.has_selection_feedback_for_reading(key)
        {
            return;
        }
        let Some(lex) = self.phrase_lexicon.as_deref() else {
            return;
        };
        if lex.lookup_pinyin_hot(key).is_some()
            || lex.lookup_literal_code(key).is_some()
            || (self.jianpin_enabled() && lex.lookup_hot(key).is_some())
            || (self.mixed_pinyin_enabled() && lex.lookup_mixed_hot(key).is_some())
            || ranked.first().is_some_and(|row| {
                candidate_has_user_priority(row)
                    || matches!(
                        row.meta.source,
                        CandidateSource::Direct
                            | CandidateSource::Shortcut
                            | CandidateSource::DateTime
                            | CandidateSource::UMode
                    )
            })
            || ranked.iter().any(|row| {
                row.meta
                    .display_text()
                    .is_some_and(|text| text.contains("cold_exact=1"))
            })
            || (prefs.protect_english && crate::english_words::contains_lowercase(key))
        {
            return;
        }
        let Some(SpellingMatch {
            phrase,
            target,
            kind,
            ..
        }) = self.best_keyboard_match(lex, key, prefs.level)
        else {
            return;
        };
        let layer = lex.phrase_layer(&phrase);
        let display = if self.mode_flags & MODE_TRADITIONAL_OUTPUT != 0 {
            crate::traditional::to_traditional(&phrase)
        } else {
            phrase
        };
        if let Some(index) = ranked.iter().position(|row| row.phrase == display) {
            if candidate_has_user_priority(&ranked[index])
                || (index == 0 && kind == "missing_letter")
            {
                return;
            }
            ranked.remove(index);
        }
        let label = format!("{TYPO_CANDIDATE_META}: {key}->{target}\ttypo=1\tcorrection={kind}\tcorrected_reading={target}");
        let meta = CandidateMeta::correction(CandidateSource::Correction, label, Some(target))
            .with_source_layer(layer);
        ranked.insert(
            0,
            RankedCandidate {
                phrase: display,
                score: ranked
                    .first()
                    .map_or(PHRASE_EXACT_PINYIN_BONUS, |row| row.score + 1.0),
                meta,
            },
        );
    }

    fn best_keyboard_match(
        &self,
        lex: &AbbrevLexicon,
        key: &str,
        level: CorrectionLevel,
    ) -> Option<SpellingMatch> {
        let strong = level == CorrectionLevel::Strong;
        let mut bytes = key.as_bytes().to_vec();
        let mut best: Option<SpellingMatch> = None;
        // Probe only the in-memory whole-word index. Do not scan or load
        // optional dictionaries while the user is typing.
        let probe = |bytes: &[u8], kind, threshold, best: &mut Option<SpellingMatch>| {
            let Ok(reading) = std::str::from_utf8(bytes) else {
                return;
            };
            let Some(entries) = lex.lookup_pinyin_hot(reading) else {
                return;
            };
            for entry in entries.iter().take(4) {
                if entry.freq >= threshold
                    && best.as_ref().is_none_or(|hit| entry.freq > hit.freq)
                    && phrase_char_count(&entry.phrase) >= 2
                    && entry.phrase.chars().all(is_cjk_unified)
                    && !self.user_lexicon.phrase_is_blocked(&entry.phrase)
                {
                    *best = Some(SpellingMatch {
                        phrase: entry.phrase.clone(),
                        target: reading.to_owned(),
                        freq: entry.freq,
                        kind,
                    });
                }
            }
        };
        let min_freq = if strong { 6500 } else { 8500 };
        for i in 0..bytes.len() - 1 {
            if bytes[i] != bytes[i + 1] {
                bytes.swap(i, i + 1);
                probe(&bytes, "transpose", min_freq, &mut best);
                bytes.swap(i, i + 1);
            }
        }
        if best.is_some() || !strong {
            return best;
        }

        // A missing final vowel or nasal can leave a valid but unintended
        // split. Require a common word and keep a stronger exact match above it.
        for ending in b"aeioungvr" {
            bytes.push(*ending);
            probe(&bytes, "missing_letter", 8000, &mut best);
            bytes.pop();
        }
        if best.is_some() || !(7..=12).contains(&bytes.len()) {
            return best;
        }
        // Two disjoint transpositions: at most 45 probes for a 12-byte key.
        for i in 0..bytes.len() - 3 {
            if bytes[i] == bytes[i + 1] {
                continue;
            }
            bytes.swap(i, i + 1);
            for j in i + 2..bytes.len() - 1 {
                if bytes[j] != bytes[j + 1] {
                    bytes.swap(j, j + 1);
                    probe(&bytes, "transpose", 8000, &mut best);
                    bytes.swap(j, j + 1);
                }
            }
            bytes.swap(i, i + 1);
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine() -> PinyinEngine {
        let mut engine = PinyinEngine::with_phrase_dir(None);
        engine.clear_user_lexicon_for_eval();
        let mut lex = AbbrevLexicon::default();
        for (word, code, freq) in [
            ("晚上", "wan shang", 9600),
            ("家庭", "jia ting", 9300),
            ("现实", "xian shi", 9100),
            ("显示", "xian shi", 8800),
            ("想念", "xiang nian", 9000),
            ("香年", "xiang nian", 3000),
            ("晚膳", "wan shan", 7800),
        ] {
            assert!(lex.insert_parsed_with_layer(
                ThuoclEntry {
                    phrase: word.into(),
                    code: Some(code.into()),
                    freq,
                    pronunciation_kind: Default::default(),
                },
                LexiconLayer::Base
            ));
        }
        engine.phrase_lexicon = Some(Arc::new(lex));
        engine
    }

    #[test]
    fn correction_survives_first_batch_cache_and_backspace() {
        let mut engine = engine();
        for (raw, word, target) in [
            ("wanshagn", "晚上", "wanshang"),
            ("jiatign", "家庭", "jiating"),
            ("wanshagn", "晚上", "wanshang"),
            ("xiangnia", "想念", "xiangnian"),
            ("xinashi", "现实", "xianshi"),
        ] {
            for request_id in [u64::MAX, 0, 0] {
                let (rows, _) = engine.lookup_full_detailed_with_request_id(raw, request_id);
                let top = &rows[0];
                assert_eq!(top.phrase, word, "{raw}");
                assert_eq!(top.meta.correction_target.as_deref(), Some(target), "{raw}");
                assert_eq!(top.meta.source, CandidateSource::Correction);
                assert_eq!(rows.iter().filter(|row| row.phrase == word).count(), 1);
                assert!(rows.windows(2).all(|p| p[0].score >= p[1].score));
            }
            let shorter = &raw[..raw.len() - 1];
            engine.lookup_full(shorter);
            assert_eq!(engine.lookup_full(raw).0[0].0, word);
        }
    }

    #[test]
    fn only_strong_correction_tries_two_swaps_or_a_missing_ending() {
        let engine = engine();
        let lex = engine.phrase_lexicon.as_deref().unwrap();
        let medium = |key| engine.best_keyboard_match(lex, key, CorrectionLevel::Medium);
        assert_eq!(medium("wanshagn").unwrap().target, "wanshang");
        for (key, target) in [("wnashagn", "wanshang"), ("xiangnia", "xiangnian")] {
            assert!(medium(key).is_none());
            let hit = engine.best_keyboard_match(lex, key, CorrectionLevel::Strong);
            assert_eq!(hit.unwrap().target, target);
        }
    }

    #[test]
    fn corrections_respect_preferences_exact_matches_and_personal_choices() {
        let mut engine = engine();
        let key = "wanshagn";
        let mut rows = Vec::new();
        for prefs in [
            CorrectionPrefs {
                enabled: false,
                level: CorrectionLevel::Strong,
                ..Default::default()
            },
            CorrectionPrefs {
                enabled: true,
                level: CorrectionLevel::Light,
                ..Default::default()
            },
        ] {
            engine.promote_keyboard_correction(key, key, &mut rows, prefs);
            assert!(rows.is_empty());
        }
        for input in ["wanshan", "wan'shagn", "wanShagn", "wan_shagn"] {
            engine.promote_keyboard_correction(
                input,
                &compact_lookup_key(input),
                &mut rows,
                CorrectionPrefs::default(),
            );
            assert!(rows.is_empty(), "{input}");
        }
        engine.set_candidate_pin(key, "自选", true).unwrap();
        engine.promote_keyboard_correction(key, key, &mut rows, CorrectionPrefs::default());
        assert!(rows.is_empty());
        engine.clear_user_lexicon_for_eval();
        engine.block_user_phrase("晚上").unwrap();
        engine.promote_keyboard_correction(key, key, &mut rows, CorrectionPrefs::default());
        assert!(rows.is_empty());
    }

    #[test]
    fn changing_trial_mode_does_not_reuse_previous_results() {
        let mut e = engine();
        let mut prefs = CorrectionPrefs::default();
        e.trial_correction = Some(prefs);
        for (enabled, first) in [(true, true), (true, false), (false, true), (true, true)] {
            prefs.enabled = enabled;
            prefs.allow_first = first;
            let rows = e.trial_lookup("wanshagn", prefs).unwrap();
            assert_eq!(
                rows.first()
                    .is_some_and(|x| correction_style_kind(&x.2).is_some()),
                enabled && first
            );
            assert_eq!(
                rows.iter()
                    .any(|x| x.0 == "晚上" && x.2.correction_target.is_some()),
                enabled
            );
        }
        prefs.remember = false;
        e.trial_correction = Some(prefs);
        e.learn_correction("wanshagn", "wanshang").unwrap();
        assert!(e.user_lexicon.lookup_correction_pairs("wanshagn").is_none());
    }

    #[test]
    fn case_folding_preserves_identifiers_and_shortcuts() {
        let mut engine = engine();
        assert_eq!(engine.input_intent("JiaTing"), InputIntent::FullPinyin);
        assert_eq!(
            engine.lookup_full("JiaTing").0,
            engine.lookup_full("jiating").0
        );
        for key in [
            "getUserId",
            "My_HTTP",
            "foo.bar",
            "F12",
            "https://Example.org",
        ] {
            assert!(engine.fold_pinyin_case(key).is_none(), "{key}");
        }
    }
}
