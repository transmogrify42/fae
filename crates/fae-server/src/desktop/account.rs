//! The account that this program runs as.

use std::process::Command;
use std::sync::OnceLock;

pub struct Account {
    pub name: String,
    pub groups: Vec<String>,
}

/// `id` knows accounts from directories too, which `/etc/passwd` doesn't have.
pub fn account() -> &'static Account {
    static ACCOUNT: OnceLock<Account> = OnceLock::new();
    ACCOUNT.get_or_init(|| Account {
        name: ask("-un").pop().unwrap_or_else(|| "owner".into()),
        // Groups from Windows networks can have spaces in their names.
        groups: ask("-Gnz"),
    })
}

fn ask(what: &str) -> Vec<String> {
    let answer = Command::new("id").arg(what).output();
    let answer = answer.map(|output| output.stdout).unwrap_or_default();
    String::from_utf8_lossy(&answer)
        .split(['\0', '\n'])
        .filter(|name| !name.is_empty())
        .map(Into::into)
        .collect()
}
