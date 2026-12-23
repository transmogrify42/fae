//! Finds out whether someone's computer is one that their organization manages. Their client's
//! word for it doesn't count: a device manager has given the computer a certificate, or the
//! provider where they sign in says so.

use super::accounts;
use super::authorities::Authorities;
use rustls::pki_types::{CertificateDer, UnixTime};
use serde::Deserialize;
use serde_json::Value;
use std::path::{Path, PathBuf};

const FILE: &str = "/etc/fae/devices.toml";

/// What the administrator has decided.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Settings {
    /// Those who give certificates only to computers that are managed.
    authorities: Option<PathBuf>,
    #[serde(default)]
    revoked: Vec<PathBuf>,
    /// What the provider says about managed computers, and what it has to be.
    claim: Option<String>,
    #[serde(default = "yes")]
    values: Vec<String>,
}

fn yes() -> Vec<String> {
    vec!["true".into()]
}

impl Settings {
    /// None if no computer counts as managed.
    pub fn load() -> Result<Option<Self>, String> {
        accounts::load(Path::new(FILE), Self::check)
    }

    fn check(&self) -> Result<(), String> {
        if self.authorities.is_none() && self.claim.is_none() {
            return Err("it needs authorities or a claim".into());
        }
        if self.authorities.is_none() && !self.revoked.is_empty() {
            return Err("revoked: this needs authorities".into());
        }
        Ok(())
    }

    /// None if certificates say nothing about computers.
    pub fn authorities(&self) -> Option<Authorities<'_>> {
        let file = self.authorities.as_deref()?;
        Some(Authorities {
            file,
            revoked: &self.revoked,
        })
    }

    /// Whether this certificate is a managed computer's. Whoever sent it has its key.
    pub fn vouches_for(&self, chain: &[CertificateDer]) -> bool {
        let (Some(authorities), Some((own, others))) = (self.authorities(), chain.split_first())
        else {
            return false;
        };
        match authorities.check(UnixTime::now(), own, others) {
            // It can be one that says who the person is.
            Ok(checked) => checked.is_ok(),
            Err(reason) => {
                log!("No computer counts as managed now: {reason}");
                false
            }
        }
    }

    /// Whether the provider says that the computer is managed.
    pub fn is_claimed(&self, claims: &Value) -> bool {
        let Some(claim) = &self.claim else {
            return false;
        };
        let fits = |said: &Value| match said {
            Value::String(said) => self.values.contains(said),
            Value::Bool(_) | Value::Number(_) => self.values.contains(&said.to_string()),
            _ => false,
        };
        match &claims[claim] {
            Value::Array(all) => all.iter().any(fits),
            said => fits(said),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn settings(text: &str) -> Result<Settings, String> {
        let settings: Settings = toml::from_str(text).map_err(|reason| reason.to_string())?;
        settings.check().map(|()| settings)
    }

    #[test]
    fn only_the_right_claim_counts() {
        let simple = settings("claim = \"managed\"").unwrap();
        for (said, is_managed) in [
            (json!({"managed": true}), true),
            (json!({"managed": "true"}), true),
            (json!({"managed": false}), false),
            (json!({"managed": null}), false),
            (json!({"managed": {"true": true}}), false),
            (json!({"other": true}), false),
            (json!({}), false),
        ] {
            assert_eq!(simple.is_claimed(&said), is_managed, "{said}");
        }
        let listed = settings("claim = \"acrs\"\nvalues = [\"c1\", \"c2\"]").unwrap();
        assert!(listed.is_claimed(&json!({"acrs": ["c9", "c2"]})));
        assert!(!listed.is_claimed(&json!({"acrs": ["c9", "true"]})));
        let certificates = settings("authorities = \"/nowhere.pem\"").unwrap();
        assert!(!certificates.is_claimed(&json!({"null": true})));
        assert!(!certificates.vouches_for(&[]));
        assert!(!certificates.vouches_for(&[vec![1, 2, 3].into()]));
    }

    #[test]
    fn settings_that_say_nothing_are_refused() {
        for wrong in [
            "",
            "revoked = [\"a.pem\"]\nclaim = \"managed\"",
            "clam = \"managed\"",
        ] {
            assert!(settings(wrong).is_err());
        }
    }
}
