use super::*;

// This layer is never serialized. Only an independently confirmed phrase
// can enter the existing user dictionary, without an application identifier.
#[derive(Clone)]
struct Part {
    text: String,
    key: String,
    initials: String,
    when: Instant,
}

#[derive(Clone, Default)]
struct LocalHistory {
    recent: VecDeque<Part>,
    removed: Option<Part>,
    choices: VecDeque<(String, String, u64)>,
    sequences: VecDeque<(String, String, u64, u8)>,
}

#[derive(Clone, Default)]
pub(super) struct Usage {
    clients: VecDeque<(u64, Arc<LocalHistory>)>,
}

impl Usage {
    fn history(&self, id: u64) -> Option<&LocalHistory> {
        self.clients
            .iter()
            .find(|row| row.0 == id)
            .map(|row| row.1.as_ref())
    }

    fn edit(&mut self, id: u64) -> &mut LocalHistory {
        let local = self
            .clients
            .iter()
            .position(|row| row.0 == id)
            .and_then(|i| self.clients.remove(i))
            .unwrap_or_default();
        self.clients.push_front((id, local.1));
        self.clients.truncate(24);
        Arc::make_mut(&mut self.clients[0].1)
    }

    pub(super) fn forget(&mut self, text: &str) {
        for (_, local) in &mut self.clients {
            let history = Arc::make_mut(local);
            history.choices.retain(|(_, word, _)| word != text);
            history
                .sequences
                .retain(|(_, word, _, _)| !word.contains(text));
            history.removed = None;
            history.recent.clear();
        }
    }

    pub(super) fn boundary(&mut self, id: u64, undo: bool) {
        let local = self.edit(id);
        if !undo {
            local.removed = None;
        } else if let Some(last) = local
            .recent
            .back()
            .filter(|p| p.when.elapsed() < Duration::from_secs(3))
        {
            local.removed = Some(last.clone());
        }
        local.recent.clear();
    }
}

impl PinyinEngine {
    pub(crate) fn set_input_client(&mut self, client: u64) {
        if self.client == client {
            return;
        }
        self.client = client;
        self.user_lexicon.clear_context_history();
        self.clear_user_sensitive_lookup_caches();
        self.last_lookup = None;
        if !self.snapshot_decoder {
            self.advance_shared_data_generation();
        }
    }

    pub(super) fn expire_context(&mut self) {
        if self
            .usage
            .history(self.client)
            .and_then(|local| local.recent.back())
            .is_some_and(|p| p.when.elapsed() >= Duration::from_secs(40))
        {
            Arc::make_mut(&mut self.usage).boundary(self.client, false);
            self.user_lexicon.clear_context_history();
            self.clear_user_sensitive_lookup_caches();
            self.last_lookup = None;
        }
    }

    pub(super) fn recent_text(&self) -> String {
        self.usage
            .history(self.client)
            .map(|local| {
                local
                    .recent
                    .iter()
                    .filter(|p| p.when.elapsed() < Duration::from_secs(40))
                    .map(|p| p.text.as_str())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(super) fn local_preferences(&self, key: &str, now: u64) -> HashMap<&str, f64> {
        let mut scores = HashMap::new();
        // Word choices can follow an application between windows. Never
        // share sentence fragments, pending corrections, or context across PIDs.
        for (client, history) in &self.usage.clients {
            if *client != self.client
                && (self.client >> 32 == 0 || client >> 32 != self.client >> 32)
            {
                continue;
            }
            for (k, word, tick) in &history.choices {
                if k == key {
                    let score = scores.entry(word.as_str()).or_insert(0.0_f64);
                    let weight = if self.client == *client { 0.75 } else { 0.45 };
                    *score = (*score
                        + weight * 2f64.powf(-(now.saturating_sub(*tick) as f64) / 96.0))
                    .min(3.0);
                }
            }
        }
        scores
    }

    pub(super) fn observe_conversation(
        &mut self,
        reading: &str,
        key: &str,
        phrase: &str,
        flags: u32,
    ) {
        let len = phrase_char_count(phrase);
        if !(1..=8).contains(&len)
            || !phrase.chars().all(is_cjk_unified)
            || key.is_empty()
            || !key.bytes().all(|b| b.is_ascii_lowercase())
            || self.user_lexicon.phrase_is_blocked(phrase)
            || (len > 1
                && (!is_learnable_user_phrase(phrase)
                    || !self.system_phrase_exists(key, phrase)
                        && !self.user_lexicon.lookup_input(key).is_some_and(|rows| {
                            rows.iter()
                                .any(|e| e.phrase == phrase && e.selection_count > 0)
                        })))
        {
            self.reset_learning_context();
            return;
        }
        // Never guess a polyphonic reading from individual characters.
        let initials = if key.len() == len {
            key.to_owned()
        } else if len == 1 {
            key[..1].to_owned()
        } else if let Some(syllables) = self
            .full_pinyin_learning_syllables(reading, key)
            .filter(|syllables| syllables.len() == len)
        {
            syllables.iter().filter_map(|s| s.chars().next()).collect()
        } else {
            String::new()
        };

        let now = self.user_lexicon.current_clock();
        let threshold = if self.mode_flags & MODE_LEARNING_CONSERVATIVE != 0 {
            4
        } else if self.mode_flags & MODE_LEARNING_AGGRESSIVE != 0 {
            2
        } else {
            3
        };
        let local = Arc::make_mut(&mut self.usage).edit(self.client);
        if local
            .recent
            .back()
            .is_some_and(|part| part.when.elapsed() > Duration::from_secs(12))
        {
            local.recent.clear();
        }
        let mut rejected = None;
        if let Some(old) = local.removed.take() {
            if old.key == key
                && old.text != phrase
                && old.when.elapsed() < Duration::from_secs(10)
                && flags & LEARN_FLAG_EXPLICIT_SELECTION != 0
            {
                if let Some(i) = local
                    .choices
                    .iter()
                    .position(|(k, s, _)| k == key && *s == old.text)
                {
                    local.choices.remove(i);
                }
                rejected = Some(old.text);
            }
        }
        if flags & LEARN_FLAG_EXPLICIT_SELECTION != 0 && len > 1 {
            local
                .choices
                .push_front((key.to_owned(), phrase.to_owned(), now));
            local.choices.truncate(64);
        }
        local.recent.push_back(Part {
            text: phrase.to_owned(),
            key: key.to_owned(),
            initials,
            when: Instant::now(),
        });
        if local.recent.len() > 4 {
            local.recent.pop_front();
        }

        let mut confirmed = Vec::new();
        for start in 0..local.recent.len().saturating_sub(1) {
            let parts = local.recent.iter().skip(start);
            if parts.clone().any(|part| part.initials.is_empty()) {
                continue;
            }
            let alias: String = parts.clone().map(|p| p.initials.as_str()).collect();
            if !(3..=8).contains(&alias.len()) {
                continue;
            }
            let text: String = parts.clone().map(|p| p.text.as_str()).collect();
            if !is_learnable_user_phrase(&text)
                || text.chars().all(|c| Some(c) == text.chars().next())
                || self.user_lexicon.phrase_is_blocked(&text)
            {
                continue;
            }
            let index = local
                .sequences
                .iter()
                .position(|(k, w, _, _)| k == &alias && w == &text);
            let observations = index
                .and_then(|i| local.sequences.remove(i))
                .filter(|(_, _, last, _)| now.saturating_sub(*last) < 1024)
                .map_or(1, |(_, _, _, count)| count.saturating_add(1));
            if observations == threshold || (observations > threshold && observations % 3 == 0) {
                let typed: String = parts.map(|p| p.key.as_str()).collect();
                confirmed.push((text.clone(), alias.clone(), typed));
            }
            local.sequences.push_front((alias, text, now, observations));
            local.sequences.truncate(128);
        }

        if let Some(old) = rejected {
            let _ = self
                .user_lexicon
                .record_selection_feedback(key, [(old.as_str(), -5), (phrase, 2)]);
            self.note_selection_feedback_updated(&[old, phrase.to_owned()]);
        }
        for (text, alias, typed) in confirmed {
            let mut keys = vec![alias];
            if typed != keys[0] {
                keys.push(typed);
            }
            keys.retain(|k| !self.is_effective_direct_input_shortcut(k));
            if !keys.is_empty()
                && self
                    .user_lexicon
                    .learn_mixed_aliases(&keys, &text, threshold as u64)
                    .is_ok()
            {
                self.invalidate_lookup_readings(&keys);
            }
        }
        self.advance_shared_data_generation();
    }
}
