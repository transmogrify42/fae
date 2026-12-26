//! The way to a desktop's port.

use crate::keychain;
use crate::session::{Problem, Route};
use fae_network::{Endpoint, From, Pulse, To, close, connect};
use fae_protocol::Direct;
use fae_protocol::link::{Fingerprint, Link, Place};
use std::time::Duration;

/// The way to a desktop's port.
pub struct Network {
    place: Place,
    entry: Entry,
    /// Only a desktop with this certificate is the right one.
    expected: Fingerprint,
    /// None if the last connection uses HTTPS.
    endpoint: Option<Endpoint>,
    pulse: Pulse,
}

impl Network {
    pub fn new(link: Link) -> Self {
        let kept = keychain::recall(&link.place.to_string());
        // An older desktop may have used the same port.
        let kept = kept.filter(|(certificate, _)| *certificate == link.fingerprint);
        Self {
            place: link.place.clone(),
            expected: link.fingerprint,
            entry: Entry::Link {
                token: kept.map(|(_, token)| token),
                link,
            },
            endpoint: None,
            pulse: Pulse::default(),
        }
    }
}

impl Network {
    /// For a session that began in another way and has a token.
    pub(crate) fn with_token(place: Place, certificate: Fingerprint) -> Self {
        Self {
            place,
            entry: Entry::Token,
            expected: certificate,
            endpoint: None,
            pulse: Pulse::default(),
        }
    }
}

/// How this person gets in.
enum Entry {
    Link {
        link: Link,
        /// From an earlier session.
        token: Option<Vec<u8>>,
    },
    /// With a token that the session has.
    Token,
}

impl Route for Network {
    type From = From;
    type To = To;

    async fn open(&mut self) -> Result<(From, To), Problem> {
        // The old connection ends now.
        self.pulse = Pulse::default();
        let connected = connect(&self.place, Some(self.expected), None).await?;
        self.endpoint = connected.endpoint;
        self.pulse = connected.pulse;
        Ok((connected.from, connected.to))
    }

    /// The link goes first, so that nobody else can use it later. Others may have seen it.
    fn proofs(&self) -> Vec<Vec<u8>> {
        match &self.entry {
            Entry::Link { link, token } => {
                let link = link.secret.to_vec();
                let secrets = [link].into_iter().chain(token.clone());
                secrets.collect()
            }
            Entry::Token => Vec::new(),
        }
    }

    fn computer(&self) -> Option<&str> {
        Some(&self.place.computer)
    }

    fn port(&self) -> Option<u16> {
        Some(self.place.port)
    }

    fn round_trip(&self) -> Option<Duration> {
        self.pulse.round_trip()
    }

    fn welcome(&mut self, token: &[u8], _: Option<Direct>) -> bool {
        let is_new = match &self.entry {
            Entry::Link { token: kept, .. } => kept.as_deref() != Some(token),
            Entry::Token => false,
        };
        if is_new {
            keychain::keep(self.place.to_string(), &self.expected, token);
        }
        true
    }

    async fn close(&mut self) {
        if let Some(endpoint) = self.endpoint.take() {
            close(endpoint).await;
        }
    }
}
