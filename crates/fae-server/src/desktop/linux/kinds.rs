//! What apps are called and what they are for. Each one says it in its desktop file, so there is no list of apps here.

use super::sessions::entry;
use crate::desktop::noting::WEB;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The categories of freedesktop.org, and what people call them. An app can have several, so the
/// first of these counts.
const KINDS: [(&str, &str); 20] = [
    ("Email", "Email"),
    ("Chat", "Chat"),
    ("InstantMessaging", "Chat"),
    ("IRCClient", "Chat"),
    ("VideoConference", "Chat"),
    ("WebBrowser", WEB),
    ("TerminalEmulator", "Terminal"),
    ("FileManager", "Files"),
    ("Development", "Development"),
    ("Game", "Games"),
    ("Settings", "Settings"),
    ("Office", "Documents"),
    ("TextEditor", "Documents"),
    ("Graphics", "Graphics"),
    ("AudioVideo", "Sound and video"),
    ("Audio", "Sound and video"),
    ("Video", "Sound and video"),
    ("Science", "Science"),
    ("Education", "Education"),
    ("System", "System"),
];

/// What is known about an app.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct App {
    /// What people call it. Empty if it isn't certain that this is the app.
    pub name: String,
    pub kind: &'static str,
    /// What its entry says about it: a name or a file.
    icon: String,
}

impl App {
    /// Its icon, as a PNG file. None if it only has one in another format, as many of KDE's do.
    pub fn icon(&self) -> Option<Vec<u8>> {
        if self.icon.is_empty() {
            return None;
        }
        // The first one is best. An absolute path stays as it is when joined to a folder.
        let places = ["64x64", "128x128", "48x48", "256x256", "32x32"]
            .map(|size| format!("icons/hicolor/{size}/apps"));
        let places = places.iter().map(String::as_str).chain(["pixmaps"]);
        let name = self.icon.trim_end_matches(".png");
        let folders = data_folders();
        places
            .flat_map(|place| folders.iter().map(move |folder| folder.join(place)))
            .find_map(|folder| std::fs::read(folder.join(format!("{name}.png"))).ok())
    }
}

/// Finds out what apps are for.
#[derive(Clone, Default)]
pub struct Kinds {
    /// By all names that windows can have, in small letters. None until someone asks.
    known: Option<HashMap<String, App>>,
}

impl Kinds {
    /// `names` are those that a window has for its app. Empty if no app says that it has one.
    pub fn of(&mut self, names: &[&str]) -> App {
        let known = self.known.get_or_insert_with(|| look(&folders()));
        let mut names = names.iter().map(|name| name.to_lowercase());
        names
            .find_map(|name| known.get(&name).cloned())
            .unwrap_or_default()
    }
}

fn folders() -> Vec<PathBuf> {
    let all = data_folders().into_iter();
    all.map(|folder| folder.join("applications")).collect()
}

/// The more important ones come first.
fn data_folders() -> Vec<PathBuf> {
    let own = std::env::var_os("XDG_DATA_HOME").filter(|folder| !folder.is_empty());
    let own = own.map(PathBuf::from);
    let own = own.or_else(|| Some(std::env::home_dir()?.join(".local/share")));
    let shared = std::env::var_os("XDG_DATA_DIRS").filter(|folders| !folders.is_empty());
    let shared = shared.unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    own.into_iter()
        .chain(std::env::split_paths(&shared))
        .collect()
}

fn look(folders: &[PathBuf]) -> HashMap<String, App> {
    let (mut known, mut guessed) = (HashMap::new(), HashMap::new());
    for folder in folders {
        for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = file.path();
            let is_app = path.extension().is_some_and(|ending| ending == "desktop");
            let text = is_app
                .then(|| std::fs::read_to_string(&path).ok())
                .flatten();
            let Some(names) = text.and_then(|text| Names::read(&path, &text)) else {
                continue;
            };
            for name in names.own {
                known.entry(name).or_insert_with(|| names.app.clone());
            }
            for name in names.likely {
                guessed.entry(name).or_insert_with(|| App {
                    kind: names.app.kind,
                    ..App::default()
                });
            }
        }
    }
    for (name, app) in guessed {
        known.entry(name).or_insert(app);
    }
    known
}

/// What the windows of an app can be called, and what it is for.
struct Names {
    own: Vec<String>,
    /// These only count if they are nobody's own. Several entries can start the same program,
    /// such as a terminal and its settings.
    likely: Vec<String>,
    app: App,
}

impl Names {
    fn read(path: &Path, text: &str) -> Option<Self> {
        let entry = entry(text);
        let value = |wanted| {
            let mut found = entry.iter().filter(|(key, _)| *key == wanted);
            found.next().map(|(_, value)| *value)
        };
        let categories: Vec<_> = value("Categories")?.split(';').collect();
        let mut kinds = KINDS.iter();
        let (_, kind) = kinds.find(|(category, _)| categories.contains(category))?;
        let id = path.file_stem()?.to_str()?;
        let program = value("Exec").and_then(|run| run.split_whitespace().next());
        let program = program.and_then(|run| run.trim_matches('"').rsplit('/').next());
        // Such as `Files` in `org.example.Files`.
        let short = id.rsplit('.').next();
        let list = |names: [Option<&str>; 2]| {
            let names = names.into_iter().flatten();
            names.map(str::to_lowercase).collect()
        };
        Some(Self {
            own: list([value("StartupWMClass"), Some(id)]),
            likely: list([short, program]),
            app: App {
                name: value("Name").unwrap_or_default().to_owned(),
                kind,
                icon: value("Icon").unwrap_or_default().to_owned(),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_say_what_they_are_for() {
        let folder = std::env::temp_dir().join(format!("fae-kinds-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let write = |id: &str, text: &str| {
            let text = format!("[Desktop Entry]\n{text}[Desktop Action new]\nExec=other\n");
            std::fs::write(folder.join(id).with_added_extension("desktop"), text).unwrap();
        };
        let mail = "Name=Post Office\nCategories=Network;Email;\nExec=/opt/mail/post %u\nStartupWMClass=Office\n";
        write("org.example.Mail", mail);
        write("shell", "Categories=System;TerminalEmulator;\nExec=shell\n");
        write(
            "a-shell-settings",
            "Categories=Settings;\nExec=shell --settings\n",
        );
        write("mystery", "Categories=X-Other;\nExec=mystery\n");
        let known = Some(look(std::slice::from_ref(&folder)));
        std::fs::remove_dir_all(&folder).unwrap();
        let mut kinds = Kinds { known };
        for (id, name) in [
            ("office", "Post Office"),
            ("org.example.Mail", "Post Office"),
            // Another app could be called that too.
            ("mail", ""),
            ("Post", ""),
        ] {
            let name = name.to_owned();
            let kind = "Email";
            let app = kinds.of(&["", id]);
            assert_eq!((app.name, app.kind), (name, kind), "{id}");
        }
        assert_eq!(kinds.of(&["Shell", "shell"]).kind, "Terminal");
        assert_eq!(kinds.of(&["mystery", "other"]), App::default());
    }
}
