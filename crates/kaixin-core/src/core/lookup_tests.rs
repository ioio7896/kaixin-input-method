use super::*;
use crate::core::{LEARN_FLAG_COMPOSED_PHRASE, LEARN_FLAG_WEAK};

#[test]
#[ignore = "loads the complete source lexicon"]
fn everyday_abbreviations_reach_first_page() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lexicon");
    let (lexicon, _) = crate::thuocl::load_dir_txt(&dir).unwrap();
    let mut engine = PinyinEngine::with_phrase_dir(None);
    engine.clear_user_lexicon_for_eval();
    engine.phrase_lexicon = Some(Arc::new(lexicon));
    let mut missing = Vec::new();
    for (input, expected) in [
        ("sys", "扫一扫"),
        ("zdl", "知道了"),
        ("wzdl", "我知道了"),
        ("qwyx", "请问一下"),
        ("nzdm", "你知道吗"),
        ("dwjfz", "等我几分钟"),
        ("zhjdls", "在回家的路上"),
        ("lcw", "另存为"),
        ("nkx", "你看下"),
        ("kjfs", "快捷方式"),
        ("fwyf", "发我一份"),
        ("xjwjj", "新建文件夹"),
        ("bwkyx", "帮我看一下"),
        ("kgj", "空格键"),
        ("bwcyx", "帮我查一下"),
        ("hcj", "回车键"),
        ("nbwkk", "你帮我看看"),
        ("yczm", "远程桌面"),
        ("ysmwt", "有什么问题"),
        ("fzzt", "复制粘贴"),
        ("nzss", "你再试试"),
        ("jtsz", "截图识字"),
        ("ysd", "已收到"),
        ("tpzwz", "图片转文字"),
        ("mfy", "没反应"),
        ("wjcszs", "文件传输助手"),
        ("zycs", "注意查收"),
        ("bmkyx", "帮忙看一下"),
        ("whll", "无痕浏览"),
        ("hbdyg", "合并单元格"),
        ("bycw", "编译错误"),
        ("znzs", "智能助手"),
        ("lyspq", "蓝牙适配器"),
    ] {
        let page = engine.lookup_first_page(input);
        eprintln!("{input}: {page:?}");
        if !page.iter().any(|phrase| phrase == expected) {
            missing.push((input, expected));
        }
    }
    assert!(missing.is_empty(), "{missing:?}");
}

#[test]
fn short_abbrev_lookup_keeps_fitting_words_ahead_of_hot_five_char_predictions() {
    let mut engine = PinyinEngine::with_phrase_dir(None);
    engine.clear_user_lexicon_for_eval();
    let mut lexicon = AbbrevLexicon::default();
    for (phrase, code, freq) in [
        ("计算机", "ji suan ji", 8_000),
        ("计算机系", "ji suan ji xi", 8_000),
        ("计算机系统", "ji suan ji xi tong", 10_000),
    ] {
        assert!(lexicon.insert_parsed_with_layer(
            ThuoclEntry {
                phrase: phrase.to_string(),
                code: Some(code.to_string()),
                freq,
                pronunciation_kind: Default::default(),
            },
            LexiconLayer::Base,
        ));
    }
    engine.phrase_lexicon = Some(Arc::new(lexicon));
    // Exercise first-batch, complete lookup, and subsequent cache replay.
    for _ in 0..2 {
        for (input, expected) in [("jsj", "计算机"), ("jsjx", "计算机系")] {
            let page = engine.lookup_first_page(input);
            assert!(
                page.iter().any(|phrase| phrase == expected),
                "{input}: {page:?}"
            );
            let full = engine.lookup_full_explain(input).0;
            let short = full.iter().position(|item| item.0 == expected).unwrap();
            let long = full.iter().position(|item| item.0 == "计算机系统");
            assert!(long.is_none_or(|long| short < long), "{input}: {full:?}");
        }
    }
    for input in ["jsjxt", "jisuanjixitong"] {
        let full = engine.lookup_full_explain(input).0;
        assert_eq!(
            full.first().map(|item| item.0.as_str()),
            Some("计算机系统"),
            "{input}: {full:?}"
        );
    }
}

#[test]
fn lookup_returns_non_primary_heteronym_readings() {
    let mut engine = PinyinEngine::with_phrase_dir(None);
    for (input, expected) in [("chong", "重"), ("yue", "乐"), ("hang", "行")] {
        let candidates = engine.lookup_tsf_candidates(input);
        assert!(
            candidates.iter().any(|candidate| candidate == expected),
            "{input} did not return {expected}; candidates={candidates:?}"
        );
    }
}

#[test]
fn partial_single_syllable_lookup_retains_curated_common_order() {
    let mut engine = PinyinEngine::with_phrase_dir(None);
    engine.clear_user_lexicon_for_eval();
    let mut candidates = MergedCandidateMap::default();
    merge_candidate(
        &mut candidates,
        "种".to_string(),
        1_000.0,
        Some(PINYIN_CANDIDATE_META),
    );
    let now = engine.user_lexicon.current_clock();
    let (ranked, error) = engine.finish_partial_first_batch(
        &mut candidates,
        "chong",
        "chong",
        now,
        0,
        None,
        "test_first_batch",
    );
    assert!(error.is_none());
    assert_eq!(ranked[0].phrase, "冲");
    assert_eq!(ranked[1].phrase, "重");
}

#[test]
fn xiong_does_not_offer_neng_character() {
    let mut engine = PinyinEngine::with_phrase_dir(None);
    engine.clear_user_lexicon_for_eval();
    engine.set_mode_flags(crate::core::MODE_JIANPIN | crate::core::MODE_MIXED_PINYIN);
    let base_candidates = engine.lookup_full_explain("xiong").0;
    assert!(!base_candidates.iter().any(|(phrase, _, _)| phrase == "能"));
    assert!(base_candidates
        .iter()
        .take(crate::core::TSF_PAGE_SIZE)
        .any(|(phrase, _, _)| phrase == "熊"));
    let neng_candidates = engine.lookup_full_explain("neng").0;
    assert!(neng_candidates
        .iter()
        .take(crate::core::TSF_PAGE_SIZE)
        .any(|(phrase, _, _)| phrase == "能"));
    let repo_lexicon = std::path::Path::new(env!("KAIXIN_SOURCE_DIR"))
        .parent()
        .expect("repository root")
        .join("lexicon");
    let mut lexicon_engine = PinyinEngine::with_phrase_dir(Some(&repo_lexicon));
    lexicon_engine.clear_user_lexicon_for_eval();
    lexicon_engine.set_mode_flags(crate::core::MODE_JIANPIN | crate::core::MODE_MIXED_PINYIN);
    let lexicon_candidates = lexicon_engine.lookup_full_explain("xiong").0;
    assert!(!lexicon_candidates
        .iter()
        .any(|(phrase, _, _)| phrase == "能"));
    assert!(lexicon_candidates
        .iter()
        .take(crate::core::TSF_PAGE_SIZE)
        .any(|(phrase, _, _)| phrase == "熊"));
}

#[test]
fn historical_single_reading_stays_excluded_with_old_learning_and_cached_lookup() {
    let mut engine = PinyinEngine::with_phrase_dir(None);
    engine.clear_user_lexicon_for_eval();
    engine.set_mode_flags(crate::core::MODE_JIANPIN | crate::core::MODE_MIXED_PINYIN);
    // Older releases could learn this historical reading. Reproduce that
    // stored evidence without touching the user's on-disk dictionary.
    engine
        .user_lexicon
        .learn_with_delta("tai", "大", 1000)
        .unwrap();
    for _ in 0..3 {
        for input in ["t", "ta", "tai"] {
            let candidates = engine.lookup_full_explain(input).0;
            if input == "tai" {
                assert!(
                    !candidates.iter().any(|candidate| candidate.0 == "大"),
                    "old learned reading returned: {candidates:?}"
                );
                assert!(candidates.iter().any(|candidate| candidate.0 == "太"));
            }
        }
    }
    for input in ["da", "dai"] {
        assert!(engine
            .lookup_full_explain(input)
            .0
            .iter()
            .any(|candidate| candidate.0 == "大"));
    }
}

#[test]
fn uncommon_single_character_readings_do_not_displace_primary_candidates() {
    let mut engine = PinyinEngine::with_phrase_dir(None);
    engine.clear_user_lexicon_for_eval();
    engine.set_mode_flags(crate::core::MODE_JIANPIN | crate::core::MODE_MIXED_PINYIN);
    for (input, expected) in [
        ("nai", "奶"),
        ("ru", "如"),
        ("chi", "吃"),
        ("cuo", "错"),
        ("zi", "自"),
        ("dai", "带"),
    ] {
        let candidates = engine.lookup_full_explain(input).0;
        assert_eq!(
            candidates.first().map(|candidate| candidate.0.as_str()),
            Some(expected),
            "unexpected first candidate for {input}"
        );
    }
    let nai_candidates = engine.lookup_full_explain("nai").0;
    assert!(nai_candidates.iter().any(|candidate| candidate.0 == "能"));
    let tai_candidates = engine.lookup_full_explain("tai").0;
    assert!(!tai_candidates
        .iter()
        .any(|candidate| candidate.0 == "大" || candidate.0 == "能"));
}

#[test]
fn composed_polyphonic_user_phrase_is_available_on_next_lookup() {
    let mut engine = PinyinEngine::with_phrase_dir(None);
    engine.clear_user_lexicon_for_eval();

    // Simulate selecting each character from a polyphonic path, then
    // committing the phrase assembled by the TSF continuation flow.
    engine
        .learn_commit_with_flags("chong", "重", LEARN_FLAG_WEAK)
        .expect("learn first selected character");
    engine
        .learn_commit_with_flags("qing", "庆", 0)
        .expect("learn final selected character");
    engine
        .learn_commit_with_flags("chongqing", "重庆", LEARN_FLAG_COMPOSED_PHRASE)
        .expect("learn composed user phrase");

    let candidates = engine.lookup_tsf_candidates("chongqing");
    assert!(
        candidates.iter().any(|candidate| candidate == "重庆"),
        "composed phrase was not recalled: {candidates:?}"
    );
}

#[test]
fn composed_phrase_respects_hotword_front_policy_on_the_next_full_pinyin_lookup() {
    let repo_lexicon = std::path::Path::new(env!("KAIXIN_SOURCE_DIR"))
        .parent()
        .expect("repository root")
        .join("lexicon");
    let mut engine = PinyinEngine::with_phrase_dir(Some(&repo_lexicon));
    engine.clear_user_lexicon_for_eval();
    engine.set_mode_flags(crate::core::MODE_JIANPIN | crate::core::MODE_MIXED_PINYIN);

    engine
        .learn_commit_with_flags("shishi", "湿十", LEARN_FLAG_COMPOSED_PHRASE)
        .expect("learn composed user phrase");

    // Standard learning deliberately observes a two-character composition
    // once before promoting it. Assert both sides of that confidence gate.
    let observed = engine.lookup_full_explain("shishi").0;
    // One observation is persisted but must not pollute the candidate list.
    assert!(!observed.iter().any(|(phrase, _, _)| phrase == "湿十"));
    assert!(engine
        .user_lexicon
        .lookup_observed_input("shishi")
        .unwrap()
        .iter()
        .any(|entry| entry.phrase == "湿十" && entry.freq == 1));
    engine
        .learn_commit_with_flags("shishi", "湿十", LEARN_FLAG_COMPOSED_PHRASE)
        .expect("confirm composed user phrase");
    let candidates = engine.lookup_full_explain("shishi").0;
    let learned_rank = candidates
        .iter()
        .position(|(phrase, _, _)| phrase == "湿十");
    assert!(
        learned_rank.is_some(),
        "newly composed phrase was not recalled: {candidates:?}"
    );
    if crate::user_hotword_prefs::get_user_hotword_prefs().front_limit > 0 {
        assert_eq!(
            learned_rank,
            Some(0),
            "newly composed phrase was not promoted: {candidates:?}"
        );
    }
}

#[test]
fn repeated_unselected_top_two_cool_while_selected_candidate_moves_forward() {
    let repo_lexicon = std::path::Path::new(env!("KAIXIN_SOURCE_DIR"))
        .parent()
        .expect("repository root")
        .join("lexicon");
    let mut engine = PinyinEngine::with_phrase_dir(Some(&repo_lexicon));
    engine.clear_user_lexicon_for_eval();
    engine.set_mode_flags(crate::core::MODE_JIANPIN | crate::core::MODE_MIXED_PINYIN);

    let before = engine.lookup_full_explain("fangzhi").0;
    assert!(before.len() >= 3, "not enough candidates: {before:?}");
    let first = before[0].0.clone();
    let second = before[1].0.clone();
    let selected = before[2].0.clone();
    let skipped = vec![first.clone(), second.clone()];

    for _ in 0..3 {
        engine
            .learn_selection_feedback("fangzhi", &selected, 2, 0, &skipped)
            .expect("record candidate feedback");
    }

    let weak = engine
        .user_lexicon
        .weak_unselected_signal("fangzhi")
        .expect("weak top-two feedback");
    for phrase in [&first, &second] {
        assert_eq!(
            weak.iter()
                .find(|entry| &entry.phrase == phrase)
                .map(|entry| entry.score),
            Some(-3),
            "top-two candidate did not accumulate three weak misses: {weak:?}"
        );
    }
    let strong = engine.user_lexicon.selection_signal("fangzhi");
    assert!(
        strong.is_none_or(|entries| entries
            .iter()
            .all(|entry| { entry.phrase != first && entry.phrase != second })),
        "top-two candidates received an immediate strong penalty: {strong:?}"
    );

    let after = engine.lookup_full_explain("fangzhi").0;
    let selected_rank = after
        .iter()
        .position(|(phrase, _, _)| phrase == &selected)
        .expect("selected candidate remains reachable");
    assert!(
        selected_rank < 2,
        "frequently selected candidate did not move ahead: selected={selected}, after={after:?}"
    );
}

#[test]
fn two_syllable_full_pinyin_keeps_two_char_words_on_later_pages() {
    let repo_lexicon = std::path::Path::new(env!("KAIXIN_SOURCE_DIR"))
        .parent()
        .expect("repository root")
        .join("lexicon");
    let mut engine = PinyinEngine::with_phrase_dir(Some(&repo_lexicon));
    engine.clear_user_lexicon_for_eval();
    engine.set_mode_flags(crate::core::MODE_JIANPIN | crate::core::MODE_MIXED_PINYIN);

    let candidates = engine.lookup_full_explain("shishi").0;
    let page_size = crate::candidate_prefs::get_effective_candidate_page_size()
        .clamp(3, crate::core::TSF_PAGE_SIZE);
    let two_char_per_page = candidates
        .chunks(page_size)
        .take(3)
        .map(|page| {
            page.iter()
                .filter(|(phrase, _, _)| phrase.chars().count() == 2)
                .count()
        })
        .collect::<Vec<_>>();

    assert!(
        two_char_per_page.len() >= 3 && two_char_per_page.iter().all(|count| *count >= 2),
        "two-character candidates were not distributed across pages: \
             page_size={page_size}, counts={two_char_per_page:?}, candidates={candidates:?}"
    );
}

#[test]
fn two_char_intent_page_density_matches_between_cold_and_cached_lookup() {
    let repo_lexicon = std::path::Path::new(env!("KAIXIN_SOURCE_DIR"))
        .parent()
        .expect("repository root")
        .join("lexicon");
    let mut engine = PinyinEngine::with_phrase_dir(Some(&repo_lexicon));
    engine.clear_user_lexicon_for_eval();
    engine.set_mode_flags(crate::core::MODE_JIANPIN | crate::core::MODE_MIXED_PINYIN);

    // 第一次查询是冷路径：完整 postprocess + 二字分页编排。
    let cold = engine.lookup_full_explain("shishi").0;
    // 第二次查询应命中 final 缓存，并按存储的两字意图编排模式重放分页。
    let cache_key = final_lookup_cache_key("shishi", engine.mode_flags, engine.cache_epoch);
    assert!(
        engine.final_lookup_cache.get(&cache_key).is_some(),
        "first lookup did not populate the final lookup cache"
    );
    let cached = engine.lookup_full_explain("shishi").0;

    let page_size = crate::candidate_prefs::get_effective_candidate_page_size()
        .clamp(3, crate::core::TSF_PAGE_SIZE);
    let two_char_per_page = |candidates: &[(String, f64, CandidateMeta)]| -> Vec<usize> {
        candidates
            .chunks(page_size)
            .take(3)
            .map(|page| {
                page.iter()
                    .filter(|(phrase, _, _)| phrase.chars().count() == 2)
                    .count()
            })
            .collect()
    };
    let cold_counts = two_char_per_page(&cold);
    let cached_counts = two_char_per_page(&cached);

    assert_eq!(
        cached_counts, cold_counts,
        "cached lookup lost the two-character page layout applied on the \
             cold path: page_size={page_size}, cold={cold_counts:?}, \
             cached={cached_counts:?}, cold_candidates={cold:?}, \
             cached_candidates={cached:?}"
    );
    assert!(
        cached_counts.len() >= 3 && cached_counts.iter().all(|count| *count >= 2),
        "cached lookup did not keep two-character candidates on later pages: \
             page_size={page_size}, counts={cached_counts:?}, candidates={cached:?}"
    );
}

#[test]
fn exact_full_pinyin_single_syllable_keeps_cold_chars_reachable() {
    let repo_lexicon = std::path::Path::new(env!("KAIXIN_SOURCE_DIR"))
        .parent()
        .expect("repository root")
        .join("lexicon");
    let mut engine = PinyinEngine::with_phrase_dir(Some(&repo_lexicon));
    engine.clear_user_lexicon_for_eval();
    engine.set_mode_flags(crate::core::MODE_JIANPIN | crate::core::MODE_MIXED_PINYIN);

    for (input, cold_chars) in [
        ("chang", &["昶", "氅", "鲳"][..]),
        ("da", &["龘", "妲"][..]),
        ("shang", &["熵", "殇"][..]),
        ("wang", &["罔", "辋"][..]),
        ("si", &["兕", "巳"][..]),
    ] {
        let candidates = engine.lookup_full_explain(input).0;
        let phrases: Vec<String> = candidates.iter().map(|(p, _, _)| p.clone()).collect();
        for cold in cold_chars {
            assert!(
                phrases.iter().any(|phrase| phrase == cold),
                "{input} did not list cold single char {cold}; candidates={phrases:?}"
            );
        }
    }

    // 精确单音节的完整候选池应容纳字典内全部单字（不再按高频场景截断
    // 到 128）；这里断言字典中每个单字在完整结果里都可翻页到达。
    for input in ["chang", "da", "shang", "wang", "si", "mo"] {
        let candidates = engine.lookup_full_explain(input).0;
        let phrases: Vec<String> = candidates.iter().map(|(p, _, _)| p.clone()).collect();
        let dict_chars = engine.dict.get(input);
        let missing = dict_chars.map(|chars| {
            chars
                .iter()
                .filter(|ch| !phrases.contains(&ch.to_string()))
                .map(|ch| ch.to_string())
                .collect::<Vec<_>>()
        });
        assert!(
            missing.as_ref().is_none_or(|m| m.is_empty()),
            "{input} full-pinyin candidate list dropped dict chars: \
                 missing={missing:?} total={} dict={}",
            phrases.len(),
            dict_chars.map_or(0, Vec::len)
        );
    }

    // 首屏仍保持小批量：首批候选（用户翻页前）只给单字页，完整加载由
    // 翻页触发，交互成本不变。
    assert_eq!(engine.lookup_first_page("si").len(), 9);
}

#[test]
fn cold_extension_words_are_tail_only_for_non_full_input() {
    let mut lexicon = AbbrevLexicon::default();
    assert!(lexicon.insert_parsed_with_layer(
        ThuoclEntry {
            phrase: "高频词".to_string(),
            freq: 9_000,
            code: Some("gao pin ci".to_string()),
            pronunciation_kind: Default::default(),
        },
        LexiconLayer::Base,
    ));
    assert!(lexicon.insert_parsed_with_layer(
        ThuoclEntry {
            phrase: "冷门词".to_string(),
            freq: 3_500,
            code: Some("leng men ci".to_string()),
            pronunciation_kind: Default::default(),
        },
        LexiconLayer::Ext,
    ));

    let cold = RankedCandidate {
        phrase: "冷门词".to_string(),
        score: 100.0,
        meta: CandidateMeta::legacy(ABBREV_CANDIDATE_META).with_source_layer(LexiconLayer::Ext),
    };
    let hot = RankedCandidate {
        phrase: "高频词".to_string(),
        score: 1.0,
        meta: CandidateMeta::legacy(ABBREV_CANDIDATE_META).with_source_layer(LexiconLayer::Base),
    };
    let mut abbreviated = vec![cold.clone(), hot.clone()];
    demote_cold_non_full_lexicon_candidates(
        &mut abbreviated,
        InputIntent::ShortAbbrev,
        Some(&lexicon),
    );
    assert_eq!(
        abbreviated
            .iter()
            .map(|item| item.phrase.as_str())
            .collect::<Vec<_>>(),
        ["高频词", "冷门词"]
    );

    let mut full_pinyin = vec![cold, hot];
    demote_cold_non_full_lexicon_candidates(
        &mut full_pinyin,
        InputIntent::FullPinyin,
        Some(&lexicon),
    );
    assert_eq!(full_pinyin[0].phrase, "冷门词");

    let repo_lexicon = std::path::Path::new(env!("KAIXIN_SOURCE_DIR"))
        .parent()
        .expect("repository root")
        .join("lexicon");
    let mut engine = PinyinEngine::with_phrase_dir(Some(&repo_lexicon));
    engine.clear_user_lexicon_for_eval();
    engine.set_mode_flags(crate::core::MODE_JIANPIN | crate::core::MODE_MIXED_PINYIN);
    assert_eq!(engine.input_intent("wj"), InputIntent::ShortAbbrev);
    // Use an entry that is actually part of the generated 500-item animal
    // extension lexicon.  "弯棘" lives beyond that source's configured
    // limit and therefore made this test depend on stale generated data.
    let abbreviated = engine.lookup_tsf_candidates("hpyw");
    let cold_position = abbreviated.iter().position(|phrase| phrase == "虎皮鹦鹉");
    assert!(
        cold_position.is_none_or(|position| position >= crate::core::TSF_PAGE_SIZE),
        "cold extension phrase entered the short-input page: {abbreviated:?}"
    );
    let daily = engine.lookup_full("jqzx").0;
    assert!(
        daily
            .iter()
            .take(crate::core::TSF_PAGE_SIZE)
            .any(|(phrase, _)| phrase == "敬请知悉"),
        "high-frequency daily four-character phrase fell behind the cold tail: {daily:?}"
    );
    let full_pinyin = engine.lookup_tsf_candidates("hupiyingwu");
    assert!(
        full_pinyin.iter().any(|phrase| phrase == "虎皮鹦鹉"),
        "full pinyin could not recall the cold extension phrase: {full_pinyin:?}"
    );
}

#[test]
fn reload_phrase_dir_preserves_full_single_char_recall() {
    let repo_lexicon = std::path::Path::new(env!("KAIXIN_SOURCE_DIR"))
        .parent()
        .expect("repository root")
        .join("lexicon");
    let mut engine = PinyinEngine::with_phrase_dir(Some(&repo_lexicon));
    engine.clear_user_lexicon_for_eval();
    let yi_before = engine.lookup_tsf_candidates("yi").len();
    let e_before = engine.lookup_tsf_candidates("e").len();
    assert!(yi_before > 800, "unexpected initial yi count: {yi_before}");
    assert!(e_before > 250, "unexpected initial e count: {e_before}");

    engine
        .reload_phrase_dir(Some(&repo_lexicon))
        .expect("reload lexicon dir");
    let yi_after = engine.lookup_tsf_candidates("yi").len();
    let e_after = engine.lookup_tsf_candidates("e").len();
    assert_eq!(
        yi_after, yi_before,
        "reload_phrase_dir dropped uncommon yi characters"
    );
    assert_eq!(
        e_after, e_before,
        "reload_phrase_dir dropped uncommon e characters"
    );
}

#[test]
fn umlaut_alias_and_supplemental_single_chars_are_reachable_in_full_pinyin() {
    let mut engine_a = PinyinEngine::with_phrase_dir(None);
    engine_a.clear_user_lexicon_for_eval();
    let mut engine_b = PinyinEngine::with_phrase_dir(None);
    engine_b.clear_user_lexicon_for_eval();

    assert_eq!(
        engine_a.lookup_tsf_candidates("nue"),
        engine_b.lookup_tsf_candidates("nve")
    );
    assert_eq!(
        engine_a.lookup_tsf_candidates("lue"),
        engine_b.lookup_tsf_candidates("lve")
    );

    let mut partial_candidates = MergedCandidateMap::default();
    let now = engine_a.user_lexicon.current_clock();
    let (partial_nue, error) = engine_a.finish_partial_first_batch(
        &mut partial_candidates,
        "nue",
        "nue",
        now,
        0,
        None,
        "test_nue_partial",
    );
    assert!(error.is_none());
    assert_eq!(partial_nue.first().map(|c| c.phrase.as_str()), Some("虐"));

    for (input, expected) in [
        ("a", "啊"),
        ("e", "鹅"),
        ("o", "哦"),
        ("ling", "〇"),
        ("hui", "灰"),
        ("shen", "谌"),
        ("lao", "乐"),
        ("yao", "乐"),
    ] {
        let candidates = engine_a.lookup_tsf_candidates(input);
        assert!(
            candidates.iter().any(|candidate| candidate == expected),
            "{input} did not recall {expected}"
        );
    }
}

#[cfg(windows)]
#[test]
fn published_lookup_state_is_stable_while_the_writer_learns_and_clears() {
    let mut writer = PinyinEngine::with_phrase_dir(None);
    let old = writer.lookup_snapshot();
    let reader = std::thread::spawn(move || {
        let mut decoder = PinyinEngine::reader(&old);
        let (candidates, _) = decoder.lookup_full_detailed("kaixinceshi");
        assert!(candidates.iter().all(|row| row.phrase != "开心快照测试"));
        decoder
    });
    writer
        .storage_dictionary_mut()
        .learn_with_delta("kaixinceshi", "开心快照测试", 128)
        .unwrap();
    writer.note_user_lexicon_updated();
    let learned = writer.lookup_snapshot();
    let mut decoder = reader.join().unwrap();
    // The first lookup used the retained snapshot. The next successfully
    // loaded generation also invalidates composition-local ranking caches.
    decoder.refresh_lookup_snapshot(&learned);
    assert_eq!(
        decoder.user_lexicon.lookup_input("kaixinceshi").unwrap()[0].phrase,
        "开心快照测试"
    );
    writer.clear_user_lexicon_for_eval();
    decoder.refresh_lookup_snapshot(&writer.lookup_snapshot());
    assert!(decoder.user_lexicon.lookup_input("kaixinceshi").is_none());
}

#[test]
fn common_people_names_are_recalled_via_full_pinyin_without_hijacking_short_abbrev() {
    let repo_lexicon = std::path::Path::new(env!("KAIXIN_SOURCE_DIR"))
        .parent()
        .expect("repository root")
        .join("lexicon");
    let mut engine = PinyinEngine::with_phrase_dir(Some(&repo_lexicon));
    engine.clear_user_lexicon_for_eval();
    engine.set_mode_flags(crate::core::MODE_JIANPIN | crate::core::MODE_MIXED_PINYIN);

    for (input, expected) in [
        ("geerbaqiaofu", "戈尔巴乔夫"),
        ("yalishiduode", "亚里士多德"),
        ("tuosituoyefusiji", "陀思妥耶夫斯基"),
        ("chaikefusiji", "柴可夫斯基"),
        ("mikailangjiluo", "米开朗基罗"),
        ("maikeerjiekexun", "迈克尔杰克逊"),
        ("biergaici", "比尔盖茨"),
        ("qiujier", "丘吉尔"),
        ("luobosibier", "罗伯斯庇尔"),
        ("fulajimier", "弗拉基米尔"),
        ("guailing", "谷爱凌"),
        ("tuyouyou", "屠呦呦"),
        ("qianlong", "乾隆"),
        ("zengguofan", "曾国藩"),
        ("zengzhiwei", "曾志伟"),
        ("piaojinhui", "朴槿惠"),
        ("shantianfang", "单田芳"),
        ("zhaizhigang", "翟志刚"),
        ("jiapingwa", "贾平凹"),
        ("qianweichang", "钱伟长"),
        ("xitele", "希特勒"),
        ("feidele", "费德勒"),
        ("bushier", "布什尔"),
        ("saimiuer", "塞缪尔"),
        ("hafodaxue", "哈佛大学"),
    ] {
        let candidates = engine.lookup_tsf_candidates(input);
        assert_eq!(
            candidates.first().map(String::as_str),
            Some(expected),
            "expected {expected} at #1 for {input}, got {:?}",
            candidates.iter().take(5).collect::<Vec<_>>()
        );
    }

    // Ensure default-enabled people_names does not crowd out high-frequency everyday words.
    assert_eq!(
        engine
            .lookup_tsf_candidates("libai")
            .first()
            .map(String::as_str),
        Some("礼拜")
    );
    let daily = engine.lookup_full("jqzx").0;
    assert!(
        daily
            .iter()
            .take(crate::core::TSF_PAGE_SIZE)
            .any(|(phrase, _)| phrase == "敬请知悉"),
        "daily four-char abbrev regressed: {daily:?}"
    );
}

// ============================================================================
// Extended Boundary Condition Tests
// ============================================================================

#[test]
fn lookup_handles_empty_input_gracefully() {
    let mut engine = PinyinEngine::with_phrase_dir(None);
    let candidates = engine.lookup_full("").0;
    assert!(
        candidates.is_empty(),
        "Empty input should return no candidates"
    );
}

#[test]
fn lookup_handles_very_long_input() {
    let mut engine = PinyinEngine::with_phrase_dir(None);
    // Test with extremely long input (100+ characters)
    let long_input = "a".repeat(200);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        engine.lookup_full(&long_input)
    }));
    assert!(
        result.is_ok(),
        "Engine should handle very long input without panicking"
    );
}

#[test]
fn lookup_handles_special_characters_in_input() {
    let mut engine = PinyinEngine::with_phrase_dir(None);
    for input in ["ni@hao", "hello!", "测试123", "a-b-c", "x_y_z"] {
        let result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| engine.lookup_full(input)));
        assert!(
            result.is_ok(),
            "Engine should handle special characters: {}",
            input
        );
    }
}

#[test]
fn lookup_handles_unicode_edge_cases() {
    let mut engine = PinyinEngine::with_phrase_dir(None);
    // Test various Unicode edge cases
    for input in ["café", "naïve", "resumé", "🚀", "你好", "こんにちは"] {
        let result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| engine.lookup_full(input)));
        assert!(result.is_ok(), "Engine should handle Unicode: {}", input);
    }
}

#[test]
fn lookup_maintains_consistency_across_multiple_calls() {
    let mut engine = PinyinEngine::with_phrase_dir(None);
    engine.clear_user_lexicon_for_eval();

    let inputs = ["nihao", "xihuan", "pengyou"];

    for input in &inputs {
        let first = engine.lookup_full(input).0;
        let second = engine.lookup_full(input).0;
        let third = engine.lookup_full(input).0;

        assert_eq!(
            first, second,
            "Consecutive lookups should be consistent: {}",
            input
        );
        assert_eq!(
            second, third,
            "Third lookup should match previous: {}",
            input
        );
    }
}

#[test]
fn benchmark_stages_reset_and_stay_on_the_calling_thread() {
    crate::core::begin_stage_timings();
    let mut engine = PinyinEngine::with_phrase_dir(None);
    let _ = engine.lookup_full("nihao");
    assert!(
        std::thread::spawn(|| crate::core::take_stage_timings().is_empty())
            .join()
            .unwrap()
    );
    let first = crate::core::take_stage_timings();
    assert!(first.contains_key("finish"));
    assert!(crate::core::take_stage_timings().is_empty());
}

#[test]
fn lookup_handles_rapid_sequential_queries() {
    let mut engine = PinyinEngine::with_phrase_dir(None);

    // Simulate rapid typing with incremental input
    let sequence = ["n", "ni", "nih", "niha", "nihao"];
    for input in sequence {
        let start = std::time::Instant::now();
        let _ = engine.lookup_full(input);
        let elapsed = start.elapsed();

        // Each lookup should complete within reasonable time (< 100ms)
        assert!(
            elapsed.as_millis() < 100,
            "Rapid lookup took too long: {} - {:?}",
            input,
            elapsed
        );
    }
}

#[test]
fn lookup_handles_mixed_case_input() {
    let mut engine = PinyinEngine::with_phrase_dir(None);

    // Input should be case-insensitive
    let variants = ["nihao", "NIHAO", "NiHao", "nIhAo"];
    let first_result = engine.lookup_full(variants[0]).0;

    for variant in &variants[1..] {
        let result = engine.lookup_full(variant).0;
        assert_eq!(
            result, first_result,
            "Case variants should produce same results: {}",
            variant
        );
    }
}

#[test]
fn lookup_handles_whitespace_in_input() {
    let mut engine = PinyinEngine::with_phrase_dir(None);

    for input in [" nihao", "nihao ", " nihao ", "ni hao", "  nihao  "] {
        let result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| engine.lookup_full(input)));
        assert!(
            result.is_ok(),
            "Engine should handle whitespace: '{}'",
            input
        );
    }
}

#[test]
fn lookup_returns_reasonable_candidate_count() {
    let mut engine = PinyinEngine::with_phrase_dir(None);

    for input in ["a", "ni", "nihao", "zhongguoren"] {
        let candidates = engine.lookup_full(input).0;

        // Should return at least some candidates for valid pinyin
        assert!(
            !candidates.is_empty() || input.len() > 15,
            "Should return candidates for: {}",
            input
        );

        // Should not return excessive candidates (reasonable upper bound)
        assert!(
            candidates.len() < 10000,
            "Too many candidates for: {} (got {})",
            input,
            candidates.len()
        );
    }
}

#[test]
fn lookup_handles_concurrent_access_to_different_inputs() {
    use std::sync::{Arc, Mutex};
    use std::thread;

    let engine = Arc::new(Mutex::new(PinyinEngine::with_phrase_dir(None)));
    let mut handles = vec![];

    let test_inputs = vec!["nihao", "xihuan", "pengyou", "gongzuo"];

    for input in test_inputs {
        let engine_clone = Arc::clone(&engine);
        let handle = thread::spawn(move || {
            let mut eng = engine_clone.lock().unwrap();
            let result = eng.lookup_full(input);
            assert!(!result.0.is_empty(), "Thread lookup failed for: {}", input);
        });
        handles.push(handle);
    }

    for handle in handles {
        handle
            .join()
            .expect("Thread panicked during concurrent lookup");
    }
}

#[test]
fn lookup_candidate_scores_are_monotonic_decreasing() {
    let mut engine = PinyinEngine::with_phrase_dir(None);

    for input in ["ni", "nihao", "zhongguo"] {
        let candidates = engine.lookup_full(input).0;

        if candidates.len() > 1 {
            for i in 0..candidates.len() - 1 {
                assert!(
                    candidates[i].1 >= candidates[i + 1].1,
                    "Candidate scores should be monotonic for {}: candidates[{}]={:.2} < candidates[{}]={:.2}",
                    input,
                    i,
                    candidates[i].1,
                    i + 1,
                    candidates[i + 1].1
                );
            }
        }
    }
}

#[test]
fn lookup_handles_numeric_input_gracefully() {
    let mut engine = PinyinEngine::with_phrase_dir(None);

    for input in ["123", "456789", "0", "12345"] {
        let result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| engine.lookup_full(input)));
        assert!(
            result.is_ok(),
            "Engine should handle numeric input: {}",
            input
        );
    }
}

#[test]
fn lookup_handles_repeated_characters() {
    let mut engine = PinyinEngine::with_phrase_dir(None);

    for input in ["aaa", "nnn", "zzz", "nininini"] {
        let result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| engine.lookup_full(input)));
        assert!(
            result.is_ok(),
            "Engine should handle repeated chars: {}",
            input
        );
    }
}

#[test]
fn lookup_performance_does_not_degrade_over_time() {
    let mut engine = PinyinEngine::with_phrase_dir(None);
    let test_input = "nihao";

    let mut timings = Vec::new();

    // Perform 100 lookups and measure timing
    for _ in 0..100 {
        let start = std::time::Instant::now();
        let _ = engine.lookup_full(test_input);
        timings.push(start.elapsed());
    }

    // Calculate average for first 10 and last 10
    let first_avg: std::time::Duration = timings.iter().take(10).sum::<std::time::Duration>() / 10;
    let last_avg: std::time::Duration = timings.iter().skip(90).sum::<std::time::Duration>() / 10;

    // Last batch should not be significantly slower (allow 2x degradation)
    assert!(
        last_avg < first_avg * 2,
        "Performance degradation detected: first={:?}, last={:?}",
        first_avg,
        last_avg
    );
}

#[test]
fn short_exact_first_page_has_a_complete_retry() {
    let mut engine = PinyinEngine::with_phrase_dir(None);
    engine.clear_user_lexicon_for_eval();
    let mut lexicon = AbbrevLexicon::default();
    let words = [
        "事实", "实施", "实时", "试试", "时事", "事事", "逝世", "失事", "史诗", "时时", "实事",
        "石狮", "世事", "诗史", "识时", "誓师",
    ];
    for (i, word) in words.iter().enumerate() {
        assert!(lexicon.insert_parsed_with_layer(
            ThuoclEntry {
                phrase: word.to_string(),
                code: Some("shi shi".into()),
                freq: 9000 - i as u64,
                pronunciation_kind: Default::default(),
            },
            LexiconLayer::Base,
        ));
    }
    engine.phrase_lexicon = Some(Arc::new(lexicon));
    let (first, error) = engine.lookup_full_detailed_with_request_id("shishi", u64::MAX);
    assert!(error.is_none(), "{error:?}");
    assert!(engine.has_pending_full_lookup_retry("shishi"));
    assert!(!first.is_empty() && first.len() <= TSF_PAGE_SIZE);
    let (complete, error) = engine.lookup_full_detailed_with_request_id("shishi", u64::MAX);
    assert!(error.is_none(), "{error:?}");
    assert!(!engine.has_pending_full_lookup_retry("shishi"));
    assert!(complete.len() > first.len());
}
