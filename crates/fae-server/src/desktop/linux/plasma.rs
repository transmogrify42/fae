//! What only KDE's compositor needs, because it doesn't do these things as others do: it ignores the
//! keymap of its window, and apps on Wayland don't tell others about their windows.

use super::in_front::{InFront, Look};
use super::keyboard::Layouts;
use super::keymap;
use super::kinds::{App, Kinds};
use super::own_session::OwnSession;
use crate::desktop::recordings::Front;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use zbus::Message;
use zbus::blocking::Connection;
use zbus::blocking::connection::Builder;
use zbus::zvariant::DynamicType;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const COMPOSITOR: &str = "org.kde.KWin";
const SCRIPT: &str = include_str!("plasma.js");

/// The name of the keymap in XKB's files.
const NAME: &str = "fae";

/// How long the compositor can take for an answer before typing goes on without it.
const PATIENCE: Duration = Duration::from_secs(1);

/// How often to look for a compositor that is starting.
const LOOK: Duration = Duration::from_millis(500);

/// A keymap in files, which the compositor reads when it is told to.
pub struct Keymaps {
    folder: PathBuf,
    connection: Connection,
}

impl Keymaps {
    /// `command` starts the desktop.
    pub fn start(command: &mut Command, folder: &Path, own: &OwnSession) -> Result<Self> {
        let folder = folder.join("xkb");
        let rules =
            format!("! model = keycodes types compat symbols\n  * = {NAME} {NAME} {NAME} {NAME}\n");
        std::fs::create_dir_all(folder.join("rules"))?;
        std::fs::write(folder.join("rules").join(NAME), rules)?;
        command
            .env("KWIN_XKB_DEFAULT_KEYMAP", "1")
            .env("XKB_CONFIG_EXTRA_PATH", &folder)
            .env("XKB_DEFAULT_RULES", NAME);
        let connection = Builder::address(own.address.as_str())?
            .method_timeout(PATIENCE)
            .build()?;
        let keymaps = Self { folder, connection };
        let us = keymap::with_layout("us").expect("it is a safe name");
        keymaps.write(us)?;
        Ok(keymaps)
    }

    fn write(&self, keymap: String) -> Result<()> {
        for (part, text) in keymap::as_files(keymap).ok_or("The keymap isn't right")? {
            let folder = self.folder.join(part);
            std::fs::create_dir_all(&folder)?;
            std::fs::write(folder.join(NAME), text)?;
        }
        Ok(())
    }

    fn call(&self, method: &str, what: &(impl Serialize + DynamicType)) -> zbus::Result<Message> {
        let name = Some("org.kde.KeyboardLayouts");
        self.connection
            .call_method(Some(COMPOSITOR), "/Layouts", name, method, what)
    }

    fn change(&self, keymap: &str) -> Result<()> {
        self.write(keymap.to_owned())?;
        // As if the file had changed where KDE keeps its layouts.
        let changed = HashMap::from([("Layout", vec![b"LayoutList".to_vec()])]);
        self.connection.emit_signal(
            None::<&str>,
            "/kxkbrc",
            "org.kde.kconfig.notify",
            "ConfigChanged",
            &changed,
        )?;
        // It does one after the other, so with this answer it also has the keymap.
        self.call("getLayout", &())?;
        Ok(())
    }
}

impl Layouts for Keymaps {
    fn load(&mut self, keymap: &str) -> bool {
        self.change(keymap)
            .inspect_err(|reason| log!("KDE doesn't take a keyboard layout: {reason}"))
            .is_ok()
    }

    fn choose(&mut self, layout: u8) {
        // It says no if it has it already.
        let _ = self.call("setLayout", &u32::from(layout));
    }
}

/// What the script tells.
#[derive(Debug, Clone, Default, Deserialize)]
struct Window {
    entry: String,
    class: String,
    title: String,
    area: [i32; 4],
}

#[derive(Clone, Default)]
struct Told(Arc<Mutex<Option<Window>>>);

#[zbus::interface(name = "org.fae.InFront")]
impl Told {
    fn tell(&self, window: &str) {
        let window = serde_json::from_str(window).unwrap_or_default();
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = window;
    }
}

struct Active {
    told: Told,
    window: Option<Window>,
    app: App,
    kinds: Kinds,
    connection: Connection,
    script: PathBuf,
    /// When the script was last given to the compositor. None if it runs.
    tried: Option<Instant>,
}

/// Asks a script in the compositor.
pub fn in_front(folder: &Path, own: &OwnSession) -> Result<InFront> {
    let told = Told::default();
    let connection = Builder::address(own.address.as_str())?
        .name("org.fae.InFront")?
        .serve_at("/org/fae/InFront", told.clone())?
        .method_timeout(PATIENCE)
        .build()?;
    let script = folder.join("in-front.js");
    std::fs::write(&script, SCRIPT)?;
    let mut active = Active {
        told,
        window: None,
        app: App::default(),
        kinds: Kinds::default(),
        connection,
        script,
        tried: Some(Instant::now()),
    };
    active.run();
    Ok(Box::new(active))
}

impl Active {
    fn run(&mut self) {
        let call = |place: &str, name, method, script: Option<&str>| {
            let to = Some(COMPOSITOR);
            match script {
                Some(script) => (self.connection).call_method(to, place, name, method, &script),
                None => self.connection.call_method(to, place, name, method, &()),
            }
        };
        let script = self.script.to_string_lossy();
        let number = call(
            "/Scripting",
            Some("org.kde.kwin.Scripting"),
            "loadScript",
            Some(&script),
        );
        let ran = number.and_then(|number| {
            let place = format!("/Scripting/Script{}", number.body().deserialize::<i32>()?);
            call(&place, Some("org.kde.kwin.Script"), "run", None)
        });
        self.tried = ran.is_err().then(Instant::now);
    }
}

impl Look for Active {
    fn now(&mut self) -> Front {
        if self.tried.is_some_and(|tried| tried.elapsed() > LOOK) {
            self.run();
        }
        let window = self.told.0.lock();
        self.window = window.unwrap_or_else(PoisonError::into_inner).clone();
        let Some(window) = &self.window else {
            return Front::default();
        };
        self.app = self.kinds.of(&[&window.entry, &window.class]);
        let names = [&self.app.name, &window.class];
        let name = names.into_iter().find(|name| !name.is_empty());
        Front {
            kind: self.app.kind.into(),
            app: name.cloned().unwrap_or_default(),
            title: window.title.clone(),
        }
    }

    fn icon(&self) -> Option<Vec<u8>> {
        self.app.icon()
    }

    fn area(&self) -> Option<[i32; 4]> {
        Some(self.window.as_ref()?.area)
    }
}
