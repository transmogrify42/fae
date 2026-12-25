//! Links that let someone into a desktop over the network, without signing in.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use std::fmt::{self, Display, Formatter};
use std::str::FromStr;

/// Proves that someone may connect.
pub type Secret = [u8; 16];

/// The SHA-256 hash of a desktop's certificate.
pub type Fingerprint = [u8; 32];

/// As people see and compare it.
pub fn shown(fingerprint: &Fingerprint) -> String {
    let bytes = fingerprint.iter();
    bytes.map(|byte| format!("{byte:02x}")).collect()
}

pub const START: &str = "fae://";

/// Where a desktop answers, such as `fae://server:8032`.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    /// A name or an IP address, without brackets.
    pub computer: String,
    pub port: u16,
}

impl Display for Place {
    fn fmt(&self, text: &mut Formatter) -> fmt::Result {
        let Self { computer, port } = self;
        if computer.contains(':') {
            write!(text, "{START}[{computer}]:{port}")
        } else {
            write!(text, "{START}{computer}:{port}")
        }
    }
}

impl Place {
    /// The same for a browser, which can't check the certificate by itself.
    pub fn for_browser(&self) -> String {
        for_browser(self)
    }
}

fn for_browser(address: &impl Display) -> String {
    address.to_string().replacen(START, "https://", 1)
}

/// Whether this can be a computer's name or address.
fn is_computer(text: &str) -> bool {
    let is_right = |letter: char| letter.is_alphanumeric() || "-._:%".contains(letter);
    !text.is_empty() && text.chars().all(is_right)
}

impl FromStr for Place {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let read = || {
            let place = text.strip_prefix(START)?;
            let place = place.strip_suffix('/').unwrap_or(place);
            let (computer, port) = place.rsplit_once(':')?;
            let computer = computer.strip_prefix('[').unwrap_or(computer);
            let computer = computer.strip_suffix(']').unwrap_or(computer);
            Some(Self {
                computer: is_computer(computer).then(|| computer.to_owned())?,
                port: port.parse().ok()?,
            })
        };
        read().ok_or_else(|| "write the computer and the port, such as fae://server:8032".into())
    }
}

/// Writes something as links do.
pub fn encode(proof: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(proof)
}

/// A link such as `fae://server:8032/#...`. The part after `#` holds the secret and the
/// fingerprint, so whoever has the link gets in, and only connects to the right desktop.
#[derive(Clone, PartialEq)]
pub struct Link {
    pub place: Place,
    pub secret: Secret,
    pub fingerprint: Fingerprint,
}

impl Display for Link {
    fn fmt(&self, text: &mut Formatter) -> fmt::Result {
        let proof = [&self.secret[..], &self.fingerprint].concat();
        write!(text, "{}/#{}", self.place, encode(&proof))
    }
}

impl Link {
    /// The same for a browser, which can't check the certificate by itself.
    pub fn for_browser(&self) -> String {
        for_browser(self)
    }
}

/// Leaves out the secret, so that it can't end up in a log.
impl fmt::Debug for Link {
    fn fmt(&self, text: &mut Formatter) -> fmt::Result {
        write!(text, "{}/#...", self.place)
    }
}

impl FromStr for Link {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let read = || {
            let (place, proof) = text.split_once('#')?;
            let proof = URL_SAFE_NO_PAD.decode(proof).ok()?;
            let (secret, fingerprint) = proof.split_first_chunk()?;
            Some(Self {
                place: place.parse().ok()?,
                secret: *secret,
                fingerprint: fingerprint.try_into().ok()?,
            })
        };
        read().ok_or_else(|| "the link is damaged or not complete".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_can_be_written_and_read() {
        for computer in ["server.example", "10.0.0.7", "fe80::1"] {
            let link = Link {
                place: Place {
                    computer: computer.into(),
                    port: 8032,
                },
                secret: [200; 16],
                fingerprint: [255; 32],
            };
            assert_eq!(link.place.to_string().parse(), Ok(link.place.clone()));
            assert_eq!(link.to_string().parse(), Ok(link));
        }
    }

    #[test]
    fn damaged_links_are_refused() {
        let good = format!("fae://server:8032/#{}", "A".repeat(64));
        assert!(good.parse::<Link>().is_ok());
        let short = &good[..good.len() - 1];
        let long = format!("{good}A");
        let no_port = good.replace(":8032", "");
        let nowhere = good.replace("server", "");
        for wrong in [short, &long, &no_port, &nowhere, "fae://server:8032", ""] {
            assert!(wrong.parse::<Link>().is_err(), "{wrong}");
        }
    }
}
