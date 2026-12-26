//! How people say which desktop they mean, and where it is.

use crate::link::{self, Link, Place};
use serde::{Deserialize, Serialize};
use std::fmt::{self, Display, Formatter};
use std::str::FromStr;

/// What a person calls a desktop, such as `work`. Two people can use the same name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Name(String);

impl FromStr for Name {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let allowed = |letter: char| letter.is_alphanumeric() || "-_".contains(letter);
        // A slash will separate a person from their desktop, as in `jdf/work`.
        if text.is_empty() || text.len() > 64 || !text.chars().all(allowed) {
            return Err("use up to 64 letters, digits, - and _".into());
        }
        if text.starts_with('-') || text.chars().all(|letter| letter.is_ascii_digit()) {
            return Err("it can't start with - or be a number, which means a display".into());
        }
        Ok(Self(text.to_owned()))
    }
}

impl Display for Name {
    fn fmt(&self, text: &mut Formatter) -> fmt::Result {
        text.write_str(&self.0)
    }
}

/// A person's way to say which desktop they mean.
#[derive(Debug, Clone, PartialEq)]
pub enum Which {
    Display(u32),
    Name(Name),
}

impl FromStr for Which {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        if let Ok(display) = text.strip_prefix(':').unwrap_or(text).parse() {
            return Ok(Self::Display(display));
        }
        let name = text.parse().map(Self::Name);
        name.map_err(|_| "write a name, such as work, or a number, such as 32".into())
    }
}

impl Display for Which {
    fn fmt(&self, text: &mut Formatter) -> fmt::Result {
        match self {
            Self::Display(display) => write!(text, ":{display}"),
            Self::Name(name) => write!(text, "{name}"),
        }
    }
}

/// Where a desktop is.
#[derive(Debug, Clone, PartialEq)]
pub enum Address {
    /// On this computer, such as `work` or `:32`. None means the only desktop here.
    Here(Option<Which>),
    /// On another computer, such as `me@server:32`. Whatever Fae has there says how to sign in.
    There {
        account: Option<String>,
        computer: String,
        desktop: Option<Which>,
    },
    /// On a computer that `ssh` knows, such as `ssh://me@server:32`.
    OverSsh {
        computer: String,
        desktop: Option<Which>,
    },
    Link(Link),
    /// At this port of another computer, such as `fae://jdf@server:9000/work`, or at that of the managed
    /// service.
    Service {
        account: Option<String>,
        place: Place,
        desktop: Option<Which>,
    },
}

impl Address {
    /// Where a desktop on another computer would answer by itself. None if that isn't known.
    pub fn own_port(&self) -> Option<Place> {
        let Self::There {
            computer,
            desktop: Some(Which::Display(display)),
            ..
        } = self
        else {
            return None;
        };
        Some(Place {
            computer: computer.clone(),
            port: display.checked_add(8000)?.try_into().ok()?,
        })
    }
}

/// The port of the managed service, unless someone says otherwise.
pub const SERVICE: u16 = 443;

/// The port of a person's own daemon, unless they say otherwise.
pub const OWN_DAEMON: u16 = 8443;

/// What people write in front if they want SSH.
const SSH: &str = "ssh://";

/// The account and the computer in `me@server`.
fn split(text: &str) -> (Option<String>, String) {
    match text.rsplit_once('@') {
        Some((account, computer)) => (Some(account.into()), computer.into()),
        None => (None, text.into()),
    }
}

fn service(text: &str) -> Option<Address> {
    let text = text.strip_prefix(link::START)?;
    let (server, desktop) = text.split_once('/').unwrap_or((text, ""));
    // Accounts from some directories have an @ in their name.
    let (account, computer) = match server.rsplit_once('@') {
        Some((account, computer)) => (Some(account.to_owned()), computer),
        None => (None, server),
    };
    let start = link::START;
    let place = format!("{start}{computer}").parse();
    let place: Place = place
        .or_else(|_| format!("{start}{computer}:{SERVICE}").parse())
        .ok()?;
    if account.as_deref() == Some("") {
        return None;
    }
    Some(Address::Service {
        account,
        place,
        desktop: match desktop {
            "" => None,
            desktop => Some(desktop.parse().ok()?),
        },
    })
}

/// As someone would write it, so that it can be read again.
impl Display for Address {
    fn fmt(&self, text: &mut Formatter) -> fmt::Result {
        let number_or_name = |desktop: &Option<Which>| match desktop {
            Some(Which::Display(number)) => number.to_string(),
            Some(Which::Name(name)) => name.to_string(),
            None => String::new(),
        };
        match self {
            Self::Here(desktop) => text.write_str(&number_or_name(desktop)),
            Self::There {
                account,
                computer,
                desktop,
            } => {
                if let Some(account) = account {
                    write!(text, "{account}@")?;
                }
                let desktop = number_or_name(desktop);
                if computer.contains(':') {
                    write!(text, "[{computer}]:{desktop}")
                } else {
                    write!(text, "{computer}:{desktop}")
                }
            }
            Self::OverSsh { computer, desktop } => {
                let (account, computer) = split(computer);
                let there = Self::There {
                    account,
                    computer,
                    desktop: desktop.clone(),
                };
                write!(text, "{SSH}{there}")
            }
            Self::Link(link) => link.fmt(text),
            Self::Service {
                account,
                place,
                desktop,
            } => {
                let place = place.to_string();
                let server = place.strip_prefix(link::START).unwrap_or(&place);
                let port = format!(":{SERVICE}");
                let server = server.strip_suffix(&port).unwrap_or(server);
                text.write_str(link::START)?;
                if let Some(account) = account {
                    write!(text, "{account}@")?;
                }
                text.write_str(server)?;
                match desktop {
                    Some(_) => write!(text, "/{}", number_or_name(desktop)),
                    None => Ok(()),
                }
            }
        }
    }
}

impl FromStr for Address {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        if text.starts_with(link::START) {
            return if text.contains('#') {
                text.parse().map(Self::Link)
            } else {
                service(text).ok_or_else(|| "write it as in fae://server:8032".into())
            };
        }
        let (uses_ssh, text) = match text.strip_prefix(SSH) {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let (computer, desktop) = match text.rsplit_once(':') {
            Some(parts) => parts,
            // Only computers have these in their names, so it is the only desktop there.
            None if uses_ssh || text.contains(['.', '@']) => (text, ""),
            None => ("", text),
        };
        // As an option, it could make ssh run something.
        if computer.starts_with('-') || computer.contains(char::is_whitespace) {
            return Err("that is not the name of a computer".into());
        }
        let desktop = match desktop {
            "" => None,
            desktop => {
                let desktop = desktop.parse();
                Some(desktop.map_err(|_| "write it as in server:32, or paste a link")?)
            }
        };
        if computer.is_empty() && !uses_ssh {
            return Ok(Self::Here(desktop));
        }
        // IPv6 addresses are in brackets, which ssh does not want.
        let computer = computer.replace(['[', ']'], "");
        let (account, name) = split(&computer);
        if name.is_empty() || account.as_deref() == Some("") {
            return Err("write it as in me@server:32".into());
        }
        Ok(if uses_ssh {
            Self::OverSsh { computer, desktop }
        } else {
            Self::There {
                account,
                computer: name,
                desktop,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_checked() {
        for right in ["work", "gpu-2", "büro", "3d"] {
            assert!(right.parse::<Name>().is_ok(), "{right}");
        }
        for wrong in ["", "32", ":32", "jdf/work", "..", "-x", "a b"] {
            assert!(wrong.parse::<Name>().is_err(), "{wrong}");
        }
    }

    #[test]
    fn addresses_are_understood() {
        let name = |name: &str| Some(Which::Name(Name(name.into())));
        for (text, computer, desktop) in [
            ("work", None, name("work")),
            ("32", None, Some(Which::Display(32))),
            (":32", None, Some(Which::Display(32))),
            ("server:work", Some("server"), name("work")),
            ("me@server:32", Some("me@server"), Some(Which::Display(32))),
            ("server:", Some("server"), None),
            ("10.0.0.7", Some("10.0.0.7"), None),
            ("me@server", Some("me@server"), None),
            (
                "me@[fe80::1]:3",
                Some("me@fe80::1"),
                Some(Which::Display(3)),
            ),
        ] {
            let check = |text: &str, address: Address| {
                assert_eq!(address.to_string().parse(), Ok(address.clone()), "{text}");
                assert_eq!(text.parse(), Ok(address), "{text}");
            };
            let Some(whole) = computer.map(str::to_owned) else {
                check(text, Address::Here(desktop));
                continue;
            };
            let (account, computer) = split(&whole);
            let there = Address::There {
                account,
                computer,
                desktop: desktop.clone(),
            };
            check(text, there);
            // SSH is only for those who ask for it.
            let over_ssh = Address::OverSsh {
                computer: whole,
                desktop,
            };
            check(&format!("ssh://{text}"), over_ssh);
        }
        for (text, account, computer, port, desktop) in [
            ("fae://server", None, "server", 443, None),
            ("fae://server:8032", None, "server", 8032, None),
            (
                "fae://jdf@server/work",
                Some("jdf"),
                "server",
                443,
                name("work"),
            ),
            (
                "fae://a@b.c@server:8443/3",
                Some("a@b.c"),
                "server",
                8443,
                Some(Which::Display(3)),
            ),
            ("fae://jdf@[fe80::1]/", Some("jdf"), "fe80::1", 443, None),
        ] {
            let address = Address::Service {
                account: account.map(str::to_owned),
                place: Place {
                    computer: computer.into(),
                    port,
                },
                desktop,
            };
            assert_eq!(address.to_string().parse(), Ok(address.clone()), "{text}");
            assert_eq!(text.parse(), Ok(address), "{text}");
        }
        for wrong in [
            "-oProxyCommand=x:32",
            "a b:32",
            "server:a;b",
            "-o.x",
            "server:$(x)",
            "@server:32",
            "ssh://",
            "ssh://:32",
            "ssh://-oProxyCommand=x:32",
            "fae://",
            "fae://@a",
            "fae://a b",
            "fae://a/b/c",
            "fae://a:1/#short",
        ] {
            assert!(wrong.parse::<Address>().is_err(), "{wrong}");
        }
    }
}
