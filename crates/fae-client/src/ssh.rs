//! Reaches a desktop with the person's own `ssh` command, and then directly if the network
//! allows it.
//!
//! The desktop shows at once over SSH, and the person signs in only that way. Meanwhile this
//! tries the desktop's own port, which copes better with a bad network and can come back
//! after an interruption. If the port can't be reached, SSH stays.

use crate::network::Network;
use crate::session::{Problem, Proof, Route};
use crate::ssh_questions::Questions;
use fae_network::{From, To};
use fae_protocol::Direct;
use fae_protocol::link::Place;
use fae_protocol::names::Which;
use std::future::pending;
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;
use tokio::task::JoinHandle;

pub struct Ssh {
    computer: String,
    command: Command,
    /// Without them, it asks in the terminal.
    questions: Option<Questions>,
    /// Trying the desktop's own port.
    trying: Option<JoinHandle<Option<Better>>>,
    /// The direct way, once it has worked.
    direct: Option<Network>,
    /// Its first connection, until it is used.
    ready: Option<(From, To)>,
}

struct Better {
    network: Network,
    connection: (From, To),
    token: Vec<u8>,
}

impl Ssh {
    pub fn new(computer: &str, desktop: Option<&Which>, questions: Option<Questions>) -> Self {
        Self::with(computer, relay(computer, desktop), questions)
    }

    /// Starts an app there, and leads to that.
    pub fn run(computer: &str, app: &[String]) -> Self {
        let mut command = relay(computer, None);
        command.arg("--").args(app.iter().map(|part| quote(part)));
        Self::with(computer, command, None)
    }

    fn with(computer: &str, command: Command, questions: Option<Questions>) -> Self {
        Self {
            computer: computer.into(),
            command,
            questions,
            trying: None,
            direct: None,
            ready: None,
        }
    }
}

/// Connects to a desktop on another computer through its input and output.
pub fn relay(computer: &str, desktop: Option<&Which>) -> Command {
    let mut command = Command::new("ssh");
    // `Which` allows nothing that a shell would treat specially.
    command
        .args(["-T", "--", computer, "fae", "relay"])
        .args(desktop.map(ToString::to_string))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    command
}

/// A shell on the other computer reads what `ssh` runs. In quotes it changes nothing.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// `ssh` ends by itself when its input is closed.
impl Route for Ssh {
    type From = From;
    type To = To;
    const WANTS_DIRECT: bool = true;

    async fn open(&mut self) -> Result<(From, To), Problem> {
        if let Some(ready) = self.ready.take() {
            return Ok(ready);
        }
        if let Some(direct) = &mut self.direct {
            return direct.open().await;
        }
        if let Some(questions) = &mut self.questions {
            questions.prepare(&mut self.command).await?;
        }
        let ssh = self.command.spawn();
        let mut ssh = ssh.map_err(|reason| format!("Can't run ssh: {reason}"))?;
        if let (Some(questions), Some(errors)) = (&mut self.questions, ssh.stderr.take()) {
            questions.listen_to(errors);
        }
        let from = ssh.stdout.take().expect("the output is piped");
        let to = ssh.stdin.take().expect("the input is piped");
        Ok((Box::new(from), Box::new(to)))
    }

    fn computer(&self) -> Option<&str> {
        Some(&self.computer)
    }

    fn proofs(&self) -> Vec<Proof> {
        vec![Proof::Secret(Vec::new())]
    }

    fn round_trip(&self) -> Option<Duration> {
        self.direct.as_ref()?.round_trip()
    }

    fn welcome(&mut self, token: &[u8], direct: Option<Direct>) -> bool {
        if let Some(network) = &mut self.direct {
            return network.welcome(token, direct);
        }
        let attempt = connect_directly(self.computer.clone(), direct, token.to_vec());
        self.trying = Some(tokio::spawn(attempt));
        false
    }

    async fn improved(&mut self) -> Option<Vec<u8>> {
        let Some(trying) = &mut self.trying else {
            return pending().await;
        };
        let result = trying.await;
        self.trying = None;
        let better = result.ok()??;
        self.direct = Some(better.network);
        self.ready = Some(better.connection);
        Some(better.token)
    }

    async fn explain(&mut self, reason: String) -> String {
        match &mut self.questions {
            Some(questions) => {
                let words = questions.last_words().await;
                words.map_or(reason, |words| in_words(&self.computer, words))
            }
            None => reason,
        }
    }

    async fn close(&mut self) {
        if let Some(direct) = &mut self.direct {
            direct.close().await;
        }
    }
}

/// What most people run into, said so that they know what to do.
fn in_words(computer: &str, words: String) -> String {
    if let Some(problem) = words.strip_prefix("ssh: ") {
        return format!(
            "Can’t reach {computer} over SSH: {problem}. You can also paste a link, which works without SSH."
        );
    }
    // Each shell says it in its own way.
    if words.contains("command not found") || words.ends_with("fae: not found") {
        return format!("SSH doesn’t find Fae on {computer}. Is it installed there?");
    }
    words
}

async fn connect_directly(
    computer: String,
    direct: Option<Direct>,
    token: Vec<u8>,
) -> Option<Better> {
    let direct = direct?;
    let place = Place {
        computer: real_name(&computer).await?,
        port: direct.port,
    };
    let mut network = Network::with_token(place, direct.certificate);
    let connection = network.open().await.ok()?;
    Some(Better {
        network,
        connection,
        token,
    })
}

/// What `ssh` connects to for this name, which may only exist in the person's settings.
async fn real_name(computer: &str) -> Option<String> {
    let mut ssh = Command::new("ssh");
    let settings = ssh.args(["-G", "--", computer]).stdin(Stdio::null());
    let settings = settings.stderr(Stdio::null()).output().await.ok()?;
    let settings = String::from_utf8_lossy(&settings.stdout);
    let name = settings
        .lines()
        .find_map(|line| line.strip_prefix("hostname "));
    name.map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::{in_words, quote};

    #[test]
    fn it_says_what_to_do() {
        let missing = "SSH doesn’t find Fae on gpu. Is it installed there?";
        for said in [
            "sh: 1: fae: not found",
            "bash: line 1: fae: command not found",
            "zsh:1: command not found: fae",
        ] {
            assert_eq!(in_words("gpu", said.into()), missing);
        }
        let refused = in_words("gpu", "ssh: connect to host gpu port 22: refused".into());
        assert!(refused.starts_with("Can’t reach gpu over SSH: connect to host"));
        assert_eq!(
            in_words("gpu", "You have no desktops".into()),
            "You have no desktops"
        );
    }

    #[test]
    fn a_shell_reads_the_same_text() {
        for text in ["plain", "two words", "it's $HOME; `ls` \"x\" \\", ""] {
            let shell = std::process::Command::new("sh")
                .args(["-c", &format!("printf %s {}", quote(text))])
                .output();
            let Ok(shell) = shell else { return };
            assert_eq!(String::from_utf8_lossy(&shell.stdout), text);
        }
    }
}
