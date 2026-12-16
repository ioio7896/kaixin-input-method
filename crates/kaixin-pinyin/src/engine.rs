use crate::lm::{Lm, SEARCH_CHAR_LIMIT};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

/// 自适应 beam_size 配置参数
/// 根据输入音节长度动态调整 beam_size，在延迟和准确率之间取得平衡
#[derive(Clone, Debug)]
pub struct AdaptiveBeamConfig {
    /// 短输入（1-2字）的 beam_size，优先降低延迟
    pub beam_size_short: usize,
    /// 中等输入（3-5字）的 beam_size，平衡延迟和准确率
    pub beam_size_medium: usize,
    /// 长输入（6+字）的 beam_size，优先提升准确率
    pub beam_size_long: usize,
}

impl Default for AdaptiveBeamConfig {
    fn default() -> Self {
        Self {
            beam_size_short: 24,
            beam_size_medium: 56,
            beam_size_long: 80,
        }
    }
}

impl AdaptiveBeamConfig {
    /// 根据音节数量计算自适应 beam_size
    ///
    /// 策略：
    /// - 1-2字：使用 beam_size_short（默认24），减少搜索空间，降低延迟
    /// - 3-5字：使用 beam_size_medium（默认56），平衡性能
    /// - 6+字：使用 beam_size_long（默认80），扩大搜索空间，提升长句准确率
    pub fn compute_beam_size(&self, syllable_count: usize) -> usize {
        match syllable_count {
            0 => 0,
            1..=2 => self.beam_size_short,
            3..=5 => self.beam_size_medium,
            _ => self.beam_size_long,
        }
    }
}

struct BeamItem {
    // Index in the preceding, already pruned layer.
    parent: usize,
    last: char,
    score: f64,
}

type Layer = Arc<[BeamItem]>;

struct CachedDecodeState {
    syllables: Vec<String>,
    beam_size: usize,
    layers: Vec<Layer>,
}

/// Composition-local snapshots for one immutable dictionary and LM. Clear the
/// cache when changing models. Branches share their retained prefix layers.
pub struct IncrementalDecodeCache {
    states: VecDeque<CachedDecodeState>,
    capacity: usize,
}

impl Default for IncrementalDecodeCache {
    fn default() -> Self {
        Self {
            states: VecDeque::new(),
            capacity: 48,
        }
    }
}

impl IncrementalDecodeCache {
    /// 创建新的缓存实例，使用指定容量
    ///
    /// 容量控制内存使用：较大容量可提升缓存命中率，但会占用更多内存。
    /// 推荐值：32-64，根据实际使用场景调整
    pub fn new(capacity: usize) -> Self {
        Self {
            states: VecDeque::with_capacity(capacity.min(128)),
            capacity: capacity.max(1),
        }
    }

    pub fn clear(&mut self) {
        self.states.clear();
    }

    /// 动态调整缓存容量
    ///
    /// 用于运行时根据配置更新容量限制，立即生效
    pub fn set_capacity(&mut self, capacity: usize) {
        self.capacity = capacity.max(1);
        while self.states.len() > self.capacity {
            self.states.pop_back();
        }
    }

    /// 获取当前缓存容量
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// 获取当前缓存的状态数量
    pub fn len(&self) -> usize {
        self.states.len()
    }

    /// 检查缓存是否为空
    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }

    /// 解码音节序列为候选词
    ///
    /// 使用固定 beam_size 进行解码。如需自适应调整，请使用 decode_adaptive。
    pub fn decode(
        &mut self,
        dict: &HashMap<String, Vec<char>>,
        lm: &Lm,
        syllables: &[String],
        beam_size: usize,
        max_candidates: usize,
    ) -> Vec<(String, f64)> {
        self.decode_until(dict, lm, syllables, beam_size, max_candidates, || false)
            .0
    }

    /// 解码音节序列为候选词（支持自适应 beam_size）
    ///
    /// 根据 adaptive_config 自动选择最优 beam_size：
    /// - 短输入：降低延迟
    /// - 长输入：提升准确率
    pub fn decode_adaptive(
        &mut self,
        dict: &HashMap<String, Vec<char>>,
        lm: &Lm,
        syllables: &[String],
        adaptive_config: &AdaptiveBeamConfig,
        max_candidates: usize,
    ) -> Vec<(String, f64)> {
        let beam_size = adaptive_config.compute_beam_size(syllables.len());
        self.decode(dict, lm, syllables, beam_size, max_candidates)
    }

    /// 解码音节序列（可取消版本）
    ///
    /// 支持通过 should_stop 回调中断解码过程，用于延迟敏感场景。
    /// 返回 (结果, 是否完成): 完成=true，中断=false
    pub fn decode_until(
        &mut self,
        dict: &HashMap<String, Vec<char>>,
        lm: &Lm,
        syllables: &[String],
        beam_size: usize,
        max_candidates: usize,
        should_stop: impl FnMut() -> bool,
    ) -> (Vec<(String, f64)>, bool) {
        decode_impl(
            dict,
            lm,
            syllables,
            beam_size,
            max_candidates,
            Some(self),
            should_stop,
        )
    }

    fn prefix(&self, syllables: &[String], beam_size: usize) -> &[Layer] {
        let mut best: &[Layer] = &[];
        for state in &self.states {
            if state.beam_size != beam_size || state.layers.len() <= best.len() {
                continue;
            }
            let common = state
                .syllables
                .iter()
                .zip(syllables)
                .take_while(|(a, b)| a == b)
                .count();
            if common > best.len() {
                best = &state.layers[..common];
                if common == syllables.len() {
                    break;
                }
            }
        }
        best
    }

    fn remember(&mut self, state: CachedDecodeState) {
        if let Some(index) = self
            .states
            .iter()
            .position(|old| old.beam_size == state.beam_size && old.syllables == state.syllables)
        {
            self.states.remove(index);
        }
        self.states.push_front(state);
        if self.states.len() > self.capacity {
            self.states.pop_back();
        }
    }
}

fn truncate_top_k_by_score(items: &mut Vec<BeamItem>, k: usize) {
    if k == 0 || items.is_empty() {
        items.clear();
        return;
    }
    if items.len() <= k {
        items.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        return;
    }

    // 用 partial 选择替代全量 sort：先把前 k 个元素变成 top-k（无序），再对这 k 个排序。
    let nth = k - 1;
    items.select_nth_unstable_by(nth, |a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    items.truncate(k);
    items.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
}

/// 整句 beam search：音节序列 → 得分最高的若干整句
///
/// 使用固定 beam_size 进行解码。如需自适应调整，请使用 decode_adaptive。
pub fn decode(
    dict: &HashMap<String, Vec<char>>,
    lm: &Lm,
    syllables: &[String],
    beam_size: usize,
    max_candidates: usize,
) -> Vec<(String, f64)> {
    decode_until(dict, lm, syllables, beam_size, max_candidates, || false)
}

/// 整句 beam search（支持自适应 beam_size）
///
/// 根据输入长度自动选择最优 beam_size：
/// - 1-2字：beam_size=24，降低延迟
/// - 3-5字：beam_size=56，平衡性能
/// - 6+字：beam_size=80，提升准确率
pub fn decode_adaptive(
    dict: &HashMap<String, Vec<char>>,
    lm: &Lm,
    syllables: &[String],
    adaptive_config: &AdaptiveBeamConfig,
    max_candidates: usize,
) -> Vec<(String, f64)> {
    let beam_size = adaptive_config.compute_beam_size(syllables.len());
    decode(dict, lm, syllables, beam_size, max_candidates)
}

/// Cancellable beam decoder used by latency-bounded interactive stages.
///
/// 支持通过 should_stop 回调中断解码，返回 (结果, 是否完成)
pub fn decode_until(
    dict: &HashMap<String, Vec<char>>,
    lm: &Lm,
    syllables: &[String],
    beam_size: usize,
    max_candidates: usize,
    should_stop: impl FnMut() -> bool,
) -> Vec<(String, f64)> {
    decode_impl(
        dict,
        lm,
        syllables,
        beam_size,
        max_candidates,
        None,
        should_stop,
    )
    .0
}

fn decode_impl(
    dict: &HashMap<String, Vec<char>>,
    lm: &Lm,
    syllables: &[String],
    beam_size: usize,
    max_candidates: usize,
    cache: Option<&mut IncrementalDecodeCache>,
    mut should_stop: impl FnMut() -> bool,
) -> (Vec<(String, f64)>, bool) {
    if syllables.is_empty() || beam_size == 0 || max_candidates == 0 {
        return (Vec::new(), true);
    }
    if should_stop() {
        return (Vec::new(), false);
    }

    // Snapshot only the common prefix. Never consume it on cancellation,
    // failed completion, Backspace or a change of syllable boundaries.
    let mut layers = Vec::with_capacity(syllables.len());
    if let Some(cache) = cache.as_ref() {
        layers.extend_from_slice(cache.prefix(syllables, beam_size));
    }
    // Single-character paging and the first layer share one ranking. The
    // search pool must not depend on the number of results requested by UI.
    let mut single = None;
    if layers.is_empty() || syllables.len() == 1 {
        let Some(raw) = dict.get(&syllables[0]).filter(|raw| !raw.is_empty()) else {
            return (Vec::new(), true);
        };
        let page = if syllables.len() == 1 {
            max_candidates
        } else {
            0
        };
        let choices = lm.rank_chars_by_unigram_with_limit(raw, page.max(SEARCH_CHAR_LIMIT));
        if layers.is_empty() && (cache.is_some() || page == 0) {
            let mut first = choices
                .iter()
                .take(SEARCH_CHAR_LIMIT)
                .map(|&last| BeamItem {
                    parent: 0,
                    last,
                    score: lm.log_unigram(last),
                })
                .collect::<Vec<_>>();
            truncate_top_k_by_score(&mut first, beam_size);
            layers.push(first.into());
        }
        if page > 0 {
            single = Some(choices);
        }
    }

    let mut edges = Vec::new();
    for syllable in syllables.iter().skip(layers.len().max(1)) {
        if should_stop() {
            return (Vec::new(), false);
        }
        let Some(raw) = dict.get(syllable).filter(|raw| !raw.is_empty()) else {
            return (Vec::new(), true);
        };
        let choices = lm.rank_chars_by_unigram(raw);
        let previous = &layers[layers.len() - 1];
        edges.clear();
        edges.reserve(previous.len() * choices.len());
        // Many retained paths end in the same character. The LM depends
        // only on that character, so reuse its entire transition row.
        let mut rows: HashMap<char, Vec<f64>> = HashMap::new();
        for (parent, item) in previous.iter().enumerate() {
            if parent % 4 == 0 && should_stop() {
                return (Vec::new(), false);
            }
            let row = rows.entry(item.last).or_insert_with(|| {
                choices
                    .iter()
                    .map(|&ch| lm.log_bigram(item.last, ch))
                    .collect()
            });
            edges.extend(
                choices
                    .iter()
                    .zip(row.iter())
                    .map(|(&last, &delta)| BeamItem {
                        parent,
                        last,
                        score: item.score + delta,
                    }),
            );
        }
        if should_stop() {
            return (Vec::new(), false);
        }
        truncate_top_k_by_score(&mut edges, beam_size);
        // Discard all losing edges before pinning a layer in the cache.
        layers.push(Arc::from_iter(edges.drain(..)));
    }

    let results = if let Some(chars) = single {
        chars
            .into_iter()
            .take(max_candidates)
            .map(|c| (c.to_string(), lm.log_unigram(c)))
            .collect()
    } else {
        beam_results(&layers, max_candidates)
    };
    if should_stop() {
        return (Vec::new(), false);
    }
    if let Some(cache) = cache {
        cache.remember(CachedDecodeState {
            syllables: syllables.to_vec(),
            beam_size,
            layers,
        });
    }
    (results, true)
}

fn beam_results(layers: &[Layer], limit: usize) -> Vec<(String, f64)> {
    let Some(last) = layers.last() else {
        return Vec::new();
    };
    let mut chars = vec![' '; layers.len()];
    let mut out = Vec::with_capacity(limit.min(last.len()));
    for (mut index, item) in last.iter().enumerate() {
        for (layer, ch) in layers.iter().zip(&mut chars).rev() {
            let edge = &layer[index];
            *ch = edge.last;
            index = edge.parent;
        }
        let text: String = chars.iter().collect();
        if out.last().is_none_or(|(previous, _)| previous != &text) {
            out.push((text, item.score));
            if out.len() == limit {
                break;
            }
        }
    }
    out
}

/// 与 UI 分页一致：最多保留若干整句候选。
pub const DEFAULT_MAX_CANDIDATES: usize = 256;

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (HashMap<String, Vec<char>>, Lm) {
        let dict: HashMap<_, Vec<char>> = [
            ("ni", "你泥拟逆"),
            ("hao", "好号豪耗"),
            ("ma", "吗妈马码"),
            ("ya", "呀压牙"),
        ]
        .into_iter()
        .map(|(s, chars)| (s.to_owned(), chars.chars().collect()))
        .collect();
        let vocab = dict.values().flatten().copied().collect();
        (
            dict,
            Lm::from_corpus("你好吗\n你好吗\n你好呀\n号码", &vocab),
        )
    }

    fn parts(input: &str) -> Vec<String> {
        input.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn editing_reuses_only_shared_layers_even_after_eviction() {
        let (dict, lm) = fixture();
        let mut cache = IncrementalDecodeCache::new(1);
        let original = parts("ni hao ma");
        let out = cache.decode(&dict, &lm, &original, 4, 1);
        let score = lm.log_unigram('你') + lm.log_bigram('你', '好') + lm.log_bigram('好', '吗');
        assert_eq!(out, [("你好吗".into(), score)]);
        let first = cache.states[0].layers.clone();
        for input in ["ni hao ya", "ni hao", "ni hao ma", "ni hao ma"] {
            let s = parts(input);
            assert_eq!(
                cache.decode(&dict, &lm, &s, 4, 9),
                decode(&dict, &lm, &s, 4, 9)
            );
            assert_eq!(cache.len(), 1);
            let retained = &cache.states[0].layers;
            assert!(retained.iter().all(|layer| layer.len() <= 4));
            for i in 0..2 {
                assert!(Arc::ptr_eq(&first[i], &retained[i]));
            }
        }
        assert!(!Arc::ptr_eq(&first[2], &cache.states[0].layers[2]));
        assert!(cache.prefix(&original, 3).is_empty());
        cache.clear();
        assert!(cache.is_empty());
    }

    #[test]
    fn cancelled_and_invalid_suffixes_preserve_previous_snapshot() {
        let (dict, lm) = fixture();
        let mut cache = IncrementalDecodeCache::default();
        let prefix = parts("ni hao");
        cache.decode(&dict, &lm, &prefix, 4, 2);
        let saved = cache.states[0].layers[1].clone();
        let mut ticks = 0;
        let cancelled = cache.decode_until(&dict, &lm, &parts("ni hao ma ya"), 4, 2, || {
            ticks += 1;
            ticks == 5
        });
        assert_eq!(cancelled, (vec![], false));
        assert!(cache
            .decode(&dict, &lm, &parts("ni hao unknown"), 4, 2)
            .is_empty());
        assert_eq!(cache.len(), 1);
        assert!(Arc::ptr_eq(&saved, &cache.states[0].layers[1]));
        assert_eq!(
            cache.decode(&dict, &lm, &prefix, 4, 4),
            decode(&dict, &lm, &prefix, 4, 4)
        );
    }

    #[test]
    fn ties_paging_and_width_changes_match_fresh_search() {
        let (dict, _) = fixture();
        let lm = Lm::from_corpus("", &dict.values().flatten().copied().collect());
        let mut cache = IncrementalDecodeCache::new(3);
        for width in [2, 4, 1, 2] {
            for input in ["ni", "ni hao", "ni hao ma", "ni ma", "ni", "ni hao ya"] {
                let s = parts(input);
                for limit in [1, 8, 0] {
                    let out = cache.decode(&dict, &lm, &s, width, limit);
                    assert_eq!(out, decode(&dict, &lm, &s, width, limit));
                    if s.len() == 1 && limit == 8 {
                        assert_eq!(out.len(), 4);
                    }
                }
                assert!(cache.len() <= 3);
            }
        }
        cache.set_capacity(1);
        assert_eq!(cache.len(), 1);
    }
}
