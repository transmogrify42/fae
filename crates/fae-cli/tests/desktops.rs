//! Runs `fae start`, `fae list` and `fae stop` without needing Xwayland or a GPU.
#![cfg(target_os = "linux")]

use std::process::Command;

/// Runs `fae` for a person with no desktops, and returns whether it worked and its text.
fn fae(arguments: &[&str]) -> (bool, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_fae"))
        .args(arguments)
        .env("XDG_STATE_HOME", env!("CARGO_TARGET_TMPDIR"))
        .output()
        .unwrap();
    let text = [output.stdout, output.stderr].concat();
    (output.status.success(), String::from_utf8(text).unwrap())
}

#[test]
fn someone_without_desktops_is_told_so() {
    let (worked, text) = fae(&["list"]);
    assert!(worked && text.contains("no desktops"), "{text}");
    for arguments in [&["stop"][..], &["stop", ":32"], &["stop", "work"]] {
        let (worked, text) = fae(arguments);
        assert!(!worked && text.contains("You have no desktop"), "{text}");
    }
}

#[test]
fn wrong_requests_are_refused() {
    for arguments in [
        &["start", "computer:5"][..],
        &["start", "five"],
        &["start", "--name", "jdf/work"],
        &["start", "--size", "0x0"],
        &["start", "--gpu", "/no/such/gpu"],
    ] {
        let (worked, text) = fae(arguments);
        assert!(!worked && !text.is_empty(), "{arguments:?}: {text}");
    }
}

#[test]
fn a_daemon_needs_a_good_password_first() {
    let (worked, text) = fae(&["daemon", "status"]);
    assert!(worked && text.contains("isn't running"), "{text}");
    let (worked, text) = fae(&["daemon", "stop"]);
    assert!(!worked && text.contains("isn't running"), "{text}");
    // There is nothing to read, so the password is empty.
    let (worked, text) = fae(&["daemon", "start"]);
    assert!(!worked && text.contains("at least 8"), "{text}");
}
