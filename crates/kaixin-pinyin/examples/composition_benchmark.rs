//! Replay edits with a fresh session each round against the installed model.
use kaixin_pinyin::compiled_data::shared_engine_model;
use kaixin_pinyin::engine::{decode, IncrementalDecodeCache};
use std::{hint::black_box, time::Instant};

fn main() {
    let model = shared_engine_model();
    assert!(!model.is_empty(), "set KAIXIN_MODEL_DIR to model-data");
    let mut edits = Vec::new();
    for sentence in [
        "wo xiang jin tian wan shang qu kan dian ying",
        "ni hao shi jie",
        "jin tian tian qi hen hao",
    ] {
        let parts: Vec<_> = sentence.split_whitespace().map(str::to_owned).collect();
        for end in 1..=parts.len() {
            edits.push(parts[..end].to_vec());
        }
        edits.push(parts[..parts.len() - 1].to_vec());
        let mut alternate = parts.clone();
        *alternate.last_mut().unwrap() = "ma".into();
        edits.extend([alternate, parts]);
    }
    let queries: Vec<_> = edits
        .iter()
        .map(|s| {
            let width = match s.iter().map(String::len).sum::<usize>() {
                0..=6 => 48,
                7..=9 => 24,
                _ => 16,
            };
            (s, width)
        })
        .collect();
    let mut cache = IncrementalDecodeCache::default();
    let mut mismatches = 0;
    for &(s, width) in &queries {
        let expected = decode(&model.dict, &model.lm, s, width, 20);
        assert!(!expected.is_empty());
        if cache.decode(&model.dict, &model.lm, s, width, 20) != expected {
            mismatches += 1;
        }
    }
    println!(
        "cold comparison: {mismatches} differences / {} edits",
        queries.len()
    );
    for incremental in [false, true] {
        let mut samples = Vec::new();
        for _ in 0..101 {
            cache.clear();
            let start = Instant::now();
            for &(s, width) in &queries {
                black_box(if incremental {
                    cache.decode(&model.dict, &model.lm, s, width, 20)
                } else {
                    decode(&model.dict, &model.lm, s, width, 20)
                });
            }
            samples.push(start.elapsed());
        }
        samples.sort_unstable();
        println!(
            "incremental={incremental} per replay: median {:?}, p95 {:?}",
            samples[50], samples[95]
        );
    }
    assert_eq!(mismatches, 0);
}
