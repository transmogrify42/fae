//! What apps are called and what they are for. Each one says it in its desktop file, so there is no list of apps here.

use super::sessions::entry;
use super::windows::as_png;
use crate::desktop::noting::WEB;
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{Options, Resolvers, Tree};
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
    /// Its icon, as a PNG file. None if it has none in the usual places.
    pub fn icon(&self) -> Option<Vec<u8>> {
        /// The first one is best. KDE's apps only have theirs in KDE's own style.
        const PLACES: [&str; 9] = [
            "hicolor/64x64/apps",
            "hicolor/128x128/apps",
            "hicolor/48x48/apps",
            "hicolor/scalable/apps",
            "breeze/apps/64",
            "breeze/apps/48",
            "hicolor/256x256/apps",
            "hicolor/32x32/apps",
            "../pixmaps",
        ];
        if self.icon.is_empty() {
            return None;
        }
        let name = self.icon.trim_end_matches(".png").trim_end_matches(".svg");
        let folders = data_folders();
        let mut all = PLACES.iter().flat_map(|place| {
            // An absolute path stays as it is when joined to a folder.
            let in_place = move |folder: &PathBuf| folder.join("icons").join(place).join(name);
            folders.iter().map(in_place)
        });
        all.find_map(|path| {
            let path = path.to_str()?;
            let drawing = || drawn(&std::fs::read(format!("{path}.svg")).ok()?);
            std::fs::read(format!("{path}.png")).ok().or_else(drawing)
        })
    }
}

/// An SVG file as a PNG file.
fn drawn(svg: &[u8]) -> Option<Vec<u8>> {
    const SIDE: u32 = 64;
    let drawing = Tree::from_data(svg, &Options::default(), &Resolvers::default()).ok()?;
    let mut picture = Pixmap::new(SIDE, SIDE)?;
    let size = drawing.size();
    let scale = SIDE as f32 / size.width().max(size.height());
    let scale = Transform::from_scale(scale, scale);
    resvg::render(&drawing, scale, &mut picture.as_mut());
    let mut colors = Vec::new();
    for pixel in picture.pixels() {
        let color = pixel.demultiply();
        colors.extend([color.red(), color.green(), color.blue(), color.alpha()]);
    }
    as_png(SIDE, SIDE, &colors)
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

    #[test]
    fn drawings_become_pictures() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2">
            <path fill="#f00" d="M0 0h1v2H0z"/></svg>"##;
        let picture = image::load_from_memory(&drawn(svg.as_bytes()).unwrap()).unwrap();
        let picture = picture.into_rgba8();
        assert_eq!(picture.dimensions(), (64, 64));
        assert_eq!(picture.get_pixel(5, 5).0, [255, 0, 0, 255]);
        assert_eq!(picture.get_pixel(60, 5).0[3], 0);
        assert_eq!(drawn(b"<svg"), None);
    }
}
