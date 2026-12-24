//! Writes down who did what with a desktop, but never what was in it. Unlike the log, this
//! stays when the desktop ends. All desktops of a person on a computer share one file, with an
//! event as JSON on each line.

use super::account::account;
use super::records;
use super::strangers::{Allowance, Limit};
use super::system::private_file;
use serde_json::{Map, Value, json};
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// Beyond this size a new file starts, and the last few stay. Someone who fills them on purpose
/// can't fill the disk.
const LARGEST: u64 = 10 << 20;
const OLD: usize = 9;

pub struct Audit {
    /// None for what isn't about one desktop.
    desktop: Option<u32>,
    owner: String,
    to: To,
}

enum To {
    File {
        path: PathBuf,
        /// Held while writing.
        writing: Mutex<()>,
    },
    /// The managed service, which keeps the log where the owner can't change it.
    Service(File),
}

/// How many bytes a desktop can send at once, and how fast it can go on. That is plenty for what
/// really happens there, and its owner can't push what others did out of the log.
const FROM_DESKTOP: Limit = (200_000.0, Duration::from_millis(10));

/// What a desktop doesn't decide itself.
const FROM_SERVICE: [&str; 4] = ["signed in", "sign-in refused", "started", "ended"];

/// What a desktop says about itself, for administrators. It isn't written down.
pub const STATUS: &str = "status";

/// Only the one who writes the log decides these.
const FIXED: [&str; 4] = ["time", "desktop", "owner", "event"];

/// The log of all desktops of this person on this computer.
pub fn own_file() -> Result<PathBuf, String> {
    Ok(records::folder()?.join("audit.jsonl"))
}

impl Audit {
    /// In the person's own log.
    pub fn new(display: u32) -> Result<Self, String> {
        Ok(Self::in_file(own_file()?, Some(display), &account().name))
    }

    pub fn in_file(path: PathBuf, desktop: Option<u32>, owner: &str) -> Self {
        Self {
            desktop,
            owner: owner.into(),
            to: To::File {
                path,
                writing: Mutex::default(),
            },
        }
    }

    pub fn to_service(service: File, display: u32) -> Self {
        Self {
            desktop: Some(display),
            owner: account().name.clone(),
            to: To::Service(service),
        }
    }

    /// `details` is a JSON object.
    pub fn write(&self, event: &str, details: Value) {
        let mut line = Map::new();
        let now = OffsetDateTime::now_utc().replace_nanosecond(0);
        let now = now.ok().and_then(|now| now.format(&Rfc3339).ok());
        line.insert("time".into(), now.into());
        if let Some(desktop) = self.desktop {
            line.insert("desktop".into(), desktop.into());
        }
        line.insert("owner".into(), self.owner.as_str().into());
        line.insert("event".into(), event.into());
        if let Value::Object(details) = details {
            let is_allowed = |(name, value): &(String, Value)| {
                !value.is_null() && !FIXED.contains(&name.as_str())
            };
            line.extend(details.into_iter().filter(is_allowed));
        }
        // In one piece, so that desktops can't get into each other's lines.
        let line = json!(line).to_string() + "\n";
        let written = match &self.to {
            To::File { path, writing } => {
                let _turn = writing.lock().expect("nothing panics");
                add(path, &line)
            }
            To::Service(service) => (&*service).write_all(line.as_bytes()),
        };
        if let Err(reason) = written {
            log!("Can't write to the audit log: {reason}. This is missing: {line}");
        }
    }

    /// Writes a line that a desktop has sent, if it hasn't sent too many. Its owner could have
    /// changed what it says, but not whose desktop it is about. Returns what it says about itself.
    pub fn pass_on(&self, line: &str, left: &mut Received) -> Option<Value> {
        if !left.allowance.take(line.len() as f64, FROM_DESKTOP) {
            if !left.is_too_much {
                self.write("too many events", json!({}));
            }
            left.is_too_much = true;
            return None;
        }
        left.is_too_much = false;
        let Ok(Value::Object(line)) = serde_json::from_str(line) else {
            return None;
        };
        if line.get("event").is_some_and(|event| event == STATUS) {
            return Some(Value::Object(line));
        }
        if let Some(Value::String(event)) = line.get("event").cloned()
            && !FROM_SERVICE.contains(&event.as_str())
        {
            self.write(&event, Value::Object(line));
        }
        None
    }
}

/// How much a desktop has sent for the log.
pub struct Received {
    allowance: Allowance,
    is_too_much: bool,
}

impl Default for Received {
    fn default() -> Self {
        Self {
            allowance: Allowance::new(FROM_DESKTOP),
            is_too_much: false,
        }
    }
}

/// Reads a log and the older files that belong to it, the oldest first.
pub fn lines(path: &Path) -> Result<impl Iterator<Item = Value>, String> {
    let mut all = Vec::new();
    for number in (0..=OLD).rev() {
        let file = if number == 0 {
            path.into()
        } else {
            old(path, number)
        };
        match fs::read_to_string(&file) {
            Ok(text) => all.extend(
                text.lines()
                    .filter_map(|line| serde_json::from_str(line).ok()),
            ),
            Err(reason) if number > 0 && reason.kind() == ErrorKind::NotFound => {}
            Err(reason) => return Err(format!("Can't read {}: {reason}", file.display())),
        }
    }
    Ok(all.into_iter())
}

fn add(path: &Path, line: &str) -> std::io::Result<()> {
    let mut file = open(path)?;
    // Another desktop can do this at the same moment. Then a file gets an old name early.
    if file.metadata()?.len() > LARGEST {
        for number in (1..OLD).rev() {
            let _ = fs::rename(old(path, number), old(path, number + 1));
        }
        fs::rename(path, old(path, 1))?;
        file = open(path)?;
    }
    file.write_all(line.as_bytes())
}

fn open(path: &Path) -> std::io::Result<File> {
    private_file().append(true).create(true).open(path)
}

fn old(path: &Path, number: usize) -> PathBuf {
    path.with_extension(format!("{number}.jsonl"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_file_makes_room_for_a_new_one() {
        let folder = std::env::temp_dir().join(format!("fae-audit-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("audit.jsonl");
        let audit = Audit::in_file(path.clone(), Some(1), "jdf");
        audit.write("joined", json!({"person": "Zo\u{eb}\n", "address": null}));
        let left = &mut Received::default();
        let line = r#"{"owner": "someone", "desktop": 7, "event": "left", "bytes": 5}"#;
        audit.pass_on(line, left);
        audit.pass_on("not a line", left);
        audit.pass_on(r#"{"event": "signed in"}"#, left);
        let text = fs::read_to_string(&path).unwrap();
        let lines: Vec<Value> = text
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["person"], json!("Zo\u{eb}\n"));
        assert_eq!(lines[0].get("address"), None);
        assert_eq!(
            (&lines[1]["event"], &lines[1]["bytes"]),
            (&json!("left"), &json!(5))
        );
        for line in lines {
            assert_eq!(
                (&line["owner"], &line["desktop"]),
                (&json!("jdf"), &json!(1))
            );
        }

        open(&path).unwrap().set_len(LARGEST + 1).unwrap();
        audit.write("left", json!({}));
        assert!(fs::metadata(&path).unwrap().len() < 200);
        assert_eq!(fs::metadata(old(&path, 1)).unwrap().len(), LARGEST + 1);
        for _ in 0..10_000 {
            audit.pass_on(line, left);
        }
        assert!(fs::metadata(&path).unwrap().len() < 500_000);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("too many events"));
        fs::remove_dir_all(folder).unwrap();
    }
}
