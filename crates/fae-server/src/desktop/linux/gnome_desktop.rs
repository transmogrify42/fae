//! Starts GNOME without a monitor, a login screen or a systemd session, and everything that it needs
//! to run. Nothing of it touches the person's own files, or a GNOME that they run elsewhere.

use super::gnome_session::{self, Presence};
use super::own_session::{OwnSession, copy_variables, need, wait_for};
use super::programs::{self, Program};
use super::records::Record;
use super::sessions::{Session, entry, without_codes};
use super::sockets::RunFolder;
use super::sound::server_for_pipewire;
use super::viewers::Viewers;
use super::virtual_screen::draw_on_the_cpu;
use super::x_display::XDisplay;
use super::{Wake, connections};
use connections::Controllers;
use gvdb::write::{FileWriter, HashTableBuilder};
use std::error::Error;
use std::ffi::OsString;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use zbus::blocking::Connection;
use zbus::blocking::connection::Builder;
use zbus::blocking::fdo::DBusProxy;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// What GNOME needs, and the packages that usually have it.
const NEEDED: [(&str, &str); 4] = [
    ("gnome-shell", "gnome-shell"),
    ("pipewire", "pipewire"),
    ("wireplumber", "wireplumber"),
    ("Xwayland", "xwayland or xorg-x11-server-Xwayland"),
];

/// The oldest version of GNOME that Fae has started on Wayland.
const OLDEST: u32 = 46;

/// The first version that Xwayland can tell when a picture is drawn.
const KNOWS_WHEN_DRAWN: u32 = 47;

/// GNOME for Wayland, if someone has GNOME for X11 and an NVIDIA GPU. NVIDIA's driver says that it can
/// use a window's picture in Xwayland, but fails. GNOME then copies each window itself, and crashes when
/// one changes its size meanwhile, as LibreOffice's does when it opens.
pub fn instead_of_x11(session: &Session, gpu: Option<&Path>) -> Option<Session> {
    if session.is_wayland || !session.is_gnome() || !draws_with_nvidia(gpu) {
        return None;
    }
    let other = session.for_wayland()?;
    let missing = NEEDED
        .iter()
        .find_map(|(program, package)| need(program, package).err());
    if let Some(missing) = missing {
        log!(
            "GNOME on X11 can crash with NVIDIA's driver, and on Wayland it can't start: {missing}"
        );
        return None;
    }
    if version(&shown("gnome-shell"))? < OLDEST {
        return None;
    }
    log!("GNOME runs on Wayland, because it can crash on X11 with NVIDIA's driver");
    Some(other)
}

/// Has Xwayland wait until the GPU has drawn a picture. GNOME would show the one before now and then.
fn wait_for_drawing(shell: &mut Command, folder: &Path) -> Result<()> {
    let library = folder.join("xwayland.so");
    std::fs::write(&library, fae_xwayland::LIBRARY)?;
    let mut all = library.into_os_string();
    if let Some(others) = std::env::var_os("LD_PRELOAD").filter(|others| !others.is_empty()) {
        all.push(":");
        all.push(others);
    }
    shell.env("LD_PRELOAD", all);
    Ok(())
}

/// From an answer such as `GNOME Shell 46.0`.
fn version(answer: &str) -> Option<u32> {
    let number = answer.split_whitespace().last()?;
    number.split('.').next()?.parse().ok()
}

/// Whether the desktop will draw with NVIDIA's own driver. GNOME on Wayland chooses its GPU itself, so
/// this says no if someone wants a certain one of several.
fn draws_with_nvidia(wanted: Option<&Path>) -> bool {
    let files = std::fs::read_dir("/dev/dri")
        .into_iter()
        .flatten()
        .flatten();
    let mut nodes: Vec<_> = (files.map(|file| file.file_name()))
        .filter(|name| name.to_string_lossy().starts_with("renderD"))
        .collect();
    nodes.sort();
    let Some(first) = nodes
        .first()
        .filter(|_| wanted.is_none() || nodes.len() == 1)
    else {
        return false;
    };
    let driver = Path::new("/sys/class/drm")
        .join(first)
        .join("device/driver");
    std::fs::read_link(driver).is_ok_and(|driver| driver.ends_with("nvidia"))
}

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

/// How long GNOME can take for an answer. If it hangs, Fae must not.
const PATIENCE: Duration = Duration::from_secs(10);

const MODE: &str = "fae";
const EXTENSION: &str = "in-front@fae";
const EXTENSION_CODE: &str = include_str!("gnome_shell/extension.js");

const SPEAKERS: &str = include_str!("gnome_sound.conf");

/// The programs stop in this order.
pub struct GnomeDesktop {
    shell: Program,
    others: Vec<Program>,
    pub connection: Connection,
    pub session: gnome_session::Session,
    pub own: OwnSession,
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
            need(program, package)?;
        }
        check_x_sockets()?;
        let (own, controllers) =
            OwnSession::start(wanted, display, record, viewers, |command, folder| {
                prepare(command, wanted, folder, record)
            })?;
        let mut shell = own.command("gnome-shell");
        shell
            .args(["--headless", "--mode", MODE])
            // Programs in snaps only get to see names like this. Others count from zero.
            .arg("--wayland-display")
            .arg(format!("wayland-{}", 1000 + display))
            // Then the X server for its apps takes a number that nobody expects to be free.
            .env("RUNNING_UNDER_GDM", "yes");
        if draws_with_nvidia(None)
            && version(&shown("gnome-shell")).is_some_and(|version| version < KNOWS_WHEN_DRAWN)
        {
            wait_for_drawing(&mut shell, &record.folder)?;
        }
        let mut pipewire = own.command("pipewire");
        let mut wireplumber = own.command("wireplumber");
        // What it remembers about this desktop isn't for the person's own sound.
        wireplumber.env("XDG_STATE_HOME", &record.folder);
        // It only connects the picture, and has nothing to do with the computer's own sound.
        wireplumber.args(connects_only(&shown("wireplumber")));

        let session = gnome_session::Session::default();
        let connection = Builder::address(own.address.as_str())?
            .name(gnome_session::NAME)?
            .serve_at(gnome_session::PLACE, session.clone())?
            .serve_at(Presence::PLACE, Presence)?
            .method_timeout(PATIENCE)
            .build()?;
        session.listen(&connection, wake)?;
        let mut pipewire = Program::start(&mut pipewire)?;
        wait_for("PipeWire", &mut pipewire, || {
            UnixStream::connect(own.folder.path().join("pipewire-0")).is_ok()
        })?;
        // Most apps find Fae's sound server without this. It ends by itself if PipeWire can't do it.
        let config = record.folder.join("sound.conf");
        std::fs::write(&config, SPEAKERS)?;
        let mut speakers = own.command("pipewire");
        speakers.arg("--config").arg(&config);
        speakers.env("PULSE_SERVER", server_for_pipewire(&record.folder));
        let others = vec![
            Program::start(&mut speakers)?,
            Program::start(&mut wireplumber)?,
            pipewire,
        ];
        let mut desktop = Self {
            shell: Program::start(&mut shell)?,
            others,
            connection,
            session,
            own,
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
        self.session.has_ended() || self.shell.has_ended() || self.own.bus.has_ended()
    }

    /// The one that GNOME draws on. None if that is the CPU, or if apps can't use it.
    pub fn gpu(&self) -> Option<PathBuf> {
        let variables = self.session.variables();
        let folder = self.own.runtime_folder()?;
        super::drawing_gpu::find(&folder.join(variables.get("WAYLAND_DISPLAY")?))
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

/// Adds Fae's settings to the person's.
fn prepare(
    command: &mut Command,
    wanted: &Session,
    folder: &RunFolder,
    record: &Record,
) -> Result<()> {
    command.env("PIPEWIRE_RUNTIME_DIR", folder.path());
    // Many apps still come through Xwayland.
    draw_on_the_cpu(command);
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

/// What a program says about its version. Empty if it can't.
fn shown(program: &str) -> String {
    let answer = Command::new(program).arg("--version").output();
    answer.map_or_else(
        |_| String::new(),
        |answer| String::from_utf8_lossy(&answer.stdout).into(),
    )
}

/// Has WirePlumber connect programs and leave devices alone. Version 0.4, as in Ubuntu 24.04, knows no
/// profiles and ends, but has a file for this.
fn connects_only(version: &str) -> [&'static str; 2] {
    if version.contains("libwireplumber 0.4.") {
        ["--config-file", "policy.conf"]
    } else {
        ["--profile", "video-only"]
    }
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

/// GNOME ends without a word to people if someone else has made the folder. That happens in
/// containers for several people, where nothing makes it at the start.
fn check_x_sockets() -> Result<()> {
    const FOLDER: &str = "/tmp/.X11-unix";
    let is_right = std::fs::metadata(FOLDER).map_or(true, |folder| {
        [0, rustix::process::geteuid().as_raw()].contains(&folder.uid())
    });
    is_right.then_some(()).ok_or_else(|| {
        let fix = format!("`sudo chown root {FOLDER}` corrects that");
        format!("GNOME only starts if {FOLDER} belongs to root or to you. {fix}").into()
    })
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
    fn older_versions_of_wireplumber_have_a_file_instead_of_profiles() {
        let of = |number| {
            format!(
                "wireplumber\nCompiled with libwireplumber {number}\nLinked with libwireplumber {number}\n"
            )
        };
        assert_eq!(connects_only(&of("0.4.17"))[0], "--config-file");
        assert_eq!(connects_only(&of("0.5.13"))[0], "--profile");
        assert_eq!(connects_only("")[0], "--profile");
    }

    #[test]
    fn reads_the_version_of_gnome() {
        assert_eq!(version("GNOME Shell 46.0\n"), Some(46));
        assert_eq!(version("GNOME Shell 3.32.2\n"), Some(3));
        assert_eq!(version(""), None);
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
