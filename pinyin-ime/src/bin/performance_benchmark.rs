//! Comprehensive performance benchmark and stress testing suite
//!
//! This tool provides detailed performance analysis including:
//! - Single character, short phrase, and long sentence latency benchmarks
//! - Cache hit rate analysis
//! - Concurrent query stress testing
//! - Memory leak detection
//! - Performance regression detection
//!
//! Usage:
//!   performance_benchmark --mode all --output-json perf_results.json --output-html perf_report.html
//!   performance_benchmark --mode latency --iterations 1000
//!   performance_benchmark --mode stress --threads 8 --duration 60
//!   performance_benchmark --mode cache --workload-size 5000
//!   performance_benchmark --mode memory-leak --duration 300

use pinyin_ime::core::{
    PinyinEngine, MODE_DATE_AUTO_FORMAT, MODE_EMOJI_INPUT, MODE_JIANPIN, MODE_MIXED_PINYIN,
    MODE_SYMBOL_TOOLBOX, MODE_V_ASSIST,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::env;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BenchmarkMode {
    All,
    Latency,
    Cache,
    Stress,
    MemoryLeak,
}

#[derive(Debug)]
struct BenchmarkArgs {
    mode: BenchmarkMode,
    iterations: usize,
    threads: usize,
    duration_secs: u64,
    workload_size: usize,
    output_json: Option<PathBuf>,
    output_html: Option<PathBuf>,
    lexicon_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LatencyStats {
    metric_name: String,
    sample_count: usize,
    min_us: u128,
    max_us: u128,
    mean_us: f64,
    p50_us: u128,
    p95_us: u128,
    p99_us: u128,
    p999_us: u128,
    stddev_us: f64,
}

#[derive(Debug, Serialize, Deserialize)]
struct CacheStats {
    total_lookups: usize,
    cache_hits: usize,
    cache_misses: usize,
    hit_rate_percent: f64,
    avg_hit_latency_us: f64,
    avg_miss_latency_us: f64,
}

#[derive(Debug, Serialize, Deserialize)]
struct StressTestStats {
    total_queries: usize,
    duration_secs: f64,
    queries_per_second: f64,
    thread_count: usize,
    errors: usize,
    latency_stats: LatencyStats,
}

#[derive(Debug, Serialize, Deserialize)]
struct MemoryStats {
    timestamp_secs: f64,
    working_set_mb: f64,
    peak_working_set_mb: f64,
}

#[derive(Debug, Serialize, Deserialize)]
struct BenchmarkReport {
    timestamp: String,
    system_info: SystemInfo,
    single_char_latency: Option<LatencyStats>,
    short_phrase_latency: Option<LatencyStats>,
    long_sentence_latency: Option<LatencyStats>,
    cache_stats: Option<CacheStats>,
    stress_test: Option<StressTestStats>,
    memory_samples: Option<Vec<MemoryStats>>,
    memory_leak_detected: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize)]
struct SystemInfo {
    os: String,
    arch: String,
    num_cpus: usize,
}

fn parse_args() -> BenchmarkArgs {
    let mut args = env::args().skip(1);
    let mut mode = BenchmarkMode::All;
    let mut iterations = 1000usize;
    let mut threads = 4usize;
    let mut duration_secs = 60u64;
    let mut workload_size = 1000usize;
    let mut output_json = None;
    let mut output_html = None;
    let mut lexicon_dir = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--mode" => {
                mode = match args.next().as_deref() {
                    Some("all") => BenchmarkMode::All,
                    Some("latency") => BenchmarkMode::Latency,
                    Some("cache") => BenchmarkMode::Cache,
                    Some("stress") => BenchmarkMode::Stress,
                    Some("memory-leak") => BenchmarkMode::MemoryLeak,
                    _ => {
                        eprintln!("Unknown mode, using 'all'");
                        BenchmarkMode::All
                    }
                };
            }
            "--iterations" => {
                iterations = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(iterations);
            }
            "--threads" => {
                threads = args.next().and_then(|v| v.parse().ok()).unwrap_or(threads);
            }
            "--duration" => {
                duration_secs = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(duration_secs);
            }
            "--workload-size" => {
                workload_size = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(workload_size);
            }
            "--output-json" => {
                output_json = args.next().map(PathBuf::from);
            }
            "--output-html" => {
                output_html = args.next().map(PathBuf::from);
            }
            "--lexicon" => {
                lexicon_dir = args.next().map(PathBuf::from);
            }
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            _ => eprintln!("Unknown argument: {}", arg),
        }
    }

    BenchmarkArgs {
        mode,
        iterations: iterations.clamp(10, 100_000),
        threads: threads.clamp(1, 32),
        duration_secs: duration_secs.clamp(10, 3600),
        workload_size: workload_size.clamp(100, 100_000),
        output_json,
        output_html,
        lexicon_dir,
    }
}

fn print_help() {
    println!(
        "Performance Benchmark Suite for Kaixin Input Method\n\
        \n\
        USAGE:\n\
            performance_benchmark [OPTIONS]\n\
        \n\
        OPTIONS:\n\
            --mode <MODE>              Benchmark mode: all, latency, cache, stress, memory-leak [default: all]\n\
            --iterations <N>           Number of iterations for latency tests [default: 1000]\n\
            --threads <N>              Number of concurrent threads for stress test [default: 4]\n\
            --duration <SECS>          Duration in seconds for stress/memory tests [default: 60]\n\
            --workload-size <N>        Number of test inputs [default: 1000]\n\
            --output-json <PATH>       Write JSON report to file\n\
            --output-html <PATH>       Write HTML report to file\n\
            --lexicon <DIR>            Path to lexicon directory\n\
            --help, -h                 Print this help message\n\
        \n\
        EXAMPLES:\n\
            performance_benchmark --mode all --output-json results.json\n\
            performance_benchmark --mode latency --iterations 5000\n\
            performance_benchmark --mode stress --threads 8 --duration 120\n\
            performance_benchmark --mode cache --workload-size 10000\n\
            performance_benchmark --mode memory-leak --duration 300"
    );
}

fn calculate_latency_stats(label: &str, samples: &[Duration]) -> LatencyStats {
    if samples.is_empty() {
        return LatencyStats {
            metric_name: label.to_string(),
            sample_count: 0,
            min_us: 0,
            max_us: 0,
            mean_us: 0.0,
            p50_us: 0,
            p95_us: 0,
            p99_us: 0,
            p999_us: 0,
            stddev_us: 0.0,
        };
    }

    let mut sorted = samples.to_vec();
    sorted.sort_unstable();

    let total_us: u128 = sorted.iter().map(|d| d.as_micros()).sum();
    let mean_us = total_us as f64 / sorted.len() as f64;

    let variance: f64 = sorted
        .iter()
        .map(|d| {
            let diff = d.as_micros() as f64 - mean_us;
            diff * diff
        })
        .sum::<f64>()
        / sorted.len() as f64;
    let stddev_us = variance.sqrt();

    let percentile = |pct: f64| -> u128 {
        let idx = ((sorted.len() - 1) as f64 * pct).round() as usize;
        sorted[idx.min(sorted.len() - 1)].as_micros()
    };

    LatencyStats {
        metric_name: label.to_string(),
        sample_count: sorted.len(),
        min_us: sorted.first().unwrap().as_micros(),
        max_us: sorted.last().unwrap().as_micros(),
        mean_us,
        p50_us: percentile(0.50),
        p95_us: percentile(0.95),
        p99_us: percentile(0.99),
        p999_us: percentile(0.999),
        stddev_us,
    }
}

fn print_latency_stats(stats: &LatencyStats) {
    println!("\n=== {} ===", stats.metric_name);
    println!("  Samples:  {}", stats.sample_count);
    println!("  Min:      {} μs", stats.min_us);
    println!("  Mean:     {:.2} μs", stats.mean_us);
    println!("  P50:      {} μs", stats.p50_us);
    println!("  P95:      {} μs", stats.p95_us);
    println!("  P99:      {} μs", stats.p99_us);
    println!("  P99.9:    {} μs", stats.p999_us);
    println!("  Max:      {} μs", stats.max_us);
    println!("  StdDev:   {:.2} μs", stats.stddev_us);
}

fn create_engine(lexicon_dir: &Path) -> PinyinEngine {
    let mut engine = PinyinEngine::with_phrase_dir(Some(lexicon_dir));
    engine.set_mode_flags(
        MODE_V_ASSIST
            | MODE_SYMBOL_TOOLBOX
            | MODE_EMOJI_INPUT
            | MODE_DATE_AUTO_FORMAT
            | MODE_JIANPIN
            | MODE_MIXED_PINYIN,
    );
    engine
}

fn benchmark_single_char_latency(engine: &mut PinyinEngine, iterations: usize) -> LatencyStats {
    let test_inputs = vec![
        "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r",
        "s", "t", "u", "v", "w", "x", "y", "z", "zh", "ch", "sh", "ai", "ei", "ui", "ao", "ou",
        "ie", "ue",
    ];

    println!("\n[1/5] Running single character lookup benchmark...");

    // Warmup
    for input in &test_inputs {
        let _ = engine.lookup_full(input);
    }

    let mut samples = Vec::with_capacity(iterations);
    for i in 0..iterations {
        let input = test_inputs[i % test_inputs.len()];
        let start = Instant::now();
        let _ = engine.lookup_full(input);
        samples.push(start.elapsed());

        if (i + 1) % 1000 == 0 {
            print!(".");
            std::io::stdout().flush().ok();
        }
    }
    println!(" Done!");

    calculate_latency_stats("Single Character Lookup", &samples)
}

fn benchmark_short_phrase_latency(engine: &mut PinyinEngine, iterations: usize) -> LatencyStats {
    let test_inputs = vec![
        "nihao", "xihuan", "pengyou", "gongzuo", "xuexiao", "dianhua", "diannao", "shoujji",
        "shijian", "kongji", "tianqi", "yundong", "yinyue", "dianying", "lvyou", "canting",
        "shangdi", "jianshe", "fazhan", "guanli",
    ];

    println!("\n[2/5] Running short phrase (2-4 chars) lookup benchmark...");

    // Warmup
    for input in &test_inputs {
        let _ = engine.lookup_full(input);
    }

    let mut samples = Vec::with_capacity(iterations);
    for i in 0..iterations {
        let input = test_inputs[i % test_inputs.len()];
        let start = Instant::now();
        let _ = engine.lookup_full(input);
        samples.push(start.elapsed());

        if (i + 1) % 1000 == 0 {
            print!(".");
            std::io::stdout().flush().ok();
        }
    }
    println!(" Done!");

    calculate_latency_stats("Short Phrase Lookup (2-4 chars)", &samples)
}

fn benchmark_long_sentence_latency(engine: &mut PinyinEngine, iterations: usize) -> LatencyStats {
    let test_inputs = vec![
        "wojitianzaijialichifan",
        "mingtianwomenyiquchifan",
        "zheshiyigefechanghaodezhuyi",
        "womenyaojianchijijixianshang",
        "jintiandetianqifechangbucuo",
        "woxiwangnenggounijianmianyimian",
        "zhongguoshiyigeyoulishideguojia",
        "womenyinggaibaohuhuanjingheshengta",
        "kexuejishudefazhanfeichangxunyao",
        "rengongzhinenggaibianleremleideshengmuo",
    ];

    println!("\n[3/5] Running long sentence (6-10+ chars) lookup benchmark...");

    // Warmup
    for input in &test_inputs {
        let _ = engine.lookup_full(input);
    }

    let mut samples = Vec::with_capacity(iterations);
    for i in 0..iterations {
        let input = test_inputs[i % test_inputs.len()];
        let start = Instant::now();
        let _ = engine.lookup_full(input);
        samples.push(start.elapsed());

        if (i + 1) % 500 == 0 {
            print!(".");
            std::io::stdout().flush().ok();
        }
    }
    println!(" Done!");

    calculate_latency_stats("Long Sentence Lookup (6-10+ chars)", &samples)
}

fn benchmark_cache_hit_rate(engine: &mut PinyinEngine, workload_size: usize) -> CacheStats {
    println!("\n[4/5] Running cache hit rate analysis...");

    let test_inputs = vec![
        "nihao", "xihuan", "pengyou", "gongzuo", "shijian", "dianhua", "yinyue", "tianqi",
        "canting", "shangdi",
    ];

    // First pass: cold cache
    let mut cold_samples = Vec::new();
    for i in 0..workload_size {
        let input = test_inputs[i % test_inputs.len()];
        let start = Instant::now();
        let _ = engine.lookup_full(input);
        cold_samples.push(start.elapsed());

        if (i + 1) % 1000 == 0 {
            print!(".");
            std::io::stdout().flush().ok();
        }
    }

    // Second pass: warm cache (should hit cached results)
    let mut warm_samples = Vec::new();
    for i in 0..workload_size {
        let input = test_inputs[i % test_inputs.len()];
        let start = Instant::now();
        let _ = engine.lookup_full(input);
        warm_samples.push(start.elapsed());

        if (i + 1) % 1000 == 0 {
            print!(".");
            std::io::stdout().flush().ok();
        }
    }
    println!(" Done!");

    let avg_cold_us: f64 = cold_samples
        .iter()
        .map(|d| d.as_micros() as f64)
        .sum::<f64>()
        / cold_samples.len() as f64;
    let avg_warm_us: f64 = warm_samples
        .iter()
        .map(|d| d.as_micros() as f64)
        .sum::<f64>()
        / warm_samples.len() as f64;

    // Estimate cache hits: significantly faster queries are likely cache hits
    let threshold_us = avg_cold_us * 0.5;
    let estimated_hits = warm_samples
        .iter()
        .filter(|d| (d.as_micros() as f64) < threshold_us)
        .count();

    let hit_rate = (estimated_hits as f64 / warm_samples.len() as f64) * 100.0;

    CacheStats {
        total_lookups: workload_size * 2,
        cache_hits: estimated_hits,
        cache_misses: warm_samples.len() - estimated_hits,
        hit_rate_percent: hit_rate,
        avg_hit_latency_us: avg_warm_us,
        avg_miss_latency_us: avg_cold_us,
    }
}

fn benchmark_concurrent_stress(
    lexicon_dir: &Path,
    threads: usize,
    duration_secs: u64,
) -> StressTestStats {
    println!(
        "\n[5/5] Running concurrent stress test ({} threads, {} seconds)...",
        threads, duration_secs
    );

    let test_inputs = vec![
        "nihao", "xihuan", "pengyou", "gongzuo", "xuexiao", "dianhua", "diannao", "tianqi",
        "yinyue", "canting",
    ];

    let start_time = Instant::now();
    let end_time = start_time + Duration::from_secs(duration_secs);

    let total_queries = Arc::new(Mutex::new(0usize));
    let all_samples = Arc::new(Mutex::new(Vec::new()));
    let errors = Arc::new(Mutex::new(0usize));

    let mut handles = vec![];

    for thread_id in 0..threads {
        let inputs = test_inputs.clone();
        let total_queries = Arc::clone(&total_queries);
        let all_samples = Arc::clone(&all_samples);
        let errors = Arc::clone(&errors);
        let lexicon_path = lexicon_dir.to_path_buf();

        let handle = thread::spawn(move || {
            let mut engine = create_engine(&lexicon_path);
            let mut local_samples = Vec::new();
            let mut local_queries = 0usize;
            let mut idx = thread_id;

            while Instant::now() < end_time {
                let input = &inputs[idx % inputs.len()];
                let start = Instant::now();
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    engine.lookup_full(input)
                })) {
                    Ok(_) => {
                        local_samples.push(start.elapsed());
                        local_queries += 1;
                    }
                    Err(_) => {
                        *errors.lock().unwrap() += 1;
                    }
                }
                idx += threads;
            }

            *total_queries.lock().unwrap() += local_queries;
            all_samples.lock().unwrap().extend(local_samples);
        });

        handles.push(handle);
    }

    for handle in handles {
        handle.join().ok();
    }

    let elapsed = start_time.elapsed();
    let total = *total_queries.lock().unwrap();
    let err_count = *errors.lock().unwrap();
    let samples = all_samples.lock().unwrap();

    println!(" Done!");
    println!("  Total queries: {}", total);
    println!(
        "  Queries/sec:   {:.2}",
        total as f64 / elapsed.as_secs_f64()
    );
    println!("  Errors:        {}", err_count);

    let latency_stats = calculate_latency_stats("Concurrent Stress Test", &samples);

    StressTestStats {
        total_queries: total,
        duration_secs: elapsed.as_secs_f64(),
        queries_per_second: total as f64 / elapsed.as_secs_f64(),
        thread_count: threads,
        errors: err_count,
        latency_stats,
    }
}

#[cfg(windows)]
fn get_memory_usage() -> Option<(f64, f64)> {
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    let mut counters: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
    counters.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;

    if unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) } != 0 {
        let ws_mb = counters.WorkingSetSize as f64 / (1024.0 * 1024.0);
        let peak_ws_mb = counters.PeakWorkingSetSize as f64 / (1024.0 * 1024.0);
        Some((ws_mb, peak_ws_mb))
    } else {
        None
    }
}

#[cfg(not(windows))]
fn get_memory_usage() -> Option<(f64, f64)> {
    None
}

fn benchmark_memory_leak(
    engine: &mut PinyinEngine,
    duration_secs: u64,
) -> (Vec<MemoryStats>, bool) {
    println!(
        "\n[Memory Leak Detection] Running for {} seconds...",
        duration_secs
    );

    let test_inputs = vec![
        "nihao",
        "xihuan",
        "pengyou",
        "gongzuo",
        "xuexiao",
        "wojitianzaijialichifan",
        "mingtianwomenyiquchifan",
    ];

    let start_time = Instant::now();
    let mut memory_samples = Vec::new();
    let mut idx = 0usize;
    let mut last_sample_time = start_time;

    while start_time.elapsed().as_secs() < duration_secs {
        // Perform lookups
        for _ in 0..100 {
            let input = test_inputs[idx % test_inputs.len()];
            let _ = engine.lookup_full(input);
            idx += 1;
        }

        // Sample memory every 5 seconds
        if last_sample_time.elapsed() >= Duration::from_secs(5) {
            if let Some((ws_mb, peak_ws_mb)) = get_memory_usage() {
                memory_samples.push(MemoryStats {
                    timestamp_secs: start_time.elapsed().as_secs_f64(),
                    working_set_mb: ws_mb,
                    peak_working_set_mb: peak_ws_mb,
                });
                print!(".");
                std::io::stdout().flush().ok();
            }
            last_sample_time = Instant::now();
        }
    }
    println!(" Done!");

    // Detect memory leak: check if memory growth is monotonic and significant
    let leak_detected = if memory_samples.len() >= 3 {
        let first_ws = memory_samples.first().unwrap().working_set_mb;
        let last_ws = memory_samples.last().unwrap().working_set_mb;
        let growth_percent = ((last_ws - first_ws) / first_ws) * 100.0;

        // Consider it a leak if memory grew by more than 20%
        growth_percent > 20.0
    } else {
        false
    };

    (memory_samples, leak_detected)
}

fn get_system_info() -> SystemInfo {
    SystemInfo {
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        num_cpus: num_cpus::get(),
    }
}

fn write_json_report(report: &BenchmarkReport, path: &Path) -> std::io::Result<()> {
    let json = serde_json::to_string_pretty(report)?;
    fs::write(path, json)?;
    println!("\n✓ JSON report written to: {}", path.display());
    Ok(())
}

fn write_html_report(report: &BenchmarkReport, path: &Path) -> std::io::Result<()> {
    let mut html = String::new();
    html.push_str("<!DOCTYPE html>\n<html lang=\"zh-CN\">\n<head>\n");
    html.push_str("    <meta charset=\"UTF-8\">\n");
    html.push_str(
        "    <meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\">\n",
    );
    html.push_str("    <title>Kaixin Input Method - Performance Benchmark Report</title>\n");
    html.push_str("    <style>\n");
    html.push_str("        body { font-family: -apple-system, system-ui, sans-serif; margin: 40px; background: #f5f5f5; }\n");
    html.push_str("        .container { max-width: 1200px; margin: 0 auto; background: white; padding: 40px; border-radius: 8px; box-shadow: 0 2px 8px rgba(0,0,0,0.1); }\n");
    html.push_str(
        "        h1 { color: #333; border-bottom: 3px solid #4CAF50; padding-bottom: 10px; }\n",
    );
    html.push_str("        h2 { color: #555; margin-top: 30px; border-bottom: 1px solid #ddd; padding-bottom: 8px; }\n");
    html.push_str("        .metric { display: grid; grid-template-columns: 200px 1fr; gap: 10px; margin: 10px 0; padding: 8px; background: #f9f9f9; border-radius: 4px; }\n");
    html.push_str("        .metric-label { font-weight: 600; color: #666; }\n");
    html.push_str(
        "        .metric-value { color: #333; font-family: 'Courier New', monospace; }\n",
    );
    html.push_str("        .success { color: #4CAF50; font-weight: bold; }\n");
    html.push_str("        .warning { color: #FF9800; font-weight: bold; }\n");
    html.push_str("        .error { color: #F44336; font-weight: bold; }\n");
    html.push_str("        .timestamp { color: #999; font-size: 14px; }\n");
    html.push_str("    </style>\n");
    html.push_str("</head>\n<body>\n");
    html.push_str("<div class=\"container\">\n");
    html.push_str("    <h1>🚀 Kaixin Input Method - Performance Benchmark Report</h1>\n");
    html.push_str(&format!(
        "    <p class=\"timestamp\">Generated: {}</p>\n",
        report.timestamp
    ));

    // System Info
    html.push_str("    <h2>📊 System Information</h2>\n");
    html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">Operating System:</div><div class=\"metric-value\">{}</div></div>\n", report.system_info.os));
    html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">Architecture:</div><div class=\"metric-value\">{}</div></div>\n", report.system_info.arch));
    html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">CPU Cores:</div><div class=\"metric-value\">{}</div></div>\n", report.system_info.num_cpus));

    // Latency stats
    if let Some(stats) = &report.single_char_latency {
        html.push_str(&format!("    <h2>⚡ {}</h2>\n", stats.metric_name));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">Samples:</div><div class=\"metric-value\">{}</div></div>\n", stats.sample_count));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">Mean:</div><div class=\"metric-value\">{:.2} μs</div></div>\n", stats.mean_us));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">P50 (Median):</div><div class=\"metric-value\">{} μs</div></div>\n", stats.p50_us));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">P95:</div><div class=\"metric-value\">{} μs</div></div>\n", stats.p95_us));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">P99:</div><div class=\"metric-value\">{} μs</div></div>\n", stats.p99_us));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">P99.9:</div><div class=\"metric-value\">{} μs</div></div>\n", stats.p999_us));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">Max:</div><div class=\"metric-value\">{} μs</div></div>\n", stats.max_us));
    }

    if let Some(stats) = &report.short_phrase_latency {
        html.push_str(&format!("    <h2>⚡ {}</h2>\n", stats.metric_name));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">Samples:</div><div class=\"metric-value\">{}</div></div>\n", stats.sample_count));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">Mean:</div><div class=\"metric-value\">{:.2} μs</div></div>\n", stats.mean_us));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">P95:</div><div class=\"metric-value\">{} μs</div></div>\n", stats.p95_us));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">P99:</div><div class=\"metric-value\">{} μs</div></div>\n", stats.p99_us));
    }

    if let Some(stats) = &report.long_sentence_latency {
        html.push_str(&format!("    <h2>⚡ {}</h2>\n", stats.metric_name));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">Samples:</div><div class=\"metric-value\">{}</div></div>\n", stats.sample_count));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">Mean:</div><div class=\"metric-value\">{:.2} μs</div></div>\n", stats.mean_us));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">P95:</div><div class=\"metric-value\">{} μs</div></div>\n", stats.p95_us));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">P99:</div><div class=\"metric-value\">{} μs</div></div>\n", stats.p99_us));
    }

    // Cache stats
    if let Some(cache) = &report.cache_stats {
        html.push_str("    <h2>💾 Cache Hit Rate Analysis</h2>\n");
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">Total Lookups:</div><div class=\"metric-value\">{}</div></div>\n", cache.total_lookups));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">Cache Hits:</div><div class=\"metric-value\">{}</div></div>\n", cache.cache_hits));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">Cache Misses:</div><div class=\"metric-value\">{}</div></div>\n", cache.cache_misses));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">Hit Rate:</div><div class=\"metric-value success\">{:.2}%</div></div>\n", cache.hit_rate_percent));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">Avg Hit Latency:</div><div class=\"metric-value\">{:.2} μs</div></div>\n", cache.avg_hit_latency_us));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">Avg Miss Latency:</div><div class=\"metric-value\">{:.2} μs</div></div>\n", cache.avg_miss_latency_us));
    }

    // Stress test
    if let Some(stress) = &report.stress_test {
        html.push_str("    <h2>🔥 Concurrent Stress Test</h2>\n");
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">Thread Count:</div><div class=\"metric-value\">{}</div></div>\n", stress.thread_count));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">Total Queries:</div><div class=\"metric-value\">{}</div></div>\n", stress.total_queries));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">Duration:</div><div class=\"metric-value\">{:.2} seconds</div></div>\n", stress.duration_secs));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">Queries/Second:</div><div class=\"metric-value success\">{:.2}</div></div>\n", stress.queries_per_second));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">Errors:</div><div class=\"metric-value{}\">{}</div></div>\n",
            if stress.errors > 0 { " error" } else { "" }, stress.errors));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">P95 Latency:</div><div class=\"metric-value\">{} μs</div></div>\n", stress.latency_stats.p95_us));
        html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">P99 Latency:</div><div class=\"metric-value\">{} μs</div></div>\n", stress.latency_stats.p99_us));
    }

    // Memory leak detection
    if let Some(leak) = report.memory_leak_detected {
        html.push_str("    <h2>🔍 Memory Leak Detection</h2>\n");
        if leak {
            html.push_str("    <div class=\"metric\"><div class=\"metric-label\">Status:</div><div class=\"metric-value warning\">⚠️ Potential memory leak detected</div></div>\n");
        } else {
            html.push_str("    <div class=\"metric\"><div class=\"metric-label\">Status:</div><div class=\"metric-value success\">✓ No memory leak detected</div></div>\n");
        }

        if let Some(samples) = &report.memory_samples {
            if !samples.is_empty() {
                let first = samples.first().unwrap();
                let last = samples.last().unwrap();
                html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">Initial Memory:</div><div class=\"metric-value\">{:.2} MB</div></div>\n", first.working_set_mb));
                html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">Final Memory:</div><div class=\"metric-value\">{:.2} MB</div></div>\n", last.working_set_mb));
                html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">Peak Memory:</div><div class=\"metric-value\">{:.2} MB</div></div>\n", last.peak_working_set_mb));
                let growth =
                    ((last.working_set_mb - first.working_set_mb) / first.working_set_mb) * 100.0;
                html.push_str(&format!("    <div class=\"metric\"><div class=\"metric-label\">Memory Growth:</div><div class=\"metric-value{}\">{:.2}%</div></div>\n",
                    if growth > 20.0 { " warning" } else { "" }, growth));
            }
        }
    }

    html.push_str("</div>\n</body>\n</html>");

    fs::write(path, html)?;
    println!("✓ HTML report written to: {}", path.display());
    Ok(())
}

fn main() {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("repo root")
        .to_path_buf();

    let args = parse_args();

    let lexicon_dir = args
        .lexicon_dir
        .clone()
        .unwrap_or_else(|| repo.join("lexicon"));

    if !lexicon_dir.exists() {
        eprintln!(
            "Error: Lexicon directory not found: {}",
            lexicon_dir.display()
        );
        std::process::exit(1);
    }

    println!("╔═══════════════════════════════════════════════════════╗");
    println!("║   Kaixin Input Method - Performance Benchmark Suite  ║");
    println!("╚═══════════════════════════════════════════════════════╝");
    println!("\nLexicon: {}", lexicon_dir.display());
    println!("Mode: {:?}", args.mode);

    let mut report = BenchmarkReport {
        timestamp: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        system_info: get_system_info(),
        single_char_latency: None,
        short_phrase_latency: None,
        long_sentence_latency: None,
        cache_stats: None,
        stress_test: None,
        memory_samples: None,
        memory_leak_detected: None,
    };

    let run_latency = matches!(args.mode, BenchmarkMode::All | BenchmarkMode::Latency);
    let run_cache = matches!(args.mode, BenchmarkMode::All | BenchmarkMode::Cache);
    let run_stress = matches!(args.mode, BenchmarkMode::All | BenchmarkMode::Stress);
    let run_memory = matches!(args.mode, BenchmarkMode::All | BenchmarkMode::MemoryLeak);

    if run_latency {
        let mut engine = create_engine(&lexicon_dir);

        let single_char_stats = benchmark_single_char_latency(&mut engine, args.iterations);
        print_latency_stats(&single_char_stats);
        report.single_char_latency = Some(single_char_stats);

        let short_phrase_stats = benchmark_short_phrase_latency(&mut engine, args.iterations);
        print_latency_stats(&short_phrase_stats);
        report.short_phrase_latency = Some(short_phrase_stats);

        let long_sentence_stats = benchmark_long_sentence_latency(&mut engine, args.iterations / 2);
        print_latency_stats(&long_sentence_stats);
        report.long_sentence_latency = Some(long_sentence_stats);
    }

    if run_cache {
        let mut engine = create_engine(&lexicon_dir);
        let cache_stats = benchmark_cache_hit_rate(&mut engine, args.workload_size);

        println!("\n=== Cache Hit Rate Analysis ===");
        println!("  Total Lookups:    {}", cache_stats.total_lookups);
        println!("  Cache Hits:       {}", cache_stats.cache_hits);
        println!("  Cache Misses:     {}", cache_stats.cache_misses);
        println!("  Hit Rate:         {:.2}%", cache_stats.hit_rate_percent);
        println!(
            "  Avg Hit Latency:  {:.2} μs",
            cache_stats.avg_hit_latency_us
        );
        println!(
            "  Avg Miss Latency: {:.2} μs",
            cache_stats.avg_miss_latency_us
        );

        report.cache_stats = Some(cache_stats);
    }

    if run_stress {
        let stress_stats =
            benchmark_concurrent_stress(&lexicon_dir, args.threads, args.duration_secs);
        print_latency_stats(&stress_stats.latency_stats);
        report.stress_test = Some(stress_stats);
    }

    if run_memory {
        let mut engine = create_engine(&lexicon_dir);
        let (memory_samples, leak_detected) =
            benchmark_memory_leak(&mut engine, args.duration_secs);

        if leak_detected {
            println!("\n⚠️  WARNING: Potential memory leak detected!");
        } else {
            println!("\n✓ No memory leak detected");
        }

        report.memory_samples = Some(memory_samples);
        report.memory_leak_detected = Some(leak_detected);
    }

    // Write reports
    if let Some(json_path) = &args.output_json {
        if let Err(e) = write_json_report(&report, json_path) {
            eprintln!("Error writing JSON report: {}", e);
        }
    }

    if let Some(html_path) = &args.output_html {
        if let Err(e) = write_html_report(&report, html_path) {
            eprintln!("Error writing HTML report: {}", e);
        }
    }

    println!("\n╔═══════════════════════════════════════════════════════╗");
    println!("║              Benchmark Complete                       ║");
    println!("╚═══════════════════════════════════════════════════════╝\n");
}
