//! Accounts on this computer. `id` and `getent` know those from directories too, which
//! `/etc/passwd` doesn't have.

use super::certificates::hash_of;
use super::system;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Account {
    pub name: String,
    pub groups: Vec<String>,
    /// The address of one, from the provider that they signed in with.
    #[serde(default)]
    pub picture: Option<String>,
}

static ACCOUNT: OnceLock<Account> = OnceLock::new();

/// Who runs this program: its account, unless [`runs_for`] knows better.
pub fn account() -> &'static Account {
    ACCOUNT.get_or_init(|| Account {
        name: own_name(),
        groups: system::groups(),
        picture: None,
    })
}

/// The name of the account itself, whoever uses it.
pub fn own_name() -> String {
    system::person().unwrap_or_else(|| "owner".into())
}

/// Says who runs this program, if several people share its account. This has to come before
/// anything asks.
pub fn runs_for(person: Account) {
    let _ = ACCOUNT.set(person);
}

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

/// The folder for what someone has set up themselves.
pub fn settings() -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))?;
    Some(config.join("fae"))
}

#[cfg(test)]
mod tests {
    use super::*;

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
