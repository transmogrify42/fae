//! Installs the managed service on a computer with systemd.

use super::ACCOUNT;
use super::gateway::text_of;
use super::notes::{Key, Trusted, own_fingerprint};
use super::person::Person;
use crate::desktop::certificates::Certificates;
use std::fmt::Write;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::{MetadataExt, PermissionsExt, chown};
use std::path::Path;
use std::process::{Command, Stdio};

const PAM: &str = "/etc/pam.d/fae";

/// What is there on different systems for signing in, and the file that uses it.
const STACKS: [(&str, &str); 3] = [
    ("/etc/pam.d/common-auth", include_str!("files/pam-debian")),
    (
        "/etc/pam.d/password-auth",
        include_str!("files/pam-red-hat"),
    ),
    ("/etc/pam.d/system-auth", include_str!("files/pam-other")),
];

const UNITS: [(&str, &str); 2] = [
    (
        "/etc/systemd/system/fae-login.service",
        include_str!("files/fae-login.service"),
    ),
    (
        "/etc/systemd/system/fae.service",
        include_str!("files/fae.service"),
    ),
];

/// Installs it and starts it. Returns what it did.
pub fn setup() -> Result<String, String> {
    only_root()?;
    let fae = std::env::current_exe().map_err(|reason| reason.to_string())?;
    if !can_everyone_run(&fae) {
        return Err(format!(
            "Not everyone can run {0}. Put it where they can, for example with:\n\n  \
             install {0} /usr/local/bin/fae\n\nThen run `/usr/local/bin/fae service setup`",
            fae.display()
        ));
    }
    if can_others_change(&fae) {
        return Err(format!(
            "Others than root can change {}, which is going to run as root. Its folders and the file \
             have to belong to root, and only root should be able to write to them",
            fae.display()
        ));
    }
    let mut done = String::new();
    let mut say = |text: &str| writeln!(done, "{text}").expect("writing to a string can't fail");
    if Person::find(ACCOUNT).is_none() {
        run(
            "useradd",
            &[
                "--system",
                "--no-create-home",
                "--home-dir",
                "/var/lib/fae",
                "--shell",
                "/usr/sbin/nologin",
                ACCOUNT,
            ],
        )?;
        say("Made the account fae, for the part that the network can reach");
    }
    if Path::new(PAM).exists() {
        say("Kept /etc/pam.d/fae as it is");
    } else {
        let stack = STACKS.iter().find(|(file, _)| Path::new(file).exists());
        let (stack, text) = stack.ok_or(
            "Fae doesn't know how people sign in to this computer. Write /etc/pam.d/fae, for \
             example like the one for sshd, and run this again",
        )?;
        write(PAM, text)?;
        say(&format!(
            "Wrote {PAM}, so that people sign in as {stack} says"
        ));
    }
    let has_systemd = Path::new("/run/systemd/system").exists();
    for (path, text) in UNITS {
        let text = text
            .replace("@FAE@", &fae.display().to_string())
            .replace("@ACCOUNT@", ACCOUNT);
        write(path, &text)?;
        say(&format!("Wrote {path}"));
    }
    if has_systemd {
        run("systemctl", &["daemon-reload"])?;
        run("systemctl", &["enable", "fae.service"])?;
        // Also uses a new version of Fae.
        run(
            "systemctl",
            &["restart", "fae-login.service", "fae.service"],
        )?;
        let computer = rustix::system::uname();
        say(&format!(
            "\nPeople with an account on this computer can now sign in at:\n\n  https://{}\n",
            computer.nodename().to_string_lossy()
        ));
        say("The firewall has to let port 443 through, for TCP and UDP");
    } else {
        say("\nThis computer doesn't run systemd. Start `fae service login` as root and");
        say("`fae service run` as fae in another way");
    }
    Ok(done)
}

/// Stops it and removes what [`setup`] installed. Desktops keep running, and what an
/// administrator may have changed stays.
pub fn remove() -> Result<String, String> {
    only_root()?;
    if Path::new("/run/systemd/system").exists() {
        // It fails if it isn't installed.
        let _ = run(
            "systemctl",
            &["disable", "--now", "fae.service", "fae-login.service"],
        );
    }
    let mut done = String::new();
    for (path, _) in UNITS {
        match fs::remove_file(path) {
            Ok(()) => writeln!(done, "Removed {path}").expect("writing to a string can't fail"),
            Err(reason) if reason.kind() == ErrorKind::NotFound => {}
            Err(reason) => return Err(format!("Can't remove {path}: {reason}")),
        }
    }
    done += "Desktops that are open keep running. These stay too: the account fae, /etc/pam.d/fae, \
             /etc/fae, /var/lib/fae and /var/log/fae\n";
    Ok(done)
}

/// Says what servers know this computer by, if it is a gateway. Makes a key the first time.
pub fn key() -> Result<String, String> {
    only_root()?;
    let key = Key::load()?.public();
    Ok(format!(
        "To let this gateway sign people in on a server, run this there:\n\n  \
         sudo fae service trust {key}\n"
    ))
}

/// Lets a gateway sign people in here. Returns what the gateway has to know.
pub fn trust(key: &str, port: u16, folder: &Path) -> Result<String, String> {
    only_root()?;
    make_certificate(folder)?;
    let fingerprint = text_of(&own_fingerprint(folder)?);
    Trusted::add(key)?;
    let computer = rustix::system::uname();
    let computer = computer.nodename().to_string_lossy();
    Ok(format!(
        "That gateway can sign people in here now. Add this to /etc/fae/servers.toml on it:\n\n\
         [[servers]]\nname = \"{computer}\"\naddress = \"fae://{computer}:{port}\"\n\
         fingerprint = \"{fingerprint}\"\n"
    ))
}

/// Makes the certificate for the service, if that hasn't started yet.
fn make_certificate(folder: &Path) -> Result<(), String> {
    if folder.join("certificate.der").exists() {
        return Ok(());
    }
    let front = Person::find(ACCOUNT).ok_or("Run `fae service setup` first")?;
    let problem = |reason| format!("Can't use {}: {reason}", folder.display());
    fs::create_dir_all(folder).map_err(problem)?;
    Certificates::kept_in(folder, None)?;
    for path in [
        folder.into(),
        folder.join("certificate.der"),
        folder.join("key.der"),
    ] {
        chown(path, Some(front.uid), Some(front.gid)).map_err(problem)?;
    }
    Ok(())
}

fn only_root() -> Result<(), String> {
    if rustix::process::geteuid().is_root() {
        Ok(())
    } else {
        Err("Only root can do this".into())
    }
}

fn can_everyone_run(program: &Path) -> bool {
    program
        .ancestors()
        .all(|part| fs::metadata(part).is_ok_and(|about| about.permissions().mode() & 0o001 != 0))
}

/// Debian lets the group `staff` write to `/usr/local`, so groups are the administrator's choice.
fn can_others_change(program: &Path) -> bool {
    program.ancestors().any(|part| {
        let about = fs::metadata(part);
        about.map_or(true, |about| {
            about.uid() != 0 || about.permissions().mode() & 0o002 != 0
        })
    })
}

fn write(path: &str, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|reason| format!("Can't write {path}: {reason}"))
}

fn run(program: &str, arguments: &[&str]) -> Result<(), String> {
    let output = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .output()
        .map_err(|reason| format!("Can't run {program}: {reason}"))?;
    if output.status.success() {
        Ok(())
    } else {
        let reason = String::from_utf8_lossy(&output.stderr);
        Err(format!("{program} failed: {}", reason.trim_end()))
    }
}
