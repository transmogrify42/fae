//! Runs the real `fae` command on whatever machine the tests run on.

use std::process::{Command, Stdio};

fn fae() -> Command {
    Command::new(env!("CARGO_BIN_EXE_fae"))
}

#[test]
fn both_report_formats_work_here() {
    let text = fae().arg("probe").output().unwrap();
    assert!(text.status.success());
    assert!(String::from_utf8(text.stdout).unwrap().contains("System"));

    let json = fae().args(["probe", "--json"]).output().unwrap();
    assert!(json.status.success());
    let report: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert!(report["system"]["os"].is_string());
    assert!(report["gpus"].is_array());
}

#[test]
fn a_reader_that_stops_early_is_not_a_crash() {
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let output = fae()
        .arg("probe")
        .stdout(writer)
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{errors}");
    assert!(!errors.contains("panicked"), "{errors}");
}
