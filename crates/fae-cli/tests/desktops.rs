//! Runs `fae start`, `fae list` and `fae stop` without needing Xwayland or a GPU.
#![cfg(target_os = "linux")]

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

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
    for (arguments, answer) in [
        (&["stop"][..], "You have no desktops"),
        (&["stop", ":32"], "Desktop :32 isn't running"),
        (&["stop", "work"], "Desktop work isn't running"),
    ] {
        let (worked, text) = fae(arguments);
        assert!(!worked && text.contains(answer), "{text}");
    }
}

#[test]
fn wrong_requests_are_refused() {
    for arguments in [
        &["start", "computer:5"][..],
        &["start", "computer:work"],
        &["start", "jdf/work"],
        &["start", "work", "--name", "play"],
        &["start", "--name", "jdf/work"],
        &["start", "--size", "0x0"],
        // The others are refused before Fae would start a service, and that would go on after the test.
        &["start", "--local", "--gpu", "/no/such/gpu"],
    ] {
        let (worked, text) = fae(arguments);
        assert!(!worked && !text.is_empty(), "{arguments:?}: {text}");
    }
}

/// The same with settings of their own, for someone who enters this.
fn with_settings(folder: &Path, arguments: &[&str], entered: &str) -> (bool, String) {
    let mut fae = Command::new(env!("CARGO_BIN_EXE_fae"))
        .args(arguments)
        .env("XDG_STATE_HOME", folder.join("state"))
        .env("XDG_CONFIG_HOME", folder.join("config"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // It may have ended without reading it.
    let _ = fae.stdin.take().unwrap().write_all(entered.as_bytes());
    let output = fae.wait_with_output().unwrap();
    let text = [output.stdout, output.stderr].concat();
    (output.status.success(), String::from_utf8(text).unwrap())
}

#[test]
fn people_can_be_let_in_without_locking_oneself_out() {
    if Path::new("/etc/fae").exists() {
        // Root would change the settings of this computer.
        return;
    }
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("people");
    let _ = std::fs::remove_dir_all(&folder);
    let own = Command::new("id").arg("-un").output().unwrap().stdout;
    let own = String::from_utf8(own).unwrap();
    let own = own.trim();
    let password = "correct horse\n";
    for (arguments, entered, works, said) in [
        (&["service", "status"][..], "", true, "isn't running"),
        (&["user", "add", "andy"], "short\n", false, "at least 8"),
        (&["allow", "andy"], "", false, "doesn't know andy"),
        (&["user", "add", "andy"], password, true, "andy"),
        (&["user", "add", "andy"], password, false, "in use"),
        (&["allow", "andy", "32"], "", true, "watch desktop 32"),
        (&["group", "add", "team", "andy"], "", true, "team"),
        (&["block", "team"], "", true, "team"),
        (&["user", "list"], "", true, "blocked"),
        (&["block", own], "", false, "block yourself"),
        (&["user", "add", own], password, true, own),
        (&["auth", "remove", "password"], "", false, "only way"),
        (&["user", "remove", own], "", false, "yourself"),
        (&["user", "remove", "andy"], "", true, "andy"),
        (&["disallow", "andy"], "", false, "isn't allowed"),
    ] {
        let (worked, text) = with_settings(&folder, arguments, entered);
        assert!(
            worked == works && text.contains(said),
            "{arguments:?}: {text}"
        );
    }
}
