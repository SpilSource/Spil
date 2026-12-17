use std::process::Command;

#[test]
fn rejects_unknown_codegen_flags_instead_of_overwriting_outputs() {
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["codegen", "--chek"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--chek"));
}
