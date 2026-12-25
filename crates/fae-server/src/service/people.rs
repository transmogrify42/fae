//! Runs programs as the people who have signed in.

use super::person::Person;
use rustix::process::{Gid, Uid};
use rustix::thread::{set_thread_gid, set_thread_groups, set_thread_uid};
use std::ffi::{OsStr, OsString};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

/// Where programs are if the account's own settings don't say it.
const PATH: &str = "/usr/local/bin:/usr/bin:/bin:/usr/local/sbin:/usr/sbin:/sbin";

/// A command that runs as this person, with nothing from this program's environment but the
/// language.
pub fn command(person: &Person, program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    command
        .env_clear()
        .envs(std::env::vars_os().filter(|(name, _)| name == "LANG"))
        .env("HOME", &person.home)
        .env("USER", &person.account.name)
        .env("LOGNAME", &person.account.name)
        .env("SHELL", &person.shell)
        .env("PATH", PATH)
        .current_dir("/")
        // What they say doesn't belong in the log of a program that runs as root.
        .stderr(Stdio::null());
    let uid = Uid::from_raw(person.uid);
    let gid = Gid::from_raw(person.gid);
    let groups: Vec<_> = person
        .group_ids
        .iter()
        .map(|&id| Gid::from_raw(id))
        .collect();
    let home = person.home.clone();
    let become_person = move || {
        set_thread_groups(&groups)?;
        set_thread_gid(gid)?;
        set_thread_uid(uid)?;
        // Only now, because root can't always read homes on other computers.
        let _ = rustix::process::chdir(&home);
        Ok(())
    };
    // SAFETY: this runs in the new process, which has only one thread. It only makes system
    // calls. A short path needs no memory for that, and a long one gets it from an allocator
    // that is not in use, because this program has one thread too.
    unsafe { command.pre_exec(become_person) };
    command
}

/// The same through the person's login shell, so that their settings apply, as with SSH.
pub fn in_login_shell(person: &Person, program: &str) -> Command {
    let mut command = command(person, &person.shell);
    log_in(&mut command, &person.shell, program);
    command
}

/// Tells this shell to run a program as if someone had just signed in.
pub fn log_in(command: &mut Command, shell: &Path, program: &str) {
    let mut dashed = OsString::from("-");
    dashed.push(shell.file_name().unwrap_or_default());
    // This is how login shells know that they are one.
    command
        .arg0(dashed)
        .arg("-c")
        .arg(format!("exec {program}"));
}
