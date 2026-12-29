use super::*;
use clap::Parser;
use serde_json::{Value, json};

#[derive(Parser)]
struct Args {
    #[command(flatten)]
    surface: Surface,
}

#[test]
fn surface_hub_coexists_with_the_global_health_url() {
    #[derive(Parser)]
    struct Cli {
        #[arg(long, global = true, default_value = "http://127.0.0.1:7420")]
        hub: reqwest::Url,
        #[command(subcommand)]
        command: Root,
    }
    #[derive(clap::Subcommand)]
    enum Root {
        Surface(Surface),
    }
    let args = ["spil", "surface", "test", "pad.json"];
    assert!(
        Cli::try_parse_from(args.into_iter().chain(["--fingerprint", &"f".repeat(64)])).is_err()
    );
    assert!(Cli::try_parse_from(args.into_iter().chain(["--hub", "hub:7420"])).is_err());
    let Root::Surface(offline) = Cli::try_parse_from(args).unwrap().command;
    assert!(matches!(
        offline.command,
        Command::Test {
            fingerprint: None,
            ..
        }
    ));
    let live = Cli::try_parse_from(args.into_iter().chain([
        "--hub",
        "hub:7420",
        "--fingerprint",
        &"f".repeat(64),
    ]))
    .unwrap();
    assert_eq!(live.hub.as_str(), "wss://hub:7420/surface");
}

pub(super) fn manifest() -> Value {
    json!({
        "id":"pad","kind":"desk","display":{"type":"rich"},"grid":{"cols":2,"rows":1},
        "controls":[
            {"id":"probe-0","kind":"button","at":{"col":0,"row":0}},
            {"id":"dial","kind":"encoder","at":{"col":1,"row":0}}
        ]
    })
}

#[test]
fn malformed_declarations_point_to_the_problem() {
    for (field, value, reason) in [
        ("/id", json!(" "), "surface id"),
        ("/kind", json!(""), "kind"),
        ("/controls", json!([]), "controls"),
        ("/controls/0/id", json!("bad\n"), "control"),
        ("/controls/1/id", json!("probe-0"), "duplicate"),
        ("/controls/0/at/col", json!(1), "overlap"),
        ("/controls/0/at/row", json!(1), "outside"),
        ("/grid/rows", json!(0), "grid"),
        ("/display", json!({"type":"bitmap","w":24,"h":0}), "bitmap"),
    ] {
        let mut bad = manifest();
        *bad.pointer_mut(field).unwrap() = value;
        let error = validate(&serde_json::from_value(bad).unwrap()).unwrap_err();
        assert!(error.to_string().contains(reason), "{field}: {error}");
    }
}

#[test]
fn live_flags_are_a_pair_and_only_accept_an_authority() {
    let pin = "f".repeat(64);
    for host in ["hub:7420", "127.0.0.1:7420", "[::1]:7420"] {
        Args::try_parse_from([
            "surface",
            "test",
            "pad.json",
            "--hub",
            host,
            "--fingerprint",
            &pin,
        ])
        .unwrap();
    }
    for args in [
        vec!["--hub", "hub:7420"],
        vec!["--fingerprint", &pin],
        vec!["--hub", "foo@hub:12", "--fingerprint", &pin],
        vec!["--hub", "https://hub:12", "--fingerprint", &pin],
        vec!["--hub", "hub:0", "--fingerprint", &pin],
    ] {
        assert!(
            Args::try_parse_from(["surface", "test", "pad.json"].into_iter().chain(args)).is_err()
        );
    }
}

#[tokio::test]
async fn offline_runs_all_display_tiers_without_credentials() {
    let file = tempfile::NamedTempFile::new().unwrap();
    for display in [
        json!({"type":"none"}),
        json!({"type":"led"}),
        json!({"type":"rgb_led"}),
        json!({"type":"bitmap","w":72,"h":72}),
        json!({"type":"rich"}),
    ] {
        let mut pad = manifest();
        pad["display"] = display;
        std::fs::write(file.path(), pad.to_string()).unwrap();
        let args = Args::parse_from(["surface", "test", file.path().to_str().unwrap()]);
        let result = run(args.surface).await;
        assert!(result.is_ok(), "{result:?}");
    }
}

#[test]
fn each_snapshot_must_cover_the_declared_controls_at_the_right_tier() {
    let pad = serde_json::from_value(manifest()).unwrap();
    let full = json!({"surface":"pad","seq":1,"controls":[
        {"control":"probe-0","content":{"type":"clear"}},
        {"control":"dial","content":{"type":"clear"}}
    ]});
    for (field, value) in [
        ("/seq", json!(0)),
        ("/surface", json!("other")),
        ("/controls/0/control", json!("missing")),
        ("/controls/1/control", json!("probe-0")),
        ("/controls/1/content", json!({"type":"led","on":false})),
    ] {
        let mut bad = full.clone();
        *bad.pointer_mut(field).unwrap() = value;
        let mut screen = render::Screen::default();
        assert!(
            screen
                .snapshot(&pad, serde_json::from_value(bad).unwrap())
                .is_err(),
            "{field}"
        );
    }
    let mut screen = render::Screen::default();
    screen
        .snapshot(&pad, serde_json::from_value(full.clone()).unwrap())
        .unwrap();
    let mut partial = full;
    partial["seq"] = json!(2);
    partial["controls"].as_array_mut().unwrap().pop();
    assert!(
        screen
            .snapshot(&pad, serde_json::from_value(partial).unwrap())
            .is_err()
    );
}

#[test]
fn gaps_block_deltas_until_a_full_resync() {
    let pad = serde_json::from_value(manifest()).unwrap();
    let diff = |seq| {
        serde_json::from_value(json!({"surface":"pad","seq":seq,"controls":[
            {"control":"probe-0","content":{"type":"clear"}},
            {"control":"dial","content":{"type":"clear"}}
        ]}))
        .unwrap()
    };
    let mut screen = render::Screen::default();
    screen.snapshot(&pad, diff(1)).unwrap();
    assert!(screen.delta(&pad, diff(3)).is_err());
    assert!(screen.delta(&pad, diff(2)).is_err());
    screen.snapshot(&pad, diff(4)).unwrap();
    screen.delta(&pad, diff(5)).unwrap();
}
