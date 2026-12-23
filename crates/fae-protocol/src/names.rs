//! How people say which desktop they mean, and where it is.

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

/// A desktop on this or another computer, such as `work`, `:32` or `me@server:32`.
#[derive(Debug, Clone, PartialEq)]
pub struct Address {
    /// A computer that `ssh` knows, or None for this one.
    pub computer: Option<String>,
    /// None means the only desktop there.
    pub desktop: Option<Which>,
}

impl FromStr for Address {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let (computer, desktop) = text.rsplit_once(':').unwrap_or(("", text));
        // As an option, it could make ssh run something.
        if computer.starts_with('-') || computer.contains(char::is_whitespace) {
            return Err("that is not the name of a computer".into());
        }
        // IPv6 addresses are in brackets, which ssh does not want.
        let computer = computer.replace(['[', ']'], "");
        let desktop = match desktop {
            "" => None,
            desktop => Some(desktop.parse()?),
        };
        Ok(Self {
            computer: (!computer.is_empty()).then_some(computer),
            desktop,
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
            ("me@[fe80::1]:3", Some("me@fe80::1"), Some(Which::Display(3))),
        ] {
            let computer = computer.map(str::to_owned);
            assert_eq!(text.parse(), Ok(Address { computer, desktop }), "{text}");
        }
        for wrong in ["-oProxyCommand=x:32", "a b:32", "server:a;b", "server:$(x)"] {
            assert!(wrong.parse::<Address>().is_err(), "{wrong}");
        }
    }
}
