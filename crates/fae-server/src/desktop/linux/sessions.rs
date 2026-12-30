//! Finds the desktops installed on this computer, where login screens look for them.

use super::programs;
use crate::identity::{read_own, write_own};
use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

/// An installed desktop, such as Xfce.
#[derive(Debug, PartialEq)]
pub struct Session {
    /// Its file name, such as `xfce`.
    id: String,
    pub name: String,
    run: String,
    /// What it calls itself in `XDG_CURRENT_DESKTOP`.
    desktop_names: Option<String>,
    pub is_wayland: bool,
}

impl Session {
    /// The kind that the person has chosen, or else the one they already run, or else the one with the
    /// shortest name: `gnome` comes before `gnome-classic`.
    pub fn preferred() -> Result<Self, String> {
        let first = first_of(sorted(None), chosen().as_deref());
        let first = first.or_else(|| sorted(Self::current().as_ref()).into_iter().next());
        first.ok_or_else(|| {
            "No desktop is installed here. Install one, such as GNOME or Xfce, or say what to \
             run, as in `fae start -- xterm`"
                .into()
        })
    }

    /// The same desktop for Wayland. None if it isn't installed.
    pub fn for_wayland(&self) -> Option<Self> {
        like(self, read_all("wayland-sessions", true))
    }

    /// The kinds that the person has to choose from: the names of their files, and what people call
    /// them. None if one is running, if it was asked before, or if there is only one.
    pub fn choices() -> Vec<(String, String)> {
        if Self::current().is_some() || chosen().is_some() {
            return Vec::new();
        }
        let mut kinds: Vec<Self> = Vec::new();
        for session in sorted(None) {
            if !kinds.iter().any(|kind| kind.family() == session.family()) {
                kinds.push(session);
            }
        }
        if kinds.len() < 2 {
            return Vec::new();
        }
        let kinds = kinds.into_iter().map(|kind| (kind.id, kind.name));
        kinds.collect()
    }

    /// Remembers one of them.
    pub fn choose(id: &str) -> Result<(), String> {
        write_own(CHOSEN, Some(&format!("{id}\n")))
    }

    /// The name of the kind that this person runs now, and what it calls itself. Over SSH, only the
    /// programs in it know.
    fn current() -> Option<(String, String)> {
        let of_this = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
        if let Some(id) = of_this("DESKTOP_SESSION") {
            return Some((id, of_this("XDG_CURRENT_DESKTOP").unwrap_or_default()));
        }
        all_variables().find_map(|variables| {
            let names = variables.get("XDG_CURRENT_DESKTOP").unwrap_or_default();
            Some((variables.get("DESKTOP_SESSION")?, names))
        })
    }

    /// Variants of one desktop have the same, such as `GNOME-Classic:GNOME` and `GNOME`.
    fn family(&self) -> &str {
        let names = self.desktop_names.as_deref().unwrap_or(&self.name);
        names.rsplit(':').next().unwrap_or(names)
    }

    pub fn command(&self) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", &format!("exec {}", self.run)]);
        self.describe(&mut command);
        command
    }

    /// Tells a program in which desktop it runs.
    pub fn describe(&self, command: &mut Command) {
        command.env("DESKTOP_SESSION", &self.id);
        if let Some(names) = &self.desktop_names {
            command.env("XDG_CURRENT_DESKTOP", names);
        }
    }

    /// Whether it is GNOME itself. Others have its name too, because they use its apps.
    pub fn is_gnome(&self) -> bool {
        self.family() == "GNOME" && self.run.contains("gnome-session")
    }

    pub fn is_plasma(&self) -> bool {
        self.family() == "KDE"
    }

    /// Which variant of GNOME it is, such as `classic`. Systems have their own.
    pub fn shell_mode(&self) -> String {
        let words = || self.run.split_whitespace();
        let value = |name| words().find_map(|word| word.strip_prefix(name));
        let mode = value("GNOME_SHELL_SESSION_MODE=").or_else(|| value("--session="));
        let mode = mode.or_else(|| words().skip_while(|word| *word != "--session").nth(1));
        mode.unwrap_or("user").to_owned()
    }
}

/// What a program was started with.
pub struct Variables(Vec<u8>);

impl Variables {
    /// None if it is empty or not there.
    pub fn get(&self, name: &str) -> Option<String> {
        let mut all = self.0.split(|&byte| byte == 0);
        let value = all.find_map(|one| one.strip_prefix(name.as_bytes())?.strip_prefix(b"="))?;
        let value = String::from_utf8(value.to_vec()).ok()?;
        Some(value).filter(|value| !value.is_empty())
    }
}

/// Those of all programs that this person runs. Nobody else's can be read.
pub fn all_variables() -> impl Iterator<Item = Variables> {
    let programs = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    programs.filter_map(|program| {
        let variables = std::fs::read(program.path().join("environ")).ok()?;
        Some(Variables(variables))
    })
}

/// The file with the answer of someone who had to choose.
const CHOSEN: &str = "desktop";

fn chosen() -> Option<String> {
    let chosen = read_own(CHOSEN).ok()??;
    Some(chosen.trim().to_owned()).filter(|id| !id.is_empty())
}

/// The one they have chosen. None if they haven't, or if it isn't installed anymore.
fn first_of(sessions: Vec<Session>, chosen: Option<&str>) -> Option<Session> {
    let mut sessions = sessions.into_iter();
    sessions.find(|session| Some(session.id.as_str()) == chosen)
}

/// The one that is the same desktop, and best also the same variant of it.
fn like(session: &Session, all: Vec<Session>) -> Option<Session> {
    let same = all
        .into_iter()
        .filter(|one| one.family() == session.family());
    same.min_by_key(|one| {
        let is_other = one.desktop_names != session.desktop_names;
        (is_other, one.id.len(), one.id.clone())
    })
}

/// All that are installed. Those like `current` come first.
fn sorted(current: Option<&(String, String)>) -> Vec<Session> {
    in_order(
        read_all("xsessions", false),
        read_all("wayland-sessions", true),
        current,
    )
}

/// Where a desktop has both, X11 stays: everyone's desktops have been that until now, and Fae draws
/// them with less work.
fn in_order(
    mut sessions: Vec<Session>,
    for_wayland: Vec<Session>,
    current: Option<&(String, String)>,
) -> Vec<Session> {
    let has_x11 = |family: &str| sessions.iter().any(|session| session.family() == family);
    let only: Vec<_> = (for_wayland.into_iter())
        .filter(|session| !has_x11(session.family()))
        .collect();
    sessions.extend(only);
    sessions.sort_by_key(|session: &Session| {
        let id = session.id.clone();
        // The same desktop can have another file name for Wayland.
        let (is_it, is_like_it) = current.map_or((false, false), |(current, names)| {
            let is_like_it = session.desktop_names.as_ref() == Some(names);
            (id == *current, is_like_it)
        });
        // Desktops say what they are called. Window managers that come alone usually don't.
        let is_bare = session.desktop_names.is_none();
        (
            !is_it,
            !is_like_it,
            is_bare,
            session.is_wayland,
            id.len(),
            id,
        )
    });
    sessions
}

fn read_all(kind: &str, is_wayland: bool) -> Vec<Session> {
    let shared = std::env::var_os("XDG_DATA_DIRS")
        .filter(|folders| !folders.is_empty())
        .unwrap_or_else(|| OsString::from("/usr/local/share:/usr/share"));
    std::env::split_paths(&shared)
        .flat_map(|folder| read(&folder.join(kind), is_wayland))
        .collect()
}

fn read(folder: &Path, is_wayland: bool) -> Vec<Session> {
    let Ok(files) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    files
        .flatten()
        .filter_map(|file| {
            let path = file.path();
            let id = path.file_name()?.to_str()?.strip_suffix(".desktop")?;
            parse(id, &std::fs::read_to_string(&path).ok()?, is_wayland)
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
fn parse(id: &str, text: &str, is_wayland: bool) -> Option<Session> {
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
        is_wayland,
    })
}

/// Removes codes such as `%U`, which stand for files to open.
pub fn without_codes(run: &str) -> String {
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
        let session = parse("xfce", text, false).unwrap();
        assert_eq!(session.name, "Xfce Session");
        assert_eq!(session.run, "startxfce4  --rate=50%");
        assert_eq!(session.desktop_names.as_deref(), Some("XFCE:X-Test"));
    }

    #[test]
    fn skips_what_cannot_run() {
        let start = "[Desktop Entry]\nName=Test\n";
        assert_eq!(parse("test", start, false), None);
        for extra in ["Hidden=true", "NoDisplay=true", "TryExec=/no/such/program"] {
            let text = format!("{start}Exec=true\n{extra}\n");
            assert_eq!(parse("test", &text, false), None, "{extra}");
        }
        assert!(parse("test", &format!("{start}Exec=true\nTryExec=sh\n"), false).is_some());
    }

    #[test]
    fn x11_stays_where_a_desktop_has_both() {
        let session = |id: &str, names: &str, is_wayland| {
            let text = format!("[Desktop Entry]\nExec=gnome-session\nDesktopNames={names}\n");
            parse(id, &text, is_wayland).unwrap()
        };
        let x11 = || {
            vec![
                session("xfce", "XFCE", false),
                session("gnome-xorg", "GNOME", false),
            ]
        };
        let wayland = || {
            vec![
                session("gnome", "GNOME", true),
                session("ubuntu", "KDE", true),
            ]
        };
        let ids = |current: Option<&str>| {
            let current = current.map(|id| (id.to_owned(), String::new()));
            let all = in_order(x11(), wayland(), current.as_ref());
            all.into_iter().map(|one| one.id).collect::<Vec<_>>()
        };
        assert_eq!(ids(None), ["xfce", "gnome-xorg", "ubuntu"]);
        assert_eq!(ids(Some("ubuntu"))[0], "ubuntu");
    }

    #[test]
    fn finds_the_same_desktop_for_wayland() {
        let session = |id: &str, names: &str, is_wayland| {
            let text = format!("[Desktop Entry]\nExec=gnome-session\nDesktopNames={names}\n");
            parse(id, &text, is_wayland).unwrap()
        };
        let all = || {
            vec![
                session("kde", "KDE", true),
                session("gnome", "GNOME", true),
                session("ubuntu-wayland", "ubuntu;GNOME", true),
                session("ubuntu", "ubuntu;GNOME", true),
            ]
        };
        let found = like(&session("ubuntu-xorg", "ubuntu;GNOME", false), all());
        assert_eq!(found.unwrap().id, "ubuntu");
        assert_eq!(like(&session("xfce", "XFCE", false), all()), None);
    }

    #[test]
    fn a_window_manager_alone_comes_after_a_desktop() {
        let alone = parse("openbox", "[Desktop Entry]\nExec=openbox\n", false);
        let desktop = "[Desktop Entry]\nExec=gnome-session\nDesktopNames=ubuntu:GNOME\n";
        let desktop = parse("ubuntu", desktop, true);
        let all = in_order(vec![alone.unwrap()], vec![desktop.unwrap()], None);
        assert_eq!(all[0].id, "ubuntu");

        // Unless the person has asked for it.
        let first = first_of(all, Some("openbox"));
        assert_eq!(first.unwrap().id, "openbox");
        assert_eq!(first_of(Vec::new(), Some("gone")), None);
    }

    #[test]
    fn knows_variants_of_gnome() {
        let of = |run: &str| {
            let text = format!("[Desktop Entry]\nExec={run}\nDesktopNames=a;GNOME;\n");
            let session = parse("test", &text, true).unwrap();
            (session.is_gnome(), session.shell_mode())
        };
        assert_eq!(of("/usr/bin/gnome-session"), (true, "user".into()));
        assert_eq!(
            of("gnome-session --session=ubuntu"),
            (true, "ubuntu".into())
        );
        let classic = "env GNOME_SHELL_SESSION_MODE=classic gnome-session";
        assert_eq!(of(classic), (true, "classic".into()));
        assert!(!of("budgie-desktop").0);
    }
}
