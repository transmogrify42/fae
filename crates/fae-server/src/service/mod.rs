//! The managed service, for desktops of many people.
//!
//! It has two parts. [`run`] is the one that the network can reach. It runs as an account of its
//! own that can do nothing else. [`login`] runs as root and only listens to the first one. For
//! each connection it starts a process with [`login_one`], which asks PAM who someone is, checks
//! the policies, and starts desktops as that person.
//!
//! What a person and their desktop say to each other doesn't go through anything that runs as
//! root: a program that runs as that person passes it on.

mod accounts;
mod api;
mod authorities;
pub(crate) mod certificates;
mod devices;
#[cfg(test)]
mod documented;
mod front;
mod gateway;
mod history;
mod kerberos;
mod limits;
mod load;
pub(crate) mod login;
mod notes;
pub(crate) mod openid;
mod orders;
mod pam;
pub(crate) mod people;
pub(crate) mod person;
mod pools;
mod power;
pub mod profiles;
mod rooms;
mod saml;
mod setup;
mod signed_xml;

use authorities::Authorities;
use std::time::{SystemTime, UNIX_EPOCH};

pub use front::{Settings, run};
pub(crate) use login::signed_in;
pub use login::{login, login_one, sign_out};
pub use orders::{ANNOUNCE, make_token, remove_token};
pub use setup::{key, remove, setup, trust};

/// The account of the part that the network can reach.
pub const ACCOUNT: &str = "fae";

/// Where the two parts meet.
const SOCKET: &str = "/run/fae/login";

/// What only root can read, and what only has to last until this computer restarts.
const STATE: &str = "/run/fae/private";

const AUDIT: &str = "/var/log/fae/audit.jsonl";

/// Whether an administrator has set Fae up for everyone here, and it runs.
pub fn is_running() -> bool {
    // Only the service itself may use it, which others learn while it is there.
    let answer = std::os::unix::net::UnixStream::connect(SOCKET);
    answer.map_or_else(
        |reason| reason.kind() == std::io::ErrorKind::PermissionDenied,
        |_| true,
    )
}

/// The ways to sign in that only an administrator's files set up.
pub(crate) fn other_ways() -> Result<Vec<&'static str>, String> {
    let ways = Ways::load()?;
    let all = [
        (ways.has_passwords(), "Password of the account"),
        (ways.saml.is_some(), "SAML"),
        (ways.kerberos.is_some(), "Kerberos"),
    ];
    Ok(all
        .into_iter()
        .filter_map(|(is_on, name)| is_on.then_some(name))
        .collect())
}

/// In seconds.
fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| now.as_secs())
}

/// How people can sign in, apart from passwords, and which computers are managed.
#[derive(Default)]
struct Ways {
    provider: Option<openid::Settings>,
    saml: Option<saml::Settings>,
    certificates: Option<certificates::Settings>,
    kerberos: Option<kerberos::Settings>,
    devices: Option<devices::Settings>,
}

impl Ways {
    fn load() -> Result<Self, String> {
        let ways = Self {
            provider: openid::Settings::load()?,
            saml: saml::Settings::load()?,
            certificates: certificates::Settings::load()?,
            kerberos: kerberos::Settings::load()?,
            devices: devices::Settings::load()?,
        };
        if ways.provider.is_some() && ways.saml.is_some() {
            return Err("Use either openid.toml or saml.toml, not both".into());
        }
        Ok(ways)
    }

    /// What people call the provider with a page of its own.
    fn provider_name(&self) -> Option<&str> {
        let openid = self.provider.as_ref().map(|provider| &provider.name);
        let name = openid.or(self.saml.as_ref().map(|provider| &provider.name));
        name.map(String::as_str)
    }

    /// Whether someone who says this goes to the provider's page. Someone who gives a name wants to
    /// use its password.
    fn leads_away(&self, account: &str, return_to: &str) -> bool {
        self.provider_name().is_some()
            && !return_to.is_empty()
            && (account.is_empty() || !self.has_passwords())
    }

    /// Everyone whose certificates mean something here.
    fn authorities(&self) -> impl Iterator<Item = Authorities<'_>> {
        let of_people = self.certificates.as_ref().map(|way| way.authorities());
        let of_devices = self
            .devices
            .as_ref()
            .and_then(devices::Settings::authorities);
        of_people.into_iter().chain(of_devices)
    }

    /// Whether people can use the password of their account. Each other way can turn that off.
    fn has_passwords(&self) -> bool {
        self.provider.as_ref().is_none_or(|way| way.passwords)
            && self.saml.as_ref().is_none_or(|way| way.passwords)
            && self.certificates.as_ref().is_none_or(|way| way.passwords)
            && self.kerberos.as_ref().is_none_or(|way| way.passwords)
    }
}
