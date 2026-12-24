//! A desktop's only app: how it starts, and when it has ended.

use std::ffi::OsStr;
use std::io::{BufRead, BufReader};
use std::process::{ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

/// Many apps only start another program, or ask one that runs already, and end at once. They all
/// need the message bus that ends with the shell. So the shell says how the program has ended, and
/// waits.
const SHELL: &str = r#""$@" </dev/null >&2; echo $?; read -r _"#;

/// How long the app can be without a window after the program has ended.
const START: Duration = Duration::from_secs(30);
const PAUSE: Duration = Duration::from_secs(2);

/// Runs this program in a way that [`App`] can watch.
pub fn wrap(program: &OsStr) -> Command {
    let mut command = Command::new("sh");
    command.args(["-c", SHELL, "sh"]).arg(program);
    command
}

/// To be called after everything else is said about the command.
pub fn prepare(command: &mut Command) {
    command.stdin(Stdio::piped()).stdout(Stdio::piped());
    // Apps would look for parts of a desktop that isn't there.
    for about_desktop in [
        "DESKTOP_SESSION",
        "XDG_CURRENT_DESKTOP",
        "XDG_SESSION_DESKTOP",
    ] {
        command.env_remove(about_desktop);
    }
}

pub struct App {
    name: String,
    /// The shell waits until this closes.
    _input: ChildStdin,
    ended: Receiver<i32>,
    /// How the program has ended.
    code: Option<i32>,
    has_shown: bool,
    /// When it last had a window, or when it started.
    seen: Instant,
}

impl App {
    pub fn new(name: String, (input, output): (ChildStdin, ChildStdout)) -> Self {
        let (tell, ended) = mpsc::channel();
        std::thread::spawn(move || {
            let mut line = String::new();
            let _ = BufReader::new(output).read_line(&mut line);
            // This only fails if the desktop has ended.
            let _ = tell.send(line.trim().parse().unwrap_or(1));
        });
        Self {
            name,
            _input: input,
            ended,
            code: None,
            has_shown: false,
            seen: Instant::now(),
        }
    }

    /// Also says why, if the app has never shown anything.
    pub fn has_ended(&mut self, has_window: bool) -> Option<Result<(), String>> {
        if let Ok(code) = self.ended.try_recv() {
            self.code = Some(code);
        }
        if has_window {
            self.has_shown = true;
            self.seen = Instant::now();
            return None;
        }
        let code = self.code?;
        let name = &self.name;
        match (self.has_shown, code) {
            (true, _) => (self.seen.elapsed() > PAUSE).then_some(Ok(())),
            (false, 0) => (self.seen.elapsed() > START)
                .then(|| Err(format!("{name} has ended without showing a window"))),
            (false, 127) => Some(Err(format!("There is no program called {name}"))),
            (false, code) => Some(Err(format!("{name} has ended with the code {code}"))),
        }
    }
}
