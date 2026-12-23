//! Links that let someone into a desktop over the network, without signing in.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use std::fmt::{self, Display, Formatter};
use std::str::FromStr;

/// Proves that someone may connect.
pub type Secret = [u8; 16];

/// The SHA-256 hash of a desktop's certificate.
pub type Fingerprint = [u8; 32];

/// A link such as `fae://server:8032/#...`. The part after `#` holds the secret and the
/// fingerprint, so whoever has the link gets in, and only connects to the right desktop.
#[derive(Clone, PartialEq)]
pub struct Link {
    /// A name or an IP address, without brackets.
    pub computer: String,
    pub port: u16,
    pub secret: Secret,
    pub fingerprint: Fingerprint,
}

pub const START: &str = "fae://";

impl Display for Link {
    fn fmt(&self, text: &mut Formatter) -> fmt::Result {
        let Self { computer, port, .. } = self;
        let proof = [&self.secret[..], &self.fingerprint].concat();
        let proof = URL_SAFE_NO_PAD.encode(proof);
        if computer.contains(':') {
            write!(text, "{START}[{computer}]:{port}/#{proof}")
        } else {
            write!(text, "{START}{computer}:{port}/#{proof}")
        }
    }
}

/// Leaves out the secret, so that it can't end up in a log.
impl fmt::Debug for Link {
    fn fmt(&self, text: &mut Formatter) -> fmt::Result {
        write!(text, "{START}{}:{}/#...", self.computer, self.port)
    }
}

impl FromStr for Link {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let read = || {
            let (place, proof) = text.strip_prefix(START)?.split_once('#')?;
            let place = place.strip_suffix('/').unwrap_or(place);
            let (computer, port) = place.rsplit_once(':')?;
            let computer = computer.strip_prefix('[').unwrap_or(computer);
            let computer = computer.strip_suffix(']').unwrap_or(computer);
            let proof = URL_SAFE_NO_PAD.decode(proof).ok()?;
            let (secret, fingerprint) = proof.split_first_chunk()?;
            Some(Self {
                computer: (!computer.is_empty()).then(|| computer.to_owned())?,
                port: port.parse().ok()?,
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
                computer: computer.into(),
                port: 8032,
                secret: [200; 16],
                fingerprint: [255; 32],
            };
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
