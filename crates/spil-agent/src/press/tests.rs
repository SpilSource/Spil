mod hub;

use anyhow::Result;
use clap::Parser;

use super::load;
use crate::{cli::Cli, credentials::Credentials};

#[test]
fn press_requires_valid_profile_and_button_ids() {
    let parse = |profile: &str, button: &str| {
        Cli::try_parse_from([
            "spil-agent",
            "press",
            "--profile",
            profile,
            "--button",
            button,
        ])
    };
    assert!(parse("studio", "tpl.demo.mute").is_ok());
    for bad in ["Bad", "../desk", "a..b", &"a".repeat(129)] {
        assert!(parse(bad, "mic").is_err());
        assert!(parse("studio", bad).is_err());
    }
    for flag in ["--profile", "--button"] {
        assert!(Cli::try_parse_from(["spil-agent", "press", flag, "mic"]).is_err());
    }
}

#[test]
fn never_guesses_between_paired_machines() -> Result<()> {
    let data = tempfile::tempdir()?;
    let dir = data.path();
    assert!(load(dir, None).is_err());
    for machine in ["desk", "laptop"] {
        Credentials {
            machine: machine.into(),
            hub: "spil.local:7420".into(),
            fingerprint: "a".repeat(64),
            key: vec![1],
            cert: vec![2],
        }
        .save(dir)?;
    }
    assert!(load(dir, None).is_err());
    assert!(load(dir, Some("unknown")).is_err());
    assert_eq!(load(dir, Some("laptop"))?.machine, "laptop");
    Ok(())
}
