//! The way to a desktop's port.

use crate::keychain;
use crate::session::{Problem, Proof, Route};
use fae_network::{Endpoint, From, To, close, connect};
use fae_protocol::Direct;
use fae_protocol::link::{Fingerprint, Link, Place};

/// The way to a desktop's port.
pub struct Network {
    place: Place,
    entry: Entry,
    /// Only a desktop with this certificate is the right one. None while it isn't known.
    expected: Option<Fingerprint>,
    /// From the last connection.
    seen: Option<Fingerprint>,
    /// None if the last connection uses HTTPS.
    endpoint: Option<Endpoint>,
}

impl Network {
    pub fn new(link: Link) -> Self {
        Self {
            place: link.place.clone(),
            expected: Some(link.fingerprint),
            entry: Entry::Link {
                token: keychain::recall(&link),
                link,
            },
            seen: None,
            endpoint: None,
        }
    }

    pub fn with_password(place: Place, password: String) -> Self {
        Self {
            place,
            entry: Entry::Password(password),
            expected: None,
            seen: None,
            endpoint: None,
        }
    }
}

impl Network {
    /// For a session that began in another way and has a token.
    pub(crate) fn with_token(place: Place, certificate: Fingerprint) -> Self {
        Self {
            place,
            entry: Entry::Token,
            expected: Some(certificate),
            seen: None,
            endpoint: None,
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
    Password(String),
    /// With a token that the session has.
    Token,
}

impl Route for Network {
    type From = From;
    type To = To;

    async fn open(&mut self) -> Result<(From, To), Problem> {
        let connected = connect(&self.place, self.expected, None).await?;
        self.seen = connected.certificate;
        self.endpoint = connected.endpoint;
        Ok((connected.from, connected.to))
    }

    /// The link goes first, so that nobody else can use it later. Others may have seen it.
    fn proofs(&self) -> Vec<Proof> {
        match &self.entry {
            Entry::Link { link, token } => {
                let link = link.secret.to_vec();
                let secrets = [link].into_iter().chain(token.clone());
                secrets.map(Proof::Secret).collect()
            }
            Entry::Password(password) => vec![Proof::Password(password.clone())],
            Entry::Token => Vec::new(),
        }
    }

    fn certificate(&self) -> Option<Fingerprint> {
        self.seen
    }

    fn computer(&self) -> Option<&str> {
        Some(&self.place.computer)
    }

    fn port(&self) -> Option<u16> {
        Some(self.place.port)
    }

    fn welcome(&mut self, token: &[u8], _: Option<Direct>) -> bool {
        // Whoever knew the password has this certificate. Nobody else gets the token.
        self.expected = self.seen.or(self.expected);
        if let Entry::Link { link, token: kept } = &self.entry
            && kept.as_deref() != Some(token)
        {
            keychain::keep(link, token);
        }
        true
    }

    async fn close(&mut self) {
        if let Some(endpoint) = self.endpoint.take() {
            close(endpoint).await;
        }
    }
}
