//! Settings for apps that don't work well on NVIDIA without them. They only apply in Fae's
//! desktops, and nothing in the person's own files changes.

use super::devices::preload;
use super::programs;
use std::error::Error;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use x11rb::protocol::xproto::ConnectionExt;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// For Xfce's window manager, in Fae's desktops only. With `vblank_mode` it would use a GLX
/// feature that NVIDIA's driver leaves out under Xwayland, and crash. Without see-through
/// windows, browsers can decode video on the GPU. Both have to be locked: Xfce saves what it
/// starts with as the person's own settings the first time it runs. `unlocked="nobody"`
/// means locked for everyone.
const XFWM4_SETTINGS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<channel name="xfwm4" version="1.0">
  <property name="general" type="empty">
    <property name="vblank_mode" type="string" value="off" unlocked="nobody"/>
    <property name="use_compositing" type="bool" value="false" unlocked="nobody"/>
  </property>
</channel>
"#;

/// How KDE's window manager draws see-through windows. `N` is for not at all.
const KWIN_DRAWS: &str = "KWIN_COMPOSE";

/// The hidden command of `fae` that calls [`check_windows`].
pub const CHECK: &str = "check-windows";

/// Fails if the window manager lets windows be see-through.
pub fn check_windows() -> std::result::Result<(), String> {
    let owner = || -> Result<u32> {
        let (connection, screen) = x11rb::connect(None)?;
        let name = format!("_NET_WM_CM_S{screen}");
        let name = connection.intern_atom(false, name.as_bytes())?.reply()?;
        Ok(connection.get_selection_owner(name.atom)?.reply()?.owner)
    };
    match owner() {
        Ok(x11rb::NONE) => Ok(()),
        Ok(_) => Err("Windows can be see-through here".into()),
        Err(reason) => Err(format!("Can't ask the desktop: {reason}")),
    }
}

/// Chrome and the browsers made from it. They only decode video on NVIDIA GPUs when told to
/// at their start.
const BROWSERS: [&str; 10] = [
    "brave-browser",
    "brave-browser-stable",
    "chromium",
    "chromium-browser",
    "google-chrome",
    "google-chrome-beta",
    "google-chrome-stable",
    "google-chrome-unstable",
    "microsoft-edge",
    "microsoft-edge-stable",
];

/// Makes the apps that `command` starts work on the GPU with this render device. `folder`
/// is the desktop's own.
pub fn prepare(command: &mut Command, folder: &Path, render_node: &Path) -> Result<()> {
    let folder = new_folder(folder)?;
    preload(command, &folder.join("pixmaps.so"), fae_xwayland::PIXMAPS)?;

    // KDE's window manager would use the same GLX feature as Xfce's for see-through windows, and crash.
    if std::env::var_os(KWIN_DRAWS).is_none() {
        command.env(KWIN_DRAWS, "N");
    }

    let settings = folder.join("settings");
    let xfce = settings.join("xfce4/xfconf/xfce-perchannel-xml");
    fs::create_dir_all(&xfce)?;
    fs::write(xfce.join("xfwm4.xml"), XFWM4_SETTINGS)?;
    add_first(command, "XDG_CONFIG_DIRS", settings, "/etc/xdg")?;
    prepare_browsers(command, &folder, render_node)
}

/// The same for GNOME on Wayland, where only browsers need something.
pub fn prepare_on_wayland(command: &mut Command, folder: &Path, render_node: &Path) -> Result<()> {
    prepare_browsers(command, &new_folder(folder)?, render_node)
}

fn new_folder(desktops: &Path) -> Result<PathBuf> {
    let folder = desktops.join("nvidia");
    // From the last desktop with this number.
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder)?;
    Ok(folder)
}

fn prepare_browsers(command: &mut Command, folder: &Path, render_node: &Path) -> Result<()> {
    let programs = folder.join("programs");
    let menu = folder.join("menu");
    if add_browsers(&programs, &menu, &folder.join("video"), render_node)? {
        add_first(command, "PATH", programs, "/usr/local/bin:/usr/bin:/bin")?;
        add_first(command, "XDG_DATA_DIRS", menu, DATA_FOLDERS)?;
    }
    Ok(())
}

/// Has Xwayland's pictures say when the GPU has drawn them. The one before would be shown now and then.
/// `command` starts Xwayland, or GNOME, which starts it.
pub fn put_fences(command: &mut Command, folder: &Path) -> io::Result<()> {
    preload(command, &folder.join("xwayland.so"), fae_xwayland::FENCES)
}

/// Where Linux looks for apps when XDG_DATA_DIRS isn't set.
const DATA_FOLDERS: &str = "/usr/local/share:/usr/share";

/// The folders in a variable, or the usual ones if it isn't set.
fn folders(variable: &str, usual: &str) -> Vec<PathBuf> {
    let set = std::env::var_os(variable).filter(|folders| !folders.is_empty());
    std::env::split_paths(&set.unwrap_or_else(|| usual.into())).collect()
}

fn add_first(command: &mut Command, variable: &str, folder: PathBuf, usual: &str) -> Result<()> {
    let all = std::iter::once(folder).chain(folders(variable, usual));
    command.env(variable, std::env::join_paths(all)?);
    Ok(())
}

/// Writes a script for every browser here that starts it with video decoding, and entries
/// for the desktop's menu that use these scripts. Returns false if there are no browsers.
fn add_browsers(programs: &Path, menu: &Path, video: &Path, render_node: &Path) -> Result<bool> {
    let found: Vec<(&str, PathBuf)> = BROWSERS
        .into_iter()
        .filter_map(|name| Some((name, programs::find(name)?)))
        .collect();
    if found.is_empty() {
        return Ok(false);
    }
    for folder in [programs, video] {
        fs::create_dir_all(folder)?;
    }
    for (name, contents) in fae_vaapi::LIBRARIES {
        fs::write(video.join(name), contents)?;
    }
    let fae = std::env::current_exe()?;
    for (name, program) in &found {
        let script = programs.join(name);
        fs::write(&script, start_script(program, video, render_node, &fae))?;
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700))?;
    }

    let menu = menu.join("applications");
    fs::create_dir_all(&menu)?;
    // The first folder that has an entry decides, so the last one is written first.
    for folder in folders("XDG_DATA_DIRS", DATA_FOLDERS).iter().rev() {
        let Ok(entries) = fs::read_dir(folder.join("applications")) else {
            continue;
        };
        for entry in entries.flatten() {
            let is_entry = entry
                .path()
                .extension()
                .is_some_and(|kind| kind == "desktop");
            let text = if is_entry {
                fs::read_to_string(entry.path()).unwrap_or_default()
            } else {
                continue;
            };
            let known = |name: &str| found.iter().any(|(browser, _)| *browser == name);
            if let Some(text) = menu_entry(&text, programs, known) {
                fs::write(menu.join(entry.file_name()), text)?;
            }
        }
    }
    Ok(true)
}

/// Video has to be decoded where Chrome draws. Naming the GPU makes that work in X11, and
/// only for OpenGL through EGL.
///
/// Where windows can be see-through, Chrome wants a kind of window that NVIDIA's EGL doesn't
/// have, and would then draw everything on the CPU. It starts as usual there, and only
/// decodes video on the CPU.
fn start_script(program: &Path, video: &Path, render_node: &Path, fae: &Path) -> String {
    let [program, video, node, fae] = [program, video, render_node, fae].map(quoted);
    format!(
        "#!/bin/sh\n\
         # Made by Fae, so that this browser decodes video on the GPU.\n\
         # On X11 that only works where windows can't be see-through.\n\
         [ -n \"$WAYLAND_DISPLAY\" ] || {fae} {CHECK} 2>/dev/null || exec {program} \"$@\"\n\
         export LD_LIBRARY_PATH={video}${{LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}}\n\
         export LIBVA_DRIVERS_PATH={video} LIBVA_DRIVER_NAME=nvidia\n\
         exec {program} --enable-features=VaapiOnNvidiaGPUs --use-angle=gl-egl \\\n    \
         --ozone-platform-hint=auto --render-node-override={node} \"$@\"\n"
    )
}

/// For a shell.
fn quoted(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"))
}

/// Changes a menu entry to use Fae's script for a browser. None if it starts something else.
fn menu_entry(text: &str, programs: &Path, known: impl Fn(&str) -> bool) -> Option<String> {
    let mut changed = false;
    let mut result = String::new();
    for line in text.lines() {
        let command = line.strip_prefix("Exec=").map(str::trim_start);
        let (program, rest) = command
            .map(|command| command.split_once(' ').unwrap_or((command, "")))
            .unwrap_or_default();
        let name = program.trim_matches('"').rsplit('/').next().unwrap_or("");
        if known(name) {
            let script = programs.join(name);
            // Between quotes, these need a backslash, which itself needs another one here.
            let mut path = String::new();
            for character in script.to_string_lossy().chars() {
                if matches!(character, '"' | '`' | '$' | '\\') {
                    path.push_str(r"\\");
                }
                path.push(character);
            }
            result.push_str(&format!("Exec=\"{path}\" {rest}"));
            changed = true;
        } else {
            result.push_str(line);
        }
        result.push('\n');
    }
    changed.then_some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_entries_start_the_script_and_keep_the_rest() {
        let entry = "[Desktop Entry]\nName=Google Chrome\n\
                     Exec=/usr/bin/google-chrome-stable %U\n\
                     [Desktop Action new-window]\nExec=/usr/bin/google-chrome-stable\n";
        let known = |name: &str| name == "google-chrome-stable";
        let changed = menu_entry(entry, Path::new("/home/a b/fae"), known).unwrap();
        let script = "Exec=\"/home/a b/fae/google-chrome-stable\"";
        assert!(changed.contains(&format!("{script} %U\n")), "{changed}");
        assert_eq!(changed.matches(script).count(), 2, "{changed}");
        assert!(changed.contains("Name=Google Chrome\n"));
        assert!(menu_entry("[Desktop Entry]\nExec=xterm\n", Path::new("/"), known).is_none());
    }

    /// Runs the script with a program that prints what it got.
    #[test]
    fn the_script_passes_everything_on() {
        let folder = std::env::temp_dir().join(format!("fae it's {}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let program = folder.join("browser");
        fs::write(
            &program,
            "#!/bin/sh\necho \"$LIBVA_DRIVERS_PATH\"\nprintf '%s\\n' \"$@\"\n",
        )
        .unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        let run = |check: &str, wayland: &str| {
            let node = Path::new("/dev/dri/renderD128");
            let script = start_script(&program, &folder, node, Path::new(check));
            let output = Command::new("sh")
                .args(["-c", &script, "sh", "a page", "--more"])
                .env_remove("LIBVA_DRIVERS_PATH")
                .env("WAYLAND_DISPLAY", wayland)
                .output()
                .unwrap();
            String::from_utf8(output.stdout).unwrap()
        };
        let [solid, see_through] = ["true", "false"].map(|check| run(check, ""));
        let on_wayland = run("false", "wayland-1002");
        fs::remove_dir_all(&folder).unwrap();
        let lines: Vec<&str> = solid.lines().collect();
        assert_eq!(lines[0], folder.to_string_lossy(), "{solid}");
        assert!(lines.contains(&"--render-node-override=/dev/dri/renderD128"));
        assert_eq!(lines[lines.len() - 2..], ["a page", "--more"]);
        assert_eq!(see_through, "\na page\n--more\n");
        assert_eq!(on_wayland, solid);
    }
}
