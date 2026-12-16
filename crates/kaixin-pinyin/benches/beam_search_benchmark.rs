use kaixin_pinyin::compiled_data::shared_engine_model;
use kaixin_pinyin::engine::{decode, decode_adaptive, AdaptiveBeamConfig, IncrementalDecodeCache};
use std::time::Instant;

fn main() {
    println!("正在加载字典和语言模型...");
    let model = shared_engine_model();

    if model.is_empty() {
        eprintln!("错误：模型加载失败或为空");
        return;
    }

    println!(
        "模型加载完成：字符数 = {}, 字典条目 = {}",
        model.char_count,
        model.dict.len()
    );

    let test_cases = vec![
        (vec!["ni".to_string()], "短输入(1字)"),
        (vec!["ni".to_string(), "hao".to_string()], "短输入(2字)"),
        (
            vec!["ni".to_string(), "hao".to_string(), "ma".to_string()],
            "中等输入(3字)",
        ),
        (
            vec![
                "jin".to_string(),
                "tian".to_string(),
                "tian".to_string(),
                "qi".to_string(),
                "hen".to_string(),
                "hao".to_string(),
            ],
            "长输入(6字)",
        ),
        (
            vec![
                "wo".to_string(),
                "men".to_string(),
                "yi".to_string(),
                "qi".to_string(),
                "qu".to_string(),
                "kan".to_string(),
                "dian".to_string(),
                "ying".to_string(),
            ],
            "长输入(8字)",
        ),
    ];

    let max_candidates = 20;
    let iterations = 100;

    println!("\n========================================");
    println!("Beam Search 性能对比测试");
    println!("========================================\n");

    let fixed_beam_size = 64;
    let adaptive_config = AdaptiveBeamConfig {
        beam_size_short: 24,
        beam_size_medium: 56,
        beam_size_long: 80,
    };

    for (syllables, label) in &test_cases {
        println!("测试场景: {}", label);
        println!("音节: {:?}", syllables);

        let adaptive_beam = adaptive_config.compute_beam_size(syllables.len());
        println!("  固定 beam_size: {}", fixed_beam_size);
        println!("  自适应 beam_size: {}", adaptive_beam);

        let mut total_fixed = std::time::Duration::ZERO;
        let mut results_fixed = Vec::new();
        for _ in 0..iterations {
            let start = Instant::now();
            results_fixed = decode(
                &model.dict,
                &model.lm,
                syllables,
                fixed_beam_size,
                max_candidates,
            );
            total_fixed += start.elapsed();
        }
        let avg_fixed = total_fixed / iterations;

        let mut total_adaptive = std::time::Duration::ZERO;
        let mut results_adaptive = Vec::new();
        for _ in 0..iterations {
            let start = Instant::now();
            results_adaptive = decode_adaptive(
                &model.dict,
                &model.lm,
                syllables,
                &adaptive_config,
                max_candidates,
            );
            total_adaptive += start.elapsed();
        }
        let avg_adaptive = total_adaptive / iterations;

        println!("  固定模式平均耗时: {:?}", avg_fixed);
        println!("  自适应模式平均耗时: {:?}", avg_adaptive);

        let speedup = avg_fixed.as_secs_f64() / avg_adaptive.as_secs_f64();
        if speedup > 1.0 {
            println!("  性能提升: {:.2}x (自适应更快)", speedup);
        } else {
            println!("  性能变化: {:.2}x (固定更快)", 1.0 / speedup);
        }

        let top5_fixed: Vec<_> = results_fixed.iter().take(5).map(|(s, _)| s).collect();
        let top5_adaptive: Vec<_> = results_adaptive.iter().take(5).map(|(s, _)| s).collect();
        let accuracy_match = top5_fixed == top5_adaptive;
        println!(
            "  Top-5候选一致性: {}",
            if accuracy_match {
                "✓ 完全一致"
            } else {
                "✗ 有差异"
            }
        );

        if !accuracy_match {
            println!("    固定模式 Top-5: {:?}", top5_fixed);
            println!("    自适应 Top-5: {:?}", top5_adaptive);
        }
        println!();
    }

    println!("========================================");
    println!("IncrementalDecodeCache 性能测试");
    println!("========================================\n");

    for (syllables, label) in &test_cases {
        println!("测试场景: {}", label);

        let mut cache_fixed = IncrementalDecodeCache::default();
        let mut cache_adaptive = IncrementalDecodeCache::default();

        let start = Instant::now();
        for _ in 0..iterations {
            cache_fixed.decode(
                &model.dict,
                &model.lm,
                syllables,
                fixed_beam_size,
                max_candidates,
            );
        }
        let time_fixed = start.elapsed();

        let start = Instant::now();
        for _ in 0..iterations {
            cache_adaptive.decode_adaptive(
                &model.dict,
                &model.lm,
                syllables,
                &adaptive_config,
                max_candidates,
            );
        }
        let time_adaptive = start.elapsed();

        println!(
            "  固定模式总耗时: {:?} (平均 {:?})",
            time_fixed,
            time_fixed / iterations
        );
        println!(
            "  自适应总耗时: {:?} (平均 {:?})",
            time_adaptive,
            time_adaptive / iterations
        );

        let speedup = time_fixed.as_secs_f64() / time_adaptive.as_secs_f64();
        if speedup > 1.0 {
            println!("  性能提升: {:.2}x", speedup);
        } else {
            println!("  性能变化: {:.2}x (固定更快)", 1.0 / speedup);
        }
        println!();
    }

    println!("测试完成！");
}
