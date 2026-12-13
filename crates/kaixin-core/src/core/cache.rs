use super::*;

/// 性能监控指标：缓存命中率统计
///
/// 使用原子操作确保线程安全，支持可配置的采样率以降低性能开销。
#[derive(Debug)]
pub(crate) struct CacheMetrics {
    // 前缀缓存统计
    pub(super) prefix_cache_hits: AtomicU64,
    pub(super) prefix_cache_misses: AtomicU64,

    // 最终查询缓存统计
    pub(super) final_lookup_cache_hits: AtomicU64,
    pub(super) final_lookup_cache_misses: AtomicU64,

    // 短查询缓存统计
    pub(super) short_lookup_cache_hits: AtomicU64,
    pub(super) short_lookup_cache_misses: AtomicU64,

    // 混合拼音扩展缓存统计
    pub(super) mixed_expansion_cache_hits: AtomicU64,
    pub(super) mixed_expansion_cache_misses: AtomicU64,

    // 重排序分数缓存统计
    pub(super) rerank_score_cache_hits: AtomicU64,
    pub(super) rerank_score_cache_misses: AtomicU64,

    // 缓存驱逐统计
    pub(super) cache_evictions: AtomicU64,

    // 内存使用峰值（字节）
    pub(super) peak_cache_memory_bytes: AtomicU64,
}

impl Default for CacheMetrics {
    fn default() -> Self {
        Self {
            prefix_cache_hits: AtomicU64::new(0),
            prefix_cache_misses: AtomicU64::new(0),
            final_lookup_cache_hits: AtomicU64::new(0),
            final_lookup_cache_misses: AtomicU64::new(0),
            short_lookup_cache_hits: AtomicU64::new(0),
            short_lookup_cache_misses: AtomicU64::new(0),
            mixed_expansion_cache_hits: AtomicU64::new(0),
            mixed_expansion_cache_misses: AtomicU64::new(0),
            rerank_score_cache_hits: AtomicU64::new(0),
            rerank_score_cache_misses: AtomicU64::new(0),
            cache_evictions: AtomicU64::new(0),
            peak_cache_memory_bytes: AtomicU64::new(0),
        }
    }
}

impl CacheMetrics {
    /// 计算缓存命中率（百分比）
    pub fn hit_rate(&self, hits: &AtomicU64, misses: &AtomicU64) -> f64 {
        let hit_count = hits.load(Ordering::Relaxed);
        let miss_count = misses.load(Ordering::Relaxed);
        let total = hit_count + miss_count;
        if total == 0 {
            0.0
        } else {
            (hit_count as f64 / total as f64) * 100.0
        }
    }

    /// 记录内存使用并更新峰值
    pub(crate) fn update_peak_memory(&self, current_bytes: u64) {
        let mut current_peak = self.peak_cache_memory_bytes.load(Ordering::Relaxed);
        while current_bytes > current_peak {
            match self.peak_cache_memory_bytes.compare_exchange_weak(
                current_peak,
                current_bytes,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(x) => current_peak = x,
            }
        }
    }

    /// 重置所有统计数据
    pub(crate) fn reset(&self) {
        self.prefix_cache_hits.store(0, Ordering::Relaxed);
        self.prefix_cache_misses.store(0, Ordering::Relaxed);
        self.final_lookup_cache_hits.store(0, Ordering::Relaxed);
        self.final_lookup_cache_misses.store(0, Ordering::Relaxed);
        self.short_lookup_cache_hits.store(0, Ordering::Relaxed);
        self.short_lookup_cache_misses.store(0, Ordering::Relaxed);
        self.mixed_expansion_cache_hits.store(0, Ordering::Relaxed);
        self.mixed_expansion_cache_misses
            .store(0, Ordering::Relaxed);
        self.rerank_score_cache_hits.store(0, Ordering::Relaxed);
        self.rerank_score_cache_misses.store(0, Ordering::Relaxed);
        self.cache_evictions.store(0, Ordering::Relaxed);
        self.peak_cache_memory_bytes.store(0, Ordering::Relaxed);
    }
}

/// 全局缓存性能指标
pub(crate) static CACHE_METRICS: OnceLock<CacheMetrics> = OnceLock::new();

pub(crate) fn cache_metrics() -> &'static CacheMetrics {
    CACHE_METRICS.get_or_init(CacheMetrics::default)
}

/// 获取缓存性能指标（如果已初始化）
pub fn cache_metrics_opt() -> Option<&'static CacheMetrics> {
    CACHE_METRICS.get()
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct EngineTuning {
    pub(super) prefix_cache_capacity: usize,
    pub(super) final_lookup_cache_capacity: usize,
    pub(super) short_lookup_cache_capacity: usize,
    pub(super) long_lookup_soft_budget: Duration,
    pub(super) long_lookup_min_first_batch_candidates: usize,
    pub(super) unified_memory_budget_mb: usize,
    pub(super) enable_dynamic_capacity: bool,
    pub(super) enable_cache_prewarming: bool,
    pub(super) memory_pressure_threshold_percent: usize,
}

impl Default for EngineTuning {
    fn default() -> Self {
        Self {
            prefix_cache_capacity: DEFAULT_PREFIX_CACHE_CAPACITY,
            final_lookup_cache_capacity: DEFAULT_FINAL_LOOKUP_CACHE_CAPACITY,
            short_lookup_cache_capacity: DEFAULT_SHORT_LOOKUP_CACHE_CAPACITY,
            long_lookup_soft_budget: Duration::from_millis(DEFAULT_LONG_LOOKUP_SOFT_BUDGET_MS),
            long_lookup_min_first_batch_candidates: DEFAULT_LONG_LOOKUP_MIN_FIRST_BATCH_CANDIDATES,
            unified_memory_budget_mb: DEFAULT_UNIFIED_MEMORY_BUDGET_MB,
            enable_dynamic_capacity: true,
            enable_cache_prewarming: true,
            memory_pressure_threshold_percent: DEFAULT_MEMORY_PRESSURE_THRESHOLD,
        }
    }
}

const DEFAULT_UNIFIED_MEMORY_BUDGET_MB: usize = 32;
const DEFAULT_MEMORY_PRESSURE_THRESHOLD: usize = 80;
const CACHE_TIER_HOT_ACCESS_THRESHOLD: u32 = 10;
const CACHE_TIER_WARM_ACCESS_THRESHOLD: u32 = 3;

struct UnifiedMemoryBudget {
    total_budget_bytes: AtomicU64,
    current_usage_bytes: AtomicU64,
    last_adjustment: Mutex<Instant>,
}

impl UnifiedMemoryBudget {
    fn new(budget_mb: usize) -> Self {
        Self {
            total_budget_bytes: AtomicU64::new((budget_mb * 1024 * 1024) as u64),
            current_usage_bytes: AtomicU64::new(0),
            last_adjustment: Mutex::new(Instant::now()),
        }
    }

    fn total_budget(&self) -> usize {
        self.total_budget_bytes.load(Ordering::Relaxed) as usize
    }

    fn current_usage(&self) -> usize {
        self.current_usage_bytes.load(Ordering::Relaxed) as usize
    }

    fn add_usage(&self, bytes: usize) {
        self.current_usage_bytes
            .fetch_add(bytes as u64, Ordering::Relaxed);
    }

    fn sub_usage(&self, bytes: usize) {
        self.current_usage_bytes
            .fetch_sub(bytes as u64, Ordering::Relaxed);
    }

    fn adjust_budget(&self, new_budget_mb: usize) {
        self.total_budget_bytes
            .store((new_budget_mb * 1024 * 1024) as u64, Ordering::Relaxed);
    }

    fn usage_percent(&self) -> usize {
        let total = self.total_budget();
        if total == 0 {
            return 0;
        }
        (self.current_usage() * 100) / total
    }

    fn should_reduce(&self, threshold_percent: usize) -> bool {
        self.usage_percent() > threshold_percent
    }
}

static UNIFIED_MEMORY_BUDGET: OnceLock<UnifiedMemoryBudget> = OnceLock::new();

fn unified_memory_budget() -> &'static UnifiedMemoryBudget {
    UNIFIED_MEMORY_BUDGET.get_or_init(|| {
        let tuning = engine_tuning();
        UnifiedMemoryBudget::new(tuning.unified_memory_budget_mb)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CacheTier {
    Cold,
    Warm,
    Hot,
}

#[derive(Clone, Debug)]
struct CacheEntryMetadata {
    access_count: u32,
    last_access: Instant,
    tier: CacheTier,
}

impl CacheEntryMetadata {
    fn new() -> Self {
        Self {
            access_count: 1,
            last_access: Instant::now(),
            tier: CacheTier::Cold,
        }
    }

    fn record_access(&mut self) {
        self.access_count = self.access_count.saturating_add(1);
        self.last_access = Instant::now();
        self.update_tier();
    }

    fn update_tier(&mut self) {
        self.tier = if self.access_count >= CACHE_TIER_HOT_ACCESS_THRESHOLD {
            CacheTier::Hot
        } else if self.access_count >= CACHE_TIER_WARM_ACCESS_THRESHOLD {
            CacheTier::Warm
        } else {
            CacheTier::Cold
        };
    }

    fn age_seconds(&self) -> u64 {
        self.last_access.elapsed().as_secs()
    }
}

pub(super) static LATEST_LOOKUP_REQUEST_ID: AtomicU64 = AtomicU64::new(0);
static LOOKUP_PROFILE_FAST_SAMPLE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Cancellation domain owned by one lookup session. IPC clients use this
/// instead of the process-global request id so activity in one application
/// cannot cancel a still-current lookup in another application.
#[derive(Clone, Debug)]
pub(crate) struct LookupCancellationToken {
    latest_generation: Arc<AtomicU64>,
}

impl Default for LookupCancellationToken {
    fn default() -> Self {
        Self {
            latest_generation: Arc::new(AtomicU64::new(0)),
        }
    }
}

impl LookupCancellationToken {
    pub(crate) fn next_generation(&self) -> u64 {
        self.latest_generation
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1)
            .max(1)
    }

    pub(crate) fn publish(&self, generation: u64) {
        if generation == 0 {
            return;
        }
        let _ = self
            .latest_generation
            .try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                (generation > current).then_some(generation)
            });
    }

    #[inline]
    pub(crate) fn is_superseded(&self, generation: u64) -> bool {
        generation != 0 && self.latest_generation.load(Ordering::Acquire) > generation
    }
}

thread_local! {
    static LOOKUP_CANCELLATION_SCOPE: RefCell<Option<(LookupCancellationToken, u64)>> =
        const { RefCell::new(None) };
}

pub(crate) struct LookupCancellationScope {
    previous: Option<(LookupCancellationToken, u64)>,
}

impl LookupCancellationScope {
    pub(crate) fn enter(token: LookupCancellationToken, generation: u64) -> Self {
        token.publish(generation);
        let previous =
            LOOKUP_CANCELLATION_SCOPE.with(|scope| scope.borrow_mut().replace((token, generation)));
        Self { previous }
    }
}

impl Drop for LookupCancellationScope {
    fn drop(&mut self) {
        LOOKUP_CANCELLATION_SCOPE.with(|scope| {
            *scope.borrow_mut() = self.previous.take();
        });
    }
}

const LOOKUP_PROFILE_SLOW_THRESHOLD_US: u128 = 20_000;
const LOOKUP_PROFILE_FAST_SAMPLE_MASK: u64 = 0x3f;

pub(super) fn engine_tuning() -> EngineTuning {
    crate::runtime_config::snapshot().engine_tuning
}

pub(crate) fn parse_engine_tuning_ini(text: &str) -> EngineTuning {
    let mut tuning = EngineTuning::default();
    let mut in_engine_section = false;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if let Some(section) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            in_engine_section = section.trim().eq_ignore_ascii_case("engine");
            continue;
        }
        if !in_engine_section {
            continue;
        }
        let Some((key, value_str)) = line.split_once('=') else {
            continue;
        };
        let value_part = value_str.split([';', '#']).next().unwrap_or("").trim();

        match key.trim().to_ascii_lowercase().as_str() {
            "prefix_cache_capacity" => {
                if let Ok(value) = value_part.parse::<usize>() {
                    tuning.prefix_cache_capacity = value.clamp(8, 512);
                }
            }
            "final_lookup_cache_capacity" => {
                if let Ok(value) = value_part.parse::<usize>() {
                    tuning.final_lookup_cache_capacity = value.clamp(8, 512);
                }
            }
            "short_lookup_cache_capacity" => {
                if let Ok(value) = value_part.parse::<usize>() {
                    tuning.short_lookup_cache_capacity = value.clamp(8, 512);
                }
            }
            "long_lookup_soft_budget_ms" => {
                if let Ok(value) = value_part.parse::<usize>() {
                    tuning.long_lookup_soft_budget =
                        Duration::from_millis(value.clamp(1, 50) as u64);
                }
            }
            "long_lookup_min_first_batch_candidates" => {
                if let Ok(value) = value_part.parse::<usize>() {
                    tuning.long_lookup_min_first_batch_candidates =
                        value.clamp(1, TSF_MAX_CANDIDATES);
                }
            }
            "unified_memory_budget_mb" => {
                if let Ok(value) = value_part.parse::<usize>() {
                    tuning.unified_memory_budget_mb = value.clamp(16, 256);
                }
            }
            "enable_dynamic_capacity" => {
                tuning.enable_dynamic_capacity =
                    value_part.eq_ignore_ascii_case("true") || value_part == "1";
            }
            "enable_cache_prewarming" => {
                tuning.enable_cache_prewarming =
                    value_part.eq_ignore_ascii_case("true") || value_part == "1";
            }
            "memory_pressure_threshold_percent" => {
                if let Ok(value) = value_part.parse::<usize>() {
                    tuning.memory_pressure_threshold_percent = value.clamp(50, 95);
                }
            }
            _ => {}
        }
    }
    tuning
}

pub(super) fn nonzero_capacity(capacity: usize) -> NonZeroUsize {
    NonZeroUsize::new(capacity.max(1)).expect("LRU capacity is clamped above zero")
}

pub(crate) fn publish_latest_lookup_request_id(request_id: u64) {
    if request_id == 0 {
        return;
    }
    let published_to_session = LOOKUP_CANCELLATION_SCOPE.with(|scope| {
        let scope = scope.borrow();
        if let Some((token, _)) = scope.as_ref() {
            token.publish(request_id);
            true
        } else {
            false
        }
    });
    if published_to_session {
        return;
    }
    let _ = LATEST_LOOKUP_REQUEST_ID.try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
        (request_id > current).then_some(request_id)
    });
}

/// Allocate a process-local generation for IPC lookup work.
///
/// Wire request ids are useful for diagnostics, but older clients and
/// internal background lookups may send zero. A server-side generation makes
/// every IPC lookup cancellable and avoids comparing ids from different
/// client processes.
pub(crate) fn next_lookup_request_generation() -> u64 {
    let mut current = LATEST_LOOKUP_REQUEST_ID.load(Ordering::Acquire);
    loop {
        let next = current.wrapping_add(1).max(1);
        match LATEST_LOOKUP_REQUEST_ID.compare_exchange_weak(
            current,
            next,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => return next,
            Err(observed) => current = observed,
        }
    }
}

#[inline]
pub(crate) fn lookup_request_superseded(request_id: u64) -> bool {
    if request_id == 0 {
        return false;
    }
    LOOKUP_CANCELLATION_SCOPE.with(|scope| {
        scope.borrow().as_ref().map_or_else(
            || LATEST_LOOKUP_REQUEST_ID.load(Ordering::Acquire) > request_id,
            |(token, generation)| *generation != request_id || token.is_superseded(request_id),
        )
    })
}

#[inline]
pub(crate) fn current_lookup_request_superseded() -> bool {
    LOOKUP_CANCELLATION_SCOPE.with(|scope| {
        scope
            .borrow()
            .as_ref()
            .is_some_and(|(token, generation)| token.is_superseded(*generation))
    })
}

/// LRU cache keyed by abbreviation or pinyin prefix, yielding pre-ranked
/// phrase lists.  Backed by the `lru` crate for O(1) access and eviction.
pub(super) struct PrefixLruCache {
    inner: LruCache<String, Arc<[ThuoclEntry]>>,
}

impl Default for PrefixLruCache {
    fn default() -> Self {
        // Capacity set by `engine_tuning()` at construction time; provide a
        // reasonable floor so the default-constructed cache is usable.
        Self {
            inner: LruCache::new(nonzero_capacity(DEFAULT_PREFIX_CACHE_CAPACITY)),
        }
    }
}

#[derive(Default)]
pub(super) struct MixedExpansionLruCache {
    order: VecDeque<String>,
    map: HashMap<String, Arc<[MixedPinyinKeyExpansion]>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct MixedCompletionScoreCacheKey {
    full_key: String,
    compositional_suffix: bool,
    user_clock: u64,
    cache_epoch: u64,
}

pub(super) struct MixedCompletionScoreCache {
    map: LruCache<MixedCompletionScoreCacheKey, f64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct FinalLookupCacheKey {
    input: String,
    mode_flags: u32,
    cache_epoch: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct ShortLookupCacheKey {
    input: String,
    mode_flags: u32,
    cache_epoch: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum RerankScoreKind {
    PhrasePath,
    ContextBonus,
    WordTransition,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct RerankScoreCacheKey {
    kind: RerankScoreKind,
    phrase: String,
    cache_epoch: u64,
    context: Vec<String>,
}

impl LookupKey for FinalLookupCacheKey {
    fn input(&self) -> &str {
        &self.input
    }
    fn count_hit(hit: bool) {
        let metrics = cache_metrics();
        let counter = if hit {
            &metrics.final_lookup_cache_hits
        } else {
            &metrics.final_lookup_cache_misses
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }
}

impl LookupKey for ShortLookupCacheKey {
    fn input(&self) -> &str {
        &self.input
    }
    fn count_hit(hit: bool) {
        let metrics = cache_metrics();
        let counter = if hit {
            &metrics.short_lookup_cache_hits
        } else {
            &metrics.short_lookup_cache_misses
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }
}

pub(super) struct LookupCache<K> {
    map: LruCache<K, CachedLookupResult>,
    bytes: usize,
}

pub(super) type FinalLookupCache = LookupCache<FinalLookupCacheKey>;
pub(super) type ShortLookupCache = LookupCache<ShortLookupCacheKey>;

pub(super) trait LookupKey {
    fn input(&self) -> &str;
    fn count_hit(hit: bool);
}

/// 冷路径对二字意图应用的完整分页编排方式。缓存命中路径需要重放同样的
/// 编排，保证冷/热两条路径的候选页面结构一致（否则热路径上二字词会退化为
/// 一整块 exact_later，不再与单字逐页交错）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TwoCharDensityReplay {
    /// 全拼输入：每页 page_size-1 个二字词 + 单字填空，前 3 页保持交错。
    FullPinyin,
    /// 简拼/混拼输入：每页至少 2 个二字词，候选充足时可达 4 个。
    Minimum,
}

const LOOKUP_CACHE_MAX_BYTES: usize = 8 * 1024 * 1024;

#[cfg(test)]
mod memory_budget_tests {
    use super::*;

    #[test]
    fn lookup_capacity_replacement_and_invalidations_release_bytes() {
        let mut cache = ShortLookupCache::new(1);
        let key = short_lookup_cache_key("ni", 0, 0);
        let payload = LookupPayload::shared(vec![RankedCandidate {
            phrase: "你".into(),
            score: 1.0,
            meta: CandidateMeta::default(),
        }]);
        for _ in 0..2 {
            cache.insert(key.clone(), payload.clone(), None, None);
        }
        assert_eq!(cache.bytes, cache.map.peek(&key).unwrap().bytes);
        for _ in 0..CACHE_TIER_HOT_ACCESS_THRESHOLD {
            cache.get(&key).unwrap();
        }
        assert_eq!(cache.map.peek(&key).unwrap().metadata.tier, CacheTier::Hot);
        let next = short_lookup_cache_key("hao", 0, 0);
        cache.insert(next.clone(), payload.clone(), None, None);
        assert_eq!(cache.bytes, cache.map.peek(&next).unwrap().bytes);
        cache.evict_readings(&["hao".into()]);
        assert_eq!(cache.bytes, 0);
        cache.insert(key.clone(), payload.clone(), None, None);
        cache.evict_affected(&["你".into()]);
        assert_eq!(cache.bytes, 0);
        cache.insert(key, payload.clone(), None, None);
        cache.clear();
        assert_eq!(cache.bytes, 0);
        assert_eq!(Arc::strong_count(&payload), 1);
    }

    #[test]
    fn prewarm_history_is_bounded() {
        let tracker = CachePrewarmTracker::new();
        for n in 0..HOT_KEY_LIMIT + 10 {
            tracker.record_access(&n.to_string());
        }
        assert_eq!(tracker.hot_keys.lock().unwrap().len(), HOT_KEY_LIMIT);
    }

    #[test]
    fn candidate_cache_evicts_by_bytes_and_keeps_latest() {
        let mut cache = FinalLookupCache::new(512);
        for index in 0..12 {
            let key = FinalLookupCacheKey {
                input: index.to_string(),
                mode_flags: 0,
                cache_epoch: 0,
            };
            cache.insert(
                key,
                LookupPayload::shared(vec![RankedCandidate {
                    phrase: "a".repeat(1024 * 1024),
                    score: 1.0,
                    meta: CandidateMeta::default(),
                }]),
                None,
                None,
            );
        }
        assert!(
            cache
                .map
                .iter()
                .map(|(_, entry)| entry.bytes)
                .sum::<usize>()
                <= LOOKUP_CACHE_MAX_BYTES
        );
        assert!(cache.map.len() < 12);
        assert!(cache
            .get(&FinalLookupCacheKey {
                input: "11".into(),
                mode_flags: 0,
                cache_epoch: 0
            })
            .is_some());
    }

    #[test]
    fn oversized_candidate_does_not_displace_useful_short_cache() {
        let mut cache = ShortLookupCache::new(512);
        let key = ShortLookupCacheKey {
            input: "ni".into(),
            mode_flags: 0,
            cache_epoch: 0,
        };
        cache.insert(
            key.clone(),
            LookupPayload::shared(vec![RankedCandidate {
                phrase: "你".into(),
                score: 1.0,
                meta: CandidateMeta::default(),
            }]),
            None,
            None,
        );
        cache.insert(
            ShortLookupCacheKey {
                input: "large".into(),
                mode_flags: 0,
                cache_epoch: 0,
            },
            LookupPayload::shared(vec![RankedCandidate {
                phrase: "a".repeat(LOOKUP_CACHE_MAX_BYTES),
                score: 1.0,
                meta: CandidateMeta::default(),
            }]),
            None,
            None,
        );
        assert_eq!(cache.map.len(), 1);
        assert_eq!(cache.get(&key).unwrap().0[0].phrase, "你");
    }

    #[test]
    fn unified_memory_budget_tracks_usage() {
        let budget = UnifiedMemoryBudget::new(32);
        assert_eq!(budget.total_budget(), 32 * 1024 * 1024);
        assert_eq!(budget.current_usage(), 0);

        budget.add_usage(1024 * 1024);
        assert_eq!(budget.current_usage(), 1024 * 1024);

        budget.sub_usage(512 * 1024);
        assert_eq!(budget.current_usage(), 512 * 1024);

        assert!(budget.usage_percent() < 2);
    }

    #[test]
    fn cache_entry_metadata_tracks_access_and_tier() {
        let mut metadata = CacheEntryMetadata::new();
        assert_eq!(metadata.tier, CacheTier::Cold);
        assert_eq!(metadata.access_count, 1);

        metadata.record_access();
        metadata.record_access();
        assert_eq!(metadata.access_count, 3);
        assert_eq!(metadata.tier, CacheTier::Warm);

        for _ in 0..10 {
            metadata.record_access();
        }
        assert_eq!(metadata.tier, CacheTier::Hot);
        assert!(metadata.access_count >= CACHE_TIER_HOT_ACCESS_THRESHOLD);
    }

    #[test]
    fn prewarm_tracker_identifies_hot_keys() {
        let tracker = CachePrewarmTracker::new();

        for _ in 0..5 {
            tracker.record_access("hello");
        }
        tracker.record_access("world");

        let hot_keys = tracker.get_top_hot_keys(10);
        assert_eq!(hot_keys.len(), 2);
        assert_eq!(hot_keys[0].key, "hello");
        assert_eq!(hot_keys[0].access_count, 5);
    }

    #[test]
    fn engine_tuning_parses_new_config_options() {
        let ini_content = r#"
[engine]
unified_memory_budget_mb=64
enable_dynamic_capacity=true
enable_cache_prewarming=true
memory_pressure_threshold_percent=85
prefix_cache_capacity=256
"#;
        let tuning = parse_engine_tuning_ini(ini_content);
        assert_eq!(tuning.unified_memory_budget_mb, 64);
        assert!(tuning.enable_dynamic_capacity);
        assert!(tuning.enable_cache_prewarming);
        assert_eq!(tuning.memory_pressure_threshold_percent, 85);
        assert_eq!(tuning.prefix_cache_capacity, 256);
    }
}

fn lookup_cache_entry_bytes(input: &str, candidates: &[RankedCandidate]) -> usize {
    input.len()
        + std::mem::size_of::<CachedLookupResult>()
        + candidates
            .iter()
            .map(|candidate| {
                std::mem::size_of::<RankedCandidate>()
                    + candidate.phrase.capacity()
                    + candidate
                        .meta
                        .correction_target
                        .as_ref()
                        .map_or(0, String::capacity)
                    + candidate.meta.display.as_ref().map_or(0, String::capacity)
            })
            .sum::<usize>()
}

// The two LRUs can refer to the same allocation. Charge it once globally
// and release it when the last owner disappears, including clear and drop.
pub(super) struct LookupPayload {
    presentation: Option<(u64, usize)>,
    candidates: Vec<RankedCandidate>,
    bytes: usize,
}

impl LookupPayload {
    #[cfg(test)]
    fn shared(candidates: Vec<RankedCandidate>) -> Arc<Self> {
        Self::with_presentation(candidates, None)
    }

    pub(super) fn with_presentation(
        candidates: Vec<RankedCandidate>,
        presentation: Option<(u64, usize)>,
    ) -> Arc<Self> {
        let bytes = lookup_cache_entry_bytes("", &candidates)
            - std::mem::size_of::<CachedLookupResult>()
            + std::mem::size_of::<Self>()
            + (candidates.capacity() - candidates.len()) * std::mem::size_of::<RankedCandidate>();
        unified_memory_budget().add_usage(bytes);
        Arc::new(Self {
            candidates,
            bytes,
            presentation,
        })
    }
}

impl Drop for LookupPayload {
    fn drop(&mut self) {
        unified_memory_budget().sub_usage(self.bytes);
    }
}

struct CachedLookupResult {
    bytes: usize,
    payload: Arc<LookupPayload>,
    visible_short_intent: Option<usize>,
    two_char_density_replay: Option<TwoCharDensityReplay>,
    metadata: CacheEntryMetadata,
}

impl Drop for CachedLookupResult {
    fn drop(&mut self) {
        unified_memory_budget().sub_usage(self.bytes - self.payload.bytes);
    }
}

const HOT_KEY_LIMIT: usize = 2048;

struct CachePrewarmEntry {
    key: String,
    access_count: u32,
}

struct CachePrewarmTracker {
    hot_keys: Mutex<LruCache<String, u32>>,
    prewarmed: Mutex<LruCache<String, ()>>,
}

impl CachePrewarmTracker {
    fn new() -> Self {
        Self {
            hot_keys: Mutex::new(LruCache::new(nonzero_capacity(HOT_KEY_LIMIT))),
            prewarmed: Mutex::new(LruCache::new(nonzero_capacity(HOT_KEY_LIMIT))),
        }
    }

    fn record_access(&self, key: &str) {
        // Telemetry must not stall input behind another reader.
        if key.len() > 64 {
            return;
        }
        if let Ok(mut hot_keys) = self.hot_keys.try_lock() {
            if let Some(count) = hot_keys.get_mut(key) {
                *count = count.saturating_add(1);
            } else {
                hot_keys.put(key.to_owned(), 1);
            }
        }
    }

    fn should_prewarm(&self, key: &str) -> bool {
        if let Ok(prewarmed) = self.prewarmed.lock() {
            if prewarmed.contains(key) {
                return false;
            }
        }
        if let Ok(hot_keys) = self.hot_keys.lock() {
            if let Some(&count) = hot_keys.peek(key) {
                return count >= CACHE_TIER_HOT_ACCESS_THRESHOLD;
            }
        }
        false
    }

    fn mark_prewarmed(&self, key: &str) {
        if let Ok(mut prewarmed) = self.prewarmed.lock() {
            prewarmed.put(key.to_string(), ());
        }
    }

    fn get_top_hot_keys(&self, limit: usize) -> Vec<CachePrewarmEntry> {
        if let Ok(hot_keys) = self.hot_keys.lock() {
            let mut entries: Vec<_> = hot_keys
                .iter()
                .map(|(k, &count)| CachePrewarmEntry {
                    key: k.clone(),
                    access_count: count,
                })
                .collect();
            entries.sort_by(|a, b| b.access_count.cmp(&a.access_count));
            entries.truncate(limit);
            entries
        } else {
            Vec::new()
        }
    }
}

static PREWARM_TRACKER: OnceLock<CachePrewarmTracker> = OnceLock::new();

fn prewarm_tracker() -> &'static CachePrewarmTracker {
    PREWARM_TRACKER.get_or_init(CachePrewarmTracker::new)
}

pub(super) struct RerankScoreCache {
    map: LruCache<RerankScoreCacheKey, f64>,
}

/// True when `phrase` can be affected by a learn/feedback event touching any
/// of `affected` phrases.  Single-char phrases use exact matching so common
/// characters cannot evict nearly every entry; longer phrases match on
/// containment because a frequency bump for `a` also shifts the path score of
/// any longer phrase that embeds `a` as a segmentation span.
fn affected_matches_phrase(affected: &[String], phrase: &str) -> bool {
    affected.iter().any(|a| {
        if a.chars().count() < 2 {
            phrase == a
        } else {
            // 双向包含：学习/反馈影响词 a 后，包含 a 作为分词跨度的长短语，
            // 以及被 a 包含的词（如词序列 token）对应的上下文缓存都会失效。
            phrase.contains(a.as_str()) || a.contains(phrase)
        }
    })
}

impl MixedCompletionScoreCache {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            map: LruCache::new(nonzero_capacity(capacity)),
        }
    }

    pub(super) fn clear(&mut self) {
        self.map.clear();
    }

    pub(super) fn get(&mut self, key: &MixedCompletionScoreCacheKey) -> Option<f64> {
        let result = self.map.get(key).copied();
        let metrics = cache_metrics();
        if result.is_some() {
            metrics
                .rerank_score_cache_hits
                .fetch_add(1, Ordering::Relaxed);
        } else {
            metrics
                .rerank_score_cache_misses
                .fetch_add(1, Ordering::Relaxed);
        }
        result
    }

    pub(super) fn insert(&mut self, key: MixedCompletionScoreCacheKey, score: f64) {
        if score.is_finite() {
            self.map.put(key, score);
        }
    }
}

impl Default for MixedCompletionScoreCache {
    fn default() -> Self {
        Self::new(MIXED_COMPLETION_SCORE_CACHE_CAPACITY)
    }
}

pub(super) fn adjust_cache_capacities_for_system_memory() {
    let tuning = engine_tuning();
    if !tuning.enable_dynamic_capacity {
        return;
    }

    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

        let mut mem_status = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            dwMemoryLoad: 0,
            ullTotalPhys: 0,
            ullAvailPhys: 0,
            ullTotalPageFile: 0,
            ullAvailPageFile: 0,
            ullTotalVirtual: 0,
            ullAvailVirtual: 0,
            ullAvailExtendedVirtual: 0,
        };

        unsafe {
            if GlobalMemoryStatusEx(&mut mem_status) != 0 {
                let total_mb = (mem_status.ullTotalPhys / (1024 * 1024)) as usize;
                let available_mb = (mem_status.ullAvailPhys / (1024 * 1024)) as usize;
                let memory_load = mem_status.dwMemoryLoad as usize;

                let adjusted_budget = if total_mb >= 16384 {
                    64
                } else if total_mb >= 8192 {
                    48
                } else if total_mb >= 4096 {
                    32
                } else {
                    16
                };

                let budget = unified_memory_budget();
                if memory_load > tuning.memory_pressure_threshold_percent && available_mb < 1024 {
                    budget.adjust_budget(adjusted_budget / 2);
                } else {
                    budget.adjust_budget(adjusted_budget);
                }
            }
        }
    }
}

pub(super) fn get_cache_statistics() -> String {
    let budget = unified_memory_budget();
    format!(
        "total_budget={}MB current_usage={}MB usage_percent={}%",
        budget.total_budget() / (1024 * 1024),
        budget.current_usage() / (1024 * 1024),
        budget.usage_percent()
    )
}

#[derive(Clone, Debug)]
pub(super) struct LookupStabilityState {
    pub(super) key: String,
    pub(super) top_phrases: Vec<String>,
}

impl<K: LookupKey + Eq + std::hash::Hash + Clone> LookupCache<K> {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            map: LruCache::new(nonzero_capacity(capacity)),
            bytes: 0,
        }
    }

    pub(super) fn clear(&mut self) {
        self.map.clear();
        self.bytes = 0;
    }

    pub(super) fn get(
        &mut self,
        key: &K,
    ) -> Option<(
        Vec<RankedCandidate>,
        Option<usize>,
        Option<TwoCharDensityReplay>,
        Option<(u64, usize)>,
    )> {
        let result = self.map.get_mut(key);
        K::count_hit(result.is_some());
        let cached = result?;
        cached.metadata.record_access();
        if engine_tuning().enable_cache_prewarming {
            prewarm_tracker().record_access(key.input());
        }
        // Context reranking and page layout mutate this request's private view.
        Some((
            cached.payload.candidates.clone(),
            cached.visible_short_intent,
            cached.two_char_density_replay,
            cached.payload.presentation,
        ))
    }

    pub(super) fn insert(
        &mut self,
        key: K,
        payload: Arc<LookupPayload>,
        visible_short_intent: Option<usize>,
        two_char_density_replay: Option<TwoCharDensityReplay>,
    ) {
        let budget = unified_memory_budget();
        let tuning = engine_tuning();
        let limit = if tuning.enable_dynamic_capacity {
            (budget.total_budget() / 4).min(LOOKUP_CACHE_MAX_BYTES)
        } else {
            LOOKUP_CACHE_MAX_BYTES
        };
        let overhead = key.input().len()
            + std::mem::size_of::<K>()
            + std::mem::size_of::<CachedLookupResult>();
        let bytes = overhead + payload.bytes;
        if payload.candidates.is_empty() || bytes > limit {
            return;
        }
        budget.add_usage(overhead);
        self.bytes += bytes;
        let metrics = cache_metrics();
        let replacing = self.map.contains(&key);
        if let Some((_, old)) = self.map.push(
            key,
            CachedLookupResult {
                bytes,
                payload,
                visible_short_intent,
                two_char_density_replay,
                metadata: CacheEntryMetadata::new(),
            },
        ) {
            self.bytes -= old.bytes;
            if !replacing {
                metrics.cache_evictions.fetch_add(1, Ordering::Relaxed);
            }
        }
        metrics.update_peak_memory(budget.current_usage() as u64);
        let pressure = tuning.enable_dynamic_capacity
            && budget.should_reduce(tuning.memory_pressure_threshold_percent);
        let target = if pressure { limit / 2 } else { limit };
        if self.bytes <= target {
            return;
        }
        if pressure {
            let cold: Vec<_> = self
                .map
                .iter()
                .rev()
                .filter(|(_, v)| {
                    v.metadata.tier == CacheTier::Cold && v.metadata.age_seconds() > 60
                })
                .take(self.map.len() / 4)
                .map(|(key, _)| key.clone())
                .collect();
            for key in cold {
                self.remove(&key);
                metrics.cache_evictions.fetch_add(1, Ordering::Relaxed);
                if self.bytes <= target {
                    return;
                }
            }
        }
        while self.bytes > target {
            let Some((_, old)) = self.map.pop_lru() else {
                break;
            };
            self.bytes -= old.bytes;
            metrics.cache_evictions.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn remove(&mut self, key: &K) {
        if let Some(old) = self.map.pop(key) {
            self.bytes -= old.bytes;
        }
    }

    pub(super) fn evict_readings(&mut self, readings: &[String]) {
        if readings.is_empty() || self.map.is_empty() {
            return;
        }
        let indexed = (readings.len() > 8)
            .then(|| readings.iter().map(String::as_str).collect::<HashSet<_>>());
        let keys: Vec<_> = self
            .map
            .iter()
            .filter(|(key, _)| {
                let input = key.input();
                let normalized;
                let compact = if input.bytes().all(|b| b.is_ascii_lowercase()) {
                    input
                } else {
                    normalized = compact_lookup_key(input);
                    &normalized
                };
                indexed.as_ref().map_or_else(
                    || readings.iter().any(|r| r == compact),
                    |set| set.contains(compact),
                )
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in keys {
            self.remove(&key);
        }
    }

    pub(super) fn evict_affected(&mut self, affected: &[String]) {
        if affected.is_empty() {
            return;
        }
        let keys: Vec<_> = self
            .map
            .iter()
            .filter(|(_, cached)| {
                cached
                    .payload
                    .candidates
                    .iter()
                    .any(|c| affected_matches_phrase(affected, &c.phrase))
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in keys {
            self.remove(&key);
        }
    }
}

impl RerankScoreCache {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            map: LruCache::new(nonzero_capacity(capacity)),
        }
    }

    pub(super) fn clear(&mut self) {
        self.map.clear();
    }

    pub(super) fn get(&mut self, key: &RerankScoreCacheKey) -> Option<f64> {
        self.map.get(key).copied()
    }

    pub(super) fn insert(&mut self, key: RerankScoreCacheKey, score: f64) {
        if score.is_finite() {
            self.map.put(key, score);
        }
    }

    /// 驱逐 phrase 命中或上下文命中受影响词条的评分项。上下文词同样走
    /// affected_matches_phrase，保证学习了一个词后，依赖该词作为上文的
    /// context_bonus 缓存也会被剔除。
    pub(super) fn evict_affected(&mut self, affected: &[String]) {
        if affected.is_empty() {
            return;
        }
        let stale_keys: Vec<RerankScoreCacheKey> = self
            .map
            .iter()
            .filter(|(key, _)| {
                affected_matches_phrase(affected, &key.phrase)
                    || key
                        .context
                        .iter()
                        .any(|w| affected_matches_phrase(affected, w))
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in stale_keys {
            self.map.pop(&key);
        }
    }
}

impl Default for FinalLookupCache {
    fn default() -> Self {
        Self::new(engine_tuning().final_lookup_cache_capacity)
    }
}

impl Default for ShortLookupCache {
    fn default() -> Self {
        Self::new(engine_tuning().short_lookup_cache_capacity)
    }
}

impl Default for RerankScoreCache {
    fn default() -> Self {
        Self::new(RERANK_SCORE_CACHE_CAPACITY)
    }
}

pub(super) struct LookupProfiler {
    input: String,
    request_id: u64,
    started: Instant,
    last_mark: Instant,
    marks: Vec<(&'static str, u128)>,
}

pub(super) struct LookupSoftBudget {
    pub(super) interactive_first_pass: bool,
    started: Instant,
    request_id: u64,
    enabled: bool,
    limited: bool,
    cancelled: bool,
    limited_stage: Option<&'static str>,
    soft_budget: Duration,
    min_first_batch_candidates: usize,
}

pub(super) struct CorrectionWorkBudget {
    started: Instant,
    request_id: u64,
    limit: Duration,
    cancelled: bool,
}

impl CorrectionWorkBudget {
    pub(super) fn new(request_id: u64, input_chars: usize) -> Self {
        Self {
            started: Instant::now(),
            request_id,
            // Correction is a fallback path. On long readings cap its work
            // more aggressively so the full retry cannot monopolize the
            // shared engine after the visible first page is already shown.
            limit: Duration::from_millis(if input_chars >= 8 { 4 } else { 10 }),
            cancelled: false,
        }
    }

    #[inline]
    pub(super) fn should_stop(&mut self, iteration: usize) -> bool {
        if iteration != 0 && !iteration.is_multiple_of(8) {
            return false;
        }
        if lookup_request_superseded(self.request_id) {
            self.cancelled = true;
            return true;
        }
        self.started.elapsed() >= self.limit
    }

    pub(super) fn was_cancelled(&self) -> bool {
        self.cancelled
    }
}

impl LookupSoftBudget {
    pub(super) fn new(input_chars: usize, disabled: bool, request_id: u64) -> Self {
        let tuning = engine_tuning();
        Self {
            started: Instant::now(),
            request_id,
            interactive_first_pass: request_id != 0 && !disabled,
            enabled: request_id != 0
                && !disabled
                && input_chars >= LONG_LOOKUP_SOFT_BUDGET_INPUT_LEN,
            limited: false,
            cancelled: false,
            limited_stage: None,
            soft_budget: tuning.long_lookup_soft_budget,
            min_first_batch_candidates: tuning.long_lookup_min_first_batch_candidates,
        }
    }

    pub(super) fn should_yield(&mut self, candidate_count: usize) -> bool {
        if lookup_request_superseded(self.request_id) {
            self.limited = true;
            self.cancelled = true;
            self.limited_stage.get_or_insert("superseded");
            return true;
        }
        if !self.enabled || candidate_count < self.min_first_batch_candidates {
            return false;
        }
        if self.started.elapsed() < self.soft_budget {
            return false;
        }
        self.limited = true;
        self.limited_stage.get_or_insert("candidate_budget");
        true
    }

    pub(super) fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Stops a single expensive inner loop once the first-batch deadline has
    /// elapsed. Unlike `should_yield_stage`, this does not require the outer
    /// candidate map to be full because mixed expansions materialize their
    /// candidates only after the inner loop returns.
    pub(super) fn should_stop_expensive_work(&mut self, stage: &'static str) -> bool {
        if lookup_request_superseded(self.request_id) {
            self.limited = true;
            self.cancelled = true;
            self.limited_stage.get_or_insert("superseded");
            return true;
        }
        if !self.enabled || self.started.elapsed() < self.soft_budget {
            return false;
        }
        self.limited = true;
        self.limited_stage.get_or_insert(stage);
        true
    }

    pub(super) fn should_yield_stage(
        &mut self,
        stage: &'static str,
        candidate_count: usize,
    ) -> bool {
        if lookup_request_superseded(self.request_id) {
            self.limited = true;
            self.cancelled = true;
            self.limited_stage.get_or_insert("superseded");
            return true;
        }
        if !self.enabled || candidate_count == 0 {
            return false;
        }
        if self.started.elapsed() < self.soft_budget {
            return false;
        }
        self.limited = true;
        self.limited_stage.get_or_insert(stage);
        true
    }

    pub(super) fn should_defer_first_batch_stage(
        &mut self,
        stage: &'static str,
        candidate_count: usize,
    ) -> bool {
        if lookup_request_superseded(self.request_id) {
            self.limited = true;
            self.cancelled = true;
            self.limited_stage.get_or_insert("superseded");
            return true;
        }
        if !self.enabled || candidate_count < self.min_first_batch_candidates {
            return false;
        }
        if self.limited && !self.cancelled {
            self.limited_stage.get_or_insert(stage);
            return true;
        }
        let entering_expensive_tail = stage == "first_batch_decode";
        if !entering_expensive_tail && self.started.elapsed() < self.soft_budget {
            return false;
        }
        self.limited = true;
        self.limited_stage.get_or_insert(stage);
        true
    }

    pub(super) fn was_limited(&self) -> bool {
        self.limited
    }

    pub(super) fn was_cancelled(&self) -> bool {
        self.cancelled
    }

    pub(super) fn limited_stage(&self) -> Option<&'static str> {
        self.limited_stage
    }
}

pub(super) fn perf_log_enabled() -> bool {
    runtime_log::perf_enabled()
}

pub(super) fn final_lookup_cache_key(
    raw: &str,
    mode_flags: u32,
    cache_epoch: u64,
) -> FinalLookupCacheKey {
    FinalLookupCacheKey {
        input: raw.to_string(),
        mode_flags,
        cache_epoch,
    }
}

pub(super) fn short_lookup_cache_key(
    compact_key: &str,
    mode_flags: u32,
    cache_epoch: u64,
) -> ShortLookupCacheKey {
    ShortLookupCacheKey {
        input: compact_key.to_string(),
        mode_flags,
        cache_epoch,
    }
}

pub(super) fn rerank_score_cache_key(
    kind: RerankScoreKind,
    phrase: &str,
    cache_epoch: u64,
    context: Vec<String>,
) -> RerankScoreCacheKey {
    RerankScoreCacheKey {
        kind,
        phrase: phrase.to_string(),
        cache_epoch,
        context,
    }
}

pub(super) fn mixed_completion_score_cache_key(
    full_key: &str,
    compositional_suffix: bool,
    user_clock: u64,
    cache_epoch: u64,
) -> MixedCompletionScoreCacheKey {
    MixedCompletionScoreCacheKey {
        full_key: full_key.to_string(),
        compositional_suffix,
        user_clock,
        cache_epoch,
    }
}

pub(super) fn lookup_stability_state_from_candidates(
    compact_key: &str,
    candidates: &[RankedCandidate],
) -> Option<LookupStabilityState> {
    let top_phrases = candidates
        .iter()
        .take(LOOKUP_STABILITY_TOP_N)
        .map(|item| item.phrase.clone())
        .collect::<Vec<_>>();
    (!top_phrases.is_empty()).then(|| LookupStabilityState {
        key: compact_key.to_string(),
        top_phrases,
    })
}

pub(super) fn is_short_lookup_cacheable(
    raw: &str,
    compact_key: &str,
    direct_input_shortcut: bool,
) -> bool {
    !direct_input_shortcut
        && !compact_key.is_empty()
        && compact_key.chars().count() <= SHORT_LOOKUP_CACHE_MAX_INPUT_CHARS
        && raw.chars().all(|ch| ch.is_ascii_alphabetic())
        && raw.chars().count() == compact_key.chars().count()
}

pub(super) fn is_final_lookup_cacheable(raw: &str, direct_input_shortcut: bool) -> bool {
    !raw.is_empty()
        && !direct_input_shortcut
        && !raw.starts_with("vv")
        && raw
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '\'' || ch == ' ')
}

impl LookupProfiler {
    pub(super) fn maybe_start_with_request_id(input: &str, request_id: u64) -> Option<Self> {
        if !perf_log_enabled() {
            return None;
        }
        let now = Instant::now();
        Some(Self {
            input: input.to_string(),
            request_id,
            started: now,
            last_mark: now,
            marks: Vec::with_capacity(8),
        })
    }

    pub(super) fn mark(&mut self, name: &'static str) {
        let now = Instant::now();
        self.marks
            .push((name, now.duration_since(self.last_mark).as_micros()));
        self.last_mark = now;
    }

    pub(super) fn finish(mut self, candidate_count: usize) {
        self.mark("finish");
        let total = self.started.elapsed().as_micros();
        if !should_log_lookup_profile(total, &self.marks) {
            return;
        }
        let stages = self
            .marks
            .iter()
            .map(|(name, us)| format!("{name}={us}us"))
            .collect::<Vec<_>>()
            .join(" ");
        runtime_log::log_engine(
            RuntimeLogLevel::Perf,
            "srf_lookup_profile",
            format!(
                "request_id={} {} candidates={} total={}us {}",
                self.request_id,
                runtime_log::input_fingerprint(&self.input),
                candidate_count,
                total,
                stages
            ),
        );
    }
}

fn should_log_lookup_profile(total_us: u128, marks: &[(&'static str, u128)]) -> bool {
    if total_us >= LOOKUP_PROFILE_SLOW_THRESHOLD_US {
        return true;
    }
    if marks.iter().any(|(name, _)| {
        matches!(*name, "candidate_budget" | "mixed" | "parse" | "superseded")
            || name.starts_with("first_batch")
    }) || repeated_mark(marks, "correction")
        || repeated_mark(marks, "decode")
    {
        return true;
    }
    LOOKUP_PROFILE_FAST_SAMPLE_COUNTER.fetch_add(1, Ordering::Relaxed)
        & LOOKUP_PROFILE_FAST_SAMPLE_MASK
        == 0
}

fn repeated_mark(marks: &[(&'static str, u128)], needle: &'static str) -> bool {
    marks
        .iter()
        .filter(|(name, _)| *name == needle)
        .take(2)
        .count()
        > 1
}

impl PrefixLruCache {
    pub(super) fn clear(&mut self) {
        self.inner.clear();
    }

    pub(super) fn get(&mut self, key: &str) -> Option<Arc<[ThuoclEntry]>> {
        let result = self.inner.get(key).cloned();
        let metrics = cache_metrics();
        if result.is_some() {
            metrics.prefix_cache_hits.fetch_add(1, Ordering::Relaxed);
        } else {
            metrics.prefix_cache_misses.fetch_add(1, Ordering::Relaxed);
        }
        result
    }

    pub(super) fn put(&mut self, key: String, value: Arc<[ThuoclEntry]>) {
        // Truncate per-entry results before caching.
        let value = if value.len() > PREFIX_CACHE_MAX_ITEMS {
            Arc::from(
                value
                    .iter()
                    .take(PREFIX_CACHE_MAX_ITEMS)
                    .cloned()
                    .collect::<Vec<_>>(),
            )
        } else {
            value
        };
        self.inner.put(key, value);
    }
}

impl MixedExpansionLruCache {
    pub(super) fn clear(&mut self) {
        self.order.clear();
        self.map.clear();
    }

    pub(super) fn get(&mut self, key: &str) -> Option<Arc<[MixedPinyinKeyExpansion]>> {
        let result = self.map.get(key);
        let metrics = cache_metrics();
        if result.is_some() {
            metrics
                .mixed_expansion_cache_hits
                .fetch_add(1, Ordering::Relaxed);
        } else {
            metrics
                .mixed_expansion_cache_misses
                .fetch_add(1, Ordering::Relaxed);
        }
        let v = Arc::clone(result?);
        if let Some(pos) = self.order.iter().position(|k| k == key) {
            self.order.remove(pos);
        }
        self.order.push_front(key.to_string());
        Some(v)
    }

    pub(super) fn put(&mut self, key: String, value: Arc<[MixedPinyinKeyExpansion]>) {
        if self.map.contains_key(&key) {
            self.map.insert(key.clone(), value);
            if let Some(pos) = self.order.iter().position(|k| k == &key) {
                self.order.remove(pos);
            }
            self.order.push_front(key);
            return;
        }
        self.order.push_front(key.clone());
        self.map.insert(key, value);

        while self.order.len() > MIXED_PINYIN_EXPANSION_CACHE_CAPACITY {
            if let Some(old) = self.order.pop_back() {
                self.map.remove(&old);
            }
        }
    }
}
