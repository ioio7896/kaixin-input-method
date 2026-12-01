//! Scalar settings shared by the engine, settings editor and native TIP.

pub fn page_size(value: &str) -> usize {
    value
        .trim()
        .parse::<u64>()
        .map_or(9, |n| n.clamp(3, 9) as usize)
}

pub fn horizontal(value: &str) -> bool {
    let value = value.trim();
    !["0", "false", "no", "off"]
        .iter()
        .any(|token| value.eq_ignore_ascii_case(token))
}
