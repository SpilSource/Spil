#![allow(clippy::unwrap_used)]

use std::fs;

use serde_json::{Value, json};
use spil_model::config::Config;
use tempfile::tempdir;

use super::*;

fn files(input: &[(&str, &str)]) -> Files {
    input
        .iter()
        .map(|(name, data)| (name.to_string(), data.as_bytes().to_vec()))
        .collect()
}

fn config(value: Value) -> Config {
    serde_json::from_value(value).unwrap()
}

#[test]
fn linked_templates_and_their_reviewed_pins_are_one_snapshot() {
    let source = files(&[
        (
            "templates.yaml",
            "desk:\n  source: github:org/project@stable\n  inputs: {room: kitchen}\n",
        ),
        (
            "spil.lock",
            "desk:\n  commit: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n  upstream: {}\n",
        ),
    ]);
    let parsed = parse(&source);
    assert!(parsed.is_ok(), "{parsed:?}");
    let after = parsed.unwrap();
    let encoded = canonical(&after).unwrap();
    assert_eq!(parse(&encoded).unwrap(), after);
    assert_eq!(encoded.len(), 2);
    assert!(
        diff(&Config::default(), &after)
            .iter()
            .any(|c| c.path == "/template_locks/desk")
    );
    let mut broken = source.clone();
    broken.remove("spil.lock");
    assert!(parse(&broken).is_err());
    broken.insert(
        "spil.lock".into(),
        b"desk: {commit: stable, upstream: {}}".to_vec(),
    );
    assert!(parse(&broken).is_err());
    let temp = tempdir().unwrap();
    for (path, bytes) in &encoded {
        fs::write(temp.path().join(path), bytes).unwrap()
    }
    assert_eq!(read(temp.path()).unwrap(), encoded);
}

#[test]
fn read_only_managed_files_verbatim_even_before_they_parse() {
    let temp = tempdir().unwrap();
    let root = temp.path().join("spil.d");
    assert_eq!(read(&root).unwrap(), Files::new());
    assert!(!root.exists());
    for dir in [
        "buttons/studio",
        "pages",
        "profiles/a/b",
        "assets",
        ".git",
        "buttons/.git",
        "pages/.drafts",
        "connectors",
    ] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    let expected = files(&[
        ("buttons/studio/a.yml", "# not yet valid\r\n"),
        ("pages/b.yaml", "id: x"),
        ("profiles/a/b/c.json", "{"),
        ("connectors/a.yml", "type:"),
        ("contexts.yaml", "[]"),
        ("machines.yaml", "[]"),
        ("app-aliases.yaml", "{}"),
    ]);
    for (name, data) in &expected {
        fs::write(root.join(name), data).unwrap();
    }
    for name in [
        "buttons/readme.md",
        "pages/d.yaml~",
        "assets/file.yml",
        ".git/file.yaml",
        "buttons/.git/file.json",
        "pages/.drafts/a.yml",
        "buttons/.scratch.yaml",
        "connectors/.private.yml",
        "assets.lock.yaml",
        "machines.json",
    ] {
        fs::write(root.join(name), "ignored").unwrap();
    }
    assert_eq!(read(&root).unwrap(), expected);
}

#[cfg(unix)]
#[test]
fn links_are_rejected_at_each_level_even_when_the_target_is_inside() {
    use std::os::unix::fs::symlink;
    for name in [
        "spil.d",
        "spil.d/buttons",
        "spil.d/pages/sub",
        "spil.d/profiles/x.yaml",
        "spil.d/connectors/ha.yaml",
        "spil.d/contexts.yaml",
    ] {
        let temp = tempdir().unwrap();
        let link = temp.path().join(name);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        let target = link.parent().unwrap().join("target");
        if name.ends_with("yaml") {
            fs::write(&target, "[]").unwrap();
        } else {
            fs::create_dir(&target).unwrap();
        }
        symlink(target, link).unwrap();
        assert!(read(&temp.path().join("spil.d")).is_err(), "{name}");
    }
}

#[test]
fn path_and_snapshot_budgets_include_the_boundary() {
    let path = format!("buttons/{}a.json", "sub/".repeat(16));
    assert_eq!(tree::kind(&path).unwrap(), "buttons");
    for bad in [
        "pages/.local/foo.yml",
        "profiles/.temporary.json",
        &format!("buttons/{}a.json", "sub/".repeat(17)),
        &format!("buttons/{}.yaml", "x".repeat(1024)),
    ] {
        assert!(tree::kind(bad).is_err(), "{bad}");
    }

    let mut budget = Budget::default();
    for _ in 0..16 {
        budget.charge(&path, 1024 * 1024).unwrap();
    }
    assert!(budget.charge(&path, 1).is_err());
    let mut budget = Budget::default();
    for _ in 0..4096 {
        budget.charge(&path, 0).unwrap();
    }
    assert!(budget.charge(&path, 0).is_err());
}

#[test]
fn reject_oversize_inputs_and_unsafe_paths() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let big = vec![b' '; 1024 * 1024 + 1];
    fs::write(root.join("machines.yaml"), &big).unwrap();
    assert!(read(root).is_err());
    assert!(parse(&Files::from([("machines.yaml".into(), big)])).is_err());
    for path in [
        "buttons/../x.yaml",
        "/buttons/x.json",
        "buttons//foo.yml",
        "buttons/./a.yaml",
        "buttons/.git/file.yaml",
        "buttons/a\\b.yaml",
        "buttons/c:/x.yml",
        "buttons/bad\0.yaml",
        "pages/x.txt",
        "unmanaged.yaml",
        &format!("buttons/{}x.yaml", "dir/".repeat(32)),
    ] {
        assert!(parse(&files(&[(path, "id: x")])).is_err(), "{path:?}");
    }
    let deep = format!("buttons/{}", "dir/".repeat(32));
    fs::create_dir_all(root.join(&deep)).unwrap();
    fs::remove_file(root.join("machines.yaml")).unwrap();
    assert!(read(root).is_err());
}

#[test]
fn yaml_and_json_load_by_id_and_round_trip_as_canonical_yaml() {
    let input = files(&[
        (
            "buttons/a/horn.yml",
            "id: tpl.horn\nnotes: '001'\nlabel: 'true'\nicon: assets/horn.svg\nactions: [home, {delay_ms: 20}, back]\n",
        ),
        (
            "buttons/z.json",
            r#"{"id":"a","active_when":{"state":"pc.os","eq":"true"}}"#,
        ),
        (
            "pages/my-page.json",
            r#"{"id":"main","placements":[{"button":"tpl.horn","at":{"col":0,"row":1}}]}"#,
        ),
        ("profiles/desktop.yaml", "id: studio\nhome: main"),
        (
            "connectors/home/local.json",
            r#"{"type":"home_assistant","id":"ha","url":"ws://home.local:8123/api/websocket","token":{"secret":"ha_token"}}"#,
        ),
        (
            "connectors/wake.yml",
            "type: wake_on_lan\nid: wol\nmembers:\n  desk: {mac: '00:11:22:33:44:55', destination: '192.168.1.255:9'}",
        ),
        (
            "contexts.yaml",
            "- {id: z, profile: studio, when: {state: a.b, eq: false}}\n- {id: a, profile: studio, when: {state: a.b, eq: true}}\n",
        ),
        (
            "machines.yaml",
            "- {id: z, members: [b, a]}\n- {id: a, members: []}",
        ),
        ("app-aliases.yaml", "z: [Zulu]\na: [Apple]"),
    ]);
    let parsed = parse(&input).unwrap();
    assert_eq!(parsed.buttons.len(), 2);
    let output = canonical(&parsed).unwrap();
    let schemas = [
        ("app-aliases.yaml", "../schemas/app-aliases"),
        ("buttons/a.yaml", "../../schemas/button"),
        ("buttons/tpl.horn.yaml", "../../schemas/button"),
        ("connectors/ha.yaml", "../../schemas/connector"),
        ("connectors/wol.yaml", "../../schemas/connector"),
        ("contexts.yaml", "../schemas/contexts"),
        ("machines.yaml", "../schemas/machines"),
        ("pages/main.yaml", "../../schemas/page"),
        ("profiles/studio.yaml", "../../schemas/profile"),
    ];
    assert_eq!(
        output.keys().collect::<Vec<_>>(),
        schemas.map(|(name, _)| name)
    );
    for (name, schema) in schemas {
        let text = std::str::from_utf8(&output[name]).unwrap();
        assert!(
            text.starts_with(&format!(
                "# yaml-language-server: $schema={schema}.schema.json\n"
            )),
            "{text}"
        );
        assert!(text.ends_with('\n'), "{text}");
    }
    for name in ["contexts.yaml", "machines.yaml"] {
        let text = std::str::from_utf8(&output[name]).unwrap();
        assert!(text.find("id: a").unwrap() < text.find("id: z").unwrap());
    }
    assert_eq!(parse(&output).unwrap(), parsed);
    assert_eq!(canonical(&parse(&output).unwrap()).unwrap(), output);
    assert_eq!(canonical(&Config::default()).unwrap(), Files::new());
}

#[test]
fn partial_tree_keeps_scalar_types_and_notes_across_formats() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    fs::create_dir(root.join("buttons")).unwrap();
    let button = json!({
        "id": "true",
        "notes": "line one\n  indented: # literal\n",
        "actions": [{"connector": "demo", "action": "set", "params": {
            "values": [true, "true", null, "null", "-1", "3e5", "001", 0.125, "off", "a: b", ""]
        }}]
    });
    fs::write(root.join("buttons/a.json"), button.to_string()).unwrap();
    let parsed = parse(&read(root).unwrap()).unwrap();
    assert_eq!(parsed, config(json!({"buttons":{"true":button}})));
    let encoded = canonical(&parsed).unwrap();
    assert_eq!(parse(&encoded).unwrap(), parsed);
    assert!(root.join("buttons/a.json").exists());
    assert!(!root.join("buttons/true.yaml").exists());
}

#[test]
fn canonical_never_returns_yaml_outside_the_yaml_decoder_budget() {
    let mut nested = json!(0);
    for _ in 0..70 {
        nested = Value::Array(vec![nested]);
    }
    let button = json!({
        "id": "deep",
        "actions": [{"connector": "demo", "action": "set", "params": {"nested": nested}}]
    });
    let parsed = parse(&files(&[("buttons/deep.json", &button.to_string())])).unwrap();
    match canonical(&parsed) {
        Ok(output) => assert!(parse(&output).is_ok_and(|config| config == parsed)),
        Err(error) => assert!(error.to_string().contains("buttons/deep.yaml"), "{error}"),
    }
}

#[test]
fn diagnostics_include_filename_position_and_model_reason() {
    for (name, data, reason, line) in [
        (
            "buttons/foo.yml",
            "id: x\nicon: bad\n",
            "unrecognized asset reference",
            2,
        ),
        (
            "buttons/foo.yaml",
            "id: x\nactive_when: {state: a.b, exists: 42}\n",
            "needs a boolean",
            2,
        ),
        ("pages/foo.json", "{\n\"id\": \"BAD\"}", "invalid id", 2),
        ("buttons/foo.json", "id: yaml", "expected", 1),
    ] {
        let err = parse(&files(&[(name, data)])).unwrap_err().to_string();
        assert!(err.contains(name) && err.contains(reason), "{err}");
        assert!(
            err.contains(&format!("line {line}, column "))
                || err.contains(&format!("line {line} column ")),
            "{err}"
        );
    }
}

#[test]
fn rejects_aliases_multiple_documents_repeated_fields_and_invalid_utf8() {
    for data in [
        "id: a\n---\nid: b",
        "id: &id x\nnotes: *id",
        "id: a\nid: b",
        "id: x\nunknown: 1",
    ] {
        assert!(parse(&files(&[("buttons/x.yml", data)])).is_err(), "{data}");
    }
    assert!(parse(&Files::from([("buttons/foo.yml".into(), vec![255])])).is_err());
}

#[test]
fn reports_both_origins_for_duplicate_ids_including_lists() {
    for (input, first, second) in [
        (
            files(&[
                (
                    "connectors/1.yml",
                    "type: external\nid: x\ntoken: {secret: ext}",
                ),
                (
                    "connectors/2.yml",
                    "type: webhook\nid: x\nurl: https://example.com",
                ),
            ]),
            "connectors/1.yml",
            "connectors/2.yml",
        ),
        (
            files(&[
                ("buttons/1.json", r#"{"id":"x"}"#),
                ("buttons/sub/2.yml", "id: x"),
            ]),
            "buttons/1.json",
            "buttons/sub/2.yml",
        ),
        (
            files(&[(
                "machines.yaml",
                "- {id: x, members: []}\n- {id: x, members: []}",
            )]),
            "machines.yaml[0]",
            "machines.yaml[1]",
        ),
        (
            files(&[(
                "contexts.yaml",
                "- {id: x, profile: p, when: {state: a.b, eq: 1}}\n- {id: x, profile: p, when: {state: a.b, eq: 2}}",
            )]),
            "contexts.yaml[0]",
            "contexts.yaml[1]",
        ),
    ] {
        let error = parse(&input).unwrap_err().to_string();
        for needle in ["duplicate", "x", first, second] {
            assert!(error.contains(needle), "{error}");
        }
    }
}

#[test]
fn connector_diagnostics_keep_the_source_but_omit_credentials() {
    for (name, data) in [
        (
            "connectors/auth.yml",
            "type: external\nid: x\ntoken: do-not-print",
        ),
        (
            "connectors/auth.json",
            r#"{"type":"external","id":"x","token":"do-not-print"}"#,
        ),
        (
            "connectors/url.yml",
            "type: webhook\nid: x\nurl: https://do-not-print@host",
        ),
    ] {
        let error = parse(&files(&[(name, data)])).unwrap_err();
        assert!(error.to_string().contains(name));
        assert!(!format!("{error} {error:?}").contains("do-not-print"));
    }
}

#[test]
fn plan_changes_never_echo_invalid_connector_credentials() {
    for draft in [
        json!({"connectors":{"hook":{"type":"webhook","id":"hook","url":"https://host/?key=do-not-print"}}}),
        json!({
            "connectors":{"hook":{"type":"webhook","id":"hook","url":"https://host"}},
            "buttons":{"go":{"id":"go","actions":[{"connector":"hook","action":"send","params":{"headers":{"Authorization":"do-not-print"}}}]}}
        }),
    ] {
        let invalid = config(draft);
        for changes in [
            diff(&Config::default(), &invalid),
            diff(&invalid, &Config::default()),
        ] {
            assert!(!format!("{changes:?}").contains("do-not-print"));
        }
    }
}

#[test]
fn connector_diff_tracks_additions_and_reference_changes_by_id() {
    let hooks = |name| {
        parse(&files(&[(
            "connectors/notify.yml",
            &format!(
                "type: webhook\nid: hook\nurl: https://host/post\nsecrets: [{{secret: {name}}}]"
            ),
        )]))
        .unwrap()
    };
    let old = hooks("before");
    assert_eq!(diff(&Config::default(), &old)[0].path, "/connectors/hook");
    assert_eq!(
        diff(&old, &hooks("after")),
        [Change {
            path: "/connectors/hook/secrets/0/secret".into(),
            before: Some(json!("before")),
            after: Some(json!("after")),
        }]
    );
}

#[test]
fn validation_reports_all_broken_references_with_original_sources() {
    let err = parse(&files(&[
        (
            "buttons/sub/show.yaml",
            "id: open\nactions: [{navigate: gone}]",
        ),
        ("profiles/p.json", r#"{"id":"base","home":"absent"}"#),
    ]))
    .unwrap_err()
    .to_string();
    for needle in [
        "buttons/sub/show.yaml",
        "buttons/open",
        "navigate",
        "gone",
        "profiles/p.json",
        "profiles/base",
        "home",
        "absent",
    ] {
        assert!(err.contains(needle), "{err}");
    }
    let invalid = config(json!({"pages":{"wrong":{"id":"main"}}}));
    assert!(
        canonical(&invalid)
            .unwrap_err()
            .to_string()
            .contains("pages/wrong")
    );
}

#[test]
fn diff_uses_escaped_json_pointers_and_distinguishes_gaps_from_null() {
    let before = config(
        json!({"buttons":{"a":{"id":"a","label":"A","notes":"old","actions":[{"connector":"demo","action":"run","params":{"a~/b":null}}, "home"]}}}),
    );
    let after = config(
        json!({"buttons":{"a":{"id":"a","notes":"new","actions":[{"connector":"demo","action":"run","params":{"a~/b":42}}]}},"pages":{"p":{"id":"p"}}}),
    );
    assert!(diff(&before, &before).is_empty());
    let changes = diff(&before, &after);
    let change = |path: &str, before, after| Change {
        path: path.into(),
        before,
        after,
    };
    assert_eq!(
        changes,
        [
            change(
                "/buttons/a/actions/0/params/a~0~1b",
                Some(Value::Null),
                Some(json!(42))
            ),
            change("/buttons/a/actions/1", Some(json!("home")), None),
            change("/buttons/a/label", Some(json!("A")), None),
            change("/buttons/a/notes", Some(json!("old")), Some(json!("new"))),
            change("/pages/p", None, Some(json!({"id":"p"}))),
        ]
    );
    assert_eq!(
        serde_json::from_value::<Vec<Change>>(serde_json::to_value(&changes).unwrap()).unwrap(),
        changes
    );
    assert_eq!(
        diff(&after, &before),
        changes
            .into_iter()
            .map(|c| change(&c.path, c.after, c.before))
            .collect::<Vec<_>>()
    );
}
