//! The account that runs this program.

use super::system;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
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

/// The folder for what someone has set up themselves.
pub fn settings() -> Option<PathBuf> {
    system::settings_folder()
}
