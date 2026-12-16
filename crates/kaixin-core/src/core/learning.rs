use super::*;

fn selection_feedback_decay(now: u64, last_used: u64, half_life_ticks: f64) -> f64 {
    let age = now.saturating_sub(last_used) as f64;
    2.0f64.powf(-age / half_life_ticks.max(1.0))
}

#[derive(Clone, Copy)]
struct LearnCommitProfile {
    exact_delta: u64,
    composed_observe_threshold: u64,
    source: CommitSource,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LearningSensitivity {
    Conservative,
    Standard,
    Aggressive,
}

fn log_learning_aux_error(event: &str, err: &std::io::Error) {
    crate::runtime_log::log_engine(
        crate::runtime_log::RuntimeLogLevel::Error,
        event,
        format!(
            "auxiliary user dictionary learning failed: kind={:?}",
            err.kind()
        ),
    );
}

impl PinyinEngine {
    pub(crate) fn flush_pending_learning(&mut self) -> std::io::Result<()> {
        self.user_lexicon.flush_pending()
    }

    pub fn learn_commit(&mut self, reading: &str, phrase: &str) -> Result<(), String> {
        self.learn_commit_with_flags(reading, phrase, 0)
    }

    #[cfg(windows)]
    pub(crate) fn set_learning_mode(&mut self, mode: u32) {
        let mask = MODE_LEARNING_AGGRESSIVE | MODE_LEARNING_CONSERVATIVE;
        self.mode_flags = (self.mode_flags & !mask) | (mode & mask);
    }

    pub fn reset_learning_context(&mut self) {
        self.end_phrase_context(false);
    }

    pub(crate) fn end_phrase_context(&mut self, undo: bool) {
        Arc::make_mut(&mut self.usage).boundary(self.client, undo);
        self.user_lexicon.clear_context_history();
        self.clear_user_sensitive_lookup_caches();
        self.last_lookup = None;
        self.advance_shared_data_generation();
    }

    pub fn learn_commit_with_flags(
        &mut self,
        reading: &str,
        phrase: &str,
        flags: u32,
    ) -> Result<(), String> {
        if self.mode_flags & MODE_TRADITIONAL_OUTPUT != 0 {
            return Ok(());
        }
        if flags & LEARN_FLAG_NO_LEARN != 0 {
            self.reset_learning_context();
            return Ok(());
        }
        let phrase = phrase.trim();
        let key = compact_lookup_key(reading);
        self.expire_context();
        let before = self.user_lexicon.current_clock();
        self.learn_single_commit(reading, phrase, flags, key.clone())?;
        if self.user_lexicon.current_clock() != before
            && flags & (LEARN_FLAG_WEAK | LEARN_FLAG_COMPOSED_PHRASE) == 0
        {
            self.observe_conversation(reading, &key, phrase, flags);
        }
        Ok(())
    }

    fn learn_single_commit(
        &mut self,
        reading: &str,
        phrase: &str,
        flags: u32,
        key: String,
    ) -> Result<(), String> {
        if key.is_empty() || phrase.is_empty() {
            return Ok(());
        }
        if self.is_effective_direct_input_shortcut(&key) {
            return Ok(());
        }
        if is_learnable_single_user_char(phrase) {
            let delta = self.single_user_char_delta(flags);
            self.user_lexicon
                .learn_exact_input_without_phrase_signal(&key, phrase, delta)
                .map_err(|e| format!("save single-char user dict: {}", e))?;
            self.user_lexicon
                .record_word_sequence(phrase, &[phrase.to_string()], delta)
                .map_err(|e| format!("save single-char word context: {}", e))?;
            self.note_user_phrases_updated(&[phrase.to_string()]);
            return Ok(());
        }
        if !is_learnable_user_phrase(phrase) {
            return Ok(());
        }
        let composed_phrase = flags & LEARN_FLAG_COMPOSED_PHRASE != 0;
        let auto_novel = self.is_auto_novel_phrase(&key, reading, phrase);
        let full_pinyin_learning_syllables = self.full_pinyin_learning_syllables(reading, &key);
        let profile = self.learn_commit_profile(
            flags,
            phrase,
            auto_novel,
            full_pinyin_learning_syllables.as_deref(),
        );
        let mut composed_observation = None;
        // A short unknown string needs independent, deliberate commits.
        // Never turn passive acceptance or a previous weak alias into evidence.
        let chars = phrase_char_count(phrase);
        let new_short = (2..=4).contains(&chars)
            && !self.system_phrase_exists(&key, phrase)
            && !self.user_lexicon.lookup_input(&key).is_some_and(|entries| {
                entries.iter().any(|entry| {
                    entry.phrase == phrase && (entry.pinned || entry.selection_count > 0)
                })
            });
        if new_short
            && (flags & LEARN_FLAG_WEAK != 0
                || (!composed_phrase && flags & LEARN_FLAG_EXPLICIT_SELECTION == 0))
        {
            return Ok(());
        }
        if new_short || composed_phrase {
            if !(2..=AUTO_NOVEL_MAX_CHARS).contains(&phrase_char_count(phrase)) {
                return Ok(());
            }
            let observed = self
                .user_lexicon
                .observe_input(&key, phrase)
                .map_err(|e| format!("observe user dict: {}", e))?;
            if new_short && observed.freq < profile.composed_observe_threshold.max(2) {
                // Do not seed word context, aliases or phrase scores while pending.
                return Ok(());
            }
            if observed.freq < profile.composed_observe_threshold && !auto_novel {
                self.invalidate_lookup_readings(std::slice::from_ref(&key));
                let word_tokens =
                    self.best_phrase_tokens(phrase, self.user_lexicon.current_clock());
                self.user_lexicon
                    .record_word_sequence(phrase, &word_tokens, 1)
                    .map_err(|e| format!("save observed word context: {}", e))?;
                self.note_phrase_and_tokens_updated(phrase, &word_tokens);
                return Ok(());
            }
            composed_observation = Some(observed);
        }
        self.invalidate_lookup_readings(std::slice::from_ref(&key));
        let word_tokens = self.best_phrase_tokens(phrase, self.user_lexicon.current_clock());
        if full_pinyin_learning_syllables.is_none() && is_mixed_pinyin_learning_key(&key, phrase) {
            self.user_lexicon
                .learn_mixed_input_with_delta(&key, phrase, 1)
                .map_err(|e| format!("save mixed user dict: {}", e))?;
            if let Some(observed) = composed_observation {
                self.user_lexicon
                    .promote_observed_input_with_source_delta_and_tokens(
                        &key,
                        phrase,
                        profile.exact_delta,
                        profile.source,
                        observed,
                        &word_tokens,
                    )
                    .map_err(|e| format!("promote mixed user dict: {}", e))?;
                self.note_phrase_and_tokens_updated(phrase, &word_tokens);
                return Ok(());
            }
            // Record one real selection in both the exact-reading and phrase
            // layers. Generated aliases must never increment phrase frequency.
            self.user_lexicon
                .learn_with_source_delta_and_tokens(
                    &key,
                    phrase,
                    profile.exact_delta,
                    CommitSource::Mixed,
                    &word_tokens,
                )
                .map_err(|e| format!("save mixed selection: {}", e))?;
            self.note_phrase_and_tokens_updated(phrase, &word_tokens);
            return Ok(());
        }

        // 多字词更依赖学习提权：对完整拼写给一点额外增量。

        if let Some(observed) = composed_observation {
            self.user_lexicon
                .promote_observed_input_with_source_delta_and_tokens(
                    &key,
                    phrase,
                    profile.exact_delta,
                    profile.source,
                    observed,
                    &word_tokens,
                )
                .map_err(|e| format!("promote observed user dict: {}", e))?;
        } else {
            self.user_lexicon
                .learn_with_source_delta_and_tokens(
                    &key,
                    phrase,
                    profile.exact_delta,
                    profile.source,
                    &word_tokens,
                )
                .map_err(|e| format!("save user dict: {}", e))?;
        }

        if auto_novel {
            if let Err(err) = self.user_lexicon.record_novel_phrase(&key, phrase) {
                log_learning_aux_error("record_novel_phrase", &err);
            }
        }

        // 让“缩写也能打出常用词”：如果 reading 可解析为多个完整音节，则额外学习其首字母串（如 bei jing -> bj）。

        if let Some(syllables) = full_pinyin_learning_syllables.as_ref() {
            if (2..=8).contains(&syllables.len()) && syllables.len() == phrase_char_count(phrase) {
                let mut abbrev = String::with_capacity(syllables.len());
                for syl in syllables {
                    if let Some(ch) = syl.chars().next() {
                        if ch.is_ascii_alphabetic() {
                            abbrev.push(ch.to_ascii_lowercase());
                        }
                    }
                }
                let mut mixed_keys = mixed_pinyin_keys_from_syllables(syllables, 128);
                if !abbrev.is_empty() && abbrev != key {
                    mixed_keys.insert(0, abbrev);
                }
                mixed_keys.retain(|alias| {
                    alias != &key && !self.is_effective_direct_input_shortcut(alias)
                });
                dedup_preserved_phrase_order(&mut mixed_keys);
                // Use the actual syllables once, rather than learning a second
                // set guessed from polyphonic characters. Aliases are weaker
                // than a deliberate selection on that exact reading.
                self.invalidate_lookup_readings(&mixed_keys);
                if let Err(err) = self
                    .user_lexicon
                    .learn_mixed_aliases(&mixed_keys, phrase, 1)
                {
                    log_learning_aux_error("learn_syllable_mixed", &err);
                }
            }
        }

        self.note_phrase_and_tokens_updated(phrase, &word_tokens);
        Ok(())
    }

    // Convert commit source and confidence into concrete learning strength.
    fn learn_commit_profile(
        &self,
        flags: u32,
        phrase: &str,
        auto_novel: bool,
        full_pinyin_syllables: Option<&[String]>,
    ) -> LearnCommitProfile {
        let weak = flags & LEARN_FLAG_WEAK != 0;
        let composed = flags & LEARN_FLAG_COMPOSED_PHRASE != 0;
        let explicit_selection = flags & LEARN_FLAG_EXPLICIT_SELECTION != 0;
        let chars = phrase_char_count(phrase);
        let full_exact =
            full_pinyin_syllables.is_some_and(|syllables| syllables.len() == chars && chars >= 2);

        let source = if weak {
            CommitSource::Weak
        } else if composed {
            CommitSource::Composed
        } else {
            CommitSource::Direct
        };
        // Candidate acceptance strength is intentionally length-aware.
        // A mistaken long phrase is much more disruptive than a mistaken
        // two-character word, so long phrases need repeated evidence instead
        // of receiving the historical extra boost on their first commit.
        let mut exact_delta: u64 = if weak || composed {
            1
        } else {
            match chars {
                0 | 1 => 1,
                2 => 2,
                3 => 2,
                _ => 1,
            }
        };
        if explicit_selection && !weak && !composed {
            exact_delta = exact_delta.saturating_add(1);
        }

        let mut composed_observe_threshold: u64 = match chars {
            0 | 1 => 1,
            2 => 2,
            3 => 2,
            4 => 3,
            _ => 4,
        };
        if auto_novel && chars >= 4 {
            composed_observe_threshold = composed_observe_threshold.max(3);
        } else if full_exact && chars >= 4 {
            composed_observe_threshold = composed_observe_threshold.max(3);
        }
        match self.learning_sensitivity() {
            LearningSensitivity::Aggressive => {
                if composed {
                    composed_observe_threshold =
                        composed_observe_threshold.saturating_sub(1).max(1);
                    exact_delta += 1;
                }
            }
            LearningSensitivity::Conservative => {
                if composed {
                    composed_observe_threshold = composed_observe_threshold.saturating_add(1);
                }
            }
            LearningSensitivity::Standard => {
                // Keep the length-based observation gate. Two/three-character
                // words promote quickly; long composed phrases need repeated
                // confirmation before they can influence the first page.
            }
        }
        // 挡位也作用于多字直接提交：积极模式更快把新学词推到高频（+1），
        // 保守模式减半增量（-1），让"积极会更快置顶刚学词"对普通提交成立。
        if !weak && !composed && chars >= 2 {
            match self.learning_sensitivity() {
                LearningSensitivity::Aggressive => exact_delta += 1,
                LearningSensitivity::Conservative => exact_delta = exact_delta.saturating_sub(1),
                LearningSensitivity::Standard => {}
            }
        }

        LearnCommitProfile {
            exact_delta,
            composed_observe_threshold,
            source,
        }
    }

    fn learning_sensitivity(&self) -> LearningSensitivity {
        if self.mode_flags & MODE_LEARNING_AGGRESSIVE != 0 {
            LearningSensitivity::Aggressive
        } else if self.mode_flags & MODE_LEARNING_CONSERVATIVE != 0 {
            LearningSensitivity::Conservative
        } else {
            LearningSensitivity::Standard
        }
    }

    fn single_user_char_delta(&self, flags: u32) -> u64 {
        if flags & LEARN_FLAG_WEAK != 0 {
            return 1;
        }
        match self.learning_sensitivity() {
            LearningSensitivity::Conservative => 1,
            LearningSensitivity::Standard => 2,
            LearningSensitivity::Aggressive => 3,
        }
    }

    /// Learn one correction pair after the user commits a correction candidate.
    pub fn learn_correction(&mut self, raw: &str, corrected: &str) -> Result<(), String> {
        if !self.correction_settings().remember {
            return Ok(());
        }
        if self.mode_flags & MODE_TRADITIONAL_OUTPUT != 0 {
            return Ok(());
        }
        let raw = raw.trim();
        let corrected = corrected.trim();
        if raw.is_empty() || corrected.is_empty() {
            return Ok(());
        }
        self.user_lexicon
            .learn_correction(raw, corrected)
            .map_err(|e| format!("save correction pair: {}", e))?;
        self.note_user_lexicon_updated();
        Ok(())
    }

    /// 记录候选交互反馈：用户从非首项选择、翻页后选择或置顶候选时，
    /// 把该选择信号持久化到用户词库，用于后续同输入下的候选排序加权。
    pub fn learn_selection_feedback(
        &mut self,
        reading: &str,
        phrase: &str,
        selected_index: usize,
        page: usize,
        skipped_candidates: &[String],
    ) -> Result<(), String> {
        if self.mode_flags & MODE_TRADITIONAL_OUTPUT != 0 {
            return Ok(());
        }
        let key = compact_lookup_key(reading);
        let phrase = phrase.trim();
        if key.is_empty() || phrase.is_empty() {
            return Ok(());
        }
        if !is_learnable_user_phrase(phrase) {
            return Ok(());
        }

        let context_prev = self
            .user_lexicon
            .preceding_commits_for_context()
            .into_iter()
            .find(|prev| *prev != phrase)
            .map(str::to_string);

        let mut adjustments: Vec<(String, i64)> = Vec::new();
        if selected_index != 0 || page != 0 {
            let selected_delta = SELECTION_SELECTED_BASE_DELTA
                + selected_index.min(TSF_PAGE_SIZE * 2) as i64
                + page.min(8) as i64 * SELECTION_PAGE_SELECTED_DELTA
                + if phrase_char_count(phrase) == 4 {
                    FOUR_CHAR_SELECTION_EXTRA_DELTA
                } else {
                    0
                };
            adjustments.push((phrase.to_string(), selected_delta));
        }

        let mut weak_unselected: Vec<(String, i64)> = Vec::new();
        let mut seen_skipped = HashSet::new();
        let previous_page_cutoff = page.saturating_mul(TSF_PAGE_SIZE);
        for (rank, skipped) in skipped_candidates.iter().enumerate() {
            let skipped = skipped.trim();
            if skipped.is_empty() || skipped == phrase || !seen_skipped.insert(skipped.to_string())
            {
                continue;
            }
            if !is_learnable_user_phrase(skipped) {
                continue;
            }
            // The first two slots are shown on every ordinary candidate bar.
            // Treat not choosing them as a weak observation, even when the
            // user selects a later item: one selection may be contextual and
            // must not immediately sink an otherwise useful hot candidate.
            // Repeated observations cross the weak-feedback threshold and
            // then cool these candidates gradually.
            if rank < selected_index && rank < 2 {
                weak_unselected.push((skipped.to_string(), -1));
                continue;
            }
            if rank >= selected_index {
                weak_unselected.push((skipped.to_string(), -1));
                continue;
            }
            let mut penalty = if rank == 0 {
                SELECTION_FRONT_PENALTY
            } else {
                SELECTION_SKIPPED_PENALTY
            };
            if rank < previous_page_cutoff {
                penalty = penalty.saturating_add(SELECTION_PREVIOUS_PAGE_EXTRA_PENALTY);
            }
            adjustments.push((skipped.to_string(), penalty));
        }

        if adjustments.is_empty() && weak_unselected.is_empty() {
            return Ok(());
        }

        if !adjustments.is_empty() {
            self.user_lexicon
                .record_selection_feedback(
                    &key,
                    adjustments
                        .iter()
                        .map(|(candidate, delta)| (candidate.as_str(), *delta)),
                )
                .map_err(|e| format!("save selection feedback: {}", e))?;
            if let Some(prev) = context_prev.as_deref() {
                self.user_lexicon
                    .record_context_selection_feedback(
                        prev,
                        &key,
                        adjustments
                            .iter()
                            .map(|(candidate, delta)| (candidate.as_str(), *delta)),
                    )
                    .map_err(|e| format!("save context selection feedback: {}", e))?;
            }
        }
        if !weak_unselected.is_empty() {
            if let Some(prev) = context_prev.as_deref() {
                self.user_lexicon
                    .record_context_weak_unselected_feedback(
                        prev,
                        &key,
                        weak_unselected
                            .iter()
                            .map(|(candidate, delta)| (candidate.as_str(), *delta)),
                    )
                    .map_err(|e| format!("save context weak unselected feedback: {}", e))?;
            } else {
                self.user_lexicon
                    .record_weak_unselected_feedback(
                        &key,
                        weak_unselected
                            .iter()
                            .map(|(candidate, delta)| (candidate.as_str(), *delta)),
                    )
                    .map_err(|e| format!("save weak unselected feedback: {}", e))?;
            }
        }
        // 定向失效：仅驱逐选中词与负反馈涉及的候选，其余输入的缓存保持命中。
        let mut affected: Vec<String> = adjustments
            .iter()
            .map(|(candidate, _)| candidate.clone())
            .collect();
        for (candidate, _) in &weak_unselected {
            if !affected.iter().any(|a| a == candidate) {
                affected.push(candidate.clone());
            }
        }
        self.note_selection_feedback_updated(&affected);
        Ok(())
    }

    /// 应用候选交互反馈到候选分数；调用方会在加权后做一次 top-k 重排，
    /// 让反馈尽快生效，同时仍保留后续 promote / short-intent 链路的收尾处理。
    pub(super) fn apply_selection_feedback(
        &self,
        reading: &str,
        ranked: &mut [RankedCandidate],
    ) -> bool {
        self.adjust_selection_feedback(reading, ranked, 1.0)
    }

    pub(super) fn has_selection_feedback_for_reading(&self, reading: &str) -> bool {
        let has_entries = |entries: Option<&[crate::user_dict::SelectionFeedbackEntry]>| {
            entries.is_some_and(|items| items.iter().any(|item| item.score != 0))
        };
        if has_entries(self.user_lexicon.selection_signal(reading))
            || has_entries(self.user_lexicon.weak_unselected_signal(reading))
        {
            return true;
        }
        self.rerank_context_key().first().is_some_and(|prev| {
            has_entries(self.user_lexicon.context_selection_signal(prev, reading))
                || has_entries(
                    self.user_lexicon
                        .context_weak_unselected_signal(prev, reading),
                )
        })
    }

    pub(super) fn remove_selection_feedback(
        &self,
        reading: &str,
        ranked: &mut [RankedCandidate],
    ) -> bool {
        self.adjust_selection_feedback(reading, ranked, -1.0)
    }

    pub(super) fn apply_final_negative_selection_feedback(
        &self,
        reading: &str,
        ranked: &mut [RankedCandidate],
    ) -> bool {
        self.adjust_final_negative_selection_feedback(reading, ranked, 1.0)
    }

    pub(super) fn remove_final_negative_selection_feedback(
        &self,
        reading: &str,
        ranked: &mut [RankedCandidate],
    ) -> bool {
        self.adjust_final_negative_selection_feedback(reading, ranked, -1.0)
    }

    pub(super) fn adjust_selection_feedback(
        &self,
        reading: &str,
        ranked: &mut [RankedCandidate],
        direction: f64,
    ) -> bool {
        let mut changed = false;
        if let Some(feedback) = self.user_lexicon.selection_signal(reading) {
            changed |= self.adjust_selection_feedback_entries(ranked, feedback, direction, 1.0);
        }
        if let Some(prev) = self.rerank_context_key().first() {
            if let Some(feedback) = self.user_lexicon.context_selection_signal(prev, reading) {
                changed |= self.adjust_selection_feedback_entries(
                    ranked,
                    feedback,
                    direction,
                    SELECTION_CONTEXT_FEEDBACK_SCALE,
                );
            }
        }
        if let Some(feedback) = self.user_lexicon.weak_unselected_signal(reading) {
            changed |=
                self.adjust_weak_unselected_feedback_entries(ranked, feedback, direction, 1.0);
        }
        if let Some(prev) = self.rerank_context_key().first() {
            if let Some(feedback) = self
                .user_lexicon
                .context_weak_unselected_signal(prev, reading)
            {
                changed |= self.adjust_weak_unselected_feedback_entries(
                    ranked,
                    feedback,
                    direction,
                    SELECTION_CONTEXT_FEEDBACK_SCALE,
                );
            }
        }
        changed
    }

    fn adjust_weak_unselected_feedback_entries(
        &self,
        ranked: &mut [RankedCandidate],
        feedback: &[crate::user_dict::SelectionFeedbackEntry],
        direction: f64,
        scale: f64,
    ) -> bool {
        let mut changed = false;
        let now = self.user_lexicon.current_clock();
        for item in ranked.iter_mut() {
            if item.meta.pinned {
                continue;
            }
            let Some(entry) = feedback
                .iter()
                .find(|entry| entry.phrase == item.phrase && entry.score < 0)
            else {
                continue;
            };
            let count = entry.score.abs().min(WEAK_UNSELECTED_FEEDBACK_SCORE_CAP);
            if count < WEAK_UNSELECTED_FEEDBACK_APPLY_THRESHOLD {
                continue;
            }
            let effective = count - WEAK_UNSELECTED_FEEDBACK_APPLY_THRESHOLD + 1;
            let decay = selection_feedback_decay(
                now,
                entry.last_used,
                WEAK_UNSELECTED_FEEDBACK_HALF_LIFE_TICKS,
            );
            item.score +=
                WEAK_UNSELECTED_FEEDBACK_PENALTY * effective as f64 * decay * scale * direction;
            changed = true;
        }
        changed
    }

    fn adjust_selection_feedback_entries(
        &self,
        ranked: &mut [RankedCandidate],
        feedback: &[crate::user_dict::SelectionFeedbackEntry],
        direction: f64,
        scale: f64,
    ) -> bool {
        let mut changed = false;
        let now = self.user_lexicon.current_clock();
        for item in ranked.iter_mut() {
            let Some(entry) = feedback.iter().find(|e| e.phrase == item.phrase) else {
                continue;
            };
            let capped = entry
                .score
                .clamp(-SELECTION_FEEDBACK_SCORE_CAP, SELECTION_FEEDBACK_SCORE_CAP);
            // 负反馈在最终整理后统一应用，避免同一次查询重复降权。
            if capped <= 0 {
                continue;
            }
            let decay =
                selection_feedback_decay(now, entry.last_used, SELECTION_FEEDBACK_HALF_LIFE_TICKS);
            let mut bonus = SELECTION_POSITIVE_FEEDBACK_BONUS * capped as f64 * decay;
            if !item.meta.pinned
                && self.phrase_lexicon.as_deref().is_some_and(|lex| {
                    lex.phrase_frequency(&item.phrase) < USER_LOW_LEXICON_FREQ_THRESHOLD
                })
            {
                bonus *= USER_LOW_LEXICON_FREQ_DISCOUNT;
            }
            item.score += bonus * scale * direction;
            changed = true;
        }
        changed
    }

    pub(super) fn adjust_final_negative_selection_feedback(
        &self,
        reading: &str,
        ranked: &mut [RankedCandidate],
        direction: f64,
    ) -> bool {
        let mut changed = false;
        if let Some(feedback) = self.user_lexicon.selection_signal(reading) {
            changed |= self
                .adjust_final_negative_selection_feedback_entries(ranked, feedback, direction, 1.0);
        }
        if let Some(prev) = self.rerank_context_key().first() {
            if let Some(feedback) = self.user_lexicon.context_selection_signal(prev, reading) {
                changed |= self.adjust_final_negative_selection_feedback_entries(
                    ranked,
                    feedback,
                    direction,
                    SELECTION_CONTEXT_FEEDBACK_SCALE,
                );
            }
        }
        changed
    }

    fn adjust_final_negative_selection_feedback_entries(
        &self,
        ranked: &mut [RankedCandidate],
        feedback: &[crate::user_dict::SelectionFeedbackEntry],
        direction: f64,
        scale: f64,
    ) -> bool {
        let mut changed = false;
        let now = self.user_lexicon.current_clock();
        for item in ranked.iter_mut() {
            if item.meta.pinned {
                continue;
            }
            let Some(entry) = feedback
                .iter()
                .find(|entry| entry.phrase == item.phrase && entry.score < 0)
            else {
                continue;
            };
            let capped = entry
                .score
                .clamp(-SELECTION_FEEDBACK_SCORE_CAP, SELECTION_FEEDBACK_SCORE_CAP);
            if capped >= 0 {
                continue;
            }
            let decay =
                selection_feedback_decay(now, entry.last_used, SELECTION_FEEDBACK_HALF_LIFE_TICKS);
            item.score += SELECTION_NEGATIVE_FEEDBACK_PENALTY
                * capped.abs() as f64
                * SELECTION_FINAL_NEGATIVE_FEEDBACK_SCALE
                * decay
                * scale
                * direction;
            changed = true;
        }
        changed
    }

    fn is_auto_novel_phrase(&self, key: &str, reading: &str, phrase: &str) -> bool {
        if reading
            .chars()
            .any(|ch| ch.is_whitespace() || ch == '\'' || ch == '-')
        {
            return false;
        }
        let char_count = phrase_char_count(phrase);
        if !(AUTO_NOVEL_MIN_CHARS..=AUTO_NOVEL_MAX_CHARS).contains(&char_count) {
            return false;
        }
        if self.system_phrase_exists(key, phrase) {
            return false;
        }
        let Ok((syllables, tail)) =
            split_syllables_with_tail_mode(reading, self.syllables.as_ref(), self.parse_options())
        else {
            return false;
        };
        if tail.is_some() || syllables.len() != char_count {
            return false;
        }

        // Only learn the submitted phrase. Syllable boundaries are not word boundaries.
        true
    }

    pub(super) fn full_pinyin_learning_syllables(
        &self,
        reading: &str,
        compact_key: &str,
    ) -> Option<Vec<String>> {
        let mut options = self.parse_options();
        options.fuzzy_enabled = false;
        options.correction_enabled = false;
        let (syllables, tail) =
            split_syllables_with_tail_mode(reading, self.syllables.as_ref(), options).ok()?;
        if tail.is_some() || syllables.len() < 2 || syllables.join("") != compact_key {
            return None;
        }
        Some(syllables)
    }

    pub(super) fn system_phrase_exists(&self, key: &str, phrase: &str) -> bool {
        let Some(lex) = self.phrase_lexicon.as_deref() else {
            return false;
        };
        if lex.phrase_frequency(phrase) > 0 {
            return true;
        }
        lex.lookup_pinyin(key)
            .is_some_and(|entries| entries.iter().any(|entry| entry.phrase == phrase))
    }

    pub fn set_candidate_pin(
        &mut self,
        reading: &str,
        phrase: &str,
        pinned: bool,
    ) -> Result<(), String> {
        if self.mode_flags & MODE_TRADITIONAL_OUTPUT != 0 {
            return Ok(());
        }
        let phrase = phrase.trim();
        let key = compact_lookup_key(reading);
        if key.is_empty() || phrase.is_empty() {
            return Ok(());
        }
        if self.is_effective_direct_input_shortcut(&key) {
            return Ok(());
        }

        if pinned {
            self.user_lexicon
                .pin_exact_input(&key, phrase)
                .map_err(|e| format!("pin user dict: {}", e))?;
        } else {
            self.user_lexicon
                .unpin_exact_input(&key, phrase)
                .map_err(|e| format!("unpin user dict: {}", e))?;
        }
        self.user_lexicon
            .flush_pending()
            .map_err(|e| format!("flush user dict: {}", e))?;
        self.note_user_phrases_updated(&[phrase.to_string()]);
        Ok(())
    }

    pub fn remove_user_phrase(&mut self, reading: &str, phrase: &str) -> Result<bool, String> {
        if self.mode_flags & MODE_TRADITIONAL_OUTPUT != 0 {
            return Ok(false);
        }
        let phrase = phrase.trim();
        let key = compact_lookup_key(reading);
        if key.is_empty() || phrase.is_empty() {
            return Ok(false);
        }
        let removed = self
            .user_lexicon
            .remove_exact_input(&key, phrase)
            .map_err(|e| format!("remove user phrase: {}", e))?;
        if removed {
            Arc::make_mut(&mut self.usage).forget(phrase);
            self.user_lexicon
                .record_selection_feedback(&key, [(phrase, REMOVED_PHRASE_FEEDBACK_DELTA)])
                .map_err(|e| format!("remember removed user phrase: {}", e))?;
            self.note_user_phrases_updated(&[phrase.to_string()]);
        }
        Ok(removed)
    }

    pub fn block_user_phrase(&mut self, phrase: &str) -> Result<bool, String> {
        if self.mode_flags & MODE_TRADITIONAL_OUTPUT != 0 {
            return Ok(false);
        }
        let blocked = self
            .user_lexicon
            .block_phrase(phrase)
            .map_err(|e| format!("block user phrase: {}", e))?;
        if blocked {
            Arc::make_mut(&mut self.usage).forget(phrase);
            self.note_user_phrases_updated(&[phrase.to_string()]);
        }
        Ok(blocked)
    }

    pub fn unblock_user_phrase(&mut self, phrase: &str) -> Result<bool, String> {
        if self.mode_flags & MODE_TRADITIONAL_OUTPUT != 0 {
            return Ok(false);
        }
        let unblocked = self
            .user_lexicon
            .unblock_phrase(phrase)
            .map_err(|e| format!("unblock user phrase: {}", e))?;
        if unblocked {
            self.note_user_phrases_updated(&[phrase.to_string()]);
        }
        Ok(unblocked)
    }

    pub fn clear_user_lexicon_for_eval(&mut self) {
        self.user_lexicon = UserLexicon::default();
        self.clear_user_sensitive_lookup_caches();
        self.advance_shared_data_generation();
    }

    /// Advances the event clock without manufacturing learning records. Used
    /// by the offline replay evaluator to test recency/decay behavior.
    pub fn advance_learning_clock_for_eval(&mut self, ticks: u64) {
        self.user_lexicon.advance_clock_for_eval(ticks);
        self.clear_user_sensitive_lookup_caches();
        self.last_lookup = None;
        self.advance_shared_data_generation();
    }
}

pub(super) fn phrase_char_count(phrase: &str) -> usize {
    phrase.chars().filter(|ch| !ch.is_whitespace()).count()
}

pub(super) fn is_learnable_user_phrase(phrase: &str) -> bool {
    let count = phrase_char_count(phrase);
    if !(2..=128).contains(&count) {
        return false;
    }
    if looks_like_sensitive_user_phrase(phrase) {
        return false;
    }
    let mut has_cjk = false;
    let mut all_ascii_punctuation = true;
    let mut has_any_printable = false;
    for ch in phrase.chars() {
        if ch.is_control() {
            return false;
        }
        if is_cjk_unified(ch) {
            has_cjk = true;
        }
        if !ch.is_ascii_punctuation() {
            all_ascii_punctuation = false;
        }
        if !ch.is_whitespace() {
            has_any_printable = true;
        }
    }
    // 纯标点、空白、或纯 ASCII 非英文单词（无 CJK、无空格）不学入用户词库。
    if all_ascii_punctuation || !has_any_printable {
        return false;
    }
    if !has_cjk && !phrase.chars().any(|ch| ch.is_whitespace()) {
        return false;
    }
    has_cjk
}

pub(super) fn is_learnable_single_user_char(phrase: &str) -> bool {
    if looks_like_sensitive_user_phrase(phrase) {
        return false;
    }
    let mut chars = phrase.chars().filter(|ch| !ch.is_whitespace());
    let Some(ch) = chars.next() else {
        return false;
    };
    if chars.next().is_some() || ch.is_control() {
        return false;
    }
    is_cjk_unified(ch)
}

pub(super) fn looks_like_sensitive_user_phrase(phrase: &str) -> bool {
    let trimmed = phrase.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("://") || lower.starts_with("www.") {
        return true;
    }
    if looks_like_email(trimmed) || looks_like_windows_or_url_path(trimmed) {
        return true;
    }
    let digits: String = trimmed.chars().filter(|ch| ch.is_ascii_digit()).collect();
    if digits.len() >= 11 {
        return true;
    }
    if looks_like_mainland_id(trimmed) {
        return true;
    }
    if digits.len() >= 8 {
        return true;
    }
    false
}

pub(super) fn looks_like_email(text: &str) -> bool {
    let Some(at) = text.find('@') else {
        return false;
    };
    at > 0 && text[at + 1..].contains('.')
}

pub(super) fn looks_like_windows_or_url_path(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if lower.starts_with("\\\\") {
        return true;
    }
    let bytes = lower.as_bytes();
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\' {
        return true;
    }
    lower.contains("\\") || (lower.contains('/') && lower.contains('.'))
}

pub(super) fn looks_like_mainland_id(text: &str) -> bool {
    let compact: String = text.chars().filter(|ch| !ch.is_whitespace()).collect();
    if compact.len() != 18 {
        return false;
    }
    let mut chars = compact.chars();
    chars.by_ref().take(17).all(|ch| ch.is_ascii_digit())
        && chars
            .next()
            .is_some_and(|ch| ch.is_ascii_digit() || ch == 'x' || ch == 'X')
}

pub(super) fn is_cjk_unified(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0x20000..=0x2A6DF
            | 0x2A700..=0x2B73F
            | 0x2B740..=0x2B81F
            | 0x2B820..=0x2CEAF
            | 0x30000..=0x3134F
    )
}

pub(super) fn is_mixed_pinyin_learning_key(key: &str, phrase: &str) -> bool {
    if !(2..=8).contains(&phrase_char_count(phrase)) {
        return false;
    }
    crate::thuocl::mixed_pinyin_keys_for_phrase(phrase)
        .iter()
        .any(|mixed_key| mixed_key == key)
}

pub(super) fn mixed_pinyin_keys_from_syllables(syllables: &[String], limit: usize) -> Vec<String> {
    crate::thuocl::mixed_pinyin_keys_for_code(&syllables.join(" "))
        .into_iter()
        .take(limit)
        .collect()
}
