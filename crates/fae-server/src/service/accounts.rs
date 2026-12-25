//! Which account someone gets who doesn't sign in with its password.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::io::ErrorKind;
use std::path::Path;

/// Who someone is, according to those that the administrator trusts, and what that means here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Identity {
    pub person: String,
    pub groups: Vec<String>,
    pub account: String,
    /// The address of one.
    pub picture: Option<String>,
    /// Whether they also say that the person's computer is managed.
    pub is_managed: bool,
}

const FILE: &str = "/etc/fae/accounts.toml";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    /// Whether people get an account here when they first sign in.
    create: bool,
}

/// Whether to make accounts for people that others vouch for.
pub fn are_made() -> Result<bool, String> {
    let settings = load(Path::new(FILE), |_: &Settings| Ok(()))?;
    Ok(settings.is_some_and(|settings| settings.create))
}

/// The person, the group, or both have to be right.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    person: Option<String>,
    group: Option<String>,
    account: String,
}

impl Rule {
    pub fn has_group(&self) -> bool {
        self.group.is_some()
    }
}

/// Reads settings that the administrator has written. None if there are none.
pub fn load<T: DeserializeOwned>(
    file: &Path,
    check: impl FnOnce(&T) -> Result<(), String>,
) -> Result<Option<T>, String> {
    let problem = |reason: String| format!("Can't use {}: {reason}", file.display());
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(reason) if reason.kind() == ErrorKind::NotFound => return Ok(None),
        Err(reason) => return Err(problem(reason.to_string())),
    };
    let settings = toml::from_str(&text).map_err(|reason| problem(reason.to_string()))?;
    check(&settings).map_err(problem)?;
    Ok(Some(settings))
}

/// What settings are if the administrator doesn't say it.
pub fn yes() -> bool {
    true
}

pub fn check(rules: &[Rule]) -> Result<(), String> {
    let is_empty = |rule: &Rule| rule.person.is_none() && rule.group.is_none();
    if rules.iter().any(is_empty) {
        return Err("accounts: each one needs a person or a group".into());
    }
    Ok(())
}

/// The first rule that fits counts. Without any, people get the account with their name. If that
/// is an address in `domain`, it is the part before the @.
pub fn find(
    rules: &[Rule],
    domain: Option<&str>,
    person: &str,
    groups: Vec<String>,
) -> Result<Identity, String> {
    if rules.is_empty() {
        let account = domain
            .and_then(|domain| person.strip_suffix(domain)?.strip_suffix('@'))
            .unwrap_or(person);
        return Ok(Identity {
            person: account.into(),
            account: account.into(),
            groups,
            picture: None,
            is_managed: false,
        });
    }
    let fits = |rule: &&Rule| {
        rule.person.as_ref().is_none_or(|wanted| wanted == person)
            && rule
                .group
                .as_ref()
                .is_none_or(|wanted| groups.contains(wanted))
    };
    let rule = rules.iter().find(fits).ok_or_else(|| {
        format!("{person} can't use this computer. Ask your administrator for access.")
    })?;
    Ok(Identity {
        person: person.into(),
        account: rule.account.clone(),
        groups,
        picture: None,
        is_managed: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_get_their_own_account() {
        let find = |person| {
            find(&[], Some("example.com"), person, vec![])
                .unwrap()
                .account
        };
        assert_eq!(find("zoe"), "zoe");
        assert_eq!(find("zoe@example.com"), "zoe");
        // It isn't the zoe of this organization.
        for other in [
            "zoe@evil.com",
            "zoe@evilexample.com",
            "zoe@evil.com@evil-example.com",
        ] {
            assert_eq!(find(other), other);
        }
    }

    #[test]
    fn rules_decide_the_account() {
        let rule = |person: Option<&str>, group: &str, account: &str| Rule {
            person: person.map(Into::into),
            group: Some(group.into()),
            account: account.into(),
        };
        let rules = [
            rule(Some("ana"), "admins", "admin"),
            rule(None, "engineers", "ec2-user"),
        ];
        assert!(check(&rules).is_ok());
        let find = |person, groups: &[&str]| {
            let groups = groups.iter().map(ToString::to_string).collect();
            let found = find(&rules, None, person, groups).ok()?;
            assert_eq!(found.person, person);
            Some(found.account)
        };
        assert_eq!(find("ana", &["engineers", "admins"]).unwrap(), "admin");
        assert_eq!(find("ana", &["engineers"]).unwrap(), "ec2-user");
        assert_eq!(find("bo", &["engineers", "admins"]).unwrap(), "ec2-user");
        assert_eq!(find("bo", &[]), None);
        assert_eq!(find("ec2-user", &["other"]), None);
    }
}
