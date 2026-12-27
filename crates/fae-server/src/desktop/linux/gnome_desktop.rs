//! Starts GNOME without a monitor, a login screen or a systemd session, and everything that it needs
//! to run. Nothing of it touches the person's own files, or a GNOME that they run elsewhere.

use super::gnome_session::{self, Presence};
use super::programs::{self, Program};
use super::records::Record;
use super::sessions::{Session, entry, without_codes};
use super::sockets::RunFolder;
use super::surroundings::Surroundings;
use super::viewers::Viewers;
use super::x_display::XDisplay;
use super::{Wake, connections};
use connections::Controllers;
use gvdb::write::{FileWriter, HashTableBuilder};
use std::error::Error;
use std::ffi::OsString;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use zbus::blocking::Connection;
use zbus::blocking::connection::Builder;
use zbus::blocking::fdo::DBusProxy;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// How long a part gets to start.
const PATIENCE: Duration = Duration::from_secs(30);
const LOOK: Duration = Duration::from_millis(20);

/// What GNOME needs, and the packages that usually have it.
const NEEDED: [(&str, &str); 5] = [
    ("gnome-shell", "gnome-shell"),
    ("dbus-daemon", "dbus-daemon"),
    ("pipewire", "pipewire"),
    ("wireplumber", "wireplumber"),
    ("Xwayland", "xwayland or xorg-x11-server-Xwayland"),
];

/// GNOME's services that make sense without a monitor. The others are about the computer's power,
/// radios and plugs.
const SERVICES: [&str; 9] = [
    "A11ySettings",
    "Color",
    "Datetime",
    "Housekeeping",
    "Keyboard",
    "MediaKeys",
    "PrintNotifications",
    "Sound",
    "XSettings",
];

/// These would lock people out, because only a login screen can unlock GNOME, or leave them without
/// a way to end the desktop.
const SETTINGS: [(&str, bool); 3] = [
    ("/org/gnome/desktop/lockdown/disable-lock-screen", true),
    ("/org/gnome/desktop/lockdown/disable-user-switching", true),
    ("/org/gnome/shell/always-show-log-out", true),
];

const MODE: &str = "fae";
const EXTENSION: &str = "in-front@fae";
const EXTENSION_CODE: &str = include_str!("gnome_shell/extension.js");

/// The programs stop in this order.
pub struct GnomeDesktop {
    shell: Program,
    others: Vec<Program>,
    bus: Program,
    pub connection: Connection,
    pub session: gnome_session::Session,
    _surroundings: Surroundings,
    pub folder: RunFolder,
}

impl GnomeDesktop {
    pub fn start(
        wanted: &Session,
        display: u32,
        record: &Record,
        viewers: &Viewers,
        wake: Wake,
    ) -> Result<(Self, Controllers)> {
        for (program, package) in NEEDED {
            if programs::find(program).is_none() {
                return Err(format!(
                    "GNOME needs {program}, which is not installed. It comes in the package {package}"
                )
                .into());
            }
        }
        let folder = RunFolder::create(&record.folder)?;
        let address = format!("unix:path={}", folder.path().join("bus").display());
        // Everything else is started with the same variables as this.
        let mut bus = Command::new("dbus-daemon");
        bus.args(["--session", "--nofork", "--nopidfile", "--address"])
            .arg(&address)
            .env("DBUS_SESSION_BUS_ADDRESS", &address);
        prepare(&mut bus, wanted, &folder, record)?;
        bus.env(super::OWN_DISPLAY, display.to_string());
        let (surroundings, controllers) = Surroundings::start(&mut bus, record, viewers);
        if !has_system_bus() {
            // GNOME ends without one. This one has none of its services, which GNOME can take.
            bus.env("DBUS_SYSTEM_BUS_ADDRESS", &address);
        }
        let like = |program: &str| {
            let mut command = Command::new(program);
            copy_variables(&bus, &mut command);
            command
        };
        let mut shell = like("gnome-shell");
        shell
            .args(["--headless", "--mode", MODE])
            // Programs in snaps only get to see names like this. Others count from zero.
            .arg("--wayland-display")
            .arg(format!("wayland-{}", 1000 + display))
            // Then the X server for its apps takes a number that nobody expects to be free.
            .env("RUNNING_UNDER_GDM", "yes");
        let mut pipewire = like("pipewire");
        let mut wireplumber = like("wireplumber");
        // The sound goes to Fae. This is for pictures.
        wireplumber.args(["--profile", "video-only"]);

        let mut bus = Program::start(&mut bus)?;
        wait_for("The message bus", &mut bus, || {
            UnixStream::connect(folder.path().join("bus")).is_ok()
        })?;
        let session = gnome_session::Session::default();
        let connection = Builder::address(address.as_str())?
            .name(gnome_session::NAME)?
            .serve_at(gnome_session::PLACE, session.clone())?
            .serve_at(Presence::PLACE, Presence)?
            .build()?;
        session.listen(&connection, wake)?;
        let mut pipewire = Program::start(&mut pipewire)?;
        wait_for("PipeWire", &mut pipewire, || {
            UnixStream::connect(folder.path().join("pipewire-0")).is_ok()
        })?;
        let others = vec![Program::start(&mut wireplumber)?, pipewire];
        let mut desktop = Self {
            shell: Program::start(&mut shell)?,
            others,
            bus,
            connection,
            session,
            _surroundings: surroundings,
            folder,
        };
        desktop.wait_for_shell()?;
        desktop.start_others(&shell);
        Ok((desktop, controllers))
    }

    /// Until it has its last part, which programs ask for.
    fn wait_for_shell(&mut self) -> Result<()> {
        let names = DBusProxy::new(&self.connection)?;
        let session = &self.session;
        wait_for("GNOME", &mut self.shell, || {
            let is_there = |name: &'static str| {
                let name = name.try_into().expect("it is a safe name");
                names.name_has_owner(name).unwrap_or(false)
            };
            is_there("org.gnome.Mutter.ScreenCast")
                && is_there("org.gnome.Shell")
                && session.variables().contains_key("WAYLAND_DISPLAY")
        })
    }

    /// GNOME's own services, and what the person wants to run from the start. Without one of them, the
    /// desktop still works.
    fn start_others(&mut self, shell: &Command) {
        let runs = SERVICES.iter().filter_map(|name| service(name));
        for run in runs.chain(started_by_themselves(shell)) {
            let mut command = Command::new("sh");
            command.args(["-c", &format!("exec {run}")]);
            copy_variables(shell, &mut command);
            command.env_remove("RUNNING_UNDER_GDM");
            command.envs(&*self.session.variables());
            match Program::start(&mut command) {
                Ok(program) => self.others.push(program),
                Err(reason) => log!("{reason}"),
            }
        }
    }

    pub fn has_ended(&mut self) -> bool {
        self.session.has_ended() || self.shell.has_ended() || self.bus.has_ended()
    }

    /// The X server for apps that need one.
    pub fn x_display(&self) -> Result<XDisplay> {
        let variables = self.session.variables();
        let find = |name| variables.get(name).ok_or("GNOME has no X server for apps");
        let number = find("DISPLAY")?.trim_start_matches(':').parse()?;
        XDisplay::with_file(number, Path::new(find("XAUTHORITY")?))
    }
}

impl Drop for GnomeDesktop {
    fn drop(&mut self) {
        // All at once, so that nobody has to wait for each of them.
        for program in &self.others {
            program.ask_to_end();
        }
    }
}

fn copy_variables(from: &Command, to: &mut Command) {
    for (name, value) in from.get_envs() {
        match value {
            Some(value) => to.env(name, value),
            None => to.env_remove(name),
        };
    }
    to.stdin(Stdio::null()).stdout(super::to_errors());
}

fn wait_for(name: &str, program: &mut Program, is_ready: impl Fn() -> bool) -> Result<()> {
    let started = Instant::now();
    while !is_ready() {
        if program.has_ended() {
            return Err(
                format!("{name} stopped at its start. The desktop's log may say why").into(),
            );
        }
        if started.elapsed() > PATIENCE {
            return Err(format!("{name} did not start in time").into());
        }
        std::thread::sleep(LOOK);
    }
    Ok(())
}

fn has_system_bus() -> bool {
    std::env::var_os("DBUS_SYSTEM_BUS_ADDRESS").is_some()
        || [
            "/run/dbus/system_bus_socket",
            "/var/run/dbus/system_bus_socket",
        ]
        .iter()
        .any(|path| UnixStream::connect(path).is_ok())
}

/// Says what kind of session it is, and adds Fae's settings to the person's.
fn prepare(
    command: &mut Command,
    wanted: &Session,
    folder: &RunFolder,
    record: &Record,
) -> Result<()> {
    wanted.describe(command);
    command
        .env("XDG_SESSION_TYPE", "wayland")
        .env("PIPEWIRE_RUNTIME_DIR", folder.path())
        .stdin(Stdio::null())
        .stdout(super::to_errors());
    super::forget_place(command);
    command.env_remove("DISPLAY").env_remove("XAUTHORITY");
    // Programs keep their sockets there.
    let own = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    if !own.is_some_and(|own| own.is_dir()) {
        command.env("XDG_RUNTIME_DIR", folder.path());
    }

    let data = record.folder.join("data");
    write_extension(&data.join("gnome-shell/extensions").join(EXTENSION))?;
    write_mode(&data.join("gnome-shell/modes"), &wanted.shell_mode())?;
    let others = std::env::var_os("XDG_DATA_DIRS").filter(|others| !others.is_empty());
    let others = others.unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let all = [data].into_iter().chain(std::env::split_paths(&others));
    command.env("XDG_DATA_DIRS", std::env::join_paths(all)?);

    let settings = record.folder.join("dconf");
    let profile = record.folder.join("dconf-profile");
    std::fs::write(&settings, settings_file()?)?;
    std::fs::write(&profile, settings_profile(&own_profile(), &settings))?;
    command.env("DCONF_PROFILE", &profile);
    Ok(())
}

fn write_extension(folder: &Path) -> Result<()> {
    std::fs::create_dir_all(folder)?;
    // Such as `GNOME Shell 50.1`.
    let version = Command::new("gnome-shell").arg("--version").output()?;
    let version = String::from_utf8_lossy(&version.stdout).into_owned();
    let version = version.split_whitespace().next_back().unwrap_or_default();
    let version = version.split('.').next().unwrap_or_default();
    let about = serde_json::json!({
        "uuid": EXTENSION,
        "name": "Fae",
        "description": "Tells Fae which window someone uses",
        "shell-version": [version],
    });
    std::fs::write(folder.join("metadata.json"), about.to_string())?;
    Ok(std::fs::write(folder.join("extension.js"), EXTENSION_CODE)?)
}

/// A variant of what the desktop usually shows. It has no greeting, because the desktop isn't new to
/// this person, and no sign that says that someone looks at the screen: that is what it is for.
fn write_mode(folder: &Path, like: &str) -> Result<()> {
    std::fs::create_dir_all(folder)?;
    let name = format!("gnome-shell/modes/{like}.json");
    let shared = std::env::var_os("XDG_DATA_DIRS").filter(|folders| !folders.is_empty());
    let shared = shared.unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    // GNOME's own one has no file.
    let text = std::env::split_paths(&shared)
        .find_map(|folder| std::fs::read_to_string(folder.join(&name)).ok());
    let text = text.unwrap_or_else(|| r#"{"parentMode": "user"}"#.into());
    let mode = fae_mode(serde_json::from_str(&text)?);
    Ok(std::fs::write(
        folder.join(MODE).with_added_extension("json"),
        mode.to_string(),
    )?)
}

fn fae_mode(mut mode: serde_json::Value) -> serde_json::Value {
    const SIGN: &str = "screenSharing";
    mode["showWelcomeDialog"] = false.into();
    if mode["enabledExtensions"].is_null() {
        mode["enabledExtensions"] = serde_json::json!([]);
    }
    if let Some(extensions) = mode["enabledExtensions"].as_array_mut() {
        extensions.push(EXTENSION.into());
    }
    if mode["panel"].is_null() {
        mode["panel"] = serde_json::json!({
            "left": ["activities"],
            "center": ["dateMenu"],
            "right": ["screenRecording", "dwellClick", "a11y", "keyboard", "quickSettings"],
        });
    }
    if let Some(right) = mode["panel"]["right"].as_array_mut() {
        right.retain(|what| what != SIGN);
    }
    mode
}

/// GNOME's settings in the format of dconf's databases, and which of them nobody can change.
fn settings_file() -> Result<Vec<u8>> {
    let mut settings = HashTableBuilder::with_path_separator(None);
    let mut locks = HashTableBuilder::with_path_separator(None);
    for (name, value) in SETTINGS {
        settings.insert(name, value)?;
        locks.insert(name, true)?;
    }
    settings.insert_table(".locks", locks)?;
    Ok(FileWriter::new().write_to_vec_with_table(settings)?)
}

/// Where the person's settings come from.
fn own_profile() -> String {
    let chosen = std::env::var_os("DCONF_PROFILE").unwrap_or_else(|| "user".into());
    // An absolute path stays as it is when joined to a folder.
    std::fs::read_to_string(Path::new("/etc/dconf/profile").join(chosen))
        .unwrap_or_else(|_| "user-db:user\n".into())
}

/// The first one is where changes go. The earlier of the others count more.
fn settings_profile(own: &str, ours: &Path) -> String {
    let lines = own.lines().map(str::trim);
    let mut lines = lines.filter(|line| !line.is_empty() && !line.starts_with('#'));
    let first = lines.next().unwrap_or("user-db:user");
    let mut text = format!("{first}\nfile-db:{}\n", ours.display());
    for line in lines {
        text += line;
        text.push('\n');
    }
    text
}

/// How systemd would start one of GNOME's services. They are in other places on other systems.
fn service(name: &str) -> Option<String> {
    let file = format!("systemd/user/org.gnome.SettingsDaemon.{name}.service");
    let folders = ["/usr/lib", "/lib", "/usr/share"];
    let mut texts = folders.iter().map(|folder| Path::new(folder).join(&file));
    let text = texts.find_map(|path| std::fs::read_to_string(path).ok())?;
    let run = text
        .lines()
        .find_map(|line| line.strip_prefix("ExecStart="))?;
    Some(run.to_owned())
}

/// What the person and the system want to run in every desktop of this kind.
fn started_by_themselves(shell: &Command) -> Vec<String> {
    let own = super::settings_folder();
    let own = own.as_deref().and_then(Path::parent).map(PathBuf::from);
    let shared = std::env::var_os("XDG_CONFIG_DIRS").filter(|folders| !folders.is_empty());
    let shared = shared.unwrap_or_else(|| "/etc/xdg".into());
    let folders = own.into_iter().chain(std::env::split_paths(&shared));
    let mut files: std::collections::BTreeMap<OsString, PathBuf> = Default::default();
    for folder in folders.map(|folder| folder.join("autostart")) {
        for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            // The person's own come first, and replace the others.
            files.entry(file.file_name()).or_insert_with(|| file.path());
        }
    }
    let desktops = shell
        .get_envs()
        .find(|(name, _)| *name == "XDG_CURRENT_DESKTOP");
    let desktops = desktops.and_then(|(_, names)| Some(names?.to_string_lossy().into_owned()));
    let desktops = desktops.unwrap_or_default();
    let is_file = |path: &PathBuf| path.extension().is_some_and(|ending| ending == "desktop");
    files
        .into_values()
        .filter(is_file)
        .filter_map(|path| wanted_at_start(&std::fs::read_to_string(path).ok()?, &desktops))
        .collect()
}

/// How to run it. None if it isn't for this desktop.
fn wanted_at_start(text: &str, desktops: &str) -> Option<String> {
    let values = entry(text);
    let value = |wanted| {
        let mut found = values.iter().filter(|(key, _)| *key == wanted);
        found.next().map(|(_, value)| *value)
    };
    let names_this = |list: &str| {
        let mut names = list.split(';').filter(|name| !name.is_empty());
        names.any(|name| desktops.split(':').any(|one| one == name))
    };
    let is_off = value("Hidden") == Some("true")
        || value("X-GNOME-Autostart-enabled") == Some("false")
        // GNOME starts it otherwise.
        || value("X-GNOME-HiddenUnderSystemd") == Some("true")
        // Only GNOME's own session can tell. Those that matter have a service.
        || value("AutostartCondition").is_some()
        || value("OnlyShowIn").is_some_and(|list| !names_this(list))
        || value("NotShowIn").is_some_and(names_this);
    if is_off {
        return None;
    }
    if let Some(needed) = value("TryExec") {
        programs::find(needed)?;
    }
    value("Exec").map(without_codes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_added_to_the_persons_own() {
        let ours = Path::new("/ours");
        let plain = settings_profile("", ours);
        assert_eq!(plain, "user-db:user\nfile-db:/ours\n");
        let managed = settings_profile("# Ours\n user-db:me\nsystem-db:site\n", ours);
        assert_eq!(managed, "user-db:me\nfile-db:/ours\nsystem-db:site\n");
    }

    #[test]
    fn the_shell_keeps_what_the_system_adds_to_it() {
        let ubuntu = serde_json::json!({"parentMode": "user", "enabledExtensions": ["dock"]});
        let mode = fae_mode(ubuntu);
        assert_eq!(
            mode["enabledExtensions"],
            serde_json::json!(["dock", EXTENSION])
        );
        assert_eq!(mode["parentMode"], "user");
        let own_panel = serde_json::json!({"panel": {"right": ["clock", "screenSharing"]}});
        assert_eq!(
            fae_mode(own_panel)["panel"]["right"],
            serde_json::json!(["clock"])
        );
    }

    #[test]
    fn starts_what_is_for_this_desktop() {
        let run = |more: &str| {
            let text = format!("[Desktop Entry]\nExec=tool %u\n{more}\n");
            wanted_at_start(&text, "ubuntu:GNOME")
        };
        for wanted in ["", "OnlyShowIn=KDE;GNOME;", "NotShowIn=KDE;", "TryExec=sh"] {
            assert_eq!(run(wanted).as_deref(), Some("tool "), "{wanted}");
        }
        for other in [
            "Hidden=true",
            "OnlyShowIn=KDE;",
            "NotShowIn=GNOME;",
            "TryExec=/no/such/program",
            "AutostartCondition=unless-exists done",
        ] {
            assert_eq!(run(other), None, "{other}");
        }
    }
}
