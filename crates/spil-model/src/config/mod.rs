mod error;
mod model;
mod validate;

pub use error::{ValidationError, ValidationKind};
pub use model::Config;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn config(v: Value) -> Config {
        serde_json::from_value(v).unwrap()
    }

    fn errors(v: Value) -> Vec<String> {
        match config(v).validate() {
            Ok(()) => vec![],
            Err(errs) => errs.iter().map(ToString::to_string).collect(),
        }
    }

    fn has(v: Value, expected: &str) {
        let errs = errors(v);
        assert!(
            errs.iter().any(|e| e == expected),
            "expected {expected:?} in {errs:#?}"
        );
    }

    fn base() -> Value {
        json!({
            "buttons": {"mute": {"id": "mute"}, "airhorn": {"id": "airhorn"}},
            "pages": {"main": {"id": "main", "grid": {"cols": 5, "rows": 3},
                "placements": [{"button": "mute", "at": {"col": 0, "row": 0}}]}},
            "profiles": {"desk": {"id": "desk", "home": "main", "pages": ["main"]}},
            "contexts": {"c": {"id": "c", "profile": "desk", "when": {"state": "a.b", "exists": true}}}
        })
    }

    fn with(path: &[&str], value: Value) -> Value {
        let mut v = base();
        let mut cur = &mut v;
        for key in &path[..path.len() - 1] {
            cur = &mut cur[*key];
        }
        cur[path[path.len() - 1]] = value;
        v
    }

    #[test]
    fn a_valid_config_passes_and_empty_config_passes() {
        assert_eq!(errors(base()), Vec::<String>::new());
        assert_eq!(errors(json!({})), Vec::<String>::new());
    }

    #[test]
    fn rejects_unknown_top_level_keys() {
        assert!(serde_json::from_value::<Config>(json!({"widgets": {}})).is_err());
    }

    #[test]
    fn empty_config_serializes_to_empty_object() {
        assert_eq!(serde_json::to_value(config(json!({}))).unwrap(), json!({}));
    }

    #[test]
    fn map_key_must_match_object_id() {
        has(
            with(&["buttons", "mute", "id"], json!("other")),
            "buttons/mute: id \"other\" does not match its key \"mute\"",
        );
        has(
            with(&["pages", "main", "id"], json!("x")),
            "pages/main: id \"x\" does not match its key \"main\"",
        );
        has(
            with(&["profiles", "desk", "id"], json!("x")),
            "profiles/desk: id \"x\" does not match its key \"desk\"",
        );
        has(
            with(&["contexts", "c", "id"], json!("x")),
            "contexts/c: id \"x\" does not match its key \"c\"",
        );
    }

    #[test]
    fn machine_group_key_must_match_id() {
        has(
            with(&["machines"], json!({"g": {"id": "h", "members": []}})),
            "machines/g: id \"h\" does not match its key \"g\"",
        );
    }

    #[test]
    fn placement_must_reference_a_known_button_with_zero_based_index() {
        let placements = json!([
            {"button": "mute", "at": {"col": 0, "row": 0}},
            {"button": "mute", "at": {"col": 1, "row": 0}},
            {"button": "mute", "at": {"col": 2, "row": 0}},
            {"button": "airhorn2", "at": {"col": 3, "row": 0}}
        ]);
        has(
            with(&["pages", "main", "placements"], placements),
            "pages/main: placement 3 references unknown button \"airhorn2\"",
        );
    }

    #[test]
    fn profile_references_are_checked() {
        let mut v = base();
        v["profiles"]["desk"] = json!({"id": "desk", "home": "nope", "pages": ["main", "gone"], "dock": "nodock", "extends": ["ghost"]});
        let errs = errors(v);
        for expected in [
            "profiles/desk: home references unknown page \"nope\"",
            "profiles/desk: pages[1] references unknown page \"gone\"",
            "profiles/desk: dock references unknown page \"nodock\"",
            "profiles/desk: extends[0] references unknown profile \"ghost\"",
        ] {
            assert!(
                errs.iter().any(|e| e == expected),
                "{expected} in {errs:#?}"
            );
        }
        assert_eq!(errs.len(), 4);
    }

    #[test]
    fn context_must_reference_a_known_profile() {
        has(
            with(&["contexts", "c", "profile"], json!("nope")),
            "contexts/c: profile references unknown profile \"nope\"",
        );
    }

    #[test]
    fn navigate_targets_are_checked_in_actions_and_variants() {
        let mut v = base();
        v["buttons"]["mute"] = json!({
            "id": "mute",
            "actions": ["home", {"navigate": "main"}, {"navigate": "nowhere"}],
            "variants": [
                {"when": {"state": "a.b", "exists": true}, "actions": [{"delay_ms": 5}]},
                {"when": {"state": "a.b", "exists": true}, "actions": [{"navigate": "elsewhere"}]}
            ]
        });
        let errs = errors(v);
        assert_eq!(
            errs,
            vec![
                "buttons/mute: action 2 navigate references unknown page \"nowhere\"".to_owned(),
                "buttons/mute: variant 1 action 0 navigate references unknown page \"elsewhere\""
                    .to_owned(),
            ]
        );
    }

    #[test]
    fn extends_cycles_are_reported_once() {
        let mut v = base();
        v["profiles"] = json!({
            "a": {"id": "a", "home": "main", "extends": ["b"]},
            "b": {"id": "b", "home": "main", "extends": ["c"]},
            "c": {"id": "c", "home": "main", "extends": ["a"]},
            "d": {"id": "d", "home": "main", "extends": ["a"]}
        });
        v["contexts"] = json!({});
        assert_eq!(
            errors(v),
            vec!["profiles/a: extends cycle a -> b -> c -> a".to_owned()]
        );
    }

    #[test]
    fn self_extend_is_a_cycle_and_chains_are_not() {
        let mut v = base();
        v["profiles"] = json!({"a": {"id": "a", "home": "main", "extends": ["a"]}});
        v["contexts"] = json!({});
        assert_eq!(
            errors(v),
            vec!["profiles/a: extends cycle a -> a".to_owned()]
        );

        let mut v = base();
        v["profiles"] = json!({
            "a": {"id": "a", "home": "main", "extends": ["b", "c"]},
            "b": {"id": "b", "home": "main", "extends": ["c"]},
            "c": {"id": "c", "home": "main"}
        });
        v["contexts"] = json!({});
        assert_eq!(errors(v), Vec::<String>::new());
    }

    #[test]
    fn grid_bounds_are_checked_at_every_edge() {
        let at = |col: u32, row: u32| json!([{"button": "mute", "at": {"col": col, "row": row}}]);
        for (col, row, ok) in [
            (4, 2, true),
            (5, 2, false),
            (4, 3, false),
            (0, 0, true),
            (5, 3, false),
        ] {
            let errs = errors(with(&["pages", "main", "placements"], at(col, row)));
            assert_eq!(errs.is_empty(), ok, "({col},{row}) -> {errs:?}");
        }
        has(
            with(&["pages", "main", "placements"], at(5, 0)),
            "pages/main: placement 0 at (col 5, row 0) is outside the 5x3 grid",
        );
    }

    #[test]
    fn pages_without_a_grid_are_not_bounds_checked() {
        let mut v = base();
        v["pages"]["main"] = json!({"id": "main", "placements": [{"button": "mute", "at": {"col": 900, "row": 900}}]});
        assert_eq!(errors(v), Vec::<String>::new());
    }

    #[test]
    fn overlapping_placements_are_reported_but_adjacent_are_fine() {
        let adjacent = json!([
            {"button": "mute", "at": {"col": 1, "row": 1}},
            {"button": "mute", "at": {"col": 2, "row": 1}},
            {"button": "mute", "at": {"col": 1, "row": 2}},
            {"button": "mute", "at": {"col": 0, "row": 1}},
            {"button": "mute", "at": {"col": 1, "row": 0}}
        ]);
        assert_eq!(
            errors(with(&["pages", "main", "placements"], adjacent)),
            Vec::<String>::new()
        );

        let overlapping = json!([
            {"button": "mute", "at": {"col": 1, "row": 1}},
            {"button": "airhorn", "at": {"col": 2, "row": 1}},
            {"button": "airhorn", "at": {"col": 1, "row": 1}}
        ]);
        assert_eq!(
            errors(with(&["pages", "main", "placements"], overlapping)),
            vec!["pages/main: placements 0 and 2 both use cell (col 1, row 1)".to_owned()]
        );
    }

    #[test]
    fn collects_every_error_not_just_the_first() {
        let mut v = base();
        v["contexts"]["c"]["profile"] = json!("nope");
        v["pages"]["main"]["placements"] = json!([{"button": "ghost", "at": {"col": 9, "row": 9}}]);
        let errs = errors(v);
        assert_eq!(errs.len(), 3, "{errs:#?}");
    }

    #[test]
    fn validation_error_exposes_location_and_kind() {
        let errs = config(with(&["contexts", "c", "profile"], json!("nope")))
            .validate()
            .unwrap_err();
        assert_eq!(errs[0].location, "contexts/c");
        assert!(matches!(
            errs[0].kind,
            ValidationKind::UnknownReference { .. }
        ));
    }
}
