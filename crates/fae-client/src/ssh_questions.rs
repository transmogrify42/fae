//! Brings the questions of `ssh` into the start window, for people without a terminal.
//!
//! `ssh` can run another program that asks. That is `fae` again, which passes the question on to
//! the window over a connection that only this computer can reach.

use crate::service::Terminal;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpStream};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, BufReader};
use tokio::process::{ChildStderr, Command};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// Where that program finds the port and the secret.
const WHERE: &str = "FAE_ASK";

/// Nobody else on this computer can ask, because they don't have it.
const SECRET: usize = 32;

/// The longest question, and the most that is kept of what `ssh` says.
const LARGEST: usize = 16 << 10;

/// How long someone can take to send a question.
const PATIENCE: Duration = Duration::from_secs(5);

/// The window for the questions, and what `ssh` has said.
pub struct Questions {
    asker: Arc<Mutex<Box<dyn Terminal + Send>>>,
    said: Arc<Mutex<String>>,
    /// Reads what it says.
    reading: Option<JoinHandle<()>>,
    port: Option<u16>,
    secret: String,
}

impl Questions {
    pub fn new(asker: Box<dyn Terminal + Send>) -> Self {
        let mut secret = [0; SECRET];
        aws_lc_rs::rand::fill(&mut secret).expect("the system has random numbers");
        Self {
            asker: Arc::new(Mutex::new(asker)),
            said: Arc::default(),
            reading: None,
            port: None,
            secret: secret.iter().map(|byte| format!("{byte:02x}")).collect(),
        }
    }

    /// Makes this `ssh` ask here.
    pub async fn prepare(&mut self, ssh: &mut Command) -> Result<(), String> {
        let port = match self.port {
            Some(port) => port,
            None => self.listen().await?,
        };
        let fae = std::env::current_exe();
        let fae = fae.map_err(|reason| format!("Can't find Fae's own program: {reason}"))?;
        ssh.env("SSH_ASKPASS", fae)
            .env("SSH_ASKPASS_REQUIRE", "force")
            .env(WHERE, format!("{port} {}", self.secret))
            .stderr(Stdio::piped());
        Ok(())
    }

    async fn listen(&mut self) -> Result<u16, String> {
        let problem = |reason| format!("Can't wait for questions from ssh: {reason}");
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await;
        let listener = listener.map_err(problem)?;
        let port = listener.local_addr().map_err(problem)?.port();
        let asker = Arc::clone(&self.asker);
        let said = Arc::clone(&self.said);
        let secret = self.secret.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let reading = read_question(&mut stream, &secret);
                let Ok(Some(question)) = tokio::time::timeout(PATIENCE, reading).await else {
                    continue;
                };
                // The person can take long, and leaving doesn't wait for this thread.
                let (send, answer) = oneshot::channel();
                let asker = Arc::clone(&asker);
                let said = std::mem::take(&mut *said.lock().expect("nothing panics with it"));
                std::thread::spawn(move || {
                    let mut asker = asker.lock().expect("nothing panics with it");
                    let _ = send.send(ask(&mut **asker, &question, said.trim()));
                });
                if let Ok(Some(answer)) = answer.await {
                    use tokio::io::AsyncWriteExt;
                    let _ = stream.write_all(format!("+{answer}").as_bytes()).await;
                }
            }
        });
        self.port = Some(port);
        Ok(port)
    }

    /// Keeps what `ssh` says, such as the server's notice or what is wrong.
    pub fn listen_to(&mut self, errors: ChildStderr) {
        let said = Arc::clone(&self.said);
        said.lock().expect("nothing panics with it").clear();
        self.reading = Some(tokio::spawn(async move {
            let mut errors = BufReader::new(errors);
            let mut part = [0; 1024];
            while let Ok(length @ 1..) = errors.read(&mut part).await {
                let mut said = said.lock().expect("nothing panics with it");
                if said.len() < LARGEST {
                    *said += &String::from_utf8_lossy(&part[..length]);
                }
            }
        }));
    }

    /// The last thing that `ssh` has said, which is why it has ended.
    pub async fn last_words(&mut self) -> Option<String> {
        let reading = self.reading.take()?;
        // It has closed its output already.
        let _ = tokio::time::timeout(Duration::from_secs(1), reading).await;
        let said = self.said.lock().expect("nothing panics with it");
        let line = said.lines().rfind(|line| !line.trim().is_empty())?;
        // The other side runs Fae too.
        Some(line.trim().trim_start_matches("fae: ").to_owned())
    }
}

/// Returns None if the person doesn't want to go on.
fn ask(asker: &mut dyn Terminal, question: &str, said: &str) -> Option<String> {
    if !said.is_empty() {
        asker.tell(said);
    }
    // Such as whether to trust a computer that it has never seen.
    if let Some((question, _)) = question.split_once("(yes/no") {
        // Its last line asks what the window's buttons ask.
        let question = question
            .rsplit_once('\n')
            .map_or(question, |(text, _)| text);
        let is_right = asker.confirm(question.trim()).ok()?;
        return is_right.then(|| "yes".into());
    }
    asker.ask(question, true).ok()
}

async fn read_question(stream: &mut tokio::net::TcpStream, secret: &str) -> Option<String> {
    let mut text = Vec::new();
    let mut limited = stream.take(LARGEST as u64);
    limited.read_to_end(&mut text).await.ok()?;
    let text = String::from_utf8(text).ok()?;
    let (given, question) = text.split_once('\n')?;
    // Its length isn't secret.
    let is_right = given.len() == secret.len()
        && aws_lc_rs::constant_time::verify_slices_are_equal(given.as_bytes(), secret.as_bytes())
            .is_ok();
    is_right.then(|| question.to_owned())
}

/// Whether `ssh` has run this program to ask something. Returns the answer for it, or None if
/// there is none.
pub fn answer(mut arguments: impl Iterator<Item = OsString>) -> Option<Option<String>> {
    let place = std::env::var(WHERE).ok()?;
    let question = arguments.nth(1)?.into_string().ok()?;
    Some(pass_on(&place, &question))
}

fn pass_on(place: &str, question: &str) -> Option<String> {
    let (port, secret) = place.split_once(' ')?;
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port.parse().ok()?)).ok()?;
    write!(stream, "{secret}\n{question}").ok()?;
    stream.shutdown(Shutdown::Write).ok()?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).ok()?;
    answer.strip_prefix('+').map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Person;

    impl Terminal for Person {
        fn tell(&mut self, _: &str) {}

        fn ask(&mut self, question: &str, _: bool) -> Result<String, String> {
            assert_eq!(question, "Password: ");
            Ok(" a secret".into())
        }

        fn confirm(&mut self, question: &str) -> Result<bool, String> {
            Ok(question.ends_with("it is right."))
        }
    }

    #[tokio::test]
    async fn only_ssh_gets_answers() {
        let mut questions = Questions::new(Box::new(Person));
        let port = questions.listen().await.unwrap();
        let secret = questions.secret.clone();
        let pass_on = |secret: &str, question: &'static str| {
            let place = format!("{port} {secret}");
            tokio::task::spawn_blocking(move || pass_on(&place, question))
        };
        let password = pass_on(&secret, "Password: ").await.unwrap();
        assert_eq!(password.as_deref(), Some(" a secret"));
        let right = pass_on(&secret, "I say\nit is right.\nAre you sure (yes/no)? ").await;
        assert_eq!(right.unwrap().as_deref(), Some("yes"));
        assert_eq!(pass_on(&secret, "Wrong (yes/no)? ").await.unwrap(), None);
        assert_eq!(pass_on("wrong", "Password: ").await.unwrap(), None);
    }
}
