//! Eternal: Key Binds' search. A binding shows when what was typed is part of
//! its name or of the name of the key it is bound to, ignoring case.

/// Whether a binding named `action_name`, bound to `key_name` (if any), fits
/// the search `query`. An empty query fits everything.
pub fn matches(query: &str, action_name: &str, key_name: Option<&str>) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    action_name.to_lowercase().contains(&query)
        || key_name.is_some_and(|key| key.to_lowercase().contains(&query))
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn empty_query_fits_everything() {
        assert!(matches("", "Sprint", Some("Left Control")));
        assert!(matches("   ", "Sprint", None));
    }

    #[test]
    fn name_is_matched_ignoring_case() {
        assert!(matches("sprint", "Sprint", Some("Left Control")));
        assert!(matches("SPR", "Sprint", None));
        assert!(!matches("sneak", "Sprint", Some("Left Control")));
    }

    #[test]
    fn key_name_is_matched() {
        assert!(matches("f5", "Toggle Perspective", Some("F5")));
        assert!(matches("left ctrl", "Sprint", Some("Left Ctrl")));
        assert!(!matches("f5", "Toggle Perspective", Some("F6")));
    }

    #[test]
    fn unbound_keys_match_by_name_only() {
        assert!(matches("zoom", "Zoom In", None));
        assert!(!matches("f5", "Zoom In", None));
    }

    #[test]
    fn query_is_trimmed() {
        assert!(matches("  sprint ", "Sprint", None));
    }
}
