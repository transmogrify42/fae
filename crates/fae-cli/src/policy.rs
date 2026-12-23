//! `fae policy`.

use clap::{Subcommand, ValueEnum};
use fae_server::desktop::{Access, Action, DEFAULT, Grant, Policies, SCHEMA, Subject, account};
use std::fmt::Write;
use std::net::IpAddr;
use std::path::PathBuf;

#[derive(Subcommand)]
pub enum Command {
    /// Check a file, or the ones that Fae uses on this computer
    Check { file: Option<PathBuf> },
    /// Say whether someone could do something, and which policy decides it
    Test {
        /// Their name: an account on this computer, or anything for a guest
        person: String,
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
        /// How much text they copy
        #[arg(long, default_value_t = 1)]
        bytes: usize,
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
}

#[derive(Clone, Copy)]
pub struct Wanted(Action);

impl ValueEnum for Wanted {
    fn value_variants<'a>() -> &'a [Self] {
        static ALL: [Wanted; Action::ALL.len()] = {
            let mut all = [Wanted(Action::Join); Action::ALL.len()];
            let mut i = 0;
            while i < all.len() {
                all[i] = Wanted(Action::ALL[i]);
                i += 1;
            }
            all
        };
        &ALL
    }

    fn to_possible_value(&self) -> Option<clap::builder::PossibleValue> {
        Some(self.0.name().into())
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
                bytes,
                file,
            } => {
                let policies = match file {
                    Some(file) => Policies::from_file(file),
                    None => Policies::load(1, None),
                }?;
                let access = match role {
                    Role::Owner => Access::Owner,
                    Role::Control => Access::Control,
                    Role::Watching => Access::Watching,
                };
                if access != Access::Owner && !groups.is_empty() {
                    return Err("Guests are in no groups".into());
                }
                let is_you = access == Access::Owner && person == account().name;
                let groups = match &groups[..] {
                    [] if is_you => &account().groups[..],
                    groups => groups,
                };
                let who = Grant {
                    name: person,
                    access,
                };
                let subject = Subject {
                    who: &who,
                    origin: address.map(Into::into),
                    groups,
                };
                let verdict = policies.decide(&subject, action.0, bytes);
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
