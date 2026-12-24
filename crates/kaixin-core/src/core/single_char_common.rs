use crate::dict::{is_project_primary_reading, pinyin_plain_options};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const SINGLE_CHAR_COMMON_FILE: &str = "single_char_common_8105.txt";
const READING_PRIORITIES: &str =
    include_str!("../../../../data_sources/kaixin/single_char_reading_priorities.tsv");

/// Authoritative frequency order for common single-character candidates.
///
/// This index intentionally stays separate from `AbbrevLexicon`: the general
/// lexicon keeps only a bounded head per key and merges duplicate weights from
/// pronunciation aliases. Both behaviours are useful for phrases, but they
/// must not rewrite the frequency order of the dedicated 8,105-character list.
#[derive(Clone, Debug, Default)]
pub(super) struct SingleCharCommonIndex {
    by_pinyin: HashMap<String, Vec<char>>,
    by_initial: HashMap<char, Vec<char>>,
    indexed_chars: HashSet<char>,
    character_count: usize,
}

impl SingleCharCommonIndex {
    pub(super) fn bundled() -> Self {
        Self::from_text(
            include_str!("../../../../lexicon/zh/single_char_common_8105.txt"),
            None,
        )
        .expect("bundled common-character list must be valid")
    }

    pub(super) fn from_lexicon_dir(dir: &Path) -> io::Result<Self> {
        let candidates = [
            dir.join("zh").join(SINGLE_CHAR_COMMON_FILE),
            dir.join("base").join(SINGLE_CHAR_COMMON_FILE),
            dir.join(SINGLE_CHAR_COMMON_FILE),
        ];
        let path = candidates
            .into_iter()
            .find(|path| path.is_file())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("missing {SINGLE_CHAR_COMMON_FILE} under {}", dir.display()),
                )
            })?;
        let text = fs::read_to_string(&path)?;
        Self::from_text(&text, Some(path))
    }

    fn from_text(text: &str, path: Option<PathBuf>) -> io::Result<Self> {
        let mut out = Self::default();
        let mut seen = HashSet::new();
        let reading_priorities = READING_PRIORITIES
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(|line| {
                let (character, reading_and_weight) =
                    line.split_once('\t').expect("character field");
                let (reading, weight) = reading_and_weight.split_once('\t').expect("reading field");
                let character = character.chars().next().expect("nonempty character");
                let weight = weight.parse::<u64>().expect("numeric reading priority");
                ((character, reading), weight)
            })
            .collect::<HashMap<_, _>>();
        let mut primary_by_pinyin: HashMap<String, Vec<(char, u64)>> = HashMap::new();
        let mut secondary_by_pinyin: HashMap<String, Vec<char>> = HashMap::new();
        let mut secondary_by_initial: HashMap<char, Vec<char>> = HashMap::new();
        let mut previous_weight = None;
        for (line_index, raw) in text.lines().enumerate() {
            let line = raw.trim_start_matches('\u{feff}').trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((phrase, weight)) = line.split_once('\t') else {
                return Err(invalid_row(
                    &path,
                    line_index,
                    "expected character<TAB>weight",
                ));
            };
            let mut chars = phrase.trim().chars();
            let Some(ch) = chars.next() else {
                return Err(invalid_row(&path, line_index, "missing character"));
            };
            if chars.next().is_some() {
                return Err(invalid_row(&path, line_index, "entry is not one character"));
            }
            let weight = weight
                .trim()
                .parse::<u64>()
                .map_err(|_| invalid_row(&path, line_index, "weight is not an unsigned integer"))?;
            if previous_weight.is_some_and(|previous| previous <= weight) {
                return Err(invalid_row(
                    &path,
                    line_index,
                    "weights must be strictly descending",
                ));
            }
            previous_weight = Some(weight);
            if !seen.insert(ch) {
                return Err(invalid_row(&path, line_index, "duplicate character"));
            }
            out.indexed_chars.insert(ch);
            out.character_count += 1;

            let readings = pinyin_plain_options(ch);
            if readings.is_empty() {
                return Err(invalid_row(&path, line_index, "character has no pinyin"));
            }
            let primary = readings.first().cloned();
            for key in readings {
                if key.is_empty() {
                    continue;
                }
                let is_primary =
                    primary.as_ref() == Some(&key) || is_project_primary_reading(ch, &key);
                let priority = reading_priorities.get(&(ch, key.as_str()));
                if is_primary || priority.is_some() {
                    primary_by_pinyin
                        .entry(key.clone())
                        .or_default()
                        .push((ch, priority.copied().unwrap_or(weight)));
                } else {
                    push_unique(secondary_by_pinyin.entry(key.clone()).or_default(), ch);
                }
                if let Some(initial) = key.chars().next().filter(char::is_ascii_alphabetic) {
                    let by_initial = if is_primary {
                        &mut out.by_initial
                    } else {
                        &mut secondary_by_initial
                    };
                    push_unique(by_initial.entry(initial).or_default(), ch);
                }
            }
        }
        for (key, mut chars) in primary_by_pinyin {
            chars.sort_by_key(|&(_, score)| Reverse(score));
            out.by_pinyin
                .insert(key, chars.into_iter().map(|(ch, _)| ch).collect());
        }
        // Global character frequency is not a frequency for each pronunciation.
        // Keep every secondary reading reachable, but place it after characters
        // whose primary reading matches the input.
        for (key, chars) in secondary_by_pinyin {
            let ordered = out.by_pinyin.entry(key).or_default();
            for ch in chars {
                push_unique(ordered, ch);
            }
        }
        for (initial, chars) in secondary_by_initial {
            let ordered = out.by_initial.entry(initial).or_default();
            for ch in chars {
                push_unique(ordered, ch);
            }
        }
        if out.character_count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "{} contains no single-character entries",
                    path.as_deref()
                        .map(Path::display)
                        .map(|display| display.to_string())
                        .unwrap_or_else(|| SINGLE_CHAR_COMMON_FILE.to_string())
                ),
            ));
        }
        Ok(out)
    }

    /// Preserve the curated common-character order, then append every
    /// character from the compiled supported-character dictionary. This makes
    /// uncommon characters reachable without letting Unicode order disturb
    /// the visible common head.
    pub(super) fn extend_supported(&mut self, dict: &HashMap<String, Vec<char>>) {
        let mut keys = dict.keys().collect::<Vec<_>>();
        keys.sort_unstable();
        for key in keys {
            let Some(chars) = dict.get(key) else {
                continue;
            };
            let values = self.by_pinyin.entry((*key).clone()).or_default();
            let mut seen_for_key = values.iter().copied().collect::<HashSet<_>>();
            for &ch in chars {
                if seen_for_key.insert(ch) {
                    values.push(ch);
                }
                self.indexed_chars.insert(ch);
            }
        }

        self.character_count = self.indexed_chars.len();
    }

    pub(super) fn pinyin_order(&self, key: &str) -> &[char] {
        self.by_pinyin.get(key).map(Vec::as_slice).unwrap_or(&[])
    }

    pub(super) fn initial_order(&self, initial: char) -> &[char] {
        self.by_initial
            .get(&initial.to_ascii_lowercase())
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

fn push_unique(values: &mut Vec<char>, ch: char) {
    if !values.contains(&ch) {
        values.push(ch);
    }
}

fn invalid_row(path: &Option<PathBuf>, line_index: usize, reason: &str) -> io::Error {
    let source = path
        .as_deref()
        .map(Path::display)
        .map(|display| display.to_string())
        .unwrap_or_else(|| SINGLE_CHAR_COMMON_FILE.to_string());
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("{source}:{}: {reason}", line_index + 1),
    )
}

#[cfg(test)]
mod tests {
    use super::SingleCharCommonIndex;

    #[test]
    fn excludes_historical_neng_xiong_reading() {
        let index = SingleCharCommonIndex::from_text("能\t2\n熊\t1\n", None)
            .expect("single-character index");
        assert_eq!(index.pinyin_order("neng"), &['能']);
        assert_eq!(index.pinyin_order("xiong"), &['熊']);
    }

    #[test]
    fn secondary_readings_follow_primary_readings_without_losing_recall() {
        let index = SingleCharCommonIndex::from_text("能\t5\n乃\t4\n奶\t3\n说\t2\n月\t1\n", None)
            .expect("single-character index");
        assert_eq!(index.pinyin_order("nai"), &['乃', '奶', '能']);
        assert_eq!(index.pinyin_order("yue"), &['月', '说']);
        assert_eq!(index.initial_order('y'), &['月', '说']);
        assert_eq!(index.pinyin_order("neng"), &['能']);
    }

    #[test]
    fn alternate_reading_follows_primary_reading() {
        let index = SingleCharCommonIndex::from_text("大\t2\n带\t1\n", None)
            .expect("single-character index");
        assert_eq!(index.pinyin_order("dai"), &['带', '大']);
        let index = SingleCharCommonIndex::from_text("会\t2\n快\t1\n", None)
            .expect("single-character index");
        assert_eq!(index.pinyin_order("kuai"), &['快', '会']);
    }

    #[test]
    fn spoken_readings_compete_without_displacing_common_homophones() {
        let index = SingleCharCommonIndex::bundled();
        let jiao = index.pinyin_order("jiao");
        assert!(jiao.iter().take(10).any(|&ch| ch == '嚼'));
        assert!(
            jiao.iter().position(|&ch| ch == '叫').unwrap()
                < jiao.iter().position(|&ch| ch == '嚼').unwrap()
        );
        assert!(index.pinyin_order("jue").contains(&'嚼'));
        for (key, ch) in [
            ("bao", '剥'),
            ("hang", '行'),
            ("cheng", '盛'),
            ("huan", '还'),
        ] {
            assert!(
                index.pinyin_order(key).iter().take(15).any(|&c| c == ch),
                "{key} {ch}"
            );
        }
    }

    #[test]
    fn en_prefers_colloquial_interjection() {
        let index = SingleCharCommonIndex::bundled();
        let en = index.pinyin_order("en");
        assert!(en.contains(&'恩'));
        assert_eq!(en.first(), Some(&'嗯'));
    }
}
