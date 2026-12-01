pub mod candidate_style;
// Generated contracts keep the generator's canonical formatting.
#[rustfmt::skip]
pub mod config_schema;
#[rustfmt::skip]
pub mod game_rules;
pub mod engine_contract;
pub mod shared_rules;

pub const PEOPLE_NAMES_DEFAULT_ENABLED_SINCE: usize = 15;

pub fn is_legacy_people_names_default(config_version: usize, saved: &str) -> bool {
    config_version < PEOPLE_NAMES_DEFAULT_ENABLED_SINCE
        && matches!(
            saved.trim().to_ascii_lowercase().as_str(),
            "0" | "false" | "no" | "off" | "disabled"
        )
}

pub fn config_default(section: &str, key: &str) -> Option<&'static str> {
    config_schema::ENTRIES
        .iter()
        .find(|e| e.section.eq_ignore_ascii_case(section) && e.key.eq_ignore_ascii_case(key))
        .map(|e| e.default)
}
pub fn validate_config_value(section: &str, key: &str, value: &str) -> bool {
    let Some(e) = config_schema::ENTRIES
        .iter()
        .find(|e| e.section.eq_ignore_ascii_case(section) && e.key.eq_ignore_ascii_case(key))
    else {
        return true;
    };
    let value = value.trim().to_ascii_lowercase();
    if !e.options.is_empty() {
        return e.options.iter().any(|option| *option == value);
    }
    match e.kind {
        "bool" => matches!(
            value.as_str(),
            "0" | "1" | "true" | "false" | "yes" | "no" | "on" | "off"
        ),
        "integer" => value.parse::<u64>().is_ok(),
        _ => true,
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn defaults_and_validation_preserve_extensions() {
        assert_eq!(
            super::config_default("STYLE", "candidate_density"),
            Some("standard")
        );
        assert!(!super::validate_config_value(
            "compatibility",
            "game_input_mode",
            "invalid"
        ));
        assert!(super::validate_config_value(
            "extension",
            "future",
            "anything"
        ));
        let mut seen = std::collections::HashSet::new();
        for e in super::config_schema::ENTRIES {
            assert!(seen.insert((e.section, e.key)));
            assert!(super::validate_config_value(e.section, e.key, e.default));
        }
    }
}

pub mod engine_wire;
pub mod fuzzy_pairs;
