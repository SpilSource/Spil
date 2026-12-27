use std::time::Duration;

use spil_model::condition::{Condition, Leaf, Operator};
use spil_model::context::Context;
use spil_model::page::Page;
use spil_model::profile::Profile;

use super::*;

type State = BTreeMap<StatePath, StateValue>;

fn page(id: &str) -> PageId {
    PageId::new(id).unwrap()
}

fn config() -> Config {
    let mut config = Config::default();
    for name in ["main", "tools", "mix", "dock", "game", "live"] {
        let id = page(name);
        config.pages.insert(
            id.clone(),
            Page {
                id,
                notes: None,
                title: None,
                grid: None,
                placements: vec![],
            },
        );
    }
    for (name, home) in [("studio", "live"), ("games", "game"), ("desk", "main")] {
        let id = ProfileId::new(name).unwrap();
        let mut profile = Profile {
            overrides: Default::default(),
            id: id.clone(),
            notes: None,
            title: None,
            extends: vec![],
            home: page(home),
            pages: vec![],
            dock: None,
            unavailable: Default::default(),
        };
        if name == "desk" {
            profile.pages = vec![page("tools"), page("mix")];
            profile.dock = Some(page("dock"));
        }
        config.profiles.insert(id, profile);
    }
    config
}

fn context(config: &mut Config, name: &str, profile: &str, priority: i32, debounce_ms: u32) {
    let context = Context {
        id: name.parse().unwrap(),
        notes: None,
        profile: profile.parse().unwrap(),
        when: Condition::Leaf(Leaf {
            state: format!("pc.{name}").parse().unwrap(),
            op: Operator::Eq(true.into()),
        }),
        priority,
        debounce_ms,
    };
    config.contexts.insert(context.id.clone(), context);
}

fn active(names: &[&str]) -> State {
    names
        .iter()
        .map(|name| {
            (
                format!("pc.{name}").parse().unwrap(),
                StateValue::Known(true.into()),
            )
        })
        .collect()
}

fn location(nav: &Navigation, profile: &str, id: &str) {
    assert_eq!((nav.profile().as_str(), nav.page().as_str()), (profile, id));
}

#[test]
fn preferred_is_a_hint_and_fallback_uses_allowed_profile_id_order() {
    let config = config();
    let start = |allowed: &[String], preferred| {
        Navigation::new(&config, allowed, preferred, false, false).unwrap()
    };
    let allowed = ["studio".into(), "games".into()];
    location(&start(&[], None), "desk", "main");
    location(&start(&[], Some("studio")), "studio", "live");
    location(&start(&allowed, Some("desk")), "games", "game");
    location(&start(&allowed, Some("absent")), "games", "game");
    let nav = start(&allowed, Some("studio"));
    location(&nav, "studio", "live");
    assert!(!nav.pinned());
    assert!(nav.pending().is_none());
}

#[test]
fn no_permitted_profiles_means_no_navigation() {
    assert!(Navigation::new(&Config::default(), &[], None, true, true).is_none());
    let allowed = ["unknown".into(), "DESK".into()];
    assert!(Navigation::new(&config(), &allowed, Some("desk"), true, true).is_none());
}

#[test]
fn forbidden_profiles_cannot_be_pinned_or_win_or_block_allowed_contexts() {
    let mut config = config();
    context(&mut config, "stream", "studio", 10, 0);
    context(&mut config, "play", "games", -1, 0);
    let allowed = ["games".into(), "desk".into()];
    let mut nav = Navigation::new(&config, &allowed, Some("desk"), true, true).unwrap();
    let now = Instant::now();
    nav.update(&config, &active(&["stream"]), now);
    location(&nav, "desk", "main");
    assert!(!nav.pin(&config, Some("studio")));
    assert!(!nav.pin(&config, Some("absent")));
    assert!(!nav.pinned());
    nav.update(&config, &active(&["stream", "play"]), now);
    location(&nav, "games", "game");
}

#[test]
fn automatic_switching_is_per_surface_and_opt_in() {
    let mut config = config();
    context(&mut config, "play", "games", 1, 0);
    let mut manual = Navigation::new(&config, &[], None, false, true).unwrap();
    let mut auto = Navigation::new(&config, &[], None, true, true).unwrap();
    let now = Instant::now();
    for nav in [&mut manual, &mut auto] {
        nav.update(&config, &active(&["play"]), now);
    }
    location(&auto, "games", "game");
    location(&manual, "desk", "main");
    assert!(manual.pin(&config, Some("studio")));
    assert!(manual.pin(&config, None));
    manual.update(&config, &active(&["play"]), now);
    location(&manual, "studio", "live");
}

#[test]
fn only_true_wins_with_context_id_breaking_priority_ties() {
    let mut config = config();
    context(&mut config, "unknown", "desk", i32::MAX, 0);
    context(&mut config, "false", "desk", 1, 0);
    context(&mut config, "z", "games", i32::MIN, 0);
    context(&mut config, "a", "studio", i32::MIN, 0);
    let mut state = active(&["z", "a"]);
    state.insert("pc.unknown".parse().unwrap(), StateValue::Unknown);
    state.insert("pc.false".parse().unwrap(), StateValue::Known(false.into()));
    let mut nav = Navigation::new(&config, &[], None, true, false).unwrap();
    let now = Instant::now();
    nav.update(&config, &state, now);
    location(&nav, "studio", "live");
    nav.update(&config, &State::new(), now + Duration::from_secs(60));
    location(&nav, "studio", "live");
}

#[test]
fn highest_priority_must_win_continuously_for_its_own_delay() {
    let mut config = config();
    context(&mut config, "play", "games", 3, 1500);
    context(&mut config, "stream", "studio", 1, 0);
    context(&mut config, "work", "desk", 4, 50);
    let mut nav = Navigation::new(&config, &[], None, true, false).unwrap();
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let playing = active(&["stream", "play"]);
    nav.update(&config, &playing, at(0));
    nav.update(&config, &playing, at(1499));
    location(&nav, "desk", "main");
    assert!(nav.pending().is_none());
    nav.update(&config, &active(&["play", "work"]), at(1500));
    nav.update(&config, &playing, at(1600));
    nav.update(&config, &playing, at(3099));
    location(&nav, "desk", "main");
    nav.update(&config, &playing, at(3100));
    location(&nav, "games", "game");
    let work = active(&["work"]);
    nav.update(&config, &work, at(3101));
    nav.update(&config, &work, at(3150));
    location(&nav, "games", "game");
    nav.update(&config, &work, at(3151));
    location(&nav, "desk", "main");
}

#[test]
fn unknown_and_a_different_context_for_the_same_target_restart_debounce() {
    let mut config = config();
    context(&mut config, "a", "games", 1, 10);
    context(&mut config, "b", "games", 1, 10);
    let mut nav = Navigation::new(&config, &[], None, true, false).unwrap();
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let unknown = State::from([("pc.b".parse().unwrap(), StateValue::Unknown)]);
    nav.update(&config, &active(&["a"]), at(0));
    nav.update(&config, &active(&["b"]), at(9));
    nav.update(&config, &active(&["b"]), at(10));
    location(&nav, "desk", "main");
    nav.update(&config, &unknown, at(18));
    nav.update(&config, &active(&["b"]), at(19));
    location(&nav, "desk", "main");
    nav.update(&config, &active(&["b"]), at(29));
    location(&nav, "games", "game");
}

#[test]
fn back_and_home_stay_in_profile_and_ignore_duplicate_visits() {
    let config = config();
    let mut nav = Navigation::new(&config, &[], None, false, false).unwrap();
    assert!(nav.navigate(&config, &page("tools")));
    assert!(nav.navigate(&config, &page("mix")));
    assert!(nav.navigate(&config, &page("mix")));
    for invalid in ["absent", "game", "dock"] {
        assert!(!nav.navigate(&config, &page(invalid)));
    }
    location(&nav, "desk", "mix");
    nav.back(&config);
    location(&nav, "desk", "tools");
    nav.back(&config);
    nav.back(&config);
    location(&nav, "desk", "main");
    assert!(nav.navigate(&config, &page("tools")));
    assert!(nav.navigate(&config, &page("mix")));
    nav.home(&config);
    nav.back(&config);
    location(&nav, "desk", "main");
}

#[test]
fn bounded_history_retains_recent_subpages_then_returns_home() {
    let config = config();
    let mut nav = Navigation::new(&config, &[], None, false, false).unwrap();
    let sequence = [page("tools"), page("mix")];
    for i in 0..HISTORY_LIMIT * 3 {
        assert!(nav.navigate(&config, &sequence[i % 2]));
    }
    for i in 0..HISTORY_LIMIT {
        nav.back(&config);
        assert_eq!(nav.page(), &sequence[i % 2]);
    }
    nav.back(&config);
    location(&nav, "desk", "main");
}

#[test]
fn deferred_badge_waits_for_debounce_then_commits_on_any_return_home() {
    let mut config = config();
    context(&mut config, "play", "games", 1, 20);
    let playing = active(&["play"]);
    let now = Instant::now();
    for action in ["back", "home", "navigate"] {
        let mut nav = Navigation::new(&config, &[], None, true, true).unwrap();
        assert!(nav.navigate(&config, &page("tools")));
        assert!(nav.navigate(&config, &page("mix")));
        nav.update(&config, &playing, now);
        assert!(nav.pending().is_none());
        nav.update(&config, &playing, now + Duration::from_millis(20));
        location(&nav, "desk", "mix");
        assert_eq!(nav.pending().map(ProfileId::as_str), Some("games"));
        match action {
            "back" => {
                nav.back(&config);
                location(&nav, "desk", "tools");
                assert!(nav.pending().is_some());
                nav.back(&config);
            }
            "home" => nav.home(&config),
            _ => assert!(nav.navigate(&config, &page("main"))),
        }
        location(&nav, "games", "game");
        assert!(nav.pending().is_none());
        nav.back(&config);
        location(&nav, "games", "game");
    }
}

#[test]
fn returning_home_before_debounce_expires_does_not_restart_the_timer() {
    let mut config = config();
    context(&mut config, "play", "games", 1, 1500);
    let mut nav = Navigation::new(&config, &[], None, true, true).unwrap();
    let playing = active(&["play"]);
    let now = Instant::now();
    assert!(nav.navigate(&config, &page("tools")));
    nav.update(&config, &playing, now);
    nav.home(&config);
    location(&nav, "desk", "main");
    nav.update(&config, &playing, now + Duration::from_millis(1500));
    location(&nav, "games", "game");
    assert!(nav.pending().is_none());
}

#[test]
fn manual_profile_change_overrides_a_deferred_switch_and_clears_the_stack() {
    let mut config = config();
    context(&mut config, "play", "games", 1, 0);
    let mut nav = Navigation::new(&config, &[], None, true, true).unwrap();
    assert!(nav.navigate(&config, &page("tools")));
    assert!(nav.navigate(&config, &page("mix")));
    nav.update(&config, &active(&["play"]), Instant::now());
    assert!(nav.pending().is_some());
    assert!(nav.pin(&config, Some("studio")));
    assert!(nav.pending().is_none());
    assert!(nav.pinned());
    location(&nav, "studio", "live");
    nav.back(&config);
    location(&nav, "studio", "live");
}

#[test]
fn pending_switch_is_revoked_on_loss_and_replaced_only_after_new_winner_settles() {
    let mut config = config();
    context(&mut config, "play", "games", 1, 0);
    context(&mut config, "stream", "studio", 2, 10);
    let mut nav = Navigation::new(&config, &[], None, true, true).unwrap();
    assert!(nav.navigate(&config, &page("tools")));
    let now = Instant::now();
    nav.update(&config, &active(&["play"]), now);
    assert_eq!(nav.pending().map(ProfileId::as_str), Some("games"));
    let both = active(&["play", "stream"]);
    nav.update(&config, &both, now);
    assert!(nav.pending().is_none());
    nav.update(&config, &both, now + Duration::from_millis(10));
    assert_eq!(nav.pending().map(ProfileId::as_str), Some("studio"));
    nav.update(&config, &State::new(), now + Duration::from_millis(11));
    assert!(nav.pending().is_none());
    nav.home(&config);
    location(&nav, "desk", "main");
}

#[test]
fn immediate_switch_clears_history_even_inside_a_subpage() {
    let mut config = config();
    context(&mut config, "play", "games", 1, 0);
    let mut nav = Navigation::new(&config, &[], None, true, false).unwrap();
    assert!(nav.navigate(&config, &page("tools")));
    assert!(nav.navigate(&config, &page("mix")));
    nav.update(&config, &active(&["play"]), Instant::now());
    location(&nav, "games", "game");
    assert!(nav.pending().is_none());
    nav.back(&config);
    location(&nav, "games", "game");
}

#[test]
fn pin_cancels_pending_preserves_same_profile_and_unpin_starts_fresh() {
    let mut config = config();
    context(&mut config, "play", "games", 1, 100);
    let allowed = ["desk".into(), "games".into()];
    let mut nav = Navigation::new(&config, &allowed, None, true, true).unwrap();
    let now = Instant::now();
    let at = |ms| now + Duration::from_millis(ms);
    let playing = active(&["play"]);
    assert!(nav.navigate(&config, &page("tools")));
    nav.update(&config, &playing, at(0));
    nav.update(&config, &playing, at(100));
    assert!(!nav.pin(&config, Some("studio")));
    assert!(nav.pending().is_some());
    assert!(nav.pin(&config, Some("desk")));
    assert!(nav.pinned());
    assert!(nav.pending().is_none());
    location(&nav, "desk", "tools");
    nav.home(&config);
    nav.update(&config, &playing, at(200));
    nav.update(&config, &playing, at(600));
    location(&nav, "desk", "main");
    assert!(nav.pin(&config, None));
    assert!(!nav.pinned());
    nav.update(&config, &playing, at(700));
    nav.update(&config, &playing, at(799));
    location(&nav, "desk", "main");
    nav.update(&config, &playing, at(800));
    location(&nav, "games", "game");
    assert!(nav.pin(&config, Some("desk")));
    assert!(!nav.pin(&config, Some("studio")));
    assert!(nav.pinned());
    location(&nav, "desk", "main");
}

#[test]
fn normalize_only_known_focus_strings_and_use_canonical_names_in_conditions() {
    let mut config = config();
    config.app_aliases.0.insert(
        "cs2".into(),
        vec!["cs2.exe".into(), "Counter-Strike 2".into()],
    );
    context(&mut config, "play", "games", 1, 0);
    config.contexts.values_mut().next().unwrap().when = Condition::Leaf(Leaf {
        state: "pc.focused_app".parse().unwrap(),
        op: Operator::Eq("cs2".into()),
    });
    let known = |name: &str| StateValue::Known(name.into());
    let mut state: State = [
        ("pc.focused_app", known("CS2.ExE")),
        ("linux.focused_app", known("counter-strike 2")),
        ("desk.focused_app", known("CS2")),
        ("other.focused_app", known("Firefox")),
        ("offline.focused_app", StateValue::Unknown),
        ("bad.focused_app", StateValue::Known(false.into())),
        ("pc.title", known("CS2.EXE")),
        ("ha.sensor.focused_app", known("CS2.EXE")),
    ]
    .into_iter()
    .map(|(key, value)| (key.parse().unwrap(), value))
    .collect();
    let mut expected = state.clone();
    for key in ["pc.focused_app", "linux.focused_app", "desk.focused_app"] {
        expected.insert(key.parse().unwrap(), known("cs2"));
    }
    normalize(&config, &mut state);
    assert_eq!(state, expected);
    let mut nav = Navigation::new(&config, &[], None, true, false).unwrap();
    nav.update(&config, &state, Instant::now());
    location(&nav, "games", "game");
}
