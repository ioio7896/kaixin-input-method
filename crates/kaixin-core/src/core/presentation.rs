use super::*;

// Cached and learned candidates can outlive a dictionary update.
static REVIEWED_MISSPELLINGS: std::sync::LazyLock<HashSet<String>> =
    std::sync::LazyLock::new(|| {
        #[derive(serde::Deserialize)]
        struct Policy {
            spelling_corrections: Vec<Correction>,
        }
        #[derive(serde::Deserialize)]
        struct Correction {
            phrase: String,
        }
        let policy: Policy =
            serde_json::from_str(include_str!("../../../../shared/lexicon_quality.json"))
                .expect("invalid spelling correction policy");
        policy
            .spelling_corrections
            .into_iter()
            .map(|r| r.phrase)
            .collect()
    });

const UNSUPPORTED_SHORT_COMBINATION_PENALTY: f64 = 180.0;
const FOUR_CHAR_ABBREV_PAGE_MIN_FREQ: u64 = MAX_LEXICON_FREQ * 40 / 100;

// Move rows without cloning their strings. Leave fixed slots untouched.
fn stable_partition_positions(
    rows: &mut [RankedCandidate],
    positions: &[usize],
    tail: impl Fn(&RankedCandidate) -> bool,
) {
    let mut order = Vec::with_capacity(positions.len());
    let mut back = Vec::new();
    for (i, &pos) in positions.iter().enumerate() {
        if tail(&rows[pos]) {
            back.push(i)
        } else {
            order.push(i)
        }
    }
    order.extend(back);
    for start in 0..order.len() {
        let mut current = start;
        loop {
            let from = std::mem::replace(&mut order[current], current);
            if from == start {
                break;
            }
            rows.swap(positions[current], positions[from]);
            current = from;
        }
    }
}

impl PinyinEngine {
    // Decoder output is useful for composing new text, but matching three to
    // five syllables alone is not evidence that the result is a whole word.
    // A real lexicon hit or deliberate user learning is stronger evidence.
    pub(super) fn short_combination_penalty(&self, phrase: &str, meta: &CandidateMeta) -> f64 {
        if self.is_unsupported_short_combination(phrase, meta) {
            UNSUPPORTED_SHORT_COMBINATION_PENALTY
        } else {
            0.0
        }
    }

    fn is_unsupported_short_combination(&self, phrase: &str, meta: &CandidateMeta) -> bool {
        if !(3..=5).contains(&phrase_char_count(phrase))
            || !phrase.chars().all(is_cjk_unified)
            || meta.pinned
            || meta.user_signal
            || correction_style_kind(meta).is_some()
            || !matches!(
                meta.source,
                CandidateSource::System
                    | CandidateSource::Pinyin
                    | CandidateSource::Abbrev
                    | CandidateSource::Mixed
            )
            // The source layer also survives conversion to traditional output.
            || matches!(
                meta.source_layer,
                LexiconLayer::Core | LexiconLayer::Base | LexiconLayer::Ext | LexiconLayer::Large
            )
            || self.user_lexicon.phrase_signal(phrase).freq > 0
        {
            return false;
        }
        self.phrase_lexicon
            .as_deref()
            .is_some_and(|lexicon| lexicon.phrase_frequency(phrase) == 0)
    }

    fn demote_unsupported_short_combinations(&self, ranked: &mut [RankedCandidate]) {
        let positions = ranked
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                !candidate_has_user_priority(item)
                    && correction_style_kind(&item.meta).is_none()
                    && matches!(
                        item.meta.source,
                        CandidateSource::System
                            | CandidateSource::Pinyin
                            | CandidateSource::Abbrev
                            | CandidateSource::Mixed
                    )
            })
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        // When there is no known whole word to prefer, retain the normal
        // composition layout. Keep all user, shortcut and correction slots.
        if !positions.iter().any(|&index| {
            let item = &ranked[index];
            (2..=5).contains(&phrase_char_count(&item.phrase))
                && !self.is_unsupported_short_combination(&item.phrase, &item.meta)
        }) {
            return;
        }
        stable_partition_positions(ranked, &positions, |item| {
            self.is_unsupported_short_combination(&item.phrase, &item.meta)
        });
    }

    fn prefer_complete_two_syllable_words(&self, key: &str, ranked: &mut [RankedCandidate]) {
        let traditional = self.mode_flags & MODE_TRADITIONAL_OUTPUT != 0;
        let exact = self
            .exact_full_pinyin_phrases(key, 2)
            .into_iter()
            .map(|phrase| {
                if traditional {
                    crate::traditional::to_traditional(&phrase)
                } else {
                    phrase
                }
            })
            .collect::<HashSet<_>>();
        if exact.is_empty() {
            return;
        }
        // Keep explicit pins, shortcuts and single-character layout slots.
        // Ordinary learning may rank words within a match class, but must not
        // make a three-syllable expansion beat a complete two-syllable word.
        let positions = ranked
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                !item.meta.pinned
                    && matches!(
                        item.meta.source,
                        CandidateSource::System
                            | CandidateSource::Pinyin
                            | CandidateSource::Abbrev
                            | CandidateSource::Mixed
                            | CandidateSource::User
                            | CandidateSource::Correction
                    )
                    && (exact.contains(&item.phrase) || phrase_char_count(&item.phrase) > 2)
            })
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        stable_partition_positions(ranked, &positions, |item| !exact.contains(&item.phrase));
    }

    // This is the only presentation exit for live and cached lookup routes.
    pub(super) fn finalize_candidate_presentation(
        &self,
        raw: &str,
        key: &str,
        ranked: &mut Vec<RankedCandidate>,
    ) {
        let frequency_context = self.strict_lexicon_frequency_order_context(raw, key);
        self.finalize_stable_word_candidates(raw, key, ranked, frequency_context);
        if let Some((intent, _)) = frequency_context {
            prefer_short_abbrev_words_over_five_char_predictions(ranked, intent, key.len());
            demote_cold_non_full_lexicon_candidates(ranked, intent, self.phrase_lexicon.as_deref());
        }
        let phrases = self
            .user_lexicon
            .lookup_input(key)
            .map(|entries| {
                entries
                    .iter()
                    .map(|entry| entry.phrase.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        promote_exact_user_hotwords_front(
            ranked,
            &phrases,
            None,
            user_hotword_prefs::get_user_hotword_prefs().front_limit,
        );
        // Density, stability and cache replay may promote a decoded combination
        // after scoring. Reapply the preference once at the shared exit without
        // subtracting scores again or discarding new phrases.
        self.demote_unsupported_short_combinations(ranked);
        // An old learned entry or a prebaked lexicon can retain readings that
        // have since been excluded. Apply the same guard to live and cached
        // results, after all user/stable-word promotions.
        ranked.retain(|candidate| {
            let mut chars = candidate.phrase.chars();
            match (chars.next(), chars.next()) {
                (Some(ch), None) => !crate::dict::is_excluded_reading(ch, key),
                _ => true,
            }
        });
        // Reapply after density, stable-word and learned-word promotions, on
        // both live and cached routes. Explicit three-syllable splits stay intact.
        if frequency_context == Some((InputIntent::FullPinyin, 2)) {
            self.prefer_complete_two_syllable_words(key, ranked);
        }
        self.shape_conversation(raw, key, frequency_context, ranked);
        self.keep_one_exact_code_visible(raw, key, frequency_context, ranked);
        self.promote_keyboard_correction(raw, key, ranked, self.correction_settings());
        ranked.retain(|row| {
            matches!(
                row.meta.source,
                CandidateSource::Shortcut | CandidateSource::Direct
            ) || !REVIEWED_MISSPELLINGS.contains(row.phrase.as_str())
        });
        self.prefer_supported_words(raw, key, ranked);
        ranked.truncate(LOOKUP_FULL_MAX_CANDIDATES);
    }

    // Only suppress free combinations when the actual input has a credible
    // whole-word interpretation. Never filter learned words or explicit codes.
    fn prefer_supported_words(&self, raw: &str, key: &str, ranked: &mut Vec<RankedCandidate>) {
        let Some(lex) = self.phrase_lexicon.as_deref() else {
            return;
        };
        if raw != key
            || key.len() < 2
            || !key.bytes().all(|b| b.is_ascii_lowercase())
            || !lex.has_phrase_id_index()
        {
            return;
        }
        let traditional = self.mode_flags & MODE_TRADITIONAL_OUTPUT != 0;
        let display = |word: &str| {
            if traditional {
                crate::traditional::to_traditional(word)
            } else {
                word.to_owned()
            }
        };
        let allowed = |e: &ThuoclEntry| {
            !self.user_lexicon.phrase_is_blocked(&e.phrase)
                && !self.user_lexicon.phrase_is_blocked(&display(&e.phrase))
                && !REVIEWED_MISSPELLINGS.contains(e.phrase.as_str())
        };
        let ordinary = |row: &RankedCandidate| {
            !candidate_has_user_priority(row)
                && matches!(
                    row.meta.source,
                    CandidateSource::System
                        | CandidateSource::Pinyin
                        | CandidateSource::Mixed
                        | CandidateSource::Abbrev
                )
        };
        let single = is_exact_complete_single_syllable_input(raw, key, self.syllables.as_ref());
        let supported = |row: &RankedCandidate| {
            matches!(
                row.meta.source_layer,
                LexiconLayer::Core | LexiconLayer::Base | LexiconLayer::Ext | LexiconLayer::Large
            ) || lex.phrase_frequency(&row.phrase) > 0
        };
        let known_head = ranked.first().is_some_and(|row| {
            !ordinary(row) || (supported(row) && phrase_char_count(&row.phrase) > 1)
        });
        let mut reserve = |entry: &ThuoclEntry, tag: &str, start: usize| {
            let word = display(&entry.phrase);
            let existing = ranked.iter().position(|row| row.phrase == word);
            let slot = ranked
                .iter()
                .enumerate()
                .skip(start)
                .find(|(_, row)| ordinary(row))
                .map_or(ranked.len(), |(i, _)| i);
            if existing.is_some_and(|i| i <= slot || !ordinary(&ranked[i])) {
                return;
            }
            let row = existing.map_or_else(
                || RankedCandidate {
                    phrase: word,
                    score: (entry.freq as f64 + 1.0).ln(),
                    meta: CandidateMeta::legacy(tag)
                        .with_source_layer(lex.phrase_layer(&entry.phrase)),
                },
                |i| ranked.remove(i),
            );
            ranked.insert(slot, row);
            // Initial-only input should not evict another whole word just to
            // keep a fallback character among the first nine choices.
            if tag == ABBREV_CANDIDATE_META
                && !single
                && ranked.len() > 9
                && slot < 9
                && phrase_char_count(&ranked[9].phrase) > 1
                && ordinary(&ranked[9])
            {
                if let Some(i) = (slot + 1..9)
                    .find(|&i| ordinary(&ranked[i]) && phrase_char_count(&ranked[i].phrase) == 1)
                {
                    let fallback = ranked.remove(i);
                    ranked.insert(9, fallback);
                }
            }
        };
        if self.mode_flags & MODE_JIANPIN != 0
            && key.len() <= 4
            && (single || !key.bytes().any(|b| b"aeiouv".contains(&b)))
        {
            if let Some(entries) = lex.lookup(key) {
                if let Some(entry) = entries
                    .iter()
                    .filter(|e| {
                        phrase_char_count(&e.phrase) == key.len()
                            && if single {
                                e.freq >= 8000
                                    && matches!(
                                        lex.phrase_layer(&e.phrase),
                                        LexiconLayer::Base | LexiconLayer::Core
                                    )
                            } else {
                                lex.phrase_layer(&e.phrase) == LexiconLayer::Core
                            }
                            && allowed(e)
                    })
                    .max_by_key(|e| e.freq)
                {
                    reserve(entry, ABBREV_CANDIDATE_META, 4);
                }
            }
        }
        // A mixed or abbreviated dictionary hit can also be followed by
        // decoder fragments even when there is no literal full-pinyin key.
        let can_complete = !single && key.len() >= 4;
        let exact = if can_complete {
            lex.lookup_pinyin_hot(key)
        } else {
            None
        };
        let exact_word = exact
            .iter()
            .flat_map(|v| v.iter())
            .find(|e| phrase_char_count(&e.phrase) >= 2 && allowed(e));
        let near = if can_complete && self.mode_flags & MODE_MIXED_PINYIN != 0 {
            Some(lex.nearby_completions(key))
        } else {
            None
        };
        let completions = near
            .iter()
            .flat_map(|v| v.iter())
            // Completing a final syllable is different from predicting
            // another word after a complete reading (fangzhi -> fangzhipin).
            .filter(|e| {
                exact_word.is_none_or(|hit| {
                    phrase_char_count(&e.phrase) <= phrase_char_count(&hit.phrase)
                }) && allowed(e)
            })
            .take(4)
            .collect::<Vec<_>>();
        if let Some(entry) = exact_word {
            if !known_head {
                reserve(entry, PINYIN_CANDIDATE_META, 0);
            }
        }
        let start = if exact_word.is_some() || known_head {
            3
        } else {
            0
        };
        for (i, e) in completions.iter().enumerate() {
            reserve(e, MIXED_HIGH_CANDIDATE_META, start + i);
        }
        if exact_word.is_none()
            && completions.is_empty()
            && !ranked.first().is_some_and(|r| {
                matches!(
                    r.meta.source,
                    CandidateSource::Abbrev
                        | CandidateSource::Mixed
                        | CandidateSource::Pinyin
                        | CandidateSource::Correction
                ) && supported(r)
                    && phrase_char_count(&r.phrase) >= 2
            })
        {
            return;
        }
        // A bad segmentation can produce more characters than the intended
        // word (e.g. splitting "zhuang" into "zhu ang"). Include those rows.
        ranked.retain(|row| {
            phrase_char_count(&row.phrase) < 2
                || candidate_has_user_priority(row)
                // A correction label alone isn't evidence of a whole word.
                // Keep explicit user mappings, but not a second decoded guess.
                || (!ordinary(row) && row.meta.source != CandidateSource::Correction)
                || supported(row)
                || !row.phrase.chars().all(is_cjk_unified)
                || self.user_lexicon.phrase_signal(&row.phrase).freq > 0
        });
    }

    fn keep_one_exact_code_visible(
        &self,
        raw: &str,
        key: &str,
        context: Option<(InputIntent, usize)>,
        ranked: &mut Vec<RankedCandidate>,
    ) {
        let Some(lexicon) = &self.phrase_lexicon else {
            return;
        };
        let traditional = self.mode_flags & MODE_TRADITIONAL_OUTPUT != 0;
        let display = |phrase: &str| {
            if traditional {
                crate::traditional::to_traditional(phrase)
            } else {
                phrase.to_owned()
            }
        };
        let allowed = |entry: &&ThuoclEntry| !self.user_lexicon.phrase_is_blocked(&entry.phrase);
        let mut meta = MIXED_HIGH_CANDIDATE_META;
        let entries = lexicon.lookup_literal_code(raw);
        let abbrev_entries;
        let entry = if let Some(entry) = entries
            .as_ref()
            .and_then(|entries| entries.iter().find(allowed))
        {
            entry
        } else {
            if context != Some((InputIntent::ShortAbbrev, 4))
                || !is_pure_short_abbrev_initial_input(raw, key)
            {
                return;
            }
            let Some(entries) = lexicon.lookup_hot(key) else {
                return;
            };
            abbrev_entries = entries;
            let page_size =
                candidate_prefs::get_effective_candidate_page_size().clamp(3, TSF_PAGE_SIZE);
            let exact = abbrev_entries
                .iter()
                .filter(|entry| phrase_char_count(&entry.phrase) == 4);
            if exact.clone().any(|entry| {
                let phrase = display(&entry.phrase);
                ranked
                    .iter()
                    .take(page_size)
                    .any(|item| item.phrase == phrase)
            }) {
                return;
            }
            let Some(entry) = exact
                .filter(|entry| {
                    matches!(lexicon.phrase_layer(&entry.phrase), LexiconLayer::Ext)
                        && entry.freq >= FOUR_CHAR_ABBREV_PAGE_MIN_FREQ
                })
                .find(allowed)
            else {
                return;
            };
            meta = ABBREV_CANDIDATE_META;
            entry
        };
        let phrase = display(&entry.phrase);
        if self.user_lexicon.phrase_is_blocked(&phrase) {
            return;
        }
        let page_size =
            candidate_prefs::get_effective_candidate_page_size().clamp(3, TSF_PAGE_SIZE);
        let existing = ranked.iter().position(|item| item.phrase == phrase);
        if existing.is_some_and(|index| index < page_size) {
            return;
        }
        // Leave the first choices and all explicit user/shortcut slots alone.
        // Only the last ordinary first-page slot is reserved for the exact hit.
        let slot = if ranked.len() < page_size {
            ranked.len()
        } else if let Some(slot) = ranked.iter().take(page_size).rposition(|item| {
            !candidate_has_user_priority(item)
                && !matches!(
                    item.meta.source,
                    CandidateSource::Shortcut
                        | CandidateSource::Direct
                        | CandidateSource::DateTime
                        | CandidateSource::UMode
                )
        }) {
            slot
        } else {
            return;
        };
        let candidate = existing.map_or_else(
            || RankedCandidate {
                phrase,
                score: (entry.freq as f64 + 1.0).ln(),
                meta: CandidateMeta::legacy(meta)
                    .with_source_layer(lexicon.phrase_layer(&entry.phrase)),
            },
            |index| ranked.remove(index),
        );
        ranked.insert(slot, candidate);
    }
}

// Late density/stability promotions can undo the score penalty. Reorder only
// abbreviation/mixed word slots, preserving singles, shortcuts and user intent.
// Stable ordering also makes repeated cached presentation idempotent.
fn prefer_short_abbrev_words_over_five_char_predictions(
    ranked: &mut [RankedCandidate],
    intent: InputIntent,
    input_chars: usize,
) {
    if !matches!(intent, InputIntent::ShortAbbrev | InputIntent::MixedPrefix)
        || !(2..=4).contains(&input_chars)
    {
        return;
    }
    let positions = ranked
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            !candidate_has_user_priority(item)
                && matches!(
                    item.meta.source,
                    CandidateSource::Abbrev | CandidateSource::Mixed
                )
                && correction_style_kind(&item.meta).is_none()
                && (3..=5).contains(&phrase_char_count(&item.phrase))
        })
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    if !positions
        .iter()
        .any(|&index| phrase_char_count(&ranked[index].phrase) == 5)
        || !positions
            .iter()
            .any(|&index| phrase_char_count(&ranked[index].phrase) < 5)
    {
        return;
    }
    let mut rows = positions
        .iter()
        .map(|&index| ranked[index].clone())
        .collect::<Vec<_>>();
    rows.sort_by_key(|item| phrase_char_count(&item.phrase) == 5);
    for (index, row) in positions.into_iter().zip(rows) {
        ranked[index] = row;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(phrase: &str, meta: CandidateMeta) -> RankedCandidate {
        RankedCandidate {
            phrase: phrase.to_string(),
            score: 100.0,
            meta,
        }
    }

    #[test]
    fn supported_prefixes_replace_noise_without_losing_personal_words() {
        let mut engine = PinyinEngine::with_phrase_dir(None);
        engine.clear_user_lexicon_for_eval();
        let mut lexicon = AbbrevLexicon::default();
        for (phrase, reading) in [
            ("空调", "kong tiao"),
            ("用不了", "yong bu liao"),
            ("他们", "ta men"),
            ("安装不了", "an zhuang bu liao"),
            ("东躲西藏", "dong duo xi cang"),
            ("晚安", "wan an"),
            ("早安", "zao an"),
            ("我爱你", "wo ai ni"),
        ] {
            assert!(lexicon.insert_parsed_with_layer(
                ThuoclEntry {
                    phrase: phrase.into(),
                    code: Some(reading.into()),
                    freq: 9000,
                    pronunciation_kind: Default::default()
                },
                LexiconLayer::Base
            ));
        }
        engine.phrase_lexicon = Some(Arc::new(lexicon));
        for (key, word, noise) in [
            ("kongtia", "空调", "空题阿"),
            ("yongbulia", "用不了", "永不俩"),
            ("tame", "他们", "他没"),
            ("anzhuangbulia", "安装不了", "安装不俩"),
            ("anzhuangbulia", "安装不了", "按住昂不利阿"),
            ("dongduoxicang", "东躲西藏", "动多西藏"),
            ("dongduoxi", "东躲西藏", "动多西"),
        ] {
            let mut rows = vec![
                candidate(noise, CandidateMeta::legacy(PINYIN_CANDIDATE_META)),
                candidate(
                    "误纠错",
                    CandidateMeta {
                        source: CandidateSource::Correction,
                        ..Default::default()
                    },
                ),
                candidate("自选", CandidateMeta::user(false)),
            ];
            engine.prefer_supported_words(key, key, &mut rows);
            assert_eq!(rows[0].phrase, word);
            assert!(!rows
                .iter()
                .any(|r| r.phrase == noise || r.phrase == "误纠错"));
            assert!(rows.iter().any(|r| r.phrase == "自选"));
        }
        for (key, word) in [("wa", "晚安"), ("za", "早安"), ("wan", "我爱你")] {
            let mut rows = vec![candidate("字", CandidateMeta::default())];
            engine.prefer_supported_words(key, key, &mut rows);
            assert_eq!(rows[0].phrase, "字");
            assert!(rows.iter().any(|r| r.phrase == word), "{key}");
        }
        let mut rows = vec![candidate("新短语", CandidateMeta::default())];
        engine.prefer_supported_words("xinduanyu", "xinduanyu", &mut rows);
        assert_eq!(rows.len(), 1);
    }

    fn short_word_engine() -> PinyinEngine {
        let mut engine = PinyinEngine::with_phrase_dir(None);
        engine.clear_user_lexicon_for_eval();
        let mut lexicon = AbbrevLexicon::default();
        for (phrase, reading) in [
            ("计算机", "ji suan ji"),
            ("心平气和", "xin ping qi he"),
            ("我已经到了", "wo yi jing dao le"),
        ] {
            assert!(lexicon.insert_parsed_with_layer(
                ThuoclEntry {
                    phrase: phrase.to_string(),
                    code: Some(reading.to_string()),
                    freq: 100,
                    pronunciation_kind: Default::default(),
                },
                LexiconLayer::Base,
            ));
        }
        engine.phrase_lexicon = Some(Arc::new(lexicon));
        engine
    }

    fn two_word_engine() -> PinyinEngine {
        let mut engine = short_word_engine();
        let lexicon = Arc::make_mut(engine.phrase_lexicon.as_mut().unwrap());
        for (phrase, reading, freq) in [
            ("现实", "xian shi", 100),
            ("西安市", "xi an shi", 900000),
            ("计算", "ji suan", 100),
            ("计算器", "ji suan qi", 900000),
        ] {
            assert!(lexicon.insert_parsed_with_layer(
                ThuoclEntry {
                    phrase: phrase.into(),
                    code: Some(reading.into()),
                    freq,
                    pronunciation_kind: Default::default(),
                },
                LexiconLayer::Base
            ));
        }
        engine
    }

    #[test]
    fn reviewed_misspellings_are_removed_after_candidate_promotion() {
        let mut engine = PinyinEngine::with_phrase_dir(None);
        engine.clear_user_lexicon_for_eval();
        for (key, wrong, valid) in [
            ("women", "我门", "我们"),
            ("zhangpeng", "帐蓬", "帐篷"),
            ("yinggai", "因该", "应该"),
            ("tushuguan", "图书管", "图书馆"),
            ("tianranqi", "天燃气", "天然气"),
            ("momingqimiao", "莫明其妙", "莫名其妙"),
            ("tushuguanli", "图书管", "图书管理"),
        ] {
            let mut rows = [wrong, valid]
                .into_iter()
                .map(|phrase| RankedCandidate {
                    phrase: phrase.to_owned(),
                    score: 1000.0,
                    meta: CandidateMeta::default(),
                })
                .collect();
            engine.finalize_candidate_presentation(key, key, &mut rows);
            assert!(!rows.iter().any(|r| r.phrase == wrong));
            assert!(rows.iter().any(|r| r.phrase == valid));
        }
    }

    #[test]
    fn final_presentation_repairs_overlong_front_after_layout_and_learning() {
        let engine = two_word_engine();
        for meta in [
            CandidateMeta::legacy(PINYIN_CANDIDATE_META),
            CandidateMeta::user(false),
        ] {
            let mut rows = vec![
                candidate("西安市", meta),
                candidate("现实", CandidateMeta::legacy(PINYIN_CANDIDATE_META)),
            ];
            engine.finalize_candidate_presentation("xianshi", "xianshi", &mut rows);
            assert_eq!(rows[0].phrase, "现实", "{rows:?}");
            assert!(rows.iter().any(|row| row.phrase == "西安市"));
        }
    }

    #[test]
    fn two_syllable_guard_preserves_pins_shortcuts_and_traditional_output() {
        let mut engine = two_word_engine();
        engine.mode_flags |= MODE_TRADITIONAL_OUTPUT;
        let mut rows = vec![
            candidate("西安市", CandidateMeta::user(true)),
            candidate("自定义短语", CandidateMeta::legacy("source=custom")),
            candidate("計算器", CandidateMeta::user(false)),
            candidate("計算", CandidateMeta::legacy(PINYIN_CANDIDATE_META)),
        ];
        for _ in 0..2 {
            engine.prefer_complete_two_syllable_words("jisuan", &mut rows);
            assert_eq!(
                rows.iter()
                    .map(|row| row.phrase.as_str())
                    .collect::<Vec<_>>(),
                ["西安市", "自定义短语", "計算", "計算器"]
            );
        }
    }

    #[test]
    fn complete_two_syllable_words_precede_longer_words_on_live_and_cached_routes() {
        let mut engine = two_word_engine();
        for _ in 0..2 {
            for (input, expected) in [
                ("xianshi", "现实"),
                ("jisuan", "计算"),
                ("xian'shi", "现实"),
                ("xi'an'shi", "西安市"),
                ("jisuanqi", "计算器"),
            ] {
                let first = engine.lookup_first_page(input);
                assert_eq!(
                    first.first().map(String::as_str),
                    Some(expected),
                    "{input}: {first:?}"
                );
                let full = engine.lookup_full_explain(input).0;
                assert_eq!(
                    full.first().map(|row| row.0.as_str()),
                    Some(expected),
                    "{input}: {full:?}"
                );
            }
        }
    }

    #[test]
    fn real_short_words_precede_combinations_without_losing_user_or_shortcut_slots() {
        let engine = short_word_engine();
        let meta = CandidateMeta::legacy(PINYIN_CANDIDATE_META);
        let mut rows = vec![
            candidate("鸡蒜鸡", meta.clone()),
            candidate("用户选词", CandidateMeta::user(true)),
            candidate("新瓶弃盒", meta.clone()),
            candidate("计算机", meta.clone()),
            candidate("自定义短语", CandidateMeta::legacy("source=custom")),
            candidate("窝蚁经倒乐", meta.clone()),
            candidate("心平气和", meta.clone()),
            candidate("我已经到了", meta),
        ];
        let expected = [
            "计算机",
            "用户选词",
            "心平气和",
            "我已经到了",
            "自定义短语",
            "鸡蒜鸡",
            "新瓶弃盒",
            "窝蚁经倒乐",
        ];
        for _ in 0..3 {
            engine.demote_unsupported_short_combinations(&mut rows);
            assert_eq!(
                rows.iter()
                    .map(|row| row.phrase.as_str())
                    .collect::<Vec<_>>(),
                expected
            );
            assert!(rows.iter().all(|row| row.score == 100.0));
        }
    }

    #[test]
    fn short_combination_penalty_preserves_learning_complete_expressions_and_traditional_words() {
        let mut engine = short_word_engine();
        let meta = CandidateMeta::legacy(PINYIN_CANDIDATE_META);
        for phrase in ["鸡蒜鸡", "新瓶弃盒", "窝蚁经倒乐"] {
            assert!(engine.short_combination_penalty(phrase, &meta) > 0.0);
            assert_eq!(
                engine.short_combination_penalty(phrase, &CandidateMeta::user(false)),
                0.0
            );
            assert_eq!(
                engine.short_combination_penalty(phrase, &meta.clone().with_user_signal()),
                0.0
            );
        }
        for phrase in [
            "计算机",
            "心平气和",
            "我已经到了",
            "未知",
            "今天想去看电影",
            "Rust",
        ] {
            assert_eq!(
                engine.short_combination_penalty(phrase, &meta),
                0.0,
                "{phrase}"
            );
        }
        assert_eq!(
            engine.short_combination_penalty(
                "計算機",
                &meta.clone().with_source_layer(LexiconLayer::Base)
            ),
            0.0
        );
        engine
            .user_lexicon
            .learn_with_delta("jisuanji", "鸡蒜鸡", 2)
            .unwrap();
        assert_eq!(engine.short_combination_penalty("鸡蒜鸡", &meta), 0.0);
        // Without a lexical alternative, free composition remains reachable.
        let mut rows = vec![candidate("新瓶弃盒", meta.clone()), candidate("新", meta)];
        engine.demote_unsupported_short_combinations(&mut rows);
        assert_eq!(rows[0].phrase, "新瓶弃盒");
    }

    #[test]
    fn first_full_and_cached_lookup_keep_real_three_to_five_character_words_ahead() {
        let mut engine = short_word_engine();
        for _ in 0..2 {
            for (input, word) in [
                ("jisuanji", "计算机"),
                ("xinpingqihe", "心平气和"),
                ("woyijingdaole", "我已经到了"),
            ] {
                let first = engine.lookup_first_page(input);
                assert_eq!(
                    first.first().map(String::as_str),
                    Some(word),
                    "{input}: {first:?}"
                );
                let full = engine.lookup_full_explain(input).0;
                assert_eq!(
                    full.first().map(|item| item.0.as_str()),
                    Some(word),
                    "{input}: {full:?}"
                );
            }
        }
    }

    #[test]
    fn short_abbrev_favors_three_four_char_words_and_keeps_user_slots() {
        let abbrev = CandidateMeta::legacy(ABBREV_CANDIDATE_META);
        let mut rows = vec![
            candidate("计算机系统", abbrev.clone()),
            candidate("我", CandidateMeta::default()),
            candidate("计算机网络", CandidateMeta::user(true)),
            candidate("计算机系", CandidateMeta::legacy(MIXED_HIGH_CANDIDATE_META)),
            candidate("计算机", abbrev),
        ];
        prefer_short_abbrev_words_over_five_char_predictions(
            &mut rows,
            InputIntent::ShortAbbrev,
            3,
        );
        let expected = ["计算机系", "我", "计算机网络", "计算机", "计算机系统"];
        assert_eq!(
            rows.iter()
                .map(|item| item.phrase.as_str())
                .collect::<Vec<_>>(),
            expected
        );
        prefer_short_abbrev_words_over_five_char_predictions(
            &mut rows,
            InputIntent::ShortAbbrev,
            3,
        );
        assert_eq!(
            rows.iter()
                .map(|item| item.phrase.as_str())
                .collect::<Vec<_>>(),
            expected
        );
    }

    #[test]
    fn full_pinyin_and_complete_five_letter_abbrev_keep_long_words() {
        for (intent, len) in [(InputIntent::FullPinyin, 4), (InputIntent::ShortAbbrev, 5)] {
            let meta = CandidateMeta::legacy(ABBREV_CANDIDATE_META);
            let mut rows = vec![
                candidate("计算机系统", meta.clone()),
                candidate("计算机系", meta),
            ];
            prefer_short_abbrev_words_over_five_char_predictions(&mut rows, intent, len);
            assert_eq!(rows[0].phrase, "计算机系统");
        }
    }

    #[test]
    fn four_letter_five_char_prediction_has_penalty_but_exact_abbrev_does_not() {
        assert!(abbrev_length_penalty(true, 4, "计算机系统") > 28.0);
        assert!(
            abbrev_length_penalty(true, 3, "计算机系统")
                > abbrev_length_penalty(true, 4, "计算机系统")
        );
        assert_eq!(abbrev_length_penalty(true, 5, "计算机系统"), 0.0);
        assert_eq!(abbrev_length_penalty(false, 4, "计算机系统"), 0.0);
        assert_eq!(abbrev_length_penalty(true, 4, "计算机系"), 0.0);
    }
}
