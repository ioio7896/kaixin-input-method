//! 性能指标报告生成
//!
//! 提供缓存命中率、查询延迟分布和内存使用的性能报告功能。

use crate::core::cache::cache_metrics_opt;
#[cfg(windows)]
use crate::ipc_service::query_latency_metrics_opt;
use std::sync::atomic::Ordering;

/// 生成包含缓存命中率、查询延迟分布和内存使用的性能报告
pub fn generate_performance_report() -> String {
    let mut report = String::new();

    report.push_str("=== 开心输入法性能指标报告 ===\n\n");

    // 缓存性能部分
    if let Some(cache_metrics) = cache_metrics_opt() {
        report.push_str("【缓存命中率统计】\n");

        let prefix_hit_rate = cache_metrics.hit_rate(
            &cache_metrics.prefix_cache_hits,
            &cache_metrics.prefix_cache_misses,
        );
        let prefix_hits = cache_metrics.prefix_cache_hits.load(Ordering::Relaxed);
        let prefix_misses = cache_metrics.prefix_cache_misses.load(Ordering::Relaxed);
        report.push_str(&format!(
            "  前缀缓存: {:.2}% (命中={} 未命中={})\n",
            prefix_hit_rate, prefix_hits, prefix_misses
        ));

        let final_hit_rate = cache_metrics.hit_rate(
            &cache_metrics.final_lookup_cache_hits,
            &cache_metrics.final_lookup_cache_misses,
        );
        let final_hits = cache_metrics.final_lookup_cache_hits.load(Ordering::Relaxed);
        let final_misses = cache_metrics.final_lookup_cache_misses.load(Ordering::Relaxed);
        report.push_str(&format!(
            "  完整查询缓存: {:.2}% (命中={} 未命中={})\n",
            final_hit_rate, final_hits, final_misses
        ));

        let short_hit_rate = cache_metrics.hit_rate(
            &cache_metrics.short_lookup_cache_hits,
            &cache_metrics.short_lookup_cache_misses,
        );
        let short_hits = cache_metrics.short_lookup_cache_hits.load(Ordering::Relaxed);
        let short_misses = cache_metrics.short_lookup_cache_misses.load(Ordering::Relaxed);
        report.push_str(&format!(
            "  短查询缓存: {:.2}% (命中={} 未命中={})\n",
            short_hit_rate, short_hits, short_misses
        ));

        let mixed_hit_rate = cache_metrics.hit_rate(
            &cache_metrics.mixed_expansion_cache_hits,
            &cache_metrics.mixed_expansion_cache_misses,
        );
        let mixed_hits = cache_metrics.mixed_expansion_cache_hits.load(Ordering::Relaxed);
        let mixed_misses = cache_metrics.mixed_expansion_cache_misses.load(Ordering::Relaxed);
        report.push_str(&format!(
            "  混拼扩展缓存: {:.2}% (命中={} 未命中={})\n",
            mixed_hit_rate, mixed_hits, mixed_misses
        ));

        let rerank_hit_rate = cache_metrics.hit_rate(
            &cache_metrics.rerank_score_cache_hits,
            &cache_metrics.rerank_score_cache_misses,
        );
        let rerank_hits = cache_metrics.rerank_score_cache_hits.load(Ordering::Relaxed);
        let rerank_misses = cache_metrics.rerank_score_cache_misses.load(Ordering::Relaxed);
        report.push_str(&format!(
            "  重排序分数缓存: {:.2}% (命中={} 未命中={})\n",
            rerank_hit_rate, rerank_hits, rerank_misses
        ));

        let evictions = cache_metrics.cache_evictions.load(Ordering::Relaxed);
        let peak_memory_kb = cache_metrics.peak_cache_memory_bytes.load(Ordering::Relaxed) / 1024;
        report.push_str(&format!(
            "  缓存驱逐次数: {}\n",
            evictions
        ));
        report.push_str(&format!(
            "  峰值内存使用: {} KB\n",
            peak_memory_kb
        ));
        report.push_str("\n");
    }

    #[cfg(windows)]
    if let Some(latency_metrics) = query_latency_metrics_opt() {
        report.push_str("【查询延迟分布统计】\n");

        let total_queries = latency_metrics.total_queries.load(Ordering::Relaxed);
        let avg_latency = latency_metrics.average_latency_us();
        let min_latency = latency_metrics.min_latency_us.load(Ordering::Relaxed);
        let max_latency = latency_metrics.max_latency_us.load(Ordering::Relaxed);

        report.push_str(&format!(
            "  总查询次数: {}\n",
            total_queries
        ));
        report.push_str(&format!(
            "  平均延迟: {:.2} μs ({:.2} ms)\n",
            avg_latency, avg_latency / 1000.0
        ));

        if min_latency != u64::MAX {
            report.push_str(&format!(
                "  最小延迟: {} μs ({:.2} ms)\n",
                min_latency, min_latency as f64 / 1000.0
            ));
        }
        report.push_str(&format!(
            "  最大延迟: {} μs ({:.2} ms)\n",
            max_latency, max_latency as f64 / 1000.0
        ));

        report.push_str("\n  延迟分布:\n");

        let lt_100us = latency_metrics.latency_bucket_lt_100us.load(Ordering::Relaxed);
        let lt_500us = latency_metrics.latency_bucket_lt_500us.load(Ordering::Relaxed);
        let lt_1ms = latency_metrics.latency_bucket_lt_1ms.load(Ordering::Relaxed);
        let lt_2ms = latency_metrics.latency_bucket_lt_2ms.load(Ordering::Relaxed);
        let lt_5ms = latency_metrics.latency_bucket_lt_5ms.load(Ordering::Relaxed);
        let lt_10ms = latency_metrics.latency_bucket_lt_10ms.load(Ordering::Relaxed);
        let lt_20ms = latency_metrics.latency_bucket_lt_20ms.load(Ordering::Relaxed);
        let gte_20ms = latency_metrics.latency_bucket_gte_20ms.load(Ordering::Relaxed);

        if total_queries > 0 {
            report.push_str(&format!(
                "    < 100 μs: {} ({:.2}%)\n",
                lt_100us, (lt_100us as f64 / total_queries as f64) * 100.0
            ));
            report.push_str(&format!(
                "    100-500 μs: {} ({:.2}%)\n",
                lt_500us, (lt_500us as f64 / total_queries as f64) * 100.0
            ));
            report.push_str(&format!(
                "    0.5-1 ms: {} ({:.2}%)\n",
                lt_1ms, (lt_1ms as f64 / total_queries as f64) * 100.0
            ));
            report.push_str(&format!(
                "    1-2 ms: {} ({:.2}%)\n",
                lt_2ms, (lt_2ms as f64 / total_queries as f64) * 100.0
            ));
            report.push_str(&format!(
                "    2-5 ms: {} ({:.2}%)\n",
                lt_5ms, (lt_5ms as f64 / total_queries as f64) * 100.0
            ));
            report.push_str(&format!(
                "    5-10 ms: {} ({:.2}%)\n",
                lt_10ms, (lt_10ms as f64 / total_queries as f64) * 100.0
            ));
            report.push_str(&format!(
                "    10-20 ms: {} ({:.2}%)\n",
                lt_20ms, (lt_20ms as f64 / total_queries as f64) * 100.0
            ));
            report.push_str(&format!(
                "    >= 20 ms: {} ({:.2}%)\n",
                gte_20ms, (gte_20ms as f64 / total_queries as f64) * 100.0
            ));
        }
        report.push_str("\n");
    }

    report.push_str("=== 报告结束 ===\n");
    report
}
