//! Changes to who can sign in here, how, and what they may do. The commands and the console both come
//! here, so both follow the same rules.

use super::people::{Allowed, GROUP, GUEST, Known, People, distinguished};
use super::signing_in::Ways;
use super::{
    Proven, Recognized, Way, change, everyone, folder, is_for_everyone, own_people, read_passwords,
    recognized, ssh,
};
use crate::desktop::account::own_name;
use crate::desktop::audit::{Audit, own_file};
use crate::desktop::system;
#[cfg(target_os = "linux")]
use crate::service::{certificates, openid};
use serde::Serialize;
use serde_json::json;
use std::collections::BTreeMap;

/// Someone whom the settings name, or who has signed in.
#[derive(Debug, Default, Serialize)]
pub struct Someone {
    pub name: String,
    /// What the ways they sign in call them, if that isn't their name.
    pub identities: Vec<String>,
    pub ways: Vec<Way>,
    pub groups: Vec<String>,
    /// How many computers are recognized as theirs.
    pub computers: usize,
    /// When one of them last connected, in seconds since 1970.
    pub last_seen: Option<u64>,
    pub allowed: Vec<Allowed>,
    pub is_owner: bool,
    /// Fae keeps them, because nobody else vouches for them.
    pub is_kept: bool,
    pub is_blocked: bool,
}

/// A way to sign in that is set up.
#[derive(Debug, Serialize)]
pub struct Method {
    pub way: Way,
    /// Such as the address of the provider, or how many people use it.
    pub about: String,
}

/// Writes down who changed what, which is always the owner or an administrator.
fn note(what: &str, about: serde_json::Value) {
    // It may be the first thing that Fae ever does here.
    let file = own_file().and_then(|file| {
        let folder = file.parent().expect("it is in a folder");
        system::make_private_folder(folder).map_err(|reason| reason.to_string())?;
        Ok(file)
    });
    match file {
        Ok(file) => Audit::in_file(file, None, &own_name()).write(what, about),
        Err(reason) => log!("Can't write to the audit log: {reason}"),
    }
}

/// Finds someone in the list by name, or adds them.
fn add<'a>(
    all: &'a mut BTreeMap<String, Someone>,
    known: &Known,
    way: Option<Way>,
) -> &'a mut Someone {
    let one = all.entry(known.name.clone()).or_default();
    one.name.clone_from(&known.name);
    if known.identity != known.name && !one.identities.contains(&known.identity) {
        one.identities.push(known.identity.clone());
    }
    if let Some(way) = way.filter(|way| !one.ways.contains(way)) {
        one.ways.push(way);
    }
    for group in &known.groups {
        if !one.groups.contains(group) {
            one.groups.push(group.clone());
        }
    }
    one
}

/// Everyone, sorted by name.
pub fn list() -> Result<Vec<Someone>, String> {
    let (people, owner) = (everyone()?, own_name());
    let passwords = read_passwords(&folder()?)?;
    let mut all: BTreeMap<String, Someone> = BTreeMap::new();
    let kept = |way, name: &str| people.know(&Proven::local(way, name), &owner);
    for name in passwords.keys() {
        add(&mut all, &kept(Way::Password, name), Some(Way::Password)).is_kept = true;
    }
    for (name, user) in &people.users {
        let way = (!user.keys.is_empty()).then_some(Way::SshKey);
        add(&mut all, &kept(Way::SshKey, name), way).is_kept = true;
    }
    for (what, seen) in recognized()?.all::<Recognized>() {
        if what.proven.way == Way::Guest {
            continue;
        }
        let one = add(
            &mut all,
            &people.know(&what.proven, &owner),
            Some(what.proven.way),
        );
        one.computers += 1;
        one.last_seen = one.last_seen.max(Some(seen));
    }
    #[cfg(target_os = "linux")]
    if is_for_everyone() {
        for seen in crate::service::signed_in()? {
            let who = Proven {
                groups: seen.groups,
                ..Proven::local(Way::Password, &seen.name)
            };
            let one = add(&mut all, &people.know(&who, ""), seen.way);
            one.computers += 1;
            one.last_seen = one.last_seen.max(Some(seen.last));
        }
    }
    let named = people.allowed.iter().map(|allowed| &allowed.who);
    let named = named.chain(&people.blocked).chain(people.aliases.keys());
    for name in named.filter(|name| !name.starts_with(GROUP) && *name != GUEST) {
        // The way only matters for names that two people have.
        let known = kept(Way::Link, name);
        add(&mut all, &known, None);
    }
    for (alias, identities) in &people.aliases {
        if let Some(one) = all.get_mut(alias) {
            let more = identities.iter().filter(|it| !one.identities.contains(it));
            let more: Vec<_> = more.cloned().collect();
            one.identities.extend(more);
        }
    }
    for one in all.values_mut() {
        let is_them = |who: &String| *who == one.name || one.identities.contains(who);
        let theirs = people
            .allowed
            .iter()
            .filter(|allowed| is_them(&allowed.who));
        one.allowed = theirs.cloned().collect();
        one.is_owner = one.name == owner && !is_for_everyone();
        one.is_blocked = people.blocked.iter().any(|word| {
            is_them(word)
                || word
                    .strip_prefix(GROUP)
                    .is_some_and(|group| one.groups.iter().any(|theirs| theirs == group))
        });
    }
    Ok(all.into_values().collect())
}

/// Fails if the owner couldn't get in any more, or not at all, after this change.
fn keep_owner(before: &People, after: &People) -> Result<(), String> {
    if is_for_everyone() {
        return Ok(());
    }
    let owner = own_name();
    let blocks = |people: &People| {
        let ways = [Way::Password, Way::OAuth];
        let mut names = ways.map(|way| people.know(&Proven::local(way, &owner), &owner));
        names[1].name.clone_from(&owner);
        names.iter().any(|known| people.has_blocked(known))
            || (people.aliases.get(&owner).into_iter().flatten())
                .any(|identity| people.blocked.contains(identity))
    };
    if blocks(after) && !blocks(before) {
        return Err("That would block yourself".into());
    }
    let passwords = read_passwords(&folder()?)?;
    let ways = Ways::load()?;
    let gets_in = |people: &People| {
        let has_key = (people.users.get(&owner)).is_some_and(|user| !user.keys.is_empty());
        let is_vouched_for = ways.others_vouch() && people.aliases.contains_key(&owner);
        passwords.contains_key(&owner) || has_key || is_vouched_for
    };
    if gets_in(before) && !gets_in(after) {
        return Err(LAST.into());
    }
    Ok(())
}

const LAST: &str = "That is your only way to sign in. Add another one first, with `fae auth add`";

/// Changes the settings, if that doesn't lock the owner out.
fn alter<R>(alter: impl FnOnce(&mut People) -> Result<R, String>) -> Result<R, String> {
    change(|people| {
        let before = people.clone();
        let result = alter(people)?;
        keep_owner(&before, people)?;
        Ok(result)
    })
}

fn others_vouch() -> Result<bool, String> {
    // The computer's accounts exist, whether or not Fae has seen them.
    #[cfg(target_os = "linux")]
    if crate::service::is_running() {
        return Ok(true);
    }
    Ok(is_for_everyone() || Ways::load()?.others_vouch())
}

/// Reads the public keys in this text, as Fae keeps them.
fn read_keys(text: &str) -> Result<Vec<String>, String> {
    let keys = ssh::authorized(text);
    if keys.is_empty() {
        return Err("There is no public SSH key. One starts like ssh-ed25519 or ssh-rsa".into());
    }
    let lines = keys.iter().map(|key| key.to_openssh());
    lines
        .collect::<Result<_, _>>()
        .map_err(|reason| reason.to_string())
}

/// Adds someone who signs in with a password, public SSH keys, or both.
pub fn add_user(name: &str, password: Option<&str>, keys: Option<&str>) -> Result<(), String> {
    if is_for_everyone() {
        return Err(
            "Here people sign in with their accounts on this computer, or through OAuth or PKI. \
             Add an account to the computer instead"
                .into(),
        );
    }
    let keys = keys.map(read_keys).transpose()?.unwrap_or_default();
    if keys.is_empty() && password.is_none() {
        return Err("Give them a password or an SSH key".into());
    }
    // Before anything is written.
    let check = password.map(super::check_of).transpose()?;
    alter(|people| {
        if name != own_name() || people.users.contains_key(name) {
            people.check_new(name)?;
        }
        people
            .users
            .entry(name.into())
            .or_default()
            .keys
            .extend(keys);
        Ok(())
    })?;
    if let Some(check) = check {
        super::keep_password(name, Some(&check))?;
    }
    note("user added", json!({ "person": name }));
    Ok(())
}

/// Lets someone who is here already sign in with this, too. A new password replaces the old one.
pub fn change_user(name: &str, password: Option<&str>, keys: Option<&str>) -> Result<(), String> {
    let keys = keys.map(read_keys).transpose()?.unwrap_or_default();
    let check = password.map(super::check_of).transpose()?;
    alter(|people| {
        if !people.users.contains_key(name) && name != own_name() {
            return Err(unknown(name));
        }
        people
            .users
            .entry(name.into())
            .or_default()
            .keys
            .extend(keys);
        Ok(())
    })?;
    if let Some(check) = check {
        super::keep_password(name, Some(&check))?;
    }
    note("user changed", json!({ "person": name }));
    Ok(())
}

/// The same for someone who may be here already, such as the owner.
pub fn change_or_add(name: &str, password: Option<&str>, keys: Option<&str>) -> Result<(), String> {
    if own_people()?.users.contains_key(name) {
        change_user(name, password, keys)
    } else {
        add_user(name, password, keys)
    }
}

fn unknown(name: &str) -> String {
    format!("Fae doesn't know {name}. `fae user list` shows everyone")
}

pub fn remove_user(name: &str) -> Result<(), String> {
    if name == own_name() {
        return Err("You can't remove yourself".into());
    }
    alter(|people| {
        if people.users.remove(name).is_none() {
            return Err(unknown(name));
        }
        people.forget(name);
        Ok(())
    })?;
    super::keep_password(name, None)?;
    note("user removed", json!({ "person": name }));
    Ok(())
}

/// Puts people and groups into a group, and makes it if it isn't there.
pub fn add_to_group(group: &str, members: &[String]) -> Result<(), String> {
    let others_vouch = others_vouch()?;
    alter(|people| {
        if !people.groups.contains_key(group) {
            people.check_new(group)?;
        }
        let words = members.iter().map(|one| people.word(one, others_vouch));
        let words = words.collect::<Result<Vec<_>, _>>()?;
        if words
            .iter()
            .any(|word| word.strip_prefix(GROUP) == Some(group))
        {
            return Err("A group can't be in itself".into());
        }
        people.groups.entry(group.into()).or_default().extend(words);
        Ok(())
    })?;
    note("group changed", json!({ "group": group, "added": members }));
    Ok(())
}

/// Takes them out again. Without any, the whole group goes.
pub fn remove_from_group(group: &str, members: &[String]) -> Result<(), String> {
    alter(|people| {
        let missing = || format!("There is no group {group}");
        if members.is_empty() {
            people.groups.remove(group).ok_or_else(missing)?;
            people.forget(&format!("{GROUP}{group}"));
            return Ok(());
        }
        for member in members {
            let word = people.word(member, true)?;
            let those = people.groups.get_mut(group).ok_or_else(missing)?;
            if !those.remove(&word) {
                return Err(format!("{member} isn't in {group}"));
            }
        }
        Ok(())
    })?;
    note(
        "group changed",
        json!({ "group": group, "removed": members }),
    );
    Ok(())
}

/// Says that these identities are one person, who then has this name.
pub fn add_alias(name: &str, identities: &[String]) -> Result<(), String> {
    let others_vouch = others_vouch()?;
    alter(|people| {
        let is_someone = name == own_name() || people.users.contains_key(name);
        if !is_someone && !people.aliases.contains_key(name) {
            people.check_new(name)?;
        }
        for identity in identities {
            let word = people.word(identity, others_vouch)?;
            if word.starts_with(GROUP) || word == GUEST || people.aliases.contains_key(&word) {
                return Err(format!("{identity} isn't one person's identity"));
            }
            let taken = people
                .aliases
                .iter()
                .find(|(_, those)| those.contains(&word));
            if let Some((other, _)) = taken.filter(|(other, _)| *other != name) {
                return Err(format!("{identity} is {other} already"));
            }
            people.aliases.entry(name.into()).or_default().insert(word);
        }
        Ok(())
    })?;
    note(
        "alias changed",
        json!({ "person": name, "identities": identities }),
    );
    Ok(())
}

/// Says that these identities are someone else after all. Without any, the whole alias goes.
pub fn remove_alias(name: &str, identities: &[String]) -> Result<(), String> {
    alter(|people| {
        let those = people.aliases.get_mut(name);
        let those = those.ok_or_else(|| format!("There is no alias {name}"))?;
        for identity in identities {
            if !those.remove(&distinguished(identity)) {
                return Err(format!("{identity} isn't an identity of {name}"));
            }
        }
        if identities.is_empty() || those.is_empty() {
            people.aliases.remove(name);
            if !people.users.contains_key(name) {
                people.forget(name);
            }
        }
        Ok(())
    })?;
    note("alias removed", json!({ "person": name }));
    Ok(())
}

/// Lets a person, a group or guests into a desktop, or all of them. Returns what they are called.
pub fn allow(who: &str, desktop: Option<&str>, control: bool) -> Result<String, String> {
    let others_vouch = others_vouch()?;
    let word = alter(|people| {
        let word = people.word(who, others_vouch)?;
        if word == own_name() {
            return Err("Your desktops are yours already".into());
        }
        people.allow(&word, desktop, control);
        Ok(word)
    })?;
    let about = json!({ "who": word, "for": desktop, "control": control });
    note("allowed", about);
    Ok(word)
}

pub fn disallow(who: &str, desktop: Option<&str>) -> Result<String, String> {
    let word = alter(|people| {
        let word = people.word(who, true)?;
        if !people.disallow(&word, desktop) {
            return Err(match desktop {
                Some(desktop) => format!("{who} isn't allowed in desktop {desktop} by itself"),
                None => format!("{who} isn't allowed in any desktop"),
            });
        }
        Ok(word)
    })?;
    note("disallowed", json!({ "who": word, "for": desktop }));
    Ok(word)
}

/// Keeps someone or a group out, whatever else lets them in. Ends their connections.
pub fn block(who: &str) -> Result<String, String> {
    let word = alter(|people| {
        // Anyone can turn up later with an identity that nobody here knows yet.
        let word = people.word(who, true)?;
        if !people.blocked.insert(word.clone()) {
            return Err(format!("{who} is blocked already"));
        }
        Ok(word)
    })?;
    note("blocked", json!({ "who": word }));
    Ok(word)
}

pub fn unblock(who: &str) -> Result<String, String> {
    let word = alter(|people| {
        let word = people.word(who, true)?;
        if !people.blocked.remove(&word) {
            return Err(format!("{who} isn't blocked"));
        }
        Ok(word)
    })?;
    note("unblocked", json!({ "who": word }));
    Ok(word)
}

/// The ways to sign in that are set up, in the order in which people are asked about them.
pub fn methods() -> Result<Vec<Method>, String> {
    let mut methods = Vec::new();
    #[cfg(target_os = "linux")]
    {
        let folder = folder()?;
        if let Some(oauth) = openid::Settings::load_from(&folder)? {
            let about = oauth.about();
            methods.push(Method {
                way: Way::OAuth,
                about,
            });
        }
        if let Some(pki) = certificates::Settings::load_from(&folder)? {
            let about = pki.authorities().file.display().to_string();
            methods.push(Method {
                way: Way::Pki,
                about,
            });
        }
    }
    let count = |count: usize| match count {
        1 => "1 person".to_owned(),
        count => format!("{count} people"),
    };
    let passwords = read_passwords(&folder()?)?.len();
    if passwords > 0 {
        let about = count(passwords);
        methods.push(Method {
            way: Way::Password,
            about,
        });
    }
    let users = own_people()?.users;
    let with_keys = users.values().filter(|user| !user.keys.is_empty()).count();
    if with_keys > 0 {
        let about = count(with_keys);
        methods.push(Method {
            way: Way::SshKey,
            about,
        });
    }
    Ok(methods)
}

/// Turns OAuth on, after asking the provider about itself. `account` is what it calls the owner.
#[cfg(target_os = "linux")]
pub fn add_oauth(
    issuer: &str,
    client: &str,
    secret: Option<&str>,
    account: Option<&str>,
) -> Result<(), String> {
    let folder = folder()?;
    if openid::Settings::load_from(&folder)?.is_some() {
        return Err(
            "OAuth is set up already. Remove it first, with `fae auth remove oauth`".into(),
        );
    }
    let secret_file = folder.join(openid::SECRET);
    let text = openid::Settings::written(issuer, client, secret.map(|_| &secret_file))?;
    openid::Settings::try_out(&text)?;
    if let Some(secret) = secret {
        super::write_setting(openid::SECRET, Some(secret))?;
    }
    super::write_public(openid::FILE, &text)?;
    note(
        "sign-in added",
        json!({ "way": Way::OAuth, "provider": issuer }),
    );
    name_owner(account)
}

/// Turns PKI on, after reading the authority's certificate. `dn` is the name in the owner's.
#[cfg(target_os = "linux")]
pub fn add_pki(authority: &std::path::Path, dn: Option<&str>) -> Result<(), String> {
    if certificates::Settings::load_from(&folder()?)?.is_some() {
        return Err("PKI is set up already. Remove it first, with `fae auth remove pki`".into());
    }
    let authority = std::path::absolute(authority).map_err(|reason| reason.to_string())?;
    let text = certificates::Settings::written(&authority)?;
    super::write_public(certificates::FILE, &text)?;
    let authority = authority.display().to_string();
    note(
        "sign-in added",
        json!({ "way": Way::Pki, "authority": authority }),
    );
    name_owner(dn)
}

/// The same with the certificate itself, which is kept next to the settings.
#[cfg(target_os = "linux")]
pub fn add_pki_with(authority: &[u8], dn: Option<&str>) -> Result<(), String> {
    const FILE: &str = "authority.pem";
    if certificates::Settings::load_from(&folder()?)?.is_some() {
        return Err("PKI is set up already. Remove it first".into());
    }
    let text = std::str::from_utf8(authority)
        .ok()
        .filter(|text| text.contains("-----BEGIN CERTIFICATE-----"))
        .ok_or("Choose a PEM file, which starts with -----BEGIN CERTIFICATE-----")?;
    super::write_public(FILE, text)?;
    add_pki(&folder()?.join(FILE), dn).inspect_err(|_| {
        let _ = super::write_setting(FILE, None);
    })
}

/// What the provider or the authority calls the owner. Where Fae is for many people, everyone has an
/// account of their own instead.
#[cfg(target_os = "linux")]
fn name_owner(identity: Option<&str>) -> Result<(), String> {
    match identity.filter(|_| !is_for_everyone()) {
        // The same name from someone else is someone else, unless the owner says so.
        Some(name) if name == own_name() => Err("Fae needs the whole name".into()),
        Some(identity) => add_alias(&own_name(), &[identity.to_owned()]),
        None => Ok(()),
    }
}

/// Whether a way works, as far as Fae can find out by itself.
pub fn test(way: Way) -> Result<(), String> {
    let missing = || format!("{way} isn't set up here");
    match way {
        #[cfg(target_os = "linux")]
        Way::OAuth => {
            let settings = openid::Settings::load_from(&folder()?)?;
            settings.ok_or_else(missing)?.test()
        }
        #[cfg(target_os = "linux")]
        Way::Pki => {
            let settings = certificates::Settings::load_from(&folder()?)?;
            settings.ok_or_else(missing)?.authorities().check_files()
        }
        _ => {
            let is_there = methods()?.iter().any(|method| method.way == way);
            is_there.then_some(()).ok_or_else(missing)
        }
    }
}

/// Turns a way off. With passwords and SSH keys, that removes everyone's.
pub fn remove_way(way: Way) -> Result<(), String> {
    let mut left = methods()?;
    if !left.iter().any(|method| method.way == way) {
        return Err(format!("{way} isn't set up here"));
    }
    left.retain(|method| method.way != way);
    let (people, owner) = (own_people()?, own_name());
    let has_alias = |is_dn: bool| {
        let theirs = people.aliases.get(&owner).into_iter().flatten();
        let mut theirs = theirs.filter(|identity| identity.contains('=') == is_dn);
        theirs.next().is_some()
    };
    let passwords = read_passwords(&folder()?)?;
    let lets_owner_in = |way: Way| match way {
        Way::OAuth => has_alias(false),
        Way::Pki => has_alias(true),
        Way::Password => passwords.contains_key(&owner),
        Way::SshKey => people
            .users
            .get(&owner)
            .is_some_and(|user| !user.keys.is_empty()),
        Way::Link | Way::Guest => false,
    };
    if !is_for_everyone() && !left.iter().any(|method| lets_owner_in(method.way)) {
        return Err(LAST.into());
    }
    match way {
        #[cfg(target_os = "linux")]
        Way::OAuth => {
            super::write_setting(openid::FILE, None)?;
            super::write_setting(openid::SECRET, None)?;
        }
        #[cfg(target_os = "linux")]
        Way::Pki => super::write_setting(certificates::FILE, None)?,
        Way::Password => {
            for name in passwords.keys() {
                super::keep_password(name, None)?;
            }
        }
        Way::SshKey => change(|people| {
            for user in people.users.values_mut() {
                user.keys.clear();
            }
            Ok(())
        })?,
        _ => {}
    }
    let gone = recognized()?.forget(|one: &Recognized| one.proven.way == way, 0);
    note("sign-in removed", json!({ "way": way, "computers": gone }));
    Ok(())
}

/// Whether anyone can sign in here, or an administrator has set Fae up for everyone.
pub fn is_set_up() -> Result<bool, String> {
    #[cfg(target_os = "linux")]
    if crate::service::is_running() {
        return Ok(true);
    }
    Ok(!Ways::load()?.is_empty())
}
