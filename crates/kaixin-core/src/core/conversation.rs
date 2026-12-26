use super::*;

// Domain priors are deliberately smaller than repeated personal choices.
// Duplicate sources describe the same word and never add their frequencies.
struct Word {
    phrase: &'static str,
    syllables: Vec<&'static str>,
    initials: String,
}

#[derive(Default)]
struct Conversation {
    priors: HashMap<&'static str, f64>,
    by_initial: HashMap<u8, Vec<Word>>,
    short: HashMap<String, Vec<&'static str>>,
    tokens: HashMap<&'static str, Vec<&'static str>>,
    edges: HashMap<&'static str, HashSet<&'static str>>,
    starts: HashSet<&'static str>,
    ends: HashSet<&'static str>,
}

// Each line supplies word boundaries and attested transitions, not a
// whole-input shortcut. Edges can be recombined with other lines and
// learned bigrams. Single-character edges require an explicit reading.
const EXAMPLES: &str = "
w我 jt今天 bxq不想去
n你 jt今天 sb上班 m吗
t他 jt今天 xb下班 l了
wm我们 jt今天 yq一起 cf吃饭
nj你家 jt今天 yr有人 m吗
wm我们 mt明天 yq一起 q去
wm我们 mt明天 yq一起 sb上班
nm你们 mt明天 yq一起 kw开会
dz大家 mt明天 yq一起 w玩
w我 mt明天 zb准备 qsk去上课
n你 mt明天 yk有空 m吗
n你 smsh什么时候 hl回来
nm你们 smsh什么时候 hl回来
tm他们 smsh什么时候 hl回来
n你 smsh什么时候 df答复
n你 smsh什么时候 cf出发
wm我们 smsh什么时候 jm见面
n你 jt今天 smsh什么时候 hl回来
n你 mt明天 smsh什么时候 hl回来
t他 smsh什么时候 hl回来
w我 xz现在 j就 hl回来
w我 ms马上 d到 j家
t他 smsh什么时候 dd到达
t她 smsh什么时候 hl回来
t她 smsh什么时候 dh到家
n你 smsh什么时候 yk有空
n你 smsh什么时候 xb下班
n你 smsh什么时候 z走
n你 smsh什么时候 hl好了
n你 smsh什么时候 hl回了
w我 xy需要 gx更新
w我 xy需要 az安装 srf输入法
wm我们 xy需要 xz下载 azb安装包
n你 xy需要 sm什么
w我 y有 g个 wt问题 n呢
w我 y有 g个 wt问题 x想 wn问你
w我 y有 g个 wt问题
w我 y有 yg一个 wt问题
wd我的 y也 mwt没问题
jt今天 tq天气 bc不错
mt明天 tq天气 zmy怎么样
jt今天 ws晚上 yq一起 cf吃饭
jt今天 zm怎么 l了
jt今天 zm怎么 ap安排
n你 jt今天 zmy怎么样
jt今天 xw下午 y有 sj时间 m吗
jt今天 zw中午 c吃 sm什么
n你 xz现在 fb方便 m吗
n你 xz现在 z在 ne哪儿
n你 xz现在 z在 gm干嘛
n你 xz现在 y有 sj时间 m吗
w我 xz现在 zb准备 q去 sj睡觉
w我 xz现在 q去 sb上班
w我 xz现在 ydm有点忙
w我 ms马上 hl回来
w我 ms马上 gl过来
w我 ms马上 d到
w我 yh一会 hl回来
w我 yhe一会儿 fgn发给你
w我 yj已经 dh到家 l了
n你 yj已经 sd收到 l了 m吗
n你 cf吃饭 l了 m吗
wm我们 yq一起 q去 cs超市
wm我们 yq一起 q去 bj北京
w我 x想 m买 g个 sj手机
w我 x想 h换 yg一个 sj手机
w我 x想 wn问你 yg一个 wt问题
w我 x想 zd知道
w我 b不 zd知道
w我 b不 qd确定
n你 ky可以 bm帮忙 m吗
n你 ky可以 fg发给 w我 m吗
q请 b把 wj文件 fg发给 w我
q请 b把 fj附件 fg发给 w我
q请 ks开始 hy会议
q请 qr确认 shdz收货地址
q请 cs查收 fj附件
wj文件 yj已经 fs发送 l了
fj附件 yj已经 fs发送 l了
hy会议 smsh什么时候 ks开始
xm项目 jd进度 zmy怎么样
gz工作 jh计划 yj已经 wc完成
q请 cx重新 dl登录
q请 cx重新 az安装 srf输入法
q请 bc保存 yx一下 sj数据
w我 xy需要 bc保存 sj数据
q请 jc检查 yx一下 wj文件
q请 sr输入 yzm验证码
q请 sr输入 mm密码
w我 ysq要申请 tk退款
kd快递 smsh什么时候 d到
wm我们 z在 nl哪里 jh集合
wm我们 x先 ct撤退
dyx等一下 w我 ms马上 d到
n你 z在 nl哪里
n你 z在 ng哪个 df地方
wjd我觉得 ky可以
w我 jd觉得 mwt没问题
";

fn index() -> &'static Conversation {
    static DATA: OnceLock<Conversation> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut data = Conversation::default();
        for (src, weight) in [
            (
                include_str!("../../../../lexicon/core/kaixin_conversation.txt"),
                1.7,
            ),
            (
                include_str!("../../../../lexicon/zh/life_hot_3char_curated.txt"),
                0.6,
            ),
            (
                include_str!("../../../../lexicon/zh/life_hot_4char_curated.txt"),
                0.55,
            ),
            (
                include_str!("../../../../lexicon/zh/life_short_hot_2char.txt"),
                0.25,
            ),
        ] {
            for line in src.lines().filter(|l| !l.starts_with('#')) {
                let mut fields = line.split('\t');
                let (Some(phrase), Some(code)) = (fields.next(), fields.next()) else {
                    continue;
                };
                let syllables: Vec<_> = code.split_ascii_whitespace().collect();
                if syllables.len() != phrase.chars().count()
                    || !(2..=8).contains(&syllables.len())
                    || !syllables
                        .iter()
                        .all(|s| s.bytes().all(|b| b.is_ascii_lowercase()))
                {
                    continue;
                }
                data.priors.entry(phrase).or_insert(weight);
                let initials: String = syllables.iter().map(|s| s.as_bytes()[0] as char).collect();
                let words = data.short.entry(initials.clone()).or_default();
                if words.contains(&phrase) {
                    continue;
                }
                words.push(phrase);
                data.by_initial
                    .entry(initials.as_bytes()[0])
                    .or_default()
                    .push(Word {
                        phrase,
                        syllables,
                        initials,
                    });
            }
        }
        for line in EXAMPLES.lines() {
            let mut last: Option<&'static str> = None;
            for token in line.split_whitespace() {
                let Some(split) = token.find(|c: char| !c.is_ascii()) else {
                    continue;
                };
                let (key, text) = token.split_at(split);
                if key.len() != text.chars().count() {
                    continue;
                }
                let words = data.tokens.entry(key).or_default();
                if !words.contains(&text) {
                    words.push(text);
                }
                if let Some(prev) = last {
                    data.edges.entry(prev).or_default().insert(text);
                } else {
                    data.starts.insert(text);
                }
                last = Some(text);
            }
            if let Some(word) = last {
                data.ends.insert(word);
            }
        }
        data
    })
}

pub(super) fn everyday_prior(word: &str, layer: LexiconLayer) -> f64 {
    let daily = match word {
        "时间" | "我们" | "就是" | "好的" | "北京" | "今天" | "可以" | "现在" => {
            0.54
        }
        "手机" | "下班" | "上班" | "快递" | "测试" | "上海" | "南京" | "重庆" => {
            0.47
        }
        "世界" | "结束" | "外卖" | "完成" | "谢谢" | "睡觉" | "收到" | "再见" => {
            0.4
        }
        "数据" | "设备" | "音乐" | "医院" | "睡觉了" | "晚餐" | "客户" => 0.34,
        _ => 0.0,
    };
    let penalty = match layer {
        LexiconLayer::Ext => 0.45,
        LexiconLayer::Large => 0.85,
        _ => 0.0,
    };
    index().priors.get(word).copied().unwrap_or(0.0).max(daily) - penalty
}

fn life_context_weight(recent: &str, phrase: &str) -> f64 {
    type Pairs = HashMap<&'static str, Vec<(&'static str, f64)>>;
    static PAIRS: OnceLock<Pairs> = OnceLock::new();
    let pairs = PAIRS.get_or_init(|| {
        let mut pairs = Pairs::new();
        for line in include_str!("../../../../data_sources/life/collocations.tsv").lines() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut fields = line.split('\t');
            let before = fields.next().expect("previous word");
            let after = fields.next().expect("next word");
            let strength: u16 = fields
                .next()
                .expect("context weight")
                .parse()
                .expect("integer weight");
            // Keep the strongest pair below a repeated full-pinyin choice.
            let bonus = f64::from(strength.min(180)) / 100.0;
            pairs.entry(after).or_default().push((before, bonus));
        }
        pairs
    });
    pairs
        .get(phrase)
        .into_iter()
        .flatten()
        .filter(|(before, _)| recent.ends_with(*before))
        .map(|&(_, weight)| weight)
        .fold(0.0, f64::max)
}

pub(super) fn context_weight(recent: &str, phrase: &str) -> f64 {
    if recent.is_empty() {
        return 0.0;
    }
    let previous: &[&str] = match phrase {
        "时间" => &[
            "现在什么",
            "有空余",
            "一点",
            "没有",
            "约个",
            "什么",
            "北京时间是",
        ],
        "手机" => &[
            "买个",
            "买一部",
            "换个",
            "换一部",
            "我的新",
            "安卓",
            "苹果",
            "拿出",
        ],
        "睡觉" => &["准备去", "早点", "该去", "我要去", "去", "回家就"],
        "数据" => &[
            "备份",
            "保存",
            "保存一下",
            "恢复",
            "导出",
            "导入",
            "统计",
            "清空",
        ],
        "世界" => &["全", "整个", "改变", "这个", "走向"],
        "设计" => &["重新", "界面", "网页", "方案", "平面"],
        "结束" => &["会议", "提前", "已经", "比赛", "活动"],
        "计算" => &["重新", "开始", "自动"],
        "就是" => &["这", "那", "我说的"],
        "外卖" => &["点个", "点了", "叫个", "送", "点"],
        "编辑" => &["重新", "文本", "在线"],
        "背景" => &["更换", "桌面", "设置", "图片"],
        "北京" => &["去", "回", "飞往", "首都"],
        "医院" => &["去", "人民", "附近的", "住进"],
        "音乐" => &["听", "播放", "一首", "背景"],
        "下班" => &["几点", "准备", "马上", "还没"],
        "上班" => &["明天", "还要", "几点", "去"],
        "输入法" => &["开心", "切换", "中文", "安装", "拼音"],
        _ => &[],
    };
    if previous.iter().any(|suffix| recent.ends_with(suffix)) {
        3.25
    } else {
        life_context_weight(recent, phrase)
    }
}

// A bit per consumed byte avoids materializing every combination of
// partial syllables. A spelled-out zh/ch/sh counts as an exact initial.
fn mixed_match(key: &str, syllables: &[&str]) -> Option<bool> {
    let mut exact = 1u64;
    let mut partial = 0u64;
    for &syllable in syllables {
        let mut positions = exact | partial;
        let (mut next_exact, mut next_partial) = (0, 0);
        while positions != 0 {
            let start = positions.trailing_zeros() as usize;
            positions &= positions - 1;
            for n in 1..=syllable.len().min(key.len() - start) {
                if key.as_bytes()[start..start + n] != syllable.as_bytes()[..n] {
                    break;
                }
                let bit = 1u64 << (start + n);
                if exact & (1u64 << start) != 0
                    && (n == 1
                        || n == syllable.len()
                        || matches!(&syllable[..n], "zh" | "ch" | "sh"))
                {
                    next_exact |= bit;
                } else {
                    next_partial |= bit;
                }
            }
        }
        exact = next_exact;
        partial = next_partial;
        if exact | partial == 0 {
            return None;
        }
    }
    let end = 1u64 << key.len();
    ((exact | partial) & end != 0).then_some(exact & end != 0)
}

#[derive(Clone, Default)]
struct PathScore {
    text: String,
    last: String,
    score: f64,
    count: usize,
}

struct Offer {
    text: String,
    score: f64,
    meta: CandidateMeta,
}

fn transposed_or_extra(key: &str) -> Vec<String> {
    let mut keys = Vec::new();
    for at in 1..key.len() {
        let mut bytes = key.as_bytes().to_vec();
        if bytes[at] == bytes[at - 1] {
            bytes.remove(at);
        } else {
            bytes.swap(at, at - 1);
        }
        if let Ok(s) = String::from_utf8(bytes) {
            if !keys.contains(&s) {
                keys.push(s);
            }
        }
    }
    keys
}

impl PinyinEngine {
    // Single syllables bypass direct word ranking. Apply the two 码 pairs
    // before page truncation, leaving user priority and feedback in control.
    pub(super) fn contextual_char_order(&self, syllable: &str) -> std::borrow::Cow<'_, [char]> {
        let common = self.single_char_common.pinyin_order(syllable);
        if syllable == "ma"
            && life_context_weight(&self.recent_text(), "码") > 0.0
            && !self.user_lexicon.phrase_is_blocked("码")
        {
            if let Some(pos) = common.iter().position(|ch| *ch == '码') {
                let mut ordered = common.to_vec();
                ordered[..=pos].rotate_right(1);
                return std::borrow::Cow::Owned(ordered);
            }
        }
        std::borrow::Cow::Borrowed(common)
    }

    // Limit both the number of paths kept at a boundary and the fan-out
    // of learned transitions. Never return an uncovered suffix as a sentence.
    fn sentence_paths(&self, key: &str) -> Vec<PathScore> {
        let Some(lex) = self.phrase_lexicon.as_ref() else {
            return Vec::new();
        };
        let data = index();
        if !(1..=key.len().min(7)).any(|i| data.tokens.contains_key(&key[..i])) {
            return Vec::new();
        }
        let mut beam = vec![Vec::<PathScore>::new(); key.len() + 1];
        beam[0].push(PathScore::default());
        let mut work = 0;
        for start in 0..key.len() {
            if lookup_request_superseded(self.active_lookup_id) {
                return Vec::new();
            }
            let mut paths = std::mem::take(&mut beam[start]);
            if paths.is_empty() {
                continue;
            }
            paths.sort_by(|a, b| b.score.total_cmp(&a.score));
            paths.truncate(8);
            for end in (start + 1..=(start + 7).min(key.len())).rev() {
                let piece = &key[start..end];
                let options = data
                    .tokens
                    .get(piece)
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                if start > 0 && piece.len() >= 2 {
                    if let Some(rows) = lex.lookup_hot(piece) {
                        for row in rows.iter().take(6) {
                            if !options.contains(&row.phrase.as_str())
                                && row.phrase.chars().count() == piece.len()
                            {
                                // Only observed transitions can use a non-grammar lexicon entry.
                                let word = row.phrase.as_str();
                                for path in &paths {
                                    if path.count == 0
                                        || self.user_lexicon.context_signal(&path.last, word).freq
                                            < 2
                                    {
                                        continue;
                                    }
                                    if !self.user_lexicon.phrase_is_blocked(word) {
                                        beam[end].push(PathScore {
                                            text: format!("{}{word}", path.text),
                                            last: word.into(),
                                            score: path.score + 2.0,
                                            count: path.count + 1,
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
                for &word in options {
                    if self.user_lexicon.phrase_is_blocked(word) {
                        continue;
                    }
                    for path in &paths {
                        work += 1;
                        if work > 1800 {
                            return Vec::new();
                        }
                        let learned = self.user_lexicon.context_signal(&path.last, word).freq;
                        let grammatical = if start == 0 {
                            data.starts.contains(word)
                        } else {
                            data.edges
                                .get(path.last.as_str())
                                .is_some_and(|set| set.contains(word))
                        };
                        if !grammatical && learned < 2 {
                            continue;
                        }
                        if end == key.len() && !data.ends.contains(word) && learned < 2 {
                            continue;
                        }
                        // A longer matching word avoids an extra split penalty.
                        let gain = 1.5 * piece.len() as f64 - 0.75
                            + (learned as f64 + 1.0).ln().min(2.0)
                            + (lex.phrase_frequency(word) as f64 / 10000.0) * 0.12;
                        beam[end].push(PathScore {
                            text: format!("{}{word}", path.text),
                            last: word.to_owned(),
                            score: path.score + gain,
                            count: path.count + 1,
                        });
                    }
                }
            }
        }
        let mut result = beam.pop().unwrap_or_default();
        result.retain(|p| p.count >= 2 && !self.user_lexicon.phrase_is_blocked(&p.text));
        result.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.text.cmp(&b.text))
        });
        result.dedup_by(|a, b| a.text == b.text);
        result.truncate(3);
        result
    }

    fn abbreviation_repairs(&self, key: &str, offers: &mut Vec<Offer>) {
        let prefs = self.correction_settings();
        if !prefs.enabled || !(3..=16).contains(&key.len()) {
            return;
        }
        let Some(lex) = self.phrase_lexicon.as_ref() else {
            return;
        };
        let mut edits = transposed_or_extra(key);
        if key.len() >= 4 && prefs.level != CorrectionLevel::Light {
            for i in 0..key.len() {
                let mut removed = key.to_owned();
                removed.remove(i);
                if !edits.contains(&removed) {
                    edits.push(removed);
                }
            }
        }
        // One missing initial. Use the small hot list instead of a 26-way
        // expansion at every position. Repeated-letter keys are de-duplicated.
        if (4..=7).contains(&key.len()) && prefs.level != CorrectionLevel::Light {
            for target in index().short.keys() {
                if target.len() != key.len() + 1 {
                    continue;
                }
                let i = target
                    .bytes()
                    .zip(key.bytes())
                    .take_while(|(a, b)| a == b)
                    .count();
                if target[i + 1..] == key[i..] {
                    edits.push(target.to_string());
                }
            }
        }
        let mut repairs = Vec::new();
        for target in edits {
            if lookup_request_superseded(self.active_lookup_id) {
                return;
            }
            if target.len() < 3 {
                continue;
            }
            let Some(phrases) = index().short.get(&target) else {
                continue;
            };
            for &text in phrases.iter().take(3) {
                if lex.phrase_frequency(text) == 0 || self.user_lexicon.phrase_is_blocked(text) {
                    continue;
                }
                let merit = everyday_prior(text, lex.phrase_layer(text))
                    + (lex.phrase_frequency(text) as f64 / 10000.0) * 0.3;
                repairs.push((merit, text, target.clone()));
            }
        }
        if repairs.is_empty() && key.len() >= 6 && prefs.level != CorrectionLevel::Light {
            let mut targets = transposed_or_extra(key);
            // Correct only one explicitly modelled token, keeping both
            // surrounding boundaries unchanged. Bound work for long noise.
            if prefs.level != CorrectionLevel::Light {
                let mut replacements = Vec::new();
                for &piece in index()
                    .tokens
                    .keys()
                    .filter(|k| k.len() >= 3 && k.len() < key.len())
                {
                    for i in 0..=key.len() - piece.len() {
                        if key[i..i + piece.len()]
                            .bytes()
                            .zip(piece.bytes())
                            .filter(|(a, b)| a != b)
                            .count()
                            == 1
                        {
                            let mut target = key.to_owned();
                            target.replace_range(i..i + piece.len(), piece);
                            replacements.push(target);
                        }
                    }
                }
                replacements.sort();
                targets.extend(replacements.into_iter().take(4));
            }
            for target in targets.into_iter().take(20) {
                if let Some(path) = self.sentence_paths(&target).into_iter().next() {
                    offers.push(Offer {
                        text: path.text,
                        score: 5.0,
                        meta: CandidateMeta::legacy(format!("纠错\tcorrected_reading={target}")),
                    });
                    break;
                }
            }
        }
        repairs.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(b.1)));
        for (i, (_, text, target)) in repairs.into_iter().take(2).enumerate() {
            offers.push(Offer {
                text: text.into(),
                score: 6.0 - i as f64,
                meta: CandidateMeta::legacy(format!("纠错\tcorrected_reading={target}")),
            });
        }
    }

    pub(super) fn shape_conversation(
        &self,
        raw: &str,
        key: &str,
        intent: Option<(InputIntent, usize)>,
        ranked: &mut Vec<RankedCandidate>,
    ) {
        if raw != key
            || !(2..=24).contains(&key.len())
            || !key.bytes().all(|c| c.is_ascii_lowercase())
            || self.mode_flags & MODE_DOUBLE_PINYIN != 0
            || (!self.jianpin_enabled() && !self.mixed_pinyin_enabled())
            || self.is_effective_direct_input_shortcut(raw)
            || lookup_request_superseded(self.active_lookup_id)
            || ranked.first().is_some_and(|row| {
                matches!(
                    row.meta.source,
                    CandidateSource::English | CandidateSource::Shortcut | CandidateSource::UMode
                )
            })
        {
            return;
        }
        let Some(lex) = self.phrase_lexicon.as_ref() else {
            return;
        };
        let single = self.syllables.contains(key);
        let direct = self.direct_words(raw, key);
        // A spelling such as "sh" can be one initial or two consecutive
        // initials. Keep paths that consume every key as an initial.
        let initials_only = key.len() >= 5 && key.bytes().all(|c| !b"aeiouv".contains(&c));
        if direct.iter().any(|w| w.quality == 3)
            || (!initials_only && intent.is_some_and(|(kind, _)| kind == InputIntent::FullPinyin))
        {
            return;
        }
        let size = candidate_prefs::get_effective_candidate_page_size().clamp(3, TSF_PAGE_SIZE);
        let mut offers = Vec::new();
        let mut exact_count = 0;
        if single && self.mixed_pinyin_enabled() && key.len() >= 3 {
            if let Some(rows) = lex.lookup_mixed_hot(key) {
                if let Some(row) = rows.iter().find(|r| {
                    r.freq >= 8000
                        && r.phrase.chars().count() == 2
                        && !self.user_lexicon.phrase_is_blocked(&r.phrase)
                }) {
                    offers.push(Offer {
                        text: row.phrase.clone(),
                        score: 7.0,
                        meta: CandidateMeta::legacy(MIXED_HIGH_CANDIDATE_META),
                    });
                }
            }
        }
        for word in direct.iter() {
            let phrase = &word.entry.phrase;
            let layer = lex.phrase_layer(phrase);
            if matches!(layer, LexiconLayer::Ext | LexiconLayer::Large) && word.entry.freq < 8000 {
                continue;
            }
            if word.entry.freq < 2500 && word.score < 9.0 {
                continue;
            }
            let mixed = word.meta == MIXED_HIGH_CANDIDATE_META;
            let strength = if mixed && key.len() > phrase_char_count(phrase) {
                0.35
            } else {
                0.0
            };
            offers.push(Offer {
                text: phrase.clone(),
                score: word.score + strength,
                meta: CandidateMeta::legacy(word.meta).with_source_layer(layer),
            });
            exact_count += 1;
            if exact_count >= size {
                break;
            }
        }
        // A duplicated boundary key in a mixed spelling (e.g. xian + g)
        // is a correction, never an alternative exact reading.
        let prefs = self.correction_settings();
        if self.mixed_pinyin_enabled()
            && !single
            && key.len() >= 6
            && exact_count == 0
            && prefs.enabled
            && prefs.level != CorrectionLevel::Light
        {
            for (i, pair) in key.as_bytes().windows(2).enumerate() {
                if pair[0] != pair[1] {
                    continue;
                }
                let mut fixed = key.to_owned();
                fixed.remove(i);
                if let Some(rows) = lex.lookup_mixed_hot(&fixed) {
                    if let Some(entry) = rows.iter().find(|row| {
                        row.freq >= 8000
                            && row.phrase.chars().count() >= 3
                            && !self.user_lexicon.phrase_is_blocked(&row.phrase)
                    }) {
                        offers.push(Offer {
                            text: entry.phrase.clone(),
                            score: 6.0,
                            meta: CandidateMeta::legacy(format!("纠错\tcorrected_reading={fixed}")),
                        });
                        break;
                    }
                }
            }
        }
        let initial_shape = key.bytes().all(|b| !b"iuv".contains(&b))
            && !key
                .as_bytes()
                .windows(2)
                .any(|pair| pair.iter().all(|c| b"aeo".contains(c)));
        if self.mixed_pinyin_enabled() && key.len() >= 3 && !single && exact_count < size {
            if let Some(words) = index().by_initial.get(&key.as_bytes()[0]) {
                for word in words {
                    if word.initials.len() >= key.len() || lex.phrase_frequency(word.phrase) == 0 {
                        continue;
                    }
                    if let Some(exact) = mixed_match(key, &word.syllables) {
                        if self.user_lexicon.phrase_is_blocked(word.phrase) {
                            continue;
                        }
                        if exact {
                            exact_count += 1;
                        }
                        let weight = everyday_prior(word.phrase, lex.phrase_layer(word.phrase));
                        offers.push(Offer {
                            text: word.phrase.into(),
                            score: if exact {
                                9.0 + weight
                            } else {
                                6.5 + weight * 0.3
                            },
                            meta: CandidateMeta::legacy(if exact {
                                MIXED_HIGH_CANDIDATE_META
                            } else {
                                "混拼"
                            }),
                        });
                    }
                }
            }
        }
        // Long, fully spelled phrases can lose an entire short syllable.
        // Require an exact concatenation of the remaining syllables and
        // never displace a valid word or an explicit split.
        if key.len() >= 8
            && exact_count == 0
            && !single
            && self.mixed_pinyin_enabled()
            && !initial_shape
            && self.correction_settings().enabled
            && self.correction_settings().level != CorrectionLevel::Light
        {
            if let Some(words) = index().by_initial.get(&key.as_bytes()[0]) {
                for word in words.iter().filter(|w| w.syllables.len() >= 4) {
                    if lex.phrase_frequency(word.phrase) < 8000
                        || self.user_lexicon.phrase_is_blocked(word.phrase)
                    {
                        continue;
                    }
                    let full = word.syllables.concat();
                    if full.len() <= key.len() || full.len() > key.len() + 3 {
                        continue;
                    }
                    let mut offset = 0;
                    for syllable in &word.syllables {
                        let after = offset + syllable.len();
                        if offset > 0
                            && after < full.len()
                            && full.len() == key.len() + syllable.len()
                            && key.starts_with(&full[..offset])
                            && key[offset..] == full[after..]
                        {
                            offers.push(Offer {
                                text: word.phrase.into(),
                                score: 5.5,
                                meta: CandidateMeta::legacy(format!(
                                    "纠错\tcorrected_reading={full}"
                                )),
                            });
                            break;
                        }
                        offset = after;
                    }
                }
            }
        }
        if self.jianpin_enabled() && !single && initial_shape && key.len() >= 3 {
            let mut sentence = false;
            if key.len() >= 4 && (initials_only || exact_count < size) {
                for (i, path) in self.sentence_paths(key).into_iter().enumerate() {
                    offers.push(Offer {
                        text: path.text,
                        // Do not let a compressed spelling displace an attested
                        // full sentence, an exact abbreviation or personal choices.
                        score: if initials_only
                            && i == 0
                            && !direct
                                .iter()
                                .any(|w| w.meta == ABBREV_CANDIDATE_META || w.score > 12.0)
                        {
                            12.0
                        } else {
                            8.5 - i as f64 * 0.2
                        },
                        meta: CandidateMeta::legacy("简拼组句"),
                    });
                    sentence = true;
                }
            }
            if (exact_count == 0 || (key.len() == 3 && exact_count < 3))
                && !sentence
                && key.len() >= 3
            {
                self.abbreviation_repairs(key, &mut offers);
            }
            if key.len() >= 5
                && exact_count == 0
                && !lookup_request_superseded(self.active_lookup_id)
            {
                // Commit only this prefix, then perform a normal lookup on
                // the untouched suffix. Never infer a cut from a full spelling.
                for end in (2..=7.min(key.len() - 2)).rev() {
                    let prefix = &key[..end];
                    let suffix = &key[end..];
                    let Some(entries) = lex.lookup_hot(prefix) else {
                        continue;
                    };
                    if lex.lookup_hot(suffix).is_none()
                        && !index().tokens.contains_key(suffix)
                        && self.sentence_paths(suffix).is_empty()
                    {
                        continue;
                    }
                    if let Some(entry) = entries.iter().find(|e| {
                        e.freq >= 5000
                            && e.phrase.chars().count() == end
                            && e.phrase.encode_utf16().count() == end
                            && !self.user_lexicon.phrase_is_blocked(&e.phrase)
                    }) {
                        offers.push(Offer {
                            text: entry.phrase.clone(),
                            score: 4.0,
                            meta: CandidateMeta::legacy("简拼\t续选"),
                        });
                        break;
                    }
                }
            }
        }
        if offers.is_empty() || lookup_request_superseded(self.active_lookup_id) {
            return;
        }
        offers.sort_by(|a, b| b.score.total_cmp(&a.score));
        let traditional = self.mode_flags & MODE_TRADITIONAL_OUTPUT != 0;
        let mut seen = HashSet::new();
        let mut insert_at = if single { 2.min(ranked.len()) } else { 0 };
        let mut placed = 0;
        for offer in offers {
            if !prefs.allow_first && offer.meta.source == CandidateSource::Correction {
                if ranked.is_empty() {
                    continue;
                }
                insert_at = insert_at.max(1);
            }
            if placed >= size || insert_at >= size {
                break;
            }
            let text = if traditional {
                crate::traditional::to_traditional(&offer.text)
            } else {
                offer.text
            };
            if !seen.insert(text.clone()) || self.user_lexicon.phrase_is_blocked(&text) {
                continue;
            }
            let fixed = |row: &RankedCandidate| {
                candidate_has_user_priority(row)
                    || matches!(
                        row.meta.source,
                        CandidateSource::Shortcut
                            | CandidateSource::Direct
                            | CandidateSource::DateTime
                            | CandidateSource::UMode
                    )
            };
            while insert_at < ranked.len() && fixed(&ranked[insert_at]) {
                insert_at += 1;
            }
            if insert_at >= size {
                break;
            }
            let existing = ranked.iter().position(|row| row.phrase == text);
            if existing.is_some_and(|pos| pos < insert_at || fixed(&ranked[pos])) {
                continue;
            }
            let pos = if let Some(pos) = existing {
                if offer
                    .meta
                    .display_text()
                    .is_some_and(|s| s.contains("续选"))
                    || offer.meta.source == CandidateSource::Correction
                    || ranked[pos].meta.source == CandidateSource::Correction
                {
                    ranked[pos].meta = offer.meta;
                }
                pos
            } else {
                ranked.push(RankedCandidate {
                    phrase: text,
                    score: offer.score,
                    meta: offer.meta,
                });
                ranked.len() - 1
            };
            // Move through ordinary positions only, leaving date shortcuts,
            // pinned slots and deliberately learned readings at their indexes.
            let mut cursor = pos;
            for earlier in (insert_at..pos).rev() {
                if !fixed(&ranked[earlier]) {
                    ranked.swap(cursor, earlier);
                    cursor = earlier;
                }
            }
            insert_at += 1;
            placed += 1;
        }
    }
}
