use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::{ffi_guard, path_from_utf16, slice_from_raw};

pub const CLR_INVALID: u32 = 0xFFFF_FFFF;
const MAX_SKIN_FILE_BYTES: u64 = 2 * 1024 * 1024;
const FONT_FILE_MAX_UNITS: usize = 128;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KxSkinData {
    // Colors (RGB packed as Windows COLORREF 0x00BBGGRR, or 0xFFFFFFFFu when unset)
    pub window_bg: u32,
    pub window_bg_to: u32,
    pub header_bg: u32,
    pub header_bg_to: u32,
    pub border: u32,
    pub divider: u32,
    pub text: u32,
    pub muted_text: u32,
    pub badge_bg: u32,
    pub badge_border: u32,
    pub badge_text: u32,
    pub hover_bg: u32,
    pub hover_text: u32,
    pub hover_border: u32,
    pub item_bg: u32,
    pub item_border: u32,
    pub selected_bg: u32,
    pub selected_border: u32,
    pub pressed_bg: u32,
    pub pressed_border: u32,
    pub selected_text: u32,
    pub selected_muted_text: u32,
    pub chip_bg: u32,
    pub chip_border: u32,
    pub chip_text: u32,
    pub chip_active_bg: u32,
    pub chip_active_border: u32,
    pub chip_active_text: u32,
    pub selected_outline: u32,

    // High-level style overrides
    pub material: i32,
    pub layout: i32,
    pub font_size: i32,

    // Selection accent / opacity / shadow / animation
    pub selected_accent_width: i32,
    pub selected_ring_opacity: f32,
    pub has_selected_ring_opacity: u8,
    pub selected_indicator: i8,
    pub border_opacity: f32,
    pub has_border_opacity: u8,
    pub divider_opacity: f32,
    pub has_divider_opacity: u8,
    pub shadow_opacity: f32,
    pub has_shadow_opacity: u8,
    pub shadow_size: i32,
    pub shadow_enabled: i8,
    pub animations_enabled: i8,

    pub show_animation_ms: i32,
    pub selection_animation_ms: i32,
    pub hover_animation_ms: i32,
    pub press_animation_ms: i32,
    pub page_animation_ms: i32,

    // Font weights & corner radii
    pub font_weight: i32,
    pub selected_font_weight: i32,
    pub label_font_weight: i32,
    pub chip_font_weight: i32,
    pub corner_radius: i32,
    pub header_corner_radius: i32,
    pub row_corner_radius: i32,
    pub badge_corner_radius: i32,

    // Layout metrics
    pub outer_pad_x: i32,
    pub outer_pad_y: i32,
    pub header_pad_x: i32,
    pub header_pad_y: i32,
    pub header_gap: i32,
    pub item_gap: i32,
    pub item_pad_x: i32,
    pub item_pad_y: i32,
    pub label_width: i32,
    pub label_gap: i32,
    pub comment_gap: i32,
    pub min_width: i32,
    pub preferred_width: i32,
    pub max_width: i32,
    pub min_horizontal_card_width: i32,
    pub max_horizontal_card_width: i32,

    // Optional font_file (UTF-16 units without trailing NUL)
    pub font_file: [u16; FONT_FILE_MAX_UNITS],
    pub font_file_len: u32,
}

impl KxSkinData {
    pub const fn unset() -> Self {
        Self {
            window_bg: CLR_INVALID,
            window_bg_to: CLR_INVALID,
            header_bg: CLR_INVALID,
            header_bg_to: CLR_INVALID,
            border: CLR_INVALID,
            divider: CLR_INVALID,
            text: CLR_INVALID,
            muted_text: CLR_INVALID,
            badge_bg: CLR_INVALID,
            badge_border: CLR_INVALID,
            badge_text: CLR_INVALID,
            hover_bg: CLR_INVALID,
            hover_text: CLR_INVALID,
            hover_border: CLR_INVALID,
            item_bg: CLR_INVALID,
            item_border: CLR_INVALID,
            selected_bg: CLR_INVALID,
            selected_border: CLR_INVALID,
            pressed_bg: CLR_INVALID,
            pressed_border: CLR_INVALID,
            selected_text: CLR_INVALID,
            selected_muted_text: CLR_INVALID,
            chip_bg: CLR_INVALID,
            chip_border: CLR_INVALID,
            chip_text: CLR_INVALID,
            chip_active_bg: CLR_INVALID,
            chip_active_border: CLR_INVALID,
            chip_active_text: CLR_INVALID,
            selected_outline: CLR_INVALID,
            material: -1,
            layout: -1,
            font_size: -1,
            selected_accent_width: -1,
            selected_ring_opacity: -1.0,
            has_selected_ring_opacity: 0,
            selected_indicator: -1,
            border_opacity: 1.0,
            has_border_opacity: 0,
            divider_opacity: 1.0,
            has_divider_opacity: 0,
            shadow_opacity: 0.0,
            has_shadow_opacity: 0,
            shadow_size: -1,
            shadow_enabled: -1,
            animations_enabled: -1,
            show_animation_ms: -1,
            selection_animation_ms: -1,
            hover_animation_ms: -1,
            press_animation_ms: -1,
            page_animation_ms: -1,
            font_weight: -1,
            selected_font_weight: -1,
            label_font_weight: -1,
            chip_font_weight: -1,
            corner_radius: -1,
            header_corner_radius: -1,
            row_corner_radius: -1,
            badge_corner_radius: -1,
            outer_pad_x: -1,
            outer_pad_y: -1,
            header_pad_x: -1,
            header_pad_y: -1,
            header_gap: -1,
            item_gap: -1,
            item_pad_x: -1,
            item_pad_y: -1,
            label_width: -1,
            label_gap: -1,
            comment_gap: -1,
            min_width: -1,
            preferred_width: -1,
            max_width: -1,
            min_horizontal_card_width: -1,
            max_horizontal_card_width: -1,
            font_file: [0; FONT_FILE_MAX_UNITS],
            font_file_len: 0,
        }
    }
}

fn is_ascii_drive_letter(unit: u16) -> bool {
    (b'A' as u16..=b'Z' as u16).contains(&unit) || (b'a' as u16..=b'z' as u16).contains(&unit)
}

fn is_path_sep(unit: u16) -> bool {
    unit == b'\\' as u16 || unit == b'/' as u16
}

/// Validates a local skin path:
/// - rejects empty paths
/// - rejects UNC / network paths (`\\server\...`, `//server/...`, `\\?\UNC\...`) and device paths (`\\.\...`)
/// - allows relative paths, local drive paths (`C:\...`), and extended local drive paths (`\\?\C:\...`)
pub(crate) fn is_allowed_local_skin_path_units(units: &[u16]) -> bool {
    if units.is_empty() {
        return false;
    }

    // Check extended-length prefix `\\?\` (also reject `//?/` if not a local drive).
    if units.len() >= 4
        && is_path_sep(units[0])
        && is_path_sep(units[1])
        && units[2] == b'?' as u16
        && is_path_sep(units[3])
    {
        // Only allow `\\?\C:\...` (rejects `\\?\UNC\...`, `\\?\Volume{...}`, etc.).
        return units.len() >= 7
            && is_ascii_drive_letter(units[4])
            && units[5] == b':' as u16
            && is_path_sep(units[6]);
    }

    // Reject ordinary UNC (`\\server\share`, `//server/share`) and Win32 device paths (`\\.\...`).
    if units.len() >= 2 && is_path_sep(units[0]) && is_path_sep(units[1]) {
        return false;
    }

    // Drive-letter absolute paths (`C:\...` or `C:/...`).
    if units.len() >= 2 && is_ascii_drive_letter(units[0]) && units[1] == b':' as u16 {
        return true;
    }

    // Relative paths are allowed (will be resolved against local roots).
    let path = path_from_utf16(units);
    !path.is_absolute()
}

fn is_allowed_local_skin_path(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let units: Vec<u16> = path.as_os_str().encode_wide().collect();
        is_allowed_local_skin_path_units(&units)
    }
    #[cfg(not(windows))]
    {
        let units: Vec<u16> = path.to_string_lossy().encode_utf16().collect();
        is_allowed_local_skin_path_units(&units)
    }
}

fn resolve_theme_file_inside_dir(dir: &Path) -> Option<PathBuf> {
    for name in ["theme.json", "theme.yaml", "theme.yml"] {
        let candidate = dir.join(name);
        if is_allowed_local_skin_path(&candidate) && candidate.exists() {
            return Some(candidate);
        }
    }
    None
}

enum SkinVal {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
}

impl SkinVal {
    fn as_str_owned(&self) -> String {
        match self {
            Self::Str(s) => s.clone(),
            Self::Int(v) => v.to_string(),
            Self::Float(v) => v.to_string(),
            Self::Bool(b) => if *b { "true" } else { "false" }.to_owned(),
        }
    }

    fn as_i32(&self) -> Option<i32> {
        match self {
            Self::Int(v) => i32::try_from(*v).ok(),
            Self::Float(v) if v.is_finite() && v.fract() == 0.0 => {
                if *v >= i32::MIN as f64 && *v <= i32::MAX as f64 {
                    Some(*v as i32)
                } else {
                    None
                }
            }
            Self::Str(s) => s.trim().parse::<i32>().ok(),
            _ => None,
        }
    }

    fn as_f32(&self) -> Option<f32> {
        let value = match self {
            Self::Float(v) => *v as f32,
            Self::Int(v) => *v as f32,
            Self::Str(s) => s.trim().parse::<f32>().ok()?,
            Self::Bool(_) => return None,
        };
        value.is_finite().then_some(value)
    }

    fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            Self::Int(1) => Some(true),
            Self::Int(0) => Some(false),
            Self::Str(s) => match s.trim().to_ascii_lowercase().as_str() {
                "1" | "true" | "yes" | "on" => Some(true),
                "0" | "false" | "no" | "off" => Some(false),
                _ => None,
            },
            _ => None,
        }
    }
}

fn parse_json_skin(bytes: &[u8]) -> Option<HashMap<String, SkinVal>> {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let serde_json::Value::Object(obj) = value else {
        return None;
    };
    let mut map = HashMap::with_capacity(obj.len());
    for (k, v) in obj {
        let converted = match v {
            serde_json::Value::String(s) => SkinVal::Str(s),
            serde_json::Value::Bool(b) => SkinVal::Bool(b),
            serde_json::Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    SkinVal::Int(i)
                } else if let Some(u) = n.as_u64() {
                    if let Ok(i) = i64::try_from(u) {
                        SkinVal::Int(i)
                    } else {
                        SkinVal::Float(u as f64)
                    }
                } else if let Some(f) = n.as_f64() {
                    SkinVal::Float(f)
                } else {
                    continue;
                }
            }
            _ => continue,
        };
        map.insert(k, converted);
    }
    Some(map)
}

fn parse_yaml_double_quoted(raw: &str) -> Option<String> {
    let mut chars = raw.chars();
    if chars.next() != Some('"') {
        return None;
    }
    let mut out = String::new();
    while let Some(ch) = chars.next() {
        if ch == '"' {
            let remainder = chars.as_str().trim_start_matches([' ', '\t']);
            if remainder.is_empty() || remainder.starts_with('#') {
                return Some(out);
            }
            return None;
        }
        if ch == '\\' {
            let esc = chars.next()?;
            match esc {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                other => out.push(other),
            }
        } else {
            out.push(ch);
        }
    }
    None
}

fn parse_yaml_single_quoted(raw: &str) -> Option<String> {
    let mut chars = raw.chars().peekable();
    if chars.next() != Some('\'') {
        return None;
    }
    let mut out = String::new();
    while let Some(ch) = chars.next() {
        if ch == '\'' {
            if chars.peek() == Some(&'\'') {
                chars.next();
                out.push('\'');
            } else {
                let remainder: String = chars.collect();
                let trimmed = remainder.trim_start_matches([' ', '\t']);
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    return Some(out);
                }
                return None;
            }
        } else {
            out.push(ch);
        }
    }
    None
}

fn looks_like_hex_color_token(token: &str) -> bool {
    let Some(hex) = token.strip_prefix('#') else {
        return false;
    };
    (hex.len() == 6 || hex.len() == 8) && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

fn strip_unquoted_yaml_comment(raw: &str) -> &str {
    // Allow unquoted hex colors like `#202224` at the start of the value while
    // stripping real comments (leading `#` non-color, or `#` preceded by whitespace).
    if raw.starts_with('#') {
        let token = raw.split([' ', '\t']).next().unwrap_or(raw);
        if looks_like_hex_color_token(token) {
            return token;
        }
        return "";
    }

    let bytes = raw.as_bytes();
    for i in 1..bytes.len() {
        if bytes[i] == b'#' && (bytes[i - 1] == b' ' || bytes[i - 1] == b'\t') {
            return raw[..i].trim_end_matches([' ', '\t']);
        }
    }
    raw.trim_end_matches([' ', '\t'])
}

fn parse_yaml_skin(bytes: &[u8]) -> Option<HashMap<String, SkinVal>> {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let text = std::str::from_utf8(bytes).ok()?;
    let mut map = HashMap::new();

    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        // Top-level keys only (must not start with whitespace or comment).
        if line.is_empty()
            || line.starts_with(' ')
            || line.starts_with('\t')
            || line.starts_with('#')
        {
            continue;
        }
        let Some((raw_key, raw_val)) = line.split_once(':') else {
            continue;
        };
        let key = raw_key.trim();
        if key.is_empty() {
            continue;
        }
        let val_trimmed = raw_val
            .trim_start_matches([' ', '\t'])
            .trim_end_matches([' ', '\t']);
        let parsed = if val_trimmed.starts_with('"') {
            match parse_yaml_double_quoted(val_trimmed) {
                Some(s) => s,
                None => continue,
            }
        } else if val_trimmed.starts_with('\'') {
            match parse_yaml_single_quoted(val_trimmed) {
                Some(s) => s,
                None => continue,
            }
        } else {
            strip_unquoted_yaml_comment(val_trimmed).to_owned()
        };
        if !parsed.is_empty() {
            map.insert(key.to_owned(), SkinVal::Str(parsed));
        }
    }

    Some(map)
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn parse_hex_byte(bytes: &[u8], offset: usize) -> Option<u8> {
    let hi = hex_nibble(*bytes.get(offset)?)?;
    let lo = hex_nibble(*bytes.get(offset + 1)?)?;
    Some((hi << 4) | lo)
}

pub(crate) fn parse_color_hex(text: &str) -> u32 {
    let trimmed = text.trim();
    let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
    let bytes = hex.as_bytes();
    if bytes.len() != 6 && bytes.len() != 8 {
        return CLR_INVALID;
    }
    let Some(r) = parse_hex_byte(bytes, 0) else {
        return CLR_INVALID;
    };
    let Some(g) = parse_hex_byte(bytes, 2) else {
        return CLR_INVALID;
    };
    let Some(b) = parse_hex_byte(bytes, 4) else {
        return CLR_INVALID;
    };
    if bytes.len() == 8 && parse_hex_byte(bytes, 6).is_none() {
        return CLR_INVALID;
    }
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

fn apply_color(map: &HashMap<String, SkinVal>, key: &str, out: &mut u32) {
    if let Some(val) = map.get(key) {
        let color = parse_color_hex(&val.as_str_owned());
        if color != CLR_INVALID {
            *out = color;
        }
    }
}

fn apply_int(map: &HashMap<String, SkinVal>, key: &str, out: &mut i32) {
    if let Some(v) = map.get(key).and_then(SkinVal::as_i32) {
        *out = v;
    }
}

fn apply_opacity(map: &HashMap<String, SkinVal>, key: &str, out_val: &mut f32, out_has: &mut u8) {
    if let Some(v) = map.get(key).and_then(SkinVal::as_f32) {
        *out_val = v.clamp(0.0, 1.0);
        *out_has = 1;
    }
}

fn apply_bool(map: &HashMap<String, SkinVal>, key: &str, out: &mut i8) {
    if let Some(b) = map.get(key).and_then(SkinVal::as_bool) {
        *out = i8::from(b);
    }
}

fn apply_animation_ms(map: &HashMap<String, SkinVal>, key: &str, out: &mut i32) {
    if let Some(v) = map.get(key).and_then(SkinVal::as_i32) {
        *out = if v >= 0 { v.clamp(0, 240) } else { -1 };
    }
}

fn apply_clamped_weight(
    map: &HashMap<String, SkinVal>,
    key: &str,
    min: i32,
    max: i32,
    out: &mut i32,
) {
    if let Some(v) = map.get(key).and_then(SkinVal::as_i32) {
        *out = if v >= 0 { v.clamp(min, max) } else { -1 };
    }
}

fn populate_skin(map: &HashMap<String, SkinVal>, skin: &mut KxSkinData) {
    // High-level overrides
    if let Some(val) = map.get("material") {
        let text = val.as_str_owned();
        let lowered = text.trim().to_ascii_lowercase();
        if !lowered.is_empty() {
            skin.material = match lowered.as_str() {
                "solid" => 1,
                "gradient" => 2,
                "mist" | "frosted" | "acrylic" => 3,
                _ => 0,
            };
        }
    }
    if let Some(val) = map.get("layout") {
        let text = val.as_str_owned();
        let lowered = text.trim().to_ascii_lowercase();
        if !lowered.is_empty() {
            skin.layout = match lowered.as_str() {
                "compact" => 1,
                "card" | "cards" => 2,
                _ => 0,
            };
        }
    }
    if let Some(v) = map.get("font_size").and_then(SkinVal::as_i32) {
        if v > 0 {
            skin.font_size = v.clamp(14, 28);
        }
    }
    if let Some(val) = map.get("font_file") {
        let text = val.as_str_owned();
        if !text.is_empty() {
            let mut written = 0usize;
            for ch in text.chars() {
                let mut buf = [0u16; 2];
                let encoded = ch.encode_utf16(&mut buf);
                if written + encoded.len() > FONT_FILE_MAX_UNITS {
                    break;
                }
                for unit in encoded.iter().copied() {
                    skin.font_file[written] = unit;
                    written += 1;
                }
            }
            skin.font_file_len = written as u32;
        }
    }

    // 29 colors
    apply_color(map, "window_bg", &mut skin.window_bg);
    apply_color(map, "window_bg_to", &mut skin.window_bg_to);
    apply_color(map, "header_bg", &mut skin.header_bg);
    apply_color(map, "header_bg_to", &mut skin.header_bg_to);
    apply_color(map, "border", &mut skin.border);
    apply_color(map, "divider", &mut skin.divider);
    apply_color(map, "text", &mut skin.text);
    apply_color(map, "muted_text", &mut skin.muted_text);
    apply_color(map, "badge_bg", &mut skin.badge_bg);
    apply_color(map, "badge_border", &mut skin.badge_border);
    apply_color(map, "badge_text", &mut skin.badge_text);
    apply_color(map, "hover_bg", &mut skin.hover_bg);
    apply_color(map, "hover_text", &mut skin.hover_text);
    apply_color(map, "hover_border", &mut skin.hover_border);
    apply_color(map, "item_bg", &mut skin.item_bg);
    apply_color(map, "item_border", &mut skin.item_border);
    apply_color(map, "selected_bg", &mut skin.selected_bg);
    apply_color(map, "selected_border", &mut skin.selected_border);
    apply_color(map, "pressed_bg", &mut skin.pressed_bg);
    apply_color(map, "pressed_border", &mut skin.pressed_border);
    apply_color(map, "selected_text", &mut skin.selected_text);
    apply_color(map, "selected_muted_text", &mut skin.selected_muted_text);
    apply_color(map, "chip_bg", &mut skin.chip_bg);
    apply_color(map, "chip_border", &mut skin.chip_border);
    apply_color(map, "chip_text", &mut skin.chip_text);
    apply_color(map, "chip_active_bg", &mut skin.chip_active_bg);
    apply_color(map, "chip_active_border", &mut skin.chip_active_border);
    apply_color(map, "chip_active_text", &mut skin.chip_active_text);
    apply_color(map, "selected_outline", &mut skin.selected_outline);

    // Selection accent / opacity / shadow / animation
    if let Some(v) = map.get("selected_accent_width").and_then(SkinVal::as_i32) {
        skin.selected_accent_width = if v >= 0 { v.clamp(0, 8) } else { -1 };
    }
    apply_opacity(
        map,
        "selected_ring_opacity",
        &mut skin.selected_ring_opacity,
        &mut skin.has_selected_ring_opacity,
    );
    if let Some(val) = map.get("selected_indicator") {
        let text = val.as_str_owned();
        match text.trim().to_ascii_lowercase().as_str() {
            "left_bar" => skin.selected_indicator = 0,
            "bottom_bar" => skin.selected_indicator = 1,
            "outline" => skin.selected_indicator = 2,
            "none" => skin.selected_indicator = 3,
            _ => {}
        }
    }
    apply_opacity(
        map,
        "border_opacity",
        &mut skin.border_opacity,
        &mut skin.has_border_opacity,
    );
    apply_opacity(
        map,
        "divider_opacity",
        &mut skin.divider_opacity,
        &mut skin.has_divider_opacity,
    );
    apply_opacity(
        map,
        "shadow_opacity",
        &mut skin.shadow_opacity,
        &mut skin.has_shadow_opacity,
    );
    if let Some(v) = map.get("shadow_size").and_then(SkinVal::as_i32) {
        skin.shadow_size = v.clamp(0, 24);
    }
    apply_bool(map, "shadow_enabled", &mut skin.shadow_enabled);
    apply_bool(map, "animations_enabled", &mut skin.animations_enabled);

    apply_animation_ms(map, "show_animation_ms", &mut skin.show_animation_ms);
    apply_animation_ms(
        map,
        "selection_animation_ms",
        &mut skin.selection_animation_ms,
    );
    apply_animation_ms(map, "hover_animation_ms", &mut skin.hover_animation_ms);
    apply_animation_ms(map, "press_animation_ms", &mut skin.press_animation_ms);
    apply_animation_ms(map, "page_animation_ms", &mut skin.page_animation_ms);

    // Font weights & corner radii
    apply_clamped_weight(map, "font_weight", 300, 700, &mut skin.font_weight);
    apply_clamped_weight(
        map,
        "selected_font_weight",
        400,
        800,
        &mut skin.selected_font_weight,
    );
    apply_clamped_weight(
        map,
        "label_font_weight",
        400,
        800,
        &mut skin.label_font_weight,
    );
    apply_clamped_weight(
        map,
        "chip_font_weight",
        350,
        700,
        &mut skin.chip_font_weight,
    );

    apply_int(map, "corner_radius", &mut skin.corner_radius);
    apply_int(map, "header_corner_radius", &mut skin.header_corner_radius);
    apply_int(map, "row_corner_radius", &mut skin.row_corner_radius);
    apply_int(map, "badge_corner_radius", &mut skin.badge_corner_radius);

    // Layout metrics
    apply_int(map, "outer_pad_x", &mut skin.outer_pad_x);
    apply_int(map, "outer_pad_y", &mut skin.outer_pad_y);
    apply_int(map, "header_pad_x", &mut skin.header_pad_x);
    apply_int(map, "header_pad_y", &mut skin.header_pad_y);
    apply_int(map, "header_gap", &mut skin.header_gap);
    apply_int(map, "item_gap", &mut skin.item_gap);
    apply_int(map, "item_pad_x", &mut skin.item_pad_x);
    apply_int(map, "item_pad_y", &mut skin.item_pad_y);
    apply_int(map, "label_width", &mut skin.label_width);
    apply_int(map, "label_gap", &mut skin.label_gap);
    apply_int(map, "comment_gap", &mut skin.comment_gap);
    apply_int(map, "min_width", &mut skin.min_width);
    apply_int(map, "preferred_width", &mut skin.preferred_width);
    apply_int(map, "max_width", &mut skin.max_width);
    apply_int(
        map,
        "min_horizontal_card_width",
        &mut skin.min_horizontal_card_width,
    );
    apply_int(
        map,
        "max_horizontal_card_width",
        &mut skin.max_horizontal_card_width,
    );
}

fn trim_utf16_ascii_ws(units: &[u16]) -> &[u16] {
    let is_ws = |u: &u16| matches!(*u, 0x20 | 0x09 | 0x0D | 0x0A);
    let start = units.iter().position(|u| !is_ws(u)).unwrap_or(units.len());
    let end = units
        .iter()
        .rposition(|u| !is_ws(u))
        .map_or(start, |idx| idx + 1);
    &units[start..end]
}

fn load_skin_inner(
    skin_spec: &[u16],
    config_dir: &[u16],
    module_dir: &[u16],
    out_skin: &mut KxSkinData,
) -> bool {
    *out_skin = KxSkinData::unset();

    let trimmed_spec = trim_utf16_ascii_ws(skin_spec);
    if trimmed_spec.is_empty() || !is_allowed_local_skin_path_units(trimmed_spec) {
        return false;
    }

    let mut skin_path = path_from_utf16(trimmed_spec);
    if !skin_path.is_absolute() {
        let mut roots: Vec<PathBuf> = Vec::new();
        if !config_dir.is_empty() {
            roots.push(path_from_utf16(config_dir));
        }
        if !module_dir.is_empty() {
            let mut current = path_from_utf16(module_dir);
            for _ in 0..6 {
                if current.as_os_str().is_empty() {
                    break;
                }
                roots.push(current.clone());
                let Some(parent) = current.parent() else {
                    break;
                };
                if parent.as_os_str().is_empty() || parent == current.as_path() {
                    break;
                }
                current = parent.to_path_buf();
            }
        }

        'search: for root in &roots {
            for dir in [root.clone(), root.join("skins")] {
                let candidate = dir.join(&skin_path);
                if !is_allowed_local_skin_path(&candidate) {
                    continue;
                }
                if candidate.exists() {
                    skin_path = candidate;
                    break 'search;
                }
                if candidate.extension().is_none() {
                    if let Some(theme) = resolve_theme_file_inside_dir(&candidate) {
                        skin_path = theme;
                        break 'search;
                    }
                }
            }
        }
    }

    if skin_path.as_os_str().is_empty() || !is_allowed_local_skin_path(&skin_path) {
        return false;
    }

    if skin_path.exists() {
        if skin_path.is_dir() {
            let Some(theme) = resolve_theme_file_inside_dir(&skin_path) else {
                return false;
            };
            skin_path = theme;
        }
    } else if skin_path.extension().is_none() {
        if let Some(theme) = resolve_theme_file_inside_dir(&skin_path) {
            skin_path = theme;
        }
    }

    if skin_path.as_os_str().is_empty()
        || !is_allowed_local_skin_path(&skin_path)
        || !skin_path.is_file()
    {
        return false;
    }

    let Ok(file) = File::open(&skin_path) else {
        return false;
    };
    if let Ok(meta) = file.metadata() {
        if meta.len() > MAX_SKIN_FILE_BYTES {
            return false;
        }
    }
    let mut content = Vec::new();
    if file
        .take(MAX_SKIN_FILE_BYTES + 1)
        .read_to_end(&mut content)
        .is_err()
    {
        return false;
    }
    if (content.len() as u64) > MAX_SKIN_FILE_BYTES {
        return false;
    }

    let is_yaml = skin_path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("yaml") || ext.eq_ignore_ascii_case("yml"));

    let Some(map) = (if is_yaml {
        parse_yaml_skin(&content)
    } else {
        parse_json_skin(&content)
    }) else {
        return false;
    };

    populate_skin(&map, out_skin);
    true
}

/// # Safety
/// `path` must be valid for `path_len` `u16` code units when `path_len > 0`.
#[no_mangle]
pub unsafe extern "C" fn kx_tip_is_allowed_local_skin_path(
    path: *const u16,
    path_len: usize,
) -> bool {
    ffi_guard(false, || {
        let Some(units) = (unsafe { slice_from_raw(path, path_len) }) else {
            return false;
        };
        is_allowed_local_skin_path_units(units)
    })
}

/// # Safety
/// All UTF-16 pointer/length pairs must be valid for their lengths; `out_skin` must be null or writable.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn kx_tip_load_skin(
    skin_spec: *const u16,
    skin_spec_len: usize,
    config_dir: *const u16,
    config_dir_len: usize,
    module_dir: *const u16,
    module_dir_len: usize,
    out_skin: *mut KxSkinData,
) -> bool {
    ffi_guard(false, || {
        if out_skin.is_null() {
            return false;
        }
        let out = unsafe { &mut *out_skin };
        *out = KxSkinData::unset();
        let Some(spec) = (unsafe { slice_from_raw(skin_spec, skin_spec_len) }) else {
            return false;
        };
        let Some(cfg) = (unsafe { slice_from_raw(config_dir, config_dir_len) }) else {
            return false;
        };
        let Some(mod_dir) = (unsafe { slice_from_raw(module_dir, module_dir_len) }) else {
            return false;
        };
        load_skin_inner(spec, cfg, mod_dir, out)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u16s(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn validates_local_skin_paths() {
        assert!(!is_allowed_local_skin_path_units(&[]));
        assert!(!is_allowed_local_skin_path_units(&u16s(
            r"\\server\share\theme.json"
        )));
        assert!(!is_allowed_local_skin_path_units(&u16s(
            r"//server/share/theme.json"
        )));
        assert!(!is_allowed_local_skin_path_units(&u16s(
            r"\\?\UNC\server\share\theme.json"
        )));
        assert!(!is_allowed_local_skin_path_units(&u16s(
            r"\\.\pipe\something"
        )));
        assert!(is_allowed_local_skin_path_units(&u16s("dark")));
        assert!(is_allowed_local_skin_path_units(&u16s(
            r"skins\dark\theme.json"
        )));
        assert!(is_allowed_local_skin_path_units(&u16s(
            r"C:\kaixin\skins\dark\theme.json"
        )));
        assert!(is_allowed_local_skin_path_units(&u16s(
            r"\\?\C:\kaixin\skins\dark\theme.json"
        )));
    }

    #[test]
    fn parses_json_and_clamps_values() {
        let mut payload = vec![0xEF, 0xBB, 0xBF];
        payload.extend_from_slice(
            br##"{
                "material": "acrylic",
                "layout": "cards",
                "font_size": 40,
                "font_file": "\u5fae\u8f6f\u96c5\u9ed1.ttf",
                "window_bg": "#112233",
                "header_bg": "44556677",
                "selected_accent_width": 99,
                "selected_ring_opacity": 1.8,
                "selected_indicator": "OUTLINE",
                "border_opacity": -0.5,
                "divider_opacity": 0.4,
                "shadow_opacity": 0.9,
                "shadow_size": 42,
                "shadow_enabled": false,
                "animations_enabled": true,
                "show_animation_ms": 500,
                "selection_animation_ms": -5,
                "font_weight": 100,
                "selected_font_weight": 950,
                "label_font_weight": 400,
                "chip_font_weight": 300,
                "min_width": 240
            }"##,
        );
        let map = parse_json_skin(&payload).expect("valid json");
        let mut skin = KxSkinData::unset();
        populate_skin(&map, &mut skin);
        assert_eq!(skin.material, 3);
        assert_eq!(skin.layout, 2);
        assert_eq!(skin.font_size, 28);
        assert_eq!(
            String::from_utf16_lossy(&skin.font_file[..skin.font_file_len as usize]),
            "微软雅黑.ttf"
        );
        assert_eq!(skin.window_bg, 0x0033_2211);
        assert_eq!(skin.header_bg, 0x0066_5544);
        assert_eq!(skin.selected_accent_width, 8);
        assert_eq!(skin.has_selected_ring_opacity, 1);
        assert!((skin.selected_ring_opacity - 1.0).abs() < 1e-6);
        assert_eq!(skin.selected_indicator, 2);
        assert_eq!(skin.has_border_opacity, 1);
        assert!((skin.border_opacity - 0.0).abs() < 1e-6);
        assert_eq!(skin.has_divider_opacity, 1);
        assert!((skin.divider_opacity - 0.4).abs() < 1e-6);
        assert_eq!(skin.has_shadow_opacity, 1);
        assert!((skin.shadow_opacity - 0.9).abs() < 1e-6);
        assert_eq!(skin.shadow_size, 24);
        assert_eq!(skin.shadow_enabled, 0);
        assert_eq!(skin.animations_enabled, 1);
        assert_eq!(skin.show_animation_ms, 240);
        assert_eq!(skin.selection_animation_ms, -1);
        assert_eq!(skin.font_weight, 300);
        assert_eq!(skin.selected_font_weight, 800);
        assert_eq!(skin.label_font_weight, 400);
        assert_eq!(skin.chip_font_weight, 350);
        assert_eq!(skin.min_width, 240);
        assert_eq!(skin.max_width, -1);
    }

    #[test]
    fn parses_yaml_with_quotes_and_comments() {
        let yaml = b"# header comment\n\
            material: 'gradient' # inline comment\n\
            layout: \"compact\" # comment\n\
            window_bg: #102030 # unquoted hex + comment\n\
            header_bg: \"#405060\"\n\
            font_size: 10 # clamped to 14\n\
            shadow_enabled: off\n";
        let map = parse_yaml_skin(yaml).expect("valid yaml");
        let mut skin = KxSkinData::unset();
        populate_skin(&map, &mut skin);
        assert_eq!(skin.material, 2);
        assert_eq!(skin.layout, 1);
        assert_eq!(skin.window_bg, 0x0030_2010);
        assert_eq!(skin.header_bg, 0x0060_5040);
        assert_eq!(skin.font_size, 14);
        assert_eq!(skin.shadow_enabled, 0);
    }

    #[test]
    fn resolves_bare_name_and_prefers_json_over_yaml() {
        let base = std::env::temp_dir().join(format!(
            "kaixin_skin_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let skin_dir = base.join("skins").join("demo");
        std::fs::create_dir_all(&skin_dir).unwrap();
        std::fs::write(skin_dir.join("theme.yaml"), b"font_size: 20\n").unwrap();
        std::fs::write(skin_dir.join("theme.json"), br#"{"font_size": 17}"#).unwrap();

        let mut skin = KxSkinData::unset();
        let ok = load_skin_inner(
            &u16s("demo"),
            &u16s(&base.to_string_lossy()),
            &[],
            &mut skin,
        );
        assert!(ok);
        assert_eq!(skin.font_size, 17);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn loads_real_workspace_theme_json_files() {
        let workspace_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf();
        let skins_root = workspace_root.join("skins");
        if !skins_root.is_dir() {
            return;
        }
        let mut skin = KxSkinData::unset();
        let ok = load_skin_inner(
            &u16s("aqua-breeze"),
            &u16s(&workspace_root.to_string_lossy()),
            &[],
            &mut skin,
        );
        assert!(ok);
        assert_eq!(skin.material, 1);
        assert_eq!(skin.layout, 0);
        assert_eq!(skin.font_size, 16);
        assert_eq!(skin.selected_indicator, 0);
        assert_eq!(skin.has_selected_ring_opacity, 1);
        assert!((skin.selected_ring_opacity - 0.0).abs() < 1e-6);
        assert_eq!(skin.shadow_enabled, 1);
        assert_eq!(skin.animations_enabled, 1);
        assert_eq!(skin.selection_animation_ms, 65);
        assert_eq!(skin.min_horizontal_card_width, 88);
        assert_eq!(skin.max_horizontal_card_width, 200);

        // On first use there is no user INI; resolve the bundled skin relative
        // to the installed TSF module instead of a personal skin directory.
        let module_dir = workspace_root.join("tsf").join("x64");
        assert!(load_skin_inner(
            &u16s(kaixin_common::config_schema::default::CANDIDATE_SKIN_FILE),
            &[],
            &u16s(&module_dir.to_string_lossy()),
            &mut skin,
        ));
        assert_eq!(skin.window_bg, parse_color_hex("#19191F"));
        assert_eq!(skin.selected_bg, parse_color_hex("#573BB8"));
        assert_eq!(skin.selected_text, parse_color_hex("#FFFFFF"));
    }
}
