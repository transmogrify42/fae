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
mod certificates;
mod front;
mod kept;
mod kerberos;
mod limits;
mod login;
mod openid;
mod pam;
mod people;
mod setup;

pub use front::{Settings, run};
pub use login::{login, login_one};
pub use setup::{remove, setup};

/// The account of the part that the network can reach.
pub const ACCOUNT: &str = "fae";

/// Where the two parts meet.
const SOCKET: &str = "/run/fae/login";

/// What only root can read, and what only has to last until this computer restarts.
const STATE: &str = "/run/fae/private";

const AUDIT: &str = "/var/log/fae/audit.jsonl";

/// How people can sign in, apart from passwords.
#[derive(Default)]
struct Ways {
    provider: Option<openid::Settings>,
    certificates: Option<certificates::Settings>,
    kerberos: Option<kerberos::Settings>,
}

impl Ways {
    fn load() -> Result<Self, String> {
        Ok(Self {
            provider: openid::Settings::load()?,
            certificates: certificates::Settings::load()?,
            kerberos: kerberos::Settings::load()?,
        })
    }

    /// Whether people can use the password of their account. Each other way can turn that off.
    fn has_passwords(&self) -> bool {
        self.provider.as_ref().is_none_or(|way| way.passwords)
            && self.certificates.as_ref().is_none_or(|way| way.passwords)
            && self.kerberos.as_ref().is_none_or(|way| way.passwords)
    }
}
