//! Accounts on this computer. `id` and `getent` know those from directories too, which
//! `/etc/passwd` doesn't have.

use crate::desktop::Account;
use crate::desktop::certificates::hash_of;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// What it takes to run something as someone.
#[derive(Debug, Clone)]
pub struct Person {
    pub account: Account,
    pub uid: u32,
    pub gid: u32,
    pub group_ids: Vec<u32>,
    pub home: PathBuf,
    pub shell: PathBuf,
}

impl Person {
    /// Makes an account with a home and without a password.
    pub fn create(name: &str) -> Result<Self, String> {
        let id = uid_for(name).to_string();
        let run = |program: &str, arguments: &[&str]| {
            let mut command = Command::new(program);
            command.args(arguments).args(["--", name]);
            let output = command.stdin(Stdio::null()).output();
            output.map_err(|reason| format!("Can't run {program}: {reason}"))
        };
        run("groupadd", &["--gid", &id])?;
        let mut settings = vec!["--uid", &id, "--gid", &id, "--create-home"];
        settings.extend(["--shell", "/bin/bash", "--no-log-init"]);
        let output = run("useradd", &settings)?;
        // It fails if the same person signs in twice at once.
        Self::find(name).ok_or_else(|| {
            let said = String::from_utf8_lossy(&output.stderr);
            log!("Can't make the account {name}: {}", said.trim_end());
            "Your account couldn't be created. Contact your administrator.".into()
        })
    }

    /// None if there is no such account.
    pub fn find(name: &str) -> Option<Self> {
        // These would also take a number for a name, with a sign or spaces before it.
        let number = name.trim_start().trim_start_matches(['+', '-']);
        if number.is_empty() || number.chars().all(|letter| letter.is_ascii_digit()) {
            return None;
        }
        let entry = run(Command::new("getent").args(["passwd", "--", name]));
        let entry: Vec<&str> = entry.trim_end().split(':').collect();
        let [name, _, uid, gid, _, home, shell] = entry[..] else {
            return None;
        };
        let group_ids = id(&["-G", "--", name]);
        Some(Self {
            account: Account {
                name: name.into(),
                // Groups from Windows networks can have spaces in their names.
                groups: id(&["-Gnz", "--", name]),
                picture: None,
            },
            uid: uid.parse().ok()?,
            gid: gid.parse().ok()?,
            group_ids: group_ids
                .iter()
                .flat_map(|ids| ids.split(' '))
                .map(|id| id.parse().ok())
                .collect::<Option<_>>()?,
            home: home.into(),
            // An empty one means this.
            shell: if shell.is_empty() { "/bin/sh" } else { shell }.into(),
        })
    }
}

/// The user ID of an account that Fae makes. It is the same on all servers, so that people's files
/// belong to them everywhere. These numbers are far from those that others give out.
pub fn uid_for(name: &str) -> u32 {
    let hash = hash_of(name.as_bytes());
    let number = u64::from_be_bytes(hash[..8].try_into().expect("it is longer"));
    1_000_000_000 + u32::try_from(number % 1_000_000_000).expect("it is smaller")
}

/// Something that changes when the account's password does, or when it is locked. None if this
/// computer doesn't have the password. Only root can ask.
pub fn password_mark(name: &str) -> Option<[u8; 32]> {
    let entry = run(Command::new("getent").args(["shadow", "--", name]));
    let mut parts = entry.split(':');
    let password = parts.nth(1)?;
    let changed = parts.next()?;
    Some(hash_of(format!("{password}:{changed}").as_bytes()))
}

fn id(what: &[&str]) -> Vec<String> {
    run(Command::new("id").args(what))
        .split(['\0', '\n'])
        .filter(|name| !name.is_empty())
        .map(Into::into)
        .collect()
}

fn run(command: &mut Command) -> String {
    let answer = command.output().map(|output| output.stdout);
    String::from_utf8_lossy(&answer.unwrap_or_default()).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_ids_never_change() {
        assert_ne!(uid_for("ana"), uid_for("bo"));
        assert_eq!(uid_for("ana"), 1_311_283_018);
    }

    #[test]
    fn accounts_are_found_by_name_only() {
        let root = Person::find("root").unwrap();
        assert_eq!((root.uid, &root.account.name[..]), (0, "root"));
        assert!(root.group_ids.contains(&0) && root.account.groups.contains(&"root".into()));
        for wrong in [
            "",
            "0",
            "+0",
            " 0",
            "-0",
            " +0",
            "nobody-has-this-name",
            "-x",
            "root:",
        ] {
            assert!(Person::find(wrong).is_none(), "{wrong}");
        }
    }
}
