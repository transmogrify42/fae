//! What the console shows and changes. Everything goes through the same rules as the commands.

use super::people::{Allowed, GROUP, GUEST};
use super::{Way, everyone, is_for_everyone, managing};
use crate::desktop::account::own_name;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// One thing to change.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "does", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Change {
    AddUser {
        name: String,
        password: Option<String>,
        keys: Option<String>,
    },
    ChangeUser {
        name: String,
        password: Option<String>,
        keys: Option<String>,
    },
    /// The same for the person whose Fae this is.
    AddOwn {
        password: Option<String>,
        keys: Option<String>,
    },
    RemoveUser {
        name: String,
    },
    SignOut {
        person: String,
    },
    AddToGroup {
        group: String,
        members: Vec<String>,
    },
    /// Without members, the whole group.
    RemoveFromGroup {
        group: String,
        members: Vec<String>,
    },
    AddAlias {
        name: String,
        identities: Vec<String>,
    },
    /// Without identities, the whole alias.
    RemoveAlias {
        name: String,
        identities: Vec<String>,
    },
    /// Without a desktop, all of them.
    Allow {
        who: String,
        desktop: Option<String>,
        control: bool,
    },
    Disallow {
        who: String,
        desktop: Option<String>,
    },
    Block {
        who: String,
    },
    Unblock {
        who: String,
    },
    #[serde(rename = "add-oauth")]
    AddOAuth {
        issuer: String,
        client: String,
        secret: Option<String>,
        account: Option<String>,
    },
    /// With the certificate itself, because it is on the computer of whoever asks.
    AddPki {
        authority: String,
        dn: Option<String>,
    },
    Test {
        way: Way,
    },
    RemoveWay {
        way: Way,
    },
}

/// It has passwords and secrets, which don't belong in any log.
impl std::fmt::Debug for Change {
    fn fmt(&self, to: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(to, "{}", self.about())
    }
}

impl Change {
    /// For the audit log.
    pub fn about(&self) -> Value {
        let mut about = serde_json::to_value(self).expect("it has only text");
        if let Some(about) = about.as_object_mut() {
            for hidden in ["password", "secret", "keys", "authority"] {
                about.remove(hidden);
            }
        }
        about
    }

    pub fn make(&self) -> Result<(), String> {
        let empty_is_none = |text: &Option<String>| text.clone().filter(|text| !text.is_empty());
        match self {
            Self::AddUser {
                name,
                password,
                keys,
            } => managing::add_user(name, password.as_deref(), keys.as_deref()),
            Self::ChangeUser {
                name,
                password,
                keys,
            } => managing::change_user(name, password.as_deref(), keys.as_deref()),
            Self::AddOwn { password, keys } => {
                managing::change_or_add(&own_name(), password.as_deref(), keys.as_deref())
            }
            Self::RemoveUser { name } => managing::remove_user(name),
            Self::SignOut { person } => sign_out(person).map(drop),
            Self::AddToGroup { group, members } => managing::add_to_group(group, members),
            Self::RemoveFromGroup { group, members } => managing::remove_from_group(group, members),
            Self::AddAlias { name, identities } => managing::add_alias(name, identities),
            Self::RemoveAlias { name, identities } => managing::remove_alias(name, identities),
            Self::Allow {
                who,
                desktop,
                control,
            } => managing::allow(who, empty_is_none(desktop).as_deref(), *control).map(drop),
            Self::Disallow { who, desktop } => {
                managing::disallow(who, empty_is_none(desktop).as_deref()).map(drop)
            }
            Self::Block { who } => managing::block(who).map(drop),
            Self::Unblock { who } => managing::unblock(who).map(drop),
            #[cfg(target_os = "linux")]
            Self::AddOAuth {
                issuer,
                client,
                secret,
                account,
            } => managing::add_oauth(
                issuer,
                client,
                empty_is_none(secret).as_deref(),
                account.as_deref(),
            ),
            #[cfg(target_os = "linux")]
            Self::AddPki { authority, dn } => {
                managing::add_pki_with(authority.as_bytes(), dn.as_deref())
            }
            #[cfg(not(target_os = "linux"))]
            Self::AddOAuth { .. } | Self::AddPki { .. } => {
                Err("OAuth and PKI only work on Linux so far".into())
            }
            Self::Test { way } => managing::test(*way),
            Self::RemoveWay { way } => managing::remove_way(*way),
        }
    }
}

/// Makes someone sign in again on all their computers.
fn sign_out(name: &str) -> Result<usize, String> {
    #[cfg(target_os = "linux")]
    if is_for_everyone() {
        return crate::service::sign_out(name);
    }
    super::sign_out(name)
}

/// Everything that the console shows about people. `address` is where providers send them back to.
pub fn status(address: &str) -> Result<Value, String> {
    let people = everyone()?;
    let of = |who: &str| -> Vec<&Allowed> {
        let theirs = people.allowed.iter().filter(|allowed| allowed.who == who);
        theirs.collect()
    };
    let groups = people.groups.iter().map(|(name, members)| {
        let word = format!("{GROUP}{name}");
        json!({
            "name": name,
            "members": members,
            "allowed": of(&word),
            "isBlocked": people.blocked.contains(&word),
        })
    });
    // The provider's own groups can have been allowed or blocked, too.
    let named = people.allowed.iter().map(|allowed| &allowed.who);
    let mut others: Vec<_> = named
        .chain(&people.blocked)
        .filter_map(|who| Some((who, who.strip_prefix(GROUP)?)))
        .filter(|(_, group)| !people.groups.contains_key(*group))
        .collect();
    others.sort_unstable();
    others.dedup();
    let others = others.into_iter().map(|(word, name)| {
        json!({
            "name": name,
            "members": null,
            "allowed": of(word),
            "isBlocked": people.blocked.contains(word),
        })
    });
    #[cfg(target_os = "linux")]
    let by_file = match is_for_everyone() {
        true => crate::service::other_ways()?,
        false => Vec::new(),
    };
    #[cfg(not(target_os = "linux"))]
    let by_file: Vec<&str> = Vec::new();
    Ok(json!({
        "isOwn": !is_for_everyone(),
        "people": managing::list()?,
        "groups": groups.chain(others).collect::<Vec<_>>(),
        "guests": of(GUEST),
        "methods": managing::methods()?,
        "others": by_file,
        "address": address,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_stay_out_of_the_log() {
        let text =
            r#"{ "does": "add-user", "name": "andy", "password": "hunter2hunter2", "keys": null }"#;
        let change: Change = serde_json::from_str(text).unwrap();
        assert_eq!(
            change.about(),
            json!({ "does": "add-user", "name": "andy" })
        );
        assert!(!format!("{change:?}").contains("hunter2"));
    }
}
