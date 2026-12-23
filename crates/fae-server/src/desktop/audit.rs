//! Writes down who did what with a desktop, but never what was in it. Unlike the log, this
//! stays when the desktop ends. All desktops of a person on a computer share one file, with an
//! event as JSON on each line.

use super::account::account;
use super::records;
use serde_json::{Map, Value, json};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::Mutex;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// Beyond this size a new file starts, and the last few stay. Someone who fills them on purpose
/// can't fill the disk.
const LARGEST: u64 = 10 << 20;
const OLD: usize = 9;

pub struct Audit {
    display: u32,
    path: PathBuf,
    /// Held while writing.
    writing: Mutex<()>,
}

impl Audit {
    pub fn new(display: u32) -> Result<Self, String> {
        let path = records::folder()?.join("audit.jsonl");
        Ok(Self {
            display,
            path,
            writing: Mutex::default(),
        })
    }

    /// `details` is a JSON object.
    pub fn write(&self, event: &str, details: Value) {
        let mut line = Map::new();
        let now = OffsetDateTime::now_utc().replace_nanosecond(0);
        let now = now.ok().and_then(|now| now.format(&Rfc3339).ok());
        line.insert("time".into(), now.into());
        line.insert("desktop".into(), self.display.into());
        line.insert("owner".into(), account().name.as_str().into());
        line.insert("event".into(), event.into());
        if let Value::Object(details) = details {
            line.extend(details.into_iter().filter(|(_, value)| !value.is_null()));
        }
        if let Err(reason) = self.add(&json!(line).to_string()) {
            log!("Can't write to {}: {reason}", self.path.display());
        }
    }

    fn add(&self, line: &str) -> std::io::Result<()> {
        let _turn = self.writing.lock().expect("nothing panics");
        let mut file = self.open()?;
        // Another desktop can do this at the same moment. Then a file gets an old name early.
        if file.metadata()?.len() > LARGEST {
            for number in (1..OLD).rev() {
                let _ = fs::rename(self.old(number), self.old(number + 1));
            }
            fs::rename(&self.path, self.old(1))?;
            file = self.open()?;
        }
        // In one piece, so that desktops can't get into each other's lines.
        file.write_all(format!("{line}\n").as_bytes())
    }

    fn open(&self) -> std::io::Result<File> {
        let mut options = OpenOptions::new();
        options.append(true).create(true).mode(0o600);
        options.open(&self.path)
    }

    fn old(&self, number: usize) -> PathBuf {
        self.path.with_extension(format!("{number}.jsonl"))
    }

    #[cfg(test)]
    pub fn in_file(path: PathBuf) -> Self {
        Self {
            display: 1,
            path,
            writing: Mutex::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_file_makes_room_for_a_new_one() {
        let folder = std::env::temp_dir().join(format!("fae-audit-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let audit = Audit::in_file(folder.join("audit.jsonl"));
        audit.write("joined", json!({"person": "Zo\u{eb}\n", "address": null}));
        let text = fs::read_to_string(&audit.path).unwrap();
        let line: Value = serde_json::from_str(text.trim_end()).unwrap();
        assert_eq!(
            (&line["person"], &line["desktop"]),
            (&json!("Zo\u{eb}\n"), &json!(1))
        );
        assert_eq!((text.lines().count(), line.get("address")), (1, None));

        let file = audit.open().unwrap();
        file.set_len(LARGEST + 1).unwrap();
        audit.write("left", json!({}));
        assert!(fs::metadata(&audit.path).unwrap().len() < 200);
        assert_eq!(fs::metadata(audit.old(1)).unwrap().len(), LARGEST + 1);
        fs::remove_dir_all(folder).unwrap();
    }
}
