//! `fae policy`.

use clap::{Subcommand, ValueEnum};
use fae_server::desktop::{
    Access, Action, Client, Counts, DEFAULT, Duty, Grant, Kind, Policies, SCHEMA, Subject, What,
    account,
};
use fae_server::identity::{Proven, Way, people::Known};
use std::fmt::Write;
use std::net::IpAddr;
use std::path::PathBuf;

#[derive(Subcommand)]
pub enum Command {
    /// Check a file, or the ones that Fae uses on this computer
    Check {
        /// The file [default: the ones in use]
        file: Option<PathBuf>,
    },
    /// Say whether someone could do something, and which policy decides it
    Test {
        /// Their name: an account on this computer, or anything for a guest
        person: String,
        /// What they want to do
        #[arg(value_enum)]
        action: Wanted,
        /// Their part in the desktop. Only the owner has an account
        #[arg(long, value_enum, default_value_t = Role::Owner)]
        role: Role,
        /// A group that the account is in. Can be given several times [default: your own
        /// groups, if you test your own account]
        #[arg(long = "group", value_name = "GROUP")]
        groups: Vec<String>,
        /// Where they connect from [default: the same computer]
        #[arg(long)]
        address: Option<IpAddr>,
        /// Their computer is managed
        #[arg(long)]
        managed: bool,
        /// How much they copy
        #[arg(long, default_value_t = 1)]
        bytes: u64,
        /// What they copy or paste
        #[arg(long, value_name = "KIND", default_value = "text")]
        kind: CopiedKind,
        /// The file that they copy, such as `/home/zoe/plan.pdf`
        #[arg(long)]
        path: Option<String>,
        /// How many desktops the computer already has, for `start`
        #[arg(long, value_name = "COUNT", default_value_t = 0)]
        desktops: usize,
        /// How many of them are theirs
        #[arg(long, value_name = "COUNT", default_value_t = 0)]
        own_desktops: usize,
        /// The kind of desktop that they start
        #[arg(long)]
        pool: Option<String>,
        /// Test this file instead of the ones that Fae uses
        #[arg(long)]
        file: Option<PathBuf>,
    },
    /// Print the policies that Fae comes with, as a start for your own
    Default,
    /// Print what policies can be about, as a Cedar schema
    Schema,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Role {
    Owner,
    Control,
    Watching,
    /// An AI agent. It joins to see the desktop and controls to use it
    Agent,
}

/// As policies call them.
#[derive(Clone, Copy, ValueEnum)]
#[value(rename_all = "camelCase")]
pub enum CopiedKind {
    Text,
    RichText,
    Image,
}

#[derive(Clone, Copy)]
pub enum Wanted {
    WithDesktop(Action),
    /// A new desktop from the managed service.
    Start,
    /// In the console, for all desktops of the managed service.
    Administer(Duty),
}

impl ValueEnum for Wanted {
    fn value_variants<'a>() -> &'a [Self] {
        static ALL: [Wanted; Action::ALL.len() + 3] = {
            let mut all = [Wanted::Start; Action::ALL.len() + 3];
            let mut i = 0;
            while i < Action::ALL.len() {
                all[i] = Wanted::WithDesktop(Action::ALL[i]);
                i += 1;
            }
            all[i] = Wanted::Administer(Duty::Observe);
            all[i + 1] = Wanted::Administer(Duty::Manage);
            all
        };
        &ALL
    }

    fn to_possible_value(&self) -> Option<clap::builder::PossibleValue> {
        Some(match self {
            Self::WithDesktop(action) => action.name().into(),
            Self::Start => "start".into(),
            Self::Administer(duty) => duty.name().into(),
        })
    }
}

impl Command {
    /// Returns what to print.
    pub fn run(self) -> Result<String, String> {
        match self {
            Self::Check { file: Some(file) } => {
                Policies::from_file(file.clone())?;
                Ok(format!("{} is fine\n", file.display()))
            }
            Self::Check { file: None } => {
                let mut text = String::new();
                for (file, is_there) in Policies::load(1, None)?.files() {
                    let state = if is_there { "is fine" } else { "isn't there" };
                    writeln!(text, "{} {state}", file.display())
                        .expect("writing to a string can't fail");
                }
                Ok(text)
            }
            Self::Test {
                person,
                action,
                role,
                groups,
                address,
                managed,
                bytes,
                kind,
                path,
                desktops,
                own_desktops,
                pool,
                file,
            } => {
                let policies = match file {
                    Some(file) => Policies::from_file(file),
                    None => Policies::load(1, None),
                }?;
                let access = match role {
                    Role::Owner => Access::Owner,
                    Role::Control => Access::Control,
                    Role::Watching | Role::Agent => Access::Watching,
                };
                let is_you = access == Access::Owner && person == account().name;
                let groups = match &groups[..] {
                    [] if is_you => &account().groups[..],
                    groups => groups,
                };
                let who = Grant {
                    // Only those who have signed in are in groups. The others are guests.
                    known: (access != Access::Owner && !groups.is_empty()).then(|| Known {
                        name: person.clone(),
                        identity: person.clone(),
                        groups: groups.to_vec(),
                        proven: Proven::local(Way::Password, &person),
                    }),
                    name: person,
                    access,
                };
                let subject = Subject {
                    is_agent: matches!(role, Role::Agent),
                    who: &who,
                    client: Client {
                        origin: address.map(Into::into),
                        is_managed: managed,
                        ..Client::default()
                    },
                    groups: groups.to_vec(),
                };
                let verdict = match action {
                    Wanted::WithDesktop(action) => {
                        let copied = What::Copied(match kind {
                            CopiedKind::Text => Kind::Text,
                            CopiedKind::RichText => Kind::RichText,
                            CopiedKind::Image => Kind::Image,
                        });
                        let what = path.as_deref().map_or(copied, What::File);
                        policies.decide_about(&subject, action, bytes, what)
                    }
                    Wanted::Start if access != Access::Owner => {
                        return Err("Guests can't start desktops".into());
                    }
                    Wanted::Administer(_) if access != Access::Owner => {
                        return Err("Guests can't be administrators".into());
                    }
                    Wanted::Administer(duty) => policies.may_do(&subject, duty),
                    Wanted::Start => {
                        let counts = Counts {
                            on_computer: desktops,
                            own: own_desktops,
                        };
                        policies.may_start(&subject, counts, pool.as_deref())
                    }
                };
                let word = if verdict.is_allowed {
                    "Allowed"
                } else {
                    "Denied"
                };
                Ok(if verdict.because.is_empty() {
                    format!("{word}: no policy allows it\n")
                } else {
                    format!("{word} by: {}\n", verdict.because.join(", "))
                })
            }
            Self::Default => Ok(DEFAULT.into()),
            Self::Schema => Ok(SCHEMA.into()),
        }
    }
}
