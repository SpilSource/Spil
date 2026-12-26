use std::process::{Command, Output};

pub(super) fn run(dir: &tempfile::TempDir, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_spil"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

pub(super) fn ok(dir: &tempfile::TempDir, args: &[&str]) -> String {
    let output = run(dir, args);
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}
