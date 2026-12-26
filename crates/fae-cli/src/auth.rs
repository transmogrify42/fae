//! `fae auth`, and what the first `fae start` asks.

use crate::{ask, ask_password, print};
use clap::{Subcommand, ValueEnum};
use fae_server::identity::{self, Way, managing};
use std::io::{IsTerminal, stdin};
use std::path::{Path, PathBuf};

#[derive(Subcommand)]
pub enum Command {
    /// Show how people can sign in
    List,
    /// Add a way to sign in. It asks for what that needs
    Add {
        /// Which one [default: it asks]
        way: Option<Choice>,
    },
    /// Check that a way to sign in works
    Test {
        /// Which one [default: all of them]
        way: Option<Choice>,
    },
    /// Turn a way to sign in off
    ///
    /// With passwords and SSH keys, this removes everyone's.
    Remove {
        /// Which one
        way: Choice,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, ValueEnum)]
pub enum Choice {
    #[cfg(target_os = "linux")]
    Oauth,
    #[cfg(target_os = "linux")]
    Pki,
    Password,
    SshKey,
}

impl Choice {
    fn way(self) -> Way {
        match self {
            #[cfg(target_os = "linux")]
            Self::Oauth => Way::OAuth,
            #[cfg(target_os = "linux")]
            Self::Pki => Way::Pki,
            Self::Password => Way::Password,
            Self::SshKey => Way::SshKey,
        }
    }

    fn title(self) -> &'static str {
        match self {
            #[cfg(target_os = "linux")]
            Self::Oauth => "OAuth",
            #[cfg(target_os = "linux")]
            Self::Pki => "PKI",
            Self::Password => "Username and password",
            Self::SshKey => "SSH key",
        }
    }
}

fn titled(way: Way) -> String {
    let all = Choice::value_variants().iter();
    let mut all = all.filter(|choice| choice.way() == way);
    all.next()
        .map_or(way.to_string(), |choice| choice.title().into())
}

impl Command {
    /// Returns what to print.
    pub fn run(self) -> Result<String, String> {
        match self {
            Self::List => {
                let methods = managing::methods()?;
                if methods.is_empty() && !identity::is_for_everyone() {
                    return Ok("Nobody can sign in yet. Set it up with `fae auth add`\n".into());
                }
                let lines = methods.iter();
                let lines = lines.map(|one| format!("{}: {}\n", titled(one.way), one.about));
                let accounts = "Username and password: the accounts on this computer\n";
                let more = identity::is_for_everyone().then_some(accounts);
                Ok(lines.collect::<String>() + more.unwrap_or_default())
            }
            Self::Add { way } => {
                let way = way.map_or_else(choose, Ok)?;
                add(way)?;
                Ok(format!("People can sign in with {} now\n", named(way)))
            }
            Self::Test { way } => {
                let ways = match way {
                    Some(way) => vec![way.way()],
                    None => managing::methods()?.iter().map(|one| one.way).collect(),
                };
                if ways.is_empty() {
                    return Err("Nobody can sign in yet. Set it up with `fae auth add`".into());
                }
                let mut text = String::new();
                for way in ways {
                    managing::test(way).map_err(|reason| format!("{}: {reason}", titled(way)))?;
                    text += &format!("{} works\n", titled(way));
                }
                Ok(text)
            }
            Self::Remove { way } => {
                managing::remove_way(way.way())?;
                Ok(format!("Nobody can sign in with {} now\n", named(way)))
            }
        }
    }
}

fn named(choice: Choice) -> &'static str {
    match choice {
        Choice::Password => "a username and password",
        Choice::SshKey => "an SSH key",
        #[cfg(target_os = "linux")]
        choice => choice.title(),
    }
}

/// Whether someone is there who can answer.
pub fn can_ask() -> bool {
    stdin().is_terminal()
}

/// Asks which of these someone wants, until they say one of the numbers. Returns its place.
pub fn pick(question: &str, choices: &[&str]) -> Result<usize, String> {
    for (index, choice) in choices.iter().enumerate() {
        let _ = print(&format!("  {}  {choice}\n", index + 1));
    }
    let _ = print("\n");
    loop {
        let answer = ask(question)?;
        match answer.trim().parse::<usize>() {
            Ok(number) if (1..=choices.len()).contains(&number) => return Ok(number - 1),
            _ if !can_ask() => return Err(format!("{answer:?} is none of the choices")),
            _ => {
                let _ = print(&format!("Type a number from 1 to {}\n", choices.len()));
            }
        }
    }
}

/// Asks how the person wants to sign in.
pub fn choose() -> Result<Choice, String> {
    let _ = print("Choose how to sign in to Fae:\n\n");
    let all = Choice::value_variants();
    let titles: Vec<_> = all.iter().map(|choice| choice.title()).collect();
    pick("Sign in with: ", &titles).map(|index| all[index])
}

/// Asks for what this way needs, and sets it up.
pub fn add(choice: Choice) -> Result<(), String> {
    let me = fae_server::desktop::account().name.clone();
    match choice {
        #[cfg(target_os = "linux")]
        Choice::Oauth => {
            let _ = print(&format!(
                "Add Fae at your provider first. The address to send people back to is:\n\n  {}\n\n",
                fae_server::daemon::page()?
            ));
            let issuer = ask("Address of the provider: ")?;
            let client = ask("Client ID: ")?;
            let secret = ask_password("Client secret, if it has one: ")?;
            let secret = Some(secret.trim()).filter(|secret| !secret.is_empty());
            let account = own("Your username there: ")?;
            let (issuer, client) = (issuer.trim(), client.trim());
            managing::add_oauth(issuer, client, secret, account.as_deref())
        }
        #[cfg(target_os = "linux")]
        Choice::Pki => {
            let authority = ask("File with the certificate of the authority: ")?;
            let dn = own("DN of your own certificate: ")?;
            managing::add_pki(&in_home(authority.trim()), dn.as_deref())
        }
        Choice::Password => managing::change_or_add(&me, Some(&new_password(&me)?), None),
        Choice::SshKey => {
            let suggested = suggested_key();
            let question = match &suggested {
                Some(file) => format!("Public key, or a file with it [{}]: ", file.display()),
                None => "Public key, or a file with it: ".into(),
            };
            let answer = ask(&question)?;
            let key = match (answer.trim(), suggested) {
                ("", Some(file)) => read_key(&file.display().to_string())?,
                (answer, _) => read_key(answer)?,
            };
            managing::change_or_add(&me, None, Some(&key))
        }
    }
}

/// Asks what others call this person. Where Fae is for everyone, the accounts of the computer say it.
#[cfg(target_os = "linux")]
fn own(question: &str) -> Result<Option<String>, String> {
    if identity::is_for_everyone() {
        return Ok(None);
    }
    let answer = ask(question)?;
    match answer.trim() {
        "" => Err("Without that, Fae doesn't know which one is you".into()),
        answer => Ok(Some(answer.into())),
    }
}

pub fn new_password(name: &str) -> Result<String, String> {
    let password = ask_password(&format!("Password for {name}: "))?;
    // Scripts don't mistype.
    if can_ask() && ask_password("The same again: ")? != password {
        return Err("The two passwords are different".into());
    }
    Ok(password)
}

/// The keys with which this person already signs in to this computer, or their own one.
fn suggested_key() -> Option<PathBuf> {
    let folder = std::env::home_dir()?.join(".ssh");
    let has_key = |file: &PathBuf| {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        !identity::ssh::authorized(&text).is_empty()
    };
    let files = [
        "authorized_keys",
        "id_ed25519.pub",
        "id_ecdsa.pub",
        "id_rsa.pub",
    ];
    files.iter().map(|name| folder.join(name)).find(has_key)
}

/// Reads public keys from a file, unless this is one itself.
pub fn read_key(given: &str) -> Result<String, String> {
    if identity::ssh::read(given).is_ok() {
        return Ok(given.into());
    }
    let file = in_home(given);
    std::fs::read_to_string(&file)
        .map_err(|reason| format!("Can't read {}: {reason}", file.display()))
}

/// Answers don't go through a shell, which would do this.
fn in_home(given: &str) -> PathBuf {
    let home = std::env::home_dir();
    match (given.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => Path::new(given).to_owned(),
    }
}
