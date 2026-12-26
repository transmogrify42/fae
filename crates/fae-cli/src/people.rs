//! `fae user`, `fae group`, `fae alias`, `fae allow`, `fae block` and what undoes them.

use crate::auth::{new_password, read_key};
use clap::Subcommand;
use fae_server::desktop::Which;
use fae_server::identity::managing::{self, Someone};
use std::fmt::Write;

#[derive(Subcommand)]
pub enum Command {
    /// Let a person or a group into your desktops
    ///
    /// They can watch, unless you add --control. Without a desktop, this is about all of them, also
    /// those that you start later.
    Allow {
        /// A person, a group, or guest for everyone who hasn't signed in
        who: String,
        /// The desktop's name, or its display number, such as 32 or :32 [default: all of them]
        desktop: Option<Which>,
        /// Let them use the mouse and keyboard, not just watch. They can then do everything
        /// that you can, with your files and wherever you are signed in
        #[arg(long)]
        control: bool,
    },
    /// Stop letting a person or a group in
    Disallow {
        /// A person, a group, or guest
        who: String,
        /// The desktop's name, or its display number, such as 32 or :32 [default: all of them]
        desktop: Option<Which>,
    },
    /// Keep a person or a group out, whatever else lets them in
    ///
    /// Their connections end at once.
    Block {
        /// A person or a group
        who: String,
    },
    /// Stop blocking a person or a group
    Unblock {
        /// A person or a group
        who: String,
    },
    /// Add, change, list or remove the people who can sign in
    #[command(subcommand)]
    User(User),
    /// Put people into groups
    #[command(subcommand)]
    Group(Group),
    /// Give one name to several identities of the same person
    #[command(subcommand)]
    Alias(Alias),
}

#[derive(Subcommand)]
pub enum User {
    /// List everyone whom you have added or allowed, or who has signed in
    List {
        /// Print the list as JSON
        #[arg(long)]
        json: bool,
    },
    /// Add someone with a password or an SSH key
    ///
    /// People who sign in with OAuth or PKI don't have to be added.
    Add {
        /// Their username
        name: String,
        /// Their public SSH key, or a file with it. Without this, it asks for a password
        #[arg(long, value_name = "KEY")]
        ssh_key: Option<String>,
    },
    /// Change someone's password
    ///
    /// Computers where they used the old one have to sign in again.
    Password {
        /// Their username [default: your own]
        name: Option<String>,
    },
    /// Remove someone whom you have added
    Remove {
        /// Their username
        name: String,
    },
    /// Make someone sign in again on all their computers
    SignOut {
        /// The name that `fae user list` shows
        name: String,
    },
}

#[derive(Subcommand)]
pub enum Group {
    /// List the groups and who is in them
    List,
    /// Put people into a group
    Add {
        /// The group. It is made if it isn't there
        group: String,
        /// People and other groups, also those of your OAuth provider
        #[arg(required = true)]
        members: Vec<String>,
    },
    /// Take people out of a group, or remove the whole group
    Remove {
        /// The group
        group: String,
        /// Who isn't in it any more [default: everyone, and the group goes]
        members: Vec<String>,
    },
}

#[derive(Subcommand)]
pub enum Alias {
    /// List the aliases
    List,
    /// Say that these identities are the same person
    Add {
        /// The name that the person then has here
        name: String,
        /// Such as jeremy@example.com, or "CN=Jeremy,O=Example"
        #[arg(required = true)]
        identities: Vec<String>,
    },
    /// Remove an alias, or only these identities. They are different people again
    Remove {
        /// The alias
        name: String,
        /// All of them without this
        identities: Vec<String>,
    },
}

/// How the settings write a desktop.
fn word(desktop: Option<Which>) -> Option<String> {
    desktop.map(|desktop| match desktop {
        Which::Display(display) => display.to_string(),
        Which::Name(name) => name.to_string(),
    })
}

fn place(desktop: Option<&str>) -> String {
    desktop.map_or("all your desktops".into(), |name| format!("desktop {name}"))
}

/// Groups are called so in the settings.
fn shown(who: &str) -> String {
    who.strip_prefix("group:")
        .map_or(who.into(), |group| format!("The group {group}"))
}

impl Command {
    /// Returns what to print.
    pub fn run(self) -> Result<String, String> {
        Ok(match self {
            Self::Allow {
                who,
                desktop,
                control,
            } => {
                let desktop = word(desktop);
                let who = managing::allow(&who, desktop.as_deref(), control)?;
                let may = if control { "use" } else { "watch" };
                let place = place(desktop.as_deref());
                let who = if who == "guest" {
                    "Everyone who can reach this computer".into()
                } else {
                    shown(&who)
                };
                format!("{who} can {may} {place} now\n")
            }
            Self::Disallow { who, desktop } => {
                let desktop = word(desktop);
                let who = managing::disallow(&who, desktop.as_deref())?;
                let place = desktop.map_or("any of your desktops".into(), |one| place(Some(&one)));
                let who = if who == "guest" {
                    "Guests aren't".into()
                } else {
                    shown(&who) + " isn't"
                };
                format!("{who} allowed in {place} any more\n")
            }
            Self::Block { who } => format!("Blocked {}\n", lower(&managing::block(&who)?)),
            Self::Unblock { who } => format!("Unblocked {}\n", lower(&managing::unblock(&who)?)),
            Self::User(command) => return command.run(),
            Self::Group(command) => return command.run(),
            Self::Alias(command) => return command.run(),
        })
    }
}

fn lower(who: &str) -> String {
    shown(who).replace("The group", "the group")
}

impl User {
    fn run(self) -> Result<String, String> {
        Ok(match self {
            Self::List { json } => {
                let people = managing::list()?;
                if json {
                    let text = serde_json::to_string_pretty(&people);
                    return Ok(text.map_err(|reason| reason.to_string())? + "\n");
                }
                table(&people)
            }
            Self::Add { name, ssh_key } => {
                let key = ssh_key.map(|key| read_key(&key)).transpose()?;
                let password = match key {
                    Some(_) => None,
                    None => Some(new_password(&name)?),
                };
                managing::add_user(&name, password.as_deref(), key.as_deref())?;
                format!("Added {name}. Let them into a desktop with `fae allow {name}`\n")
            }
            Self::Password { name } => {
                let name = name.unwrap_or_else(|| fae_server::desktop::account().name.clone());
                let password = new_password(&name)?;
                managing::change_user(&name, Some(&password), None)?;
                format!("Changed the password for {name}\n")
            }
            Self::Remove { name } => {
                managing::remove_user(&name)?;
                format!("Removed {name}\n")
            }
            Self::SignOut { name } => match fae_server::identity::sign_out(&name)? {
                0 => format!("{name} isn't signed in anywhere\n"),
                1 => format!("Signed {name} out on 1 computer\n"),
                count => format!("Signed {name} out on {count} computers\n"),
            },
        })
    }
}

fn table(people: &[Someone]) -> String {
    if people.is_empty() {
        return "Nobody can sign in yet. Set it up with `fae auth add`\n".into();
    }
    let longest = people.iter().map(|one| one.name.chars().count());
    let width = longest.max().unwrap_or_default() + 2;
    let mut text = String::new();
    for one in people {
        let mut about: Vec<String> = Vec::new();
        if one.is_owner {
            about.push("you".into());
        }
        if one.is_blocked {
            about.push("blocked".into());
        }
        let ways: Vec<_> = one.ways.iter().map(ToString::to_string).collect();
        if !ways.is_empty() {
            about.push(format!("signs in with {}", ways.join(" and ")));
        }
        if !one.groups.is_empty() {
            about.push(format!("in {}", one.groups.join(", ")));
        }
        for allowed in &one.allowed {
            let may = if allowed.control {
                "can use"
            } else {
                "can watch"
            };
            about.push(format!("{may} {}", place(allowed.desktop.as_deref())));
        }
        writeln!(text, "{:<width$}{}", one.name, about.join("; "))
            .expect("writing to a string can't fail");
        for identity in &one.identities {
            writeln!(text, "{:<width$}{identity}", "").expect("writing to a string can't fail");
        }
    }
    text
}

/// Each name, and what belongs to it.
fn lines<'a>(all: impl Iterator<Item = (&'a String, Vec<String>)>, nothing: &str) -> String {
    let text: String = all
        .map(|(name, those)| format!("{name}: {}\n", those.join(", ")))
        .collect();
    if text.is_empty() {
        nothing.into()
    } else {
        text
    }
}

impl Group {
    fn run(self) -> Result<String, String> {
        Ok(match self {
            Self::List => {
                let people = fae_server::identity::everyone()?;
                let groups = people.groups.iter().map(|(group, members)| {
                    let members = members.iter().map(|one| lower(one)).collect();
                    (group, members)
                });
                lines(groups, "There are no groups yet\n")
            }
            Self::Add { group, members } => {
                managing::add_to_group(&group, &members)?;
                format!("Added {} to {group}\n", members.join(", "))
            }
            Self::Remove { group, members } => {
                managing::remove_from_group(&group, &members)?;
                match members.is_empty() {
                    true => format!("Removed the group {group}\n"),
                    false => format!("Took {} out of {group}\n", members.join(", ")),
                }
            }
        })
    }
}

impl Alias {
    fn run(self) -> Result<String, String> {
        Ok(match self {
            Self::List => {
                let people = fae_server::identity::everyone()?;
                let aliases = people.aliases.iter();
                let aliases = aliases.map(|(name, those)| (name, those.iter().cloned().collect()));
                lines(aliases, "There are no aliases yet\n")
            }
            Self::Add { name, identities } => {
                managing::add_alias(&name, &identities)?;
                format!("{} is {name} now\n", identities.join(", "))
            }
            Self::Remove { name, identities } => {
                managing::remove_alias(&name, &identities)?;
                match identities.is_empty() {
                    true => format!("Removed the alias {name}\n"),
                    false => format!("{} isn't {name} any more\n", identities.join(", ")),
                }
            }
        })
    }
}
