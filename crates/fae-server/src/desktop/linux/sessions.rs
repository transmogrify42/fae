//! Finds the desktops installed on this computer, where login screens look for them.

use super::programs;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

/// An installed X11 desktop, such as Xfce.
#[derive(Debug, PartialEq)]
pub struct Session {
    /// Its file name, such as `xfce`.
    id: String,
    pub name: String,
    run: String,
    /// What it calls itself in `XDG_CURRENT_DESKTOP`.
    desktop_names: Option<String>,
}

impl Session {
    /// The one the person already uses, or else the one with the shortest name: `gnome`
    /// comes before `gnome-classic`.
    pub fn preferred() -> Result<Self, String> {
        let mut sessions: Vec<Self> = folders().iter().flat_map(|folder| read(folder)).collect();
        let current = std::env::var("DESKTOP_SESSION").unwrap_or_default();
        sessions.sort_by_key(|session| {
            let id = session.id.clone();
            (id != current, id.len(), id)
        });
        sessions.into_iter().next().ok_or_else(|| {
            "No X11 desktop is installed here. Install one, such as Xfce, or say what to \
             run, as in `fae start -- xterm`"
                .into()
        })
    }

    pub fn command(&self) -> Command {
        let mut command = Command::new("sh");
        command
            .args(["-c", &format!("exec {}", self.run)])
            .env("DESKTOP_SESSION", &self.id);
        if let Some(names) = &self.desktop_names {
            command.env("XDG_CURRENT_DESKTOP", names);
        }
        command
    }
}

fn folders() -> Vec<PathBuf> {
    let shared = std::env::var_os("XDG_DATA_DIRS")
        .filter(|folders| !folders.is_empty())
        .unwrap_or_else(|| OsString::from("/usr/local/share:/usr/share"));
    std::env::split_paths(&shared)
        .map(|folder| folder.join("xsessions"))
        .collect()
}

fn read(folder: &Path) -> Vec<Session> {
    let Ok(files) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    files
        .flatten()
        .filter_map(|file| {
            let path = file.path();
            let id = path.file_name()?.to_str()?.strip_suffix(".desktop")?;
            parse(id, &std::fs::read_to_string(&path).ok()?)
        })
        .collect()
}

/// The keys and values of a desktop file.
pub fn entry(text: &str) -> Vec<(&str, &str)> {
    let lines = text.lines();
    lines
        .skip_while(|line| line.trim() != "[Desktop Entry]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim(), value.trim()))
        .collect()
}

/// Reads a session file. None if it is hidden or what it needs is missing.
fn parse(id: &str, text: &str) -> Option<Session> {
    let values = entry(text);
    let value = |wanted| {
        let mut found = values.iter().filter(|(key, _)| *key == wanted);
        found.next().map(|(_, value)| *value)
    };
    if value("Hidden") == Some("true") || value("NoDisplay") == Some("true") {
        return None;
    }
    if let Some(needed) = value("TryExec") {
        // An absolute path stays as it is when joined to a folder.
        programs::find(needed)?;
    }
    Some(Session {
        id: id.to_owned(),
        name: value("Name").unwrap_or(id).to_owned(),
        run: without_codes(value("Exec")?),
        desktop_names: value("DesktopNames")
            .map(|names| names.trim_end_matches(';').replace(';', ":")),
    })
}

/// Removes codes such as `%U`, which stand for files to open.
fn without_codes(run: &str) -> String {
    let mut result = String::new();
    let mut letters = run.chars();
    while let Some(letter) = letters.next() {
        match letter {
            '%' if letters.next() == Some('%') => result.push('%'),
            '%' => {}
            _ => result.push(letter),
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_session_file() {
        let text = "# comment\n[Desktop Entry]\nName=Xfce Session\nName[de]=Sitzung\n\
                    Exec=startxfce4 %U --rate=50%%\nDesktopNames=XFCE;X-Test;\n\
                    [Other]\nName=Wrong\n";
        let session = parse("xfce", text).unwrap();
        assert_eq!(session.name, "Xfce Session");
        assert_eq!(session.run, "startxfce4  --rate=50%");
        assert_eq!(session.desktop_names.as_deref(), Some("XFCE:X-Test"));
    }

    #[test]
    fn skips_what_cannot_run() {
        let start = "[Desktop Entry]\nName=Test\n";
        assert_eq!(parse("test", start), None);
        for extra in ["Hidden=true", "NoDisplay=true", "TryExec=/no/such/program"] {
            let text = format!("{start}Exec=true\n{extra}\n");
            assert_eq!(parse("test", &text), None, "{extra}");
        }
        assert!(parse("test", &format!("{start}Exec=true\nTryExec=sh\n")).is_some());
    }
}
