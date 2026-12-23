//! Reaches a desktop with the person's own `ssh` command.

use crate::session::Route;
use fae_protocol::names::Which;
use std::process::Stdio;
use tokio::process::{ChildStdin, ChildStdout, Command};

pub struct Ssh(Command);

impl Ssh {
    pub fn new(computer: &str, desktop: Option<&Which>) -> Self {
        let mut ssh = Command::new("ssh");
        // `Which` allows nothing that a shell would treat specially.
        ssh.args(["-T", "--", computer, "fae", "relay"])
            .args(desktop.map(ToString::to_string))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        Self(ssh)
    }
}

/// It ends by itself when its input is closed.
impl Route for Ssh {
    type From = ChildStdout;
    type To = ChildStdin;

    async fn open(&mut self) -> Result<(ChildStdout, ChildStdin), String> {
        let ssh = self.0.spawn();
        let mut ssh = ssh.map_err(|reason| format!("Can't run ssh: {reason}"))?;
        let from = ssh.stdout.take().expect("the output is piped");
        let to = ssh.stdin.take().expect("the input is piped");
        Ok((from, to))
    }
}
