//! Shared keyboard definitions, settings preview and decoder. Only legal
//! syllables enter the table, so keys such as x (ia / ua) need no heuristic.
use std::collections::BTreeMap;

pub const SCHEMES: &[(&str, &str)] = &[
    ("xiaohe", "小鹤双拼"),
    ("ziranma", "自然码"),
    ("microsoft", "微软双拼"),
    ("sogou", "搜狗双拼"),
    ("abc", "智能 ABC"),
    ("jiajia", "拼音加加"),
    ("ziguang", "紫光双拼"),
    ("gb2017", "国标双拼"),
    ("builtin", "开心双拼（原方案）"),
    ("custom", "自定义"),
];
pub const ROWS: [&str; 3] = ["qwertyuiop", "asdfghjkl;", "zxcvbnm"];
const PARTS: &str = "zh ch sh ai an ang ao ei en eng er ia ian iang iao ie in ing iong iu ong ou ua uai uan uang ue ui un uo ve v";
const SYLLABLES: &str = include_str!("../../../pinyin-ime/data/syllables.txt");

pub fn template(id: &str) -> String {
    // Keys follow PARTS. Keep the leading zero-initial rule separate.
    let (zero, keys) = match id {
        "ziranma" => (
            "repeat",
            "v i u l j h k z f g r w m d c x n y s q s b w y r d t v p o t v",
        ),
        "microsoft" => (
            "o",
            "v i u l j h k z f g r w m d c x n ; s q s b w y r d t v p o v y",
        ),
        "sogou" => (
            "o",
            "v i u l j h k z f g r w m d c x n ; s q s b w y r d t v p o t y",
        ),
        "abc" => (
            "o",
            "a e v l j h k q f g r d w t z x c y s r s b d c p t m m n o m v",
        ),
        "jiajia" => (
            "o",
            "v u i s f g d w r t q b j h k m l q y n y p b x c h x v z o x v",
        ),
        "ziguang" => (
            "o",
            "u a i p r s q k w t j x f g b d y ; h j h z x y l g n n m o n v",
        ),
        "gb2017" => (
            "a",
            "v i u k f g c b r h l q d n m t l j s y s p q y w n x v z o x v",
        ),
        _ => (
            if id == "builtin" { "o" } else { "repeat" },
            "v i u d j h c w f g r x m l n p b k s q s z x k r l t v y o t v",
        ),
    };
    let mut result = format!("zero={zero}");
    for (part, key) in PARTS.split_whitespace().zip(keys.split_whitespace()) {
        result.push_str(&format!(" {part}={key}"));
    }
    result
}

#[derive(Clone, Debug)]
pub struct Layout {
    pub name: &'static str,
    pub zero: char,
    pub parts: BTreeMap<String, char>,
    codes: Vec<Option<&'static str>>,
    reverse: BTreeMap<&'static str, String>,
}
fn index(key: u8) -> Option<usize> {
    match key {
        b'a'..=b'z' => Some((key - b'a') as usize),
        b';' => Some(26),
        _ => None,
    }
}

impl Layout {
    pub fn new(id: &str, custom: &str) -> Result<Self, String> {
        let name = SCHEMES
            .iter()
            .find(|(k, _)| *k == id)
            .ok_or("未知双拼方案")?
            .1;
        let spec = if id == "custom" {
            custom.to_ascii_lowercase()
        } else {
            template(id)
        };
        let mut parts = BTreeMap::new();
        let mut zero = None;
        for pair in spec.split_whitespace() {
            let (part, k) = pair
                .split_once('=')
                .ok_or_else(|| format!("格式错误，检查 {pair}"))?;
            let key = match k {
                "repeat" if part == "zero" => '*',
                _ if k.len() == 1 && index(k.as_bytes()[0]).is_some() => k.as_bytes()[0] as char,
                _ => return Err(format!("{part} 需要一个字母或分号")),
            };
            if part == "zero" && zero.is_none() {
                zero = Some(key);
                continue;
            }
            if !PARTS.split_whitespace().any(|v| v == part)
                || parts.insert(part.to_owned(), key).is_some()
            {
                return Err(format!("未知或重复的音节项 {part}"));
            }
        }
        let zero = zero.ok_or("缺少 zero 零声母规则")?;
        for part in PARTS.split_whitespace() {
            if !parts.contains_key(part) {
                return Err(format!("缺少 {part} 的键位"));
            }
        }
        let mut layout = Self {
            name,
            parts,
            zero,
            codes: vec![None; 27 * 27],
            reverse: BTreeMap::new(),
        };
        for py in SYLLABLES.split_whitespace() {
            if matches!(py, "lue" | "nue" | "lo") {
                continue;
            }
            let n = if py.starts_with(['a', 'e', 'o']) {
                0
            } else if py.as_bytes().get(1) == Some(&b'h') {
                2
            } else {
                1
            };
            let (initial, fin) = py.split_at(n);
            let map = |s: &str| {
                layout
                    .parts
                    .get(s)
                    .copied()
                    .unwrap_or(s.as_bytes()[0] as char)
            };
            let (a, b) = if initial.is_empty() && zero == '*' {
                (
                    py.as_bytes()[0] as char,
                    if py.len() == 2 {
                        py.as_bytes()[1] as char
                    } else {
                        map(fin)
                    },
                )
            } else {
                (
                    if initial.is_empty() {
                        zero
                    } else {
                        map(initial)
                    },
                    map(fin),
                )
            };
            if a == ';' {
                return Err(format!("分号只能作第二键，检查 {py}"));
            }
            let slot = index(a as u8).unwrap() * 27 + index(b as u8).unwrap();
            if let Some(other) = layout.codes[slot] {
                return Err(format!("键位冲突　{a}{b} 同时对应 {other} 和 {py}"));
            }
            layout.codes[slot] = Some(py);
            layout.reverse.insert(py, format!("{a}{b}"));
        }
        if id == "builtin" {
            // The original keyboard used OO for wo. Keep that alias and
            // make the otherwise unused OV available for zero-initial o.
            layout.codes[index(b'o').unwrap() * 27 + index(b'o').unwrap()] = Some("wo");
            layout.reverse.insert("o", "ov".to_owned());
            layout.alias("ov", "o");
            for (key, py) in [
                ("ot", "yue"),
                ("oq", "you"),
                ("oy", "wen"),
                ("ox", "ya"),
                ("ol", "yang"),
                ("om", "yan"),
                ("on", "yao"),
                ("op", "ye"),
                ("ok", "ying"),
                ("ob", "yin"),
                ("os", "yong"),
            ] {
                layout.alias(key, py);
            }
        }
        if id == "microsoft" {
            for (key, py) in [
                ("lt", "lve"),
                ("nt", "nve"),
                ("jv", "jue"),
                ("qv", "que"),
                ("xv", "xue"),
                ("yv", "yue"),
            ] {
                layout.alias(key, py);
            }
        }
        Ok(layout)
    }
    fn alias(&mut self, code: &str, py: &'static str) {
        let b = code.as_bytes();
        self.codes[index(b[0]).unwrap() * 27 + index(b[1]).unwrap()].get_or_insert(py);
    }
    pub fn pair(&self, a: u8, b: u8) -> Option<&'static str> {
        self.codes[index(a)? * 27 + index(b)?]
    }
    pub fn encode(&self, py: &str) -> Option<&str> {
        self.reverse
            .get(match py {
                "lue" => "lve",
                "nue" => "nve",
                s => s,
            })
            .map(String::as_str)
    }
    pub fn initial(&self, key: char) -> Option<String> {
        for s in ["zh", "ch", "sh"] {
            if self.parts[s] == key {
                return Some(s.to_string());
            }
        }
        if "bpmfdtnlgkhjqxrzcswy".contains(key) || (self.zero == '*' && "aoe".contains(key)) {
            Some(key.to_string())
        } else {
            None
        }
    }
    pub fn key_labels(&self, key: char) -> (String, String) {
        let mut initials = self.initial(key).unwrap_or_default();
        if key == self.zero || (self.zero == '*' && "aoe".contains(key)) {
            initials = "零".into();
        }
        let mut finals = Vec::new();
        if "aioue".contains(key) {
            finals.push(key.to_string());
        }
        for (part, &k) in &self.parts {
            if k != key
                || matches!(part.as_str(), "zh" | "ch" | "sh")
                || (part == "ve" && self.parts["ue"] == key)
            {
                continue;
            }
            finals.push(part.replace('v', "ü"));
        }
        (initials, finals.join(" "))
    }
    pub fn split(&self, raw: &str) -> Option<(Vec<String>, Option<String>)> {
        let mut syllables = Vec::new();
        let mut first = None;
        for c in raw.bytes() {
            if c == b'\'' || c.is_ascii_whitespace() {
                if first.is_some() {
                    return None;
                }
                continue;
            }
            let c = c.to_ascii_lowercase();
            index(c)?;
            if let Some(a) = first.take() {
                syllables.push(self.pair(a, c)?.to_owned());
            } else if c == b';' {
                return None;
            } else {
                first = Some(c);
            }
        }
        let tail = match first {
            Some(a) => Some(self.initial(a as char)?),
            None => None,
        };
        (!syllables.is_empty() || tail.is_some()).then_some((syllables, tail))
    }
}
pub fn builtin() -> &'static Layout {
    static TABLE: std::sync::OnceLock<Layout> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| Layout::new("builtin", "").expect("built-in double pinyin keyboard"))
}
