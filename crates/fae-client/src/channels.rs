//! Runs the programs that the person has chosen for channels, and connects them with those in the
//! desktop. Only the names go to the desktop, which can't choose what runs here.

use crate::session::Remote;
use fae_protocol::channels::{MOST_WAITING, Until, carry};
use fae_protocol::{Channel, ChannelEvent, ToServer};
#[cfg(unix)]
use rustix::process::{Pid, Signal, kill_process_group};
use std::collections::HashMap;
use std::process::Stdio;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;
use tokio::process::{Child, Command};
use tokio::sync::mpsc::{Sender, channel};
use tokio::time::timeout;

/// How long a program has to end once nobody talks to it any more.
const PATIENCE: Duration = Duration::from_secs(5);

/// Each open channel is a program here, so the desktop can't have any number of them.
const MOST: usize = 32;

/// Which program to run for the channel with this name.
#[derive(Debug, Clone, PartialEq)]
pub struct ForChannel {
    name: String,
    /// For the system's shell.
    command: String,
}

impl FromStr for ForChannel {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text.split_once('=') {
            Some((name, command)) if !name.is_empty() && !command.trim().is_empty() => Ok(Self {
                name: name.to_owned(),
                command: command.to_owned(),
            }),
            _ => Err("say which program to run, such as notes=my-program"),
        }
    }
}

impl ForChannel {
    fn start(&self) -> std::io::Result<Program> {
        #[cfg(not(windows))]
        let mut command = {
            let mut command = Command::new("sh");
            // A group of its own, so that whatever the shell starts ends with it.
            command.args(["-c", &self.command]).process_group(0);
            command
        };
        #[cfg(windows)]
        let mut command = {
            let mut command = Command::new("cmd");
            // It has its own rules for quotes, so it gets the text as it is.
            command.raw_arg("/C").raw_arg(&self.command);
            command
        };
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        command.kill_on_drop(true).spawn().map(Program)
    }
}

/// It ends at the latest when this is dropped.
struct Program(Child);

#[cfg(unix)]
impl Drop for Program {
    fn drop(&mut self) {
        // There is none any more once it has ended.
        if let Some(number) = self.0.id()
            && let Some(group) = Pid::from_raw(number as i32)
        {
            let _ = kill_process_group(group, Signal::KILL);
        }
    }
}

/// Those of one session.
pub struct Channels {
    programs: Arc<[ForChannel]>,
    open: HashMap<u32, Sender<ChannelEvent<String>>>,
}

impl Channels {
    pub fn new(programs: Arc<[ForChannel]>) -> Self {
        let open = HashMap::new();
        Self { programs, open }
    }

    /// The desktop is there, perhaps again.
    pub fn offer(&mut self, remote: &Remote) {
        self.open.clear();
        if !self.programs.is_empty() {
            let names = self.programs.iter().map(|one| one.name.as_str());
            remote.send(ToServer::Channels(names.collect()));
        }
    }

    /// Without a connection, nothing that is open can go on.
    pub fn lost(&mut self) {
        self.open.clear();
    }

    /// Something from the desktop. Must be called in the session's runtime.
    pub fn hear(&mut self, Channel { number, what }: Channel<&str>, remote: &Remote) {
        if let ChannelEvent::Open(name) = what {
            self.start(number, name, remote.clone());
            return;
        }
        let is_over = what == ChannelEvent::Gone;
        if let Some(open) = self.open.get(&number)
            && (open.try_send(what.into_owned()).is_err() || is_over)
        {
            self.open.remove(&number);
        }
    }

    fn start(&mut self, number: u32, name: &str, remote: Remote) {
        let say = move |what: ChannelEvent<&str>| {
            remote.send(ToServer::Channel(Channel { number, what }));
        };
        self.open.retain(|_, one| !one.is_closed());
        let program = self.programs.iter().find(|one| one.name == name);
        let Some(program) = program.filter(|_| self.open.len() < MOST) else {
            say(ChannelEvent::Gone);
            return;
        };
        let mut program = match program.start() {
            Ok(program) => program,
            Err(reason) => {
                eprintln!("fae: Can't start the program for the channel {name}: {reason}");
                say(ChannelEvent::Gone);
                return;
            }
        };
        let (tell, heard) = channel(MOST_WAITING);
        self.open.insert(number, tell);
        let from = program.0.stdout.take().expect("it was asked for");
        let to = program.0.stdin.take().expect("it was asked for");
        tokio::spawn(async move {
            carry(from, to, heard, say, Until::WeClose).await;
            // It gets the end of its input now. If that isn't enough, dropping it is.
            let _ = timeout(PATIENCE, program.0.wait()).await;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_have_names() {
        let program: ForChannel = "notes=add --to 'a=b'".parse().unwrap();
        assert_eq!(program.name, "notes");
        assert_eq!(program.command, "add --to 'a=b'");
        for wrong in ["notes", "=add", "notes= "] {
            wrong.parse::<ForChannel>().unwrap_err();
        }
    }
}
