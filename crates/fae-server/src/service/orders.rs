//! What administrators can ask of a server, and doing it. The policies have decided before that they
//! may.

use super::accounts::Identity;
use super::gateway::Servers;
use super::limits::{self, Known};
use super::load::Shares;
use super::person::Person;
use super::{AUDIT, STATE, people};
use crate::desktop::Origin;
use crate::desktop::audit::Audit;
use crate::desktop::certificates::hash_of;
use crate::desktop::policies::Duty;
use crate::identity::changing::{self, Change};
use crate::identity::kept::make_secret;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs;
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// There is no new desktop here while this file is there.
const RESTING: &str = "/etc/fae/resting";

/// What programs can show instead of signing in. There is a file for each, named after its hash.
const TOKENS: &str = "/etc/fae/tokens";

/// The hidden command that shows a message in a desktop.
pub const ANNOUNCE: &str = "announce";

/// The longest message for people.
const LONGEST: usize = 2000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "does", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Order {
    /// Everything about the server and its desktops.
    Status,
    /// How that was before. Only the gateway knows.
    History,
    /// Ends a desktop and the apps in it.
    End { display: u32 },
    /// Shows a message on one desktop, or on all.
    Announce { display: Option<u32>, text: String },
    /// Keeps new desktops away, or lets them come again.
    Rest { rests: bool },
    /// Turns a server on or off, with the administrator's own command.
    Turn { on: bool },
    /// Makes someone sign in again.
    SignOut { person: String },
    /// Who can sign in, how, and what is known about them. `address` is where they do.
    People { address: String },
    /// Changes something of that.
    Change { change: Change },
}

impl Order {
    pub fn duty(&self) -> Duty {
        match self {
            Self::Status | Self::History => Duty::Observe,
            Self::People { .. } | Self::Change { .. } => Duty::Administer,
            Self::End { .. }
            | Self::Announce { .. }
            | Self::Rest { .. }
            | Self::Turn { .. }
            | Self::SignOut { .. } => Duty::Manage,
        }
    }

    /// Whether one computer does it for all servers.
    pub fn is_for_gateway(&self) -> bool {
        matches!(
            self,
            Self::History
                | Self::SignOut { .. }
                | Self::Turn { .. }
                | Self::People { .. }
                | Self::Change { .. }
        )
    }

    /// Whether it makes no sense for all servers.
    pub fn is_for_one(&self) -> bool {
        matches!(
            self,
            Self::End { .. }
                | Self::Rest { .. }
                | Self::Turn { .. }
                | Self::Announce {
                    display: Some(_),
                    ..
                }
        )
    }

    /// Does it on this computer. `server` is the one that it is about, if this is a gateway. Returns
    /// what to tell the administrator.
    pub fn obey(
        &self,
        who: &Identity,
        origin: Origin,
        fae: &Path,
        server: Option<&str>,
    ) -> Result<Value, String> {
        let result = self.try_to_obey(fae, server);
        let about = match self {
            Self::Status | Self::History | Self::People { .. } => None,
            Self::Change { change } => Some(change.about()),
            _ => Some(serde_json::to_value(self).expect("it has only text and numbers")),
        };
        if let Some(mut about) = about {
            about["server"] = server.into();
            about["address"] = origin.to_string().into();
            about["problem"] = result.as_ref().err().cloned().into();
            Audit::in_file(AUDIT.into(), None, &who.person).write("managed", about);
        }
        result
    }

    fn try_to_obey(&self, fae: &Path, server: Option<&str>) -> Result<Value, String> {
        let desktops = || limits::all(Path::new(STATE));
        let find = |display| {
            let mut desktops = desktops().into_iter();
            let found = desktops.find(|desktop| desktop.display == display);
            found.ok_or_else(|| format!("Desktop {display} was closed"))
        };
        match self {
            Self::Status => {
                return Ok(json!({
                    "load": Shares::now(),
                    "isResting": is_resting(),
                    "desktops": desktops().into_iter().map(shown).collect::<Vec<_>>(),
                }));
            }
            Self::End { display } => {
                run(fae, &find(*display)?, &["stop"], &[])?;
            }
            Self::Announce { display, text } => {
                let text = text.trim();
                if text.is_empty() || text.len() > LONGEST {
                    return Err("Write a message with up to 2000 letters".into());
                }
                match display {
                    Some(display) => run(fae, &find(*display)?, &[ANNOUNCE], &[text])?,
                    None => {
                        // One that has just ended doesn't matter.
                        for desktop in desktops() {
                            let _ = run(fae, &desktop, &[ANNOUNCE], &[text]);
                        }
                    }
                }
            }
            Self::Rest { rests } => set_resting(*rests)?,
            Self::Turn { on } => turn(server.unwrap_or_default(), *on)?,
            Self::SignOut { person } => {
                super::sign_out(person)?;
            }
            Self::People { address } => return changing::status(address),
            Self::Change { change } => change.make()?,
            Self::History => {}
        }
        Ok(json!({}))
    }
}

/// What administrators can see of a desktop. Whom its owner lets in isn't for them.
fn shown(desktop: Known) -> Value {
    let mut shown = serde_json::to_value(desktop).expect("it has only text and numbers");
    if let Some(shown) = shown.as_object_mut() {
        shown.remove("open");
    }
    shown
}

/// Runs `fae` as the desktop's owner.
fn run(fae: &Path, desktop: &Known, before: &[&str], after: &[&str]) -> Result<(), String> {
    let person = Person::find(&desktop.account);
    let person = person.ok_or_else(|| format!("There is no account {}", desktop.account))?;
    let result = people::command(&person, fae)
        .args(before)
        .arg(desktop.display.to_string())
        .args(after)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status();
    match result {
        Ok(status) if status.success() => Ok(()),
        Ok(_) => Err(format!("Desktop {} doesn't answer", desktop.display)),
        Err(reason) => Err(format!("Can't run fae: {reason}")),
    }
}

/// Runs the administrator's command that turns a server on or off.
fn turn(server: &str, on: bool) -> Result<(), String> {
    let servers = Servers::load()?.ok_or("This isn't a gateway")?;
    if !servers.servers.iter().any(|known| known.name == server) {
        return Err(format!("There is no server {server}"));
    }
    let power = servers
        .power
        .ok_or("servers.toml doesn't say how to turn servers on and off")?;
    let (program, arguments) = power.command.split_first().ok_or("The command is empty")?;
    let output = Command::new(program)
        .args(arguments)
        .args([if on { "on" } else { "off" }, server])
        .stdin(Stdio::null())
        .output()
        .map_err(|reason| format!("Can't run {program}: {reason}"))?;
    if output.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&output.stderr);
    let last = said
        .trim_end()
        .lines()
        .last()
        .unwrap_or("it says no reason");
    Err(format!("{program} failed: {last}"))
}

pub fn is_resting() -> bool {
    Path::new(RESTING).exists()
}

fn set_resting(rests: bool) -> Result<(), String> {
    let result = if rests {
        fs::write(
            RESTING,
            "New desktops start elsewhere while this file is here.\n",
        )
    } else {
        match fs::remove_file(RESTING) {
            Err(reason) if reason.kind() == ErrorKind::NotFound => Ok(()),
            other => other,
        }
    };
    result.map_err(|reason| format!("Can't change {RESTING}: {reason}"))
}

/// Makes a token for a program. Policies decide what the program may do, by this name.
pub fn make_token(name: &str) -> Result<String, String> {
    if !rustix::process::geteuid().is_root() {
        return Err("Only root can make one".into());
    }
    if name.trim().is_empty() {
        return Err("Say what it is for".into());
    }
    let token = URL_SAFE_NO_PAD.encode(make_secret()?);
    let file = file_of(&token);
    let mut folder = fs::DirBuilder::new();
    let mut options = fs::OpenOptions::new();
    folder
        .recursive(true)
        .mode(0o700)
        .create(TOKENS)
        .and_then(|()| options.write(true).create_new(true).mode(0o600).open(&file))
        .and_then(|mut file| file.write_all(name.trim().as_bytes()))
        .map_err(|reason| format!("Can't write {}: {reason}", file.display()))?;
    Ok(token)
}

/// Makes the tokens with this name worthless. Returns how many there were.
pub fn remove_token(name: &str) -> Result<usize, String> {
    if !rustix::process::geteuid().is_root() {
        return Err("Only root can remove one".into());
    }
    let files = fs::read_dir(TOKENS).into_iter().flatten().flatten();
    let is_it = |file: &fs::DirEntry| {
        let kept = fs::read_to_string(file.path());
        kept.is_ok_and(|kept| kept == name.trim())
    };
    Ok(files
        .filter(|file| is_it(file) && fs::remove_file(file.path()).is_ok())
        .count())
}

/// The name of the program with this token.
pub fn program_with(token: &str) -> Option<String> {
    fs::read_to_string(file_of(token)).ok()
}

fn file_of(token: &str) -> PathBuf {
    let hash = hash_of(token.as_bytes());
    let name: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    Path::new(TOKENS).join(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_are_what_the_api_documents() {
        let read = |value: Value| serde_json::from_value::<Order>(value);
        let end = read(json!({"does": "end", "display": 3})).unwrap();
        assert_eq!(
            (end.duty(), &end),
            (Duty::Manage, &Order::End { display: 3 })
        );
        let all = read(json!({"does": "announce", "text": "Hi"})).unwrap();
        assert!(matches!(all, Order::Announce { display: None, .. }));
        assert_eq!(
            read(json!({"does": "status"})).unwrap().duty(),
            Duty::Observe
        );
        for wrong in [
            json!({"does": "end"}),
            json!({"does": "end", "display": 3, "force": true}),
            json!({"does": "nothing"}),
        ] {
            assert!(read(wrong).is_err());
        }
    }
}
