//! Whom Fae knows, and what the simple settings let them do.
//!
//! There can be two files, like those with policies: the administrator's in `/etc/fae`, and that of
//! the person whose Fae this is. Blocks in either count. OAuth and PKI vouch for people that are in
//! no file.

use super::{Proven, Way};
use fae_protocol::Access;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Everyone who hasn't signed in, in the settings.
pub const GUEST: &str = "guest";

/// In front of the name of a group, where a person could be meant too.
pub const GROUP: &str = "group:";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct People {
    /// Those who sign in with a password or an SSH key. OAuth and PKI need nobody here. The passwords
    /// are in a file of their own.
    pub users: BTreeMap<String, User>,
    /// Who is in each group. They can have groups in them, such as `group:engineering`.
    pub groups: BTreeMap<String, BTreeSet<String>>,
    /// The identities that are the same person, by the name that they have here.
    pub aliases: BTreeMap<String, BTreeSet<String>>,
    pub allowed: Vec<Allowed>,
    /// People and groups that never get in, whatever else says that they do.
    pub blocked: BTreeSet<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct User {
    /// Public SSH keys, as in `authorized_keys`.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub keys: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Allowed {
    /// A person, an alias, a group or `guest`.
    pub who: String,
    /// The name or number of a desktop. All of them without it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub desktop: Option<String>,
    pub control: bool,
}

/// Someone who has signed in, as others here know them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Known {
    /// Their alias, if they have one.
    pub name: String,
    /// What the way they signed in calls them.
    pub identity: String,
    /// Fae's own groups, and those of the provider or the certificate.
    pub groups: Vec<String>,
    /// The settings can change what follows from it.
    pub proven: Proven,
}

/// Which desktop, for the settings that are about one.
#[derive(Clone, Copy)]
pub struct Place<'a> {
    pub display: u32,
    pub name: Option<&'a str>,
}

impl Place<'_> {
    fn is(self, word: &str) -> bool {
        self.name == Some(word) || word == self.display.to_string()
    }
}

impl Allowed {
    fn access(&self) -> Access {
        if self.control {
            Access::Control
        } else {
            Access::Watching
        }
    }
}

impl People {
    /// Reads what someone has written themselves, too.
    pub fn read(text: &str) -> Result<Self, String> {
        toml::from_str(text).map_err(|reason| reason.to_string())
    }

    pub fn write(&self) -> String {
        let text = toml::to_string_pretty(self).expect("it has only plain data");
        format!("# Fae's commands and the console change this file. You can too.\n\n{text}")
    }

    /// Adds what the administrator's file has, which counts more.
    pub fn under(mut self, administrator: Self) -> Self {
        self.users.extend(administrator.users);
        self.groups.extend(administrator.groups);
        self.aliases.extend(administrator.aliases);
        self.allowed.extend(administrator.allowed);
        self.blocked.extend(administrator.blocked);
        self
    }

    /// What others need to know to find out who may open these desktops.
    pub fn without_users(mut self) -> Self {
        self.users.clear();
        self
    }

    /// Whether anyone gets in without signing in.
    pub fn has_guests(&self) -> bool {
        self.allowed.iter().any(|allowed| allowed.who == GUEST)
    }

    /// Whether a name already means something here. Nobody else can come with it.
    fn is_taken(&self, name: &str) -> bool {
        name == GUEST
            || name.starts_with(GROUP)
            || self.users.contains_key(name)
            || self.aliases.contains_key(name)
    }

    /// The name of someone who has signed in. The same name from two ways is two people, so what
    /// others vouch for says so if it could be mistaken for someone here, or for someone from the other.
    /// People can often choose their name at a provider.
    pub fn identity(&self, proven: &Proven, owner: &str) -> String {
        let name = &proven.name;
        let looks_marked = || {
            let mut ways = [Way::OAuth, Way::Pki].into_iter();
            ways.any(|way| name.ends_with(&format!(" ({way})")))
        };
        // Without a mark, only a certificate's whole name has this.
        let is_unusual = (proven.way == Way::Pki) != name.contains('=');
        match proven.way {
            Way::OAuth | Way::Pki
                if is_unusual || looks_marked() || name == owner || self.is_taken(name) =>
            {
                format!("{name} ({})", proven.way)
            }
            // An account can be called guest, too.
            Way::Guest if name == owner => format!("{name} ({})", proven.way),
            _ => name.clone(),
        }
    }

    /// The group of a provider or a certificate, as it is called here.
    fn group(&self, name: &str, way: Way) -> String {
        if self.groups.contains_key(name) {
            format!("{name} ({way})")
        } else {
            name.to_owned()
        }
    }

    /// Who someone is here. `owner` is the person whose Fae this is.
    pub fn know(&self, proven: &Proven, owner: &str) -> Known {
        let identity = self.identity(proven, owner);
        let mut aliases = self.aliases.iter();
        let alias = aliases.find(|(_, those)| those.contains(&identity));
        let name = alias.map_or(&identity, |(alias, _)| alias).clone();
        let mut groups: BTreeSet<String> = proven
            .groups
            .iter()
            .map(|group| self.group(group, proven.way))
            .collect();
        // Groups can be in groups. Each round finds at least one more, or nothing.
        loop {
            let is_in = |members: &BTreeSet<String>| {
                members.iter().any(|member| {
                    member.strip_prefix(GROUP).map_or_else(
                        || *member == name || *member == identity,
                        |group| groups.contains(group),
                    )
                })
            };
            let more: Vec<_> = self
                .groups
                .iter()
                .filter(|(group, members)| !groups.contains(*group) && is_in(members))
                .map(|(group, _)| group.clone())
                .collect();
            if more.is_empty() {
                break;
            }
            groups.extend(more);
        }
        Known {
            name,
            identity,
            groups: groups.into_iter().collect(),
            proven: proven.clone(),
        }
    }

    /// Whether the settings mean this person with this word.
    fn means(word: &str, known: &Known) -> bool {
        match word.strip_prefix(GROUP) {
            Some(group) => known.groups.iter().any(|one| one == group),
            None => word == known.name || word == known.identity,
        }
    }

    pub fn has_blocked(&self, known: &Known) -> bool {
        self.blocked.iter().any(|word| Self::means(word, known))
    }

    /// What someone may do in a desktop that isn't theirs. None if they may not connect.
    pub fn access(&self, known: &Known, place: Place) -> Option<Access> {
        self.own_access(known, place).or_else(|| {
            let fits = |allowed: &&Allowed| {
                // Whoever is allowed as a guest doesn't lose that by signing in.
                let is_them = allowed.who == GUEST || Self::means(&allowed.who, known);
                allowed.desktop.as_deref().is_none_or(|name| place.is(name)) && is_them
            };
            self.allowed.iter().filter(fits).map(Allowed::access).max()
        })
    }

    /// Whether someone may see that this desktop is there.
    pub fn may_open(&self, known: &Known, owner: &str, place: Place) -> bool {
        known.name == owner || self.access(known, place).is_some()
    }

    /// What was decided for this person in this desktop alone. It counts more than the rest.
    pub fn own_access(&self, known: &Known, place: Place) -> Option<Access> {
        let fits = |allowed: &&Allowed| {
            allowed
                .desktop
                .as_deref()
                .is_some_and(|name| place.is(name))
                && !allowed.who.starts_with(GROUP)
                && Self::means(&allowed.who, known)
        };
        self.allowed.iter().filter(fits).map(Allowed::access).max()
    }

    /// Lets someone in, or changes how. Without a desktop, it is for all of them.
    pub fn allow(&mut self, who: &str, desktop: Option<&str>, control: bool) {
        self.disallow(who, desktop);
        self.allowed.push(Allowed {
            who: who.into(),
            desktop: desktop.map(Into::into),
            control,
        });
    }

    /// Returns whether they were allowed before. Without a desktop, this is about all of them.
    pub fn disallow(&mut self, who: &str, desktop: Option<&str>) -> bool {
        let before = self.allowed.len();
        self.allowed.retain(|allowed| {
            allowed.who != who || (desktop.is_some() && allowed.desktop.as_deref() != desktop)
        });
        self.allowed.len() < before
    }

    /// The word for someone or a group in the settings, as people write it. Without a way to sign in
    /// that vouches for strangers, only those that are here mean anything.
    pub fn word(&self, text: &str, others_vouch: bool) -> Result<String, String> {
        let text = &distinguished(text.trim());
        if text.is_empty() || text.chars().any(char::is_control) || text.len() > 1000 {
            return Err("Write the name of a person or a group".into());
        }
        if let Some(group) = text.strip_prefix(GROUP) {
            if self.groups.contains_key(group) || others_vouch {
                return Ok(text.into());
            }
            return Err(format!("There is no group {group}"));
        }
        let is_person = self.is_taken(text);
        let is_group = self.groups.contains_key(text);
        match (is_person, is_group) {
            (true, _) => Ok(text.into()),
            (_, true) => Ok(format!("{GROUP}{text}")),
            _ if others_vouch => Ok(text.into()),
            _ => Err(format!(
                "Fae doesn't know {text}. Add them first, with `fae user add {text}`"
            )),
        }
    }

    /// Whether the settings are about someone with this name.
    fn mentions(&self, name: &str) -> bool {
        self.allowed.iter().any(|allowed| allowed.who == name)
            || self.blocked.contains(name)
            || self.groups.values().any(|members| members.contains(name))
            || self.aliases.values().any(|those| those.contains(name))
    }

    /// Fails if this can't be a new user, alias or group.
    pub fn check_new(&self, name: &str) -> Result<(), String> {
        let is_fine = |letter: char| letter.is_alphanumeric() || "-_.@".contains(letter);
        if name.is_empty() || name.len() > 64 || !name.chars().all(is_fine) {
            return Err("Use up to 64 letters, digits and - _ . @".into());
        }
        if self.is_taken(name) || self.groups.contains_key(name) {
            return Err(format!("{name} is in use already"));
        }
        if self.mentions(name) {
            // What was decided about them would be about the new one from now on.
            return Err(format!(
                "{name} is in use already, for someone who signs in with OAuth or PKI"
            ));
        }
        Ok(())
    }

    /// Forgets someone or a group everywhere.
    pub fn forget(&mut self, word: &str) {
        self.allowed.retain(|allowed| allowed.who != word);
        for members in self.groups.values_mut() {
            members.remove(word);
        }
        for those in self.aliases.values_mut() {
            those.remove(word);
        }
        self.blocked.remove(word);
    }
}

/// Whether an identity comes from PKI, or else from OAuth. This reads what [`People::identity`] makes.
pub fn is_from_pki(identity: &str) -> bool {
    let ends_with = |way: Way| identity.ends_with(&format!(" ({way})"));
    ends_with(Way::Pki) || identity.contains('=') && !ends_with(Way::OAuth)
}

/// Writes the name in a certificate as Fae does: `CN=Andy,O=Example`, whatever program someone has
/// copied it from. Everything else stays as it is.
pub fn distinguished(text: &str) -> String {
    let mut parts = vec![String::new()];
    let mut letters = text.chars();
    while let Some(letter) = letters.next() {
        let part = parts.last_mut().expect("there is always one");
        match letter {
            '\\' => part.extend([Some(letter), letters.next()].into_iter().flatten()),
            ',' => parts.push(String::new()),
            _ => part.push(letter),
        }
    }
    let split = |part: &String| {
        let (kind, value) = part.split_once('=')?;
        let kind = kind.trim();
        let is_kind = !kind.is_empty() && kind.chars().all(|c| c.is_alphanumeric() || c == '.');
        is_kind.then(|| (kind.to_owned(), value.trim().to_owned()))
    };
    let Some(mut parts) = parts.iter().map(split).collect::<Option<Vec<_>>>() else {
        return text.to_owned();
    };
    // Some programs start with the country, and others with the person.
    let width = |part: Option<&(String, String)>| match part.map_or("", |(kind, _)| kind) {
        "C" | "DC" | "O" | "ST" | "L" => 2,
        "OU" => 1,
        _ => 0,
    };
    if width(parts.first()) > width(parts.last()) {
        parts.reverse();
    }
    let parts: Vec<_> = parts
        .iter()
        .map(|(kind, value)| format!("{kind}={value}"))
        .collect();
    parts.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn people() -> People {
        People::read(
            r#"
            blocked = ["group:contractors", "eve@example.com"]
            [users.andy]
            [groups]
            team = ["andy", "group:engineering"]
            all = ["group:team"]
            [aliases]
            jdf = ["jdf (OAuth)", "CN=Jeremy,O=Example"]
            [[allowed]]
            who = "group:all"
            control = false
            [[allowed]]
            who = "andy"
            desktop = "work"
            control = true
            [[allowed]]
            who = "guest"
            desktop = "7"
            control = false
            "#,
        )
        .unwrap()
    }

    fn proven(way: Way, name: &str, groups: &[&str]) -> Proven {
        Proven {
            way,
            name: name.into(),
            groups: groups.iter().map(|&group| group.into()).collect(),
            picture: None,
        }
    }

    const WORK: Place = Place {
        display: 32,
        name: Some("work"),
    };

    const OTHER: Place = Place {
        display: 7,
        name: None,
    };

    #[test]
    fn the_same_name_from_another_way_is_someone_else() {
        let people = people();
        let andy = people.know(&proven(Way::Password, "andy", &[]), "jdf");
        assert_eq!(people.access(&andy, WORK), Some(Access::Control));
        assert_eq!(andy.groups, ["all", "team"]);
        for way in [Way::OAuth, Way::Pki] {
            let other = people.know(&proven(way, "andy", &["team"]), "jdf");
            assert_eq!(other.name, format!("andy ({way})"));
            assert_eq!(other.groups, [format!("team ({way})")]);
            assert_eq!(people.access(&other, WORK), None);
        }
        for name in ["guest", "group:team"] {
            let other = people.know(&proven(Way::OAuth, name, &[]), "jdf");
            assert_eq!(other.name, format!("{name} (OAuth)"));
        }
    }

    #[test]
    fn nobody_can_choose_the_name_of_someone_else() {
        let people = people();
        let name = |way, name| people.know(&proven(way, name, &[]), "jdf").name;
        assert_eq!(name(Way::OAuth, "bo@x.com"), "bo@x.com");
        assert_eq!(name(Way::Pki, "CN=Bo,O=Example"), "CN=Bo,O=Example");
        // This is an alias of the owner.
        let dn = "CN=Jeremy,O=Example";
        assert_eq!(name(Way::OAuth, dn), format!("{dn} (OAuth)"));
        assert_eq!(name(Way::OAuth, "jdf (OAuth)"), "jdf (OAuth) (OAuth)");
        assert_eq!(name(Way::Pki, "bo@x.com"), "bo@x.com (PKI)");
        for (way, name) in [
            (Way::OAuth, "jdf"),
            (Way::OAuth, "bo@x.com"),
            (Way::OAuth, dn),
            (Way::Pki, "bo@x.com"),
            (Way::Pki, dn),
        ] {
            let identity = people.identity(&proven(way, name, &[]), "jdf");
            assert_eq!(is_from_pki(&identity), way == Way::Pki, "{identity}");
        }
        // They are blocked, and wouldn't be any more if someone else got the name.
        assert!(people.check_new("eve@example.com").is_err());
    }

    #[test]
    fn an_alias_joins_identities() {
        let people = people();
        let by_dn = people.know(&proven(Way::Pki, "CN=Jeremy,O=Example", &[]), "jdf");
        let by_oauth = people.know(&proven(Way::OAuth, "jdf", &[]), "jdf");
        assert_eq!((&by_dn.name[..], &by_oauth.name[..]), ("jdf", "jdf"));
        assert_eq!(by_dn.identity, "CN=Jeremy,O=Example");
    }

    #[test]
    fn groups_from_a_provider_count() {
        let people = people();
        let bo = people.know(&proven(Way::OAuth, "bo@x.com", &["engineering"]), "jdf");
        assert_eq!(bo.groups, ["all", "engineering", "team"]);
        assert_eq!(people.access(&bo, WORK), Some(Access::Watching));
        let eve = people.know(&proven(Way::OAuth, "eve@example.com", &[]), "jdf");
        let cy = people.know(&proven(Way::OAuth, "cy", &["contractors"]), "jdf");
        assert!(people.has_blocked(&eve) && people.has_blocked(&cy) && !people.has_blocked(&bo));
    }

    #[test]
    fn guests_get_in_only_where_they_may() {
        let people = people();
        let guest = people.know(&Proven::guest(), "jdf");
        assert_eq!(people.access(&guest, WORK), None);
        assert_eq!(people.access(&guest, OTHER), Some(Access::Watching));
        let bo = people.know(&proven(Way::OAuth, "bo", &[]), "jdf");
        assert_eq!(people.access(&bo, OTHER), Some(Access::Watching));
    }

    #[test]
    fn what_is_for_one_desktop_alone_counts_more() {
        let mut people = people();
        let andy = people.know(&proven(Way::Password, "andy", &[]), "jdf");
        people.allow("andy", None, true);
        people.allow("andy", Some("7"), false);
        assert_eq!(people.access(&andy, OTHER), Some(Access::Watching));
        assert_eq!(people.access(&andy, WORK), Some(Access::Control));
        assert!(people.disallow("andy", Some("7")) && !people.disallow("andy", Some("7")));
        assert_eq!(people.access(&andy, OTHER), Some(Access::Control));
        assert!(people.disallow("andy", None));
        assert_eq!(people.access(&andy, WORK), Some(Access::Watching));
    }

    #[test]
    fn words_mean_what_is_here() {
        let people = people();
        let word = |text, others| people.word(text, others).ok();
        assert_eq!(word("andy", false).as_deref(), Some("andy"));
        assert_eq!(word("team", false).as_deref(), Some("group:team"));
        assert_eq!(word("ana", false), None);
        assert_eq!(word("ana@x.com", true).as_deref(), Some("ana@x.com"));
        assert_eq!(word("group:x", false), None);
        assert!(people.check_new("zoe").is_ok());
        for taken in ["andy", "team", "jdf", "guest", "a b", "group:x", ""] {
            assert!(people.check_new(taken).is_err(), "{taken}");
        }
    }

    #[test]
    fn names_in_certificates_have_one_form() {
        for text in [
            "CN=Andy Smith,OU=Design,O=Example,C=US",
            "C = US, O = Example, OU = Design, CN = Andy Smith",
            "CN=Andy Smith, OU=Design, O=Example, C=US",
        ] {
            assert_eq!(
                distinguished(text),
                "CN=Andy Smith,OU=Design,O=Example,C=US"
            );
        }
        assert_eq!(distinguished("O=A\\, B, CN=x"), "CN=x,O=A\\, B");
        for other in ["andy", "andy@example.com", "a, b"] {
            assert_eq!(distinguished(other), other);
        }
    }

    #[test]
    fn a_user_can_have_other_identities() {
        let mut people = People::default();
        people.users.insert("andy".into(), User::default());
        let theirs = BTreeSet::from(["andy@example.com".to_owned()]);
        people.aliases.insert("andy".into(), theirs);
        people.blocked.insert("andy".into());
        for (way, name) in [
            (Way::Password, "andy"),
            (Way::SshKey, "andy"),
            (Way::OAuth, "andy@example.com"),
        ] {
            let known = people.know(&Proven::local(way, name), "jdf");
            assert_eq!(known.name, "andy");
            assert!(people.has_blocked(&known));
        }
        // Whoever has this name at the provider is someone else.
        let other = people.know(&Proven::local(Way::OAuth, "andy"), "jdf");
        assert_eq!(other.name, "andy (OAuth)");
        assert!(!people.has_blocked(&other));
        // Neither is a guest where the owner's account is called that.
        assert_ne!(people.know(&Proven::guest(), GUEST).name, GUEST);
    }

    #[test]
    fn it_is_written_as_it_is_read() {
        let people = people();
        assert_eq!(People::read(&people.write()), Ok(people));
        assert!(People::read("alowed = []").is_err());
        assert_eq!(People::read(""), Ok(People::default()));
    }
}
