//! Signing in with a Kerberos ticket, such as from Active Directory or FreeIPA.

use super::accounts::{self, Identity, Rule};
use serde::Deserialize;
use std::path::{Path, PathBuf};

const FILE: &str = "/etc/fae/kerberos.toml";

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Settings {
    /// Whose people have the accounts with their names. Others can come with tickets too, if
    /// this realm trusts theirs.
    realm: String,
    keytab: Option<PathBuf>,
    #[serde(default = "accounts::yes")]
    pub passwords: bool,
    #[serde(default)]
    accounts: Vec<Rule>,
}

impl Settings {
    pub fn load() -> Result<Option<Self>, String> {
        accounts::load(Path::new(FILE), |settings: &Self| {
            accounts::check(&settings.accounts)?;
            if settings.accounts.iter().any(Rule::has_group) {
                return Err("accounts: Kerberos doesn't say which groups people are in".into());
            }
            Ok(())
        })
    }

    pub fn identify(&self, ticket: &[u8]) -> Result<Identity, String> {
        let person = fae_kerberos::check(ticket, self.keytab.as_deref()).map_err(|reason| {
            log!("Someone's Kerberos ticket is refused: {reason}");
            "Your Kerberos ticket isn't valid here. Get a new one, or ask your administrator."
        })?;
        accounts::find(&self.accounts, Some(&self.realm), &person, Vec::new())
    }
}
