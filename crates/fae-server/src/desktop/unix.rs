//! What Linux and macOS have in common.

use super::records::Record;
use rustix::process::{Pid, Signal, kill_process, kill_process_group};
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use std::ffi::OsString;
use std::fs::{DirBuilder, File, OpenOptions};
use std::io;
use std::os::fd::AsFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};
use tokio::net::UnixListener;

/// Where an administrator says who may do what.
pub const POLICY: &str = "/etc/fae/policy.cedar";

/// What the administrator decides about recordings.
pub const RECORDINGS: &str = "/etc/fae/recordings.toml";

/// What the administrator decides about video.
pub const VIDEO: &str = "/etc/fae/video.toml";

/// How long programs get to finish by themselves.
const PATIENCE: Duration = Duration::from_secs(3);

/// A connection of this person's own programs to a desktop.
pub type Local = std::os::unix::net::UnixStream;
/// The same in the desktop.
pub type LocalTask = tokio::net::UnixStream;

/// For a file that only this person can read.
pub fn private_file() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.mode(0o600);
    options
}

/// Makes a folder that only this person can open, and those that it is in.
pub fn make_private_folder(folder: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(folder)
}

/// How many bytes this account can still write there. None if nobody knows.
pub fn free_space(folder: &Path) -> Option<u64> {
    let about = rustix::fs::statvfs(folder).ok()?;
    Some(about.f_bavail.saturating_mul(about.f_frsize))
}

/// Where Fae keeps track of desktops.
pub fn state_folder() -> Option<PathBuf> {
    folder("XDG_STATE_HOME", ".local/state")
}

/// Whether this runs for everyone on the computer.
pub fn is_administrator() -> bool {
    rustix::process::geteuid().is_root()
}

pub fn let_everyone_read(file: &std::fs::File) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    file.set_permissions(std::fs::Permissions::from_mode(0o644))
}

/// Where someone's own settings are.
pub fn settings_folder() -> Option<PathBuf> {
    folder("XDG_CONFIG_HOME", ".config")
}

fn folder(name: &str, usual: &str) -> Option<PathBuf> {
    let home = std::env::home_dir();
    if cfg!(target_os = "macos") {
        return Some(home?.join("Library/Application Support/fae"));
    }
    let chosen = std::env::var_os(name).map(PathBuf::from);
    let chosen = chosen.filter(|path| path.is_absolute());
    Some(chosen.or_else(|| Some(home?.join(usual)))?.join("fae"))
}

/// Accepts this person's own programs.
pub struct Door(UnixListener);

impl Door {
    /// This has to run in the runtime.
    pub fn open(record: &Record) -> io::Result<Self> {
        let _ = std::fs::remove_file(record.folder.join("socket"));
        let short = ShortPath::new(record)?;
        let listener = std::os::unix::net::UnixListener::bind(short.path())?;
        listener.set_nonblocking(true)?;
        UnixListener::from_std(listener).map(Self)
    }

    pub async fn next(&mut self) -> io::Result<LocalTask> {
        self.0.accept().await.map(|(stream, _)| stream)
    }
}

/// Connects to one of this person's desktops on this computer.
pub fn connect(record: &Record) -> io::Result<Local> {
    Local::connect(ShortPath::new(record)?.path())
}

/// A way to name the socket that fits more often. Sockets can't have names longer than about a
/// hundred bytes, and a home folder with a computer's full name in it can pass that.
struct ShortPath {
    path: PathBuf,
    /// The path goes through this.
    _folder: File,
}

impl ShortPath {
    fn new(record: &Record) -> io::Result<Self> {
        let folder = File::open(&record.folder)?;
        #[cfg(target_os = "linux")]
        let path = {
            use std::os::fd::AsRawFd;
            format!("/proc/self/fd/{}/socket", folder.as_raw_fd()).into()
        };
        #[cfg(not(target_os = "linux"))]
        let path = record.folder.join("socket");
        Ok(Self {
            path,
            _folder: folder,
        })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

/// A program that stops when this is dropped, along with everything in its group.
pub struct Program(Child);

impl Program {
    pub fn start(command: &mut Command) -> Result<Self, String> {
        let name = command.get_program().display().to_string();
        let child = command.process_group(0).spawn();
        child
            .map(Self)
            .map_err(|reason| format!("Can't start {name}: {reason}"))
    }

    pub fn has_ended(&mut self) -> bool {
        !matches!(self.0.try_wait(), Ok(None))
    }

    /// Doesn't wait for that, which dropping it does.
    #[cfg(target_os = "linux")]
    pub fn ask_to_end(&self) {
        // This fails if everything has already ended, which is fine.
        let _ = kill_process_group(Pid::from_child(&self.0), Signal::TERM);
    }

    /// Its input and output, if both were piped.
    pub fn pipes(&mut self) -> Option<(std::process::ChildStdin, std::process::ChildStdout)> {
        Some((self.0.stdin.take()?, self.0.stdout.take()?))
    }

    /// What it writes, if its output was piped.
    #[cfg(target_os = "linux")]
    pub fn output(&mut self) -> Option<std::process::ChildStdout> {
        self.0.stdout.take()
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let group = Pid::from_child(&self.0);
        // These fail if everything has already ended, which is fine.
        let _ = kill_process_group(group, Signal::TERM);
        let asked = Instant::now();
        while !self.has_ended() && asked.elapsed() < PATIENCE {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = kill_process_group(group, Signal::KILL);
        let _ = self.0.wait();
    }
}

/// Lets a program run on without the terminal that starts it. It does that itself, with
/// [`run_in_background`].
pub fn detach(_: &mut Command) {}

/// Lets this program run on when the terminal closes. `stopping` is set when someone asks it to
/// end.
pub fn run_in_background(stopping: &Arc<AtomicBool>, _: &Record) -> io::Result<()> {
    // This only fails if it is already so.
    let _ = rustix::process::setsid();
    // Blocking these instead would also block them in the person's programs.
    for signal in [SIGTERM, SIGINT, SIGHUP] {
        signal_hook::flag::register(signal, Arc::clone(stopping))?;
    }
    Ok(())
}

/// Asks the desktop that this process runs to end.
pub fn ask_to_end(process: u32, _: &Record) -> io::Result<()> {
    let process = i32::try_from(process).ok().and_then(Pid::from_raw);
    let process = process.ok_or(io::ErrorKind::InvalidData)?;
    Ok(kill_process(process, Signal::TERM)?)
}

/// Where this program's errors go now.
pub fn errors() -> io::Result<File> {
    Ok(io::stderr().as_fd().try_clone_to_owned()?.into())
}

/// Sends this program's errors there.
pub fn send_errors_to(file: File) -> io::Result<()> {
    Ok(rustix::stdio::dup2_stderr(file)?)
}

/// Sends what this program prints to where its errors go.
pub fn send_output_to_errors() -> io::Result<()> {
    Ok(rustix::stdio::dup2_stdout(rustix::stdio::stderr())?)
}

/// This computer's name for itself.
pub fn computer() -> String {
    let about = rustix::system::uname();
    about.nodename().to_string_lossy().into_owned()
}

/// The person's groups.
pub fn groups() -> Vec<String> {
    // Groups from Windows networks can have spaces in their names. Only some systems can keep
    // those apart.
    if cfg!(target_os = "linux") {
        ask_id("-Gnz", '\0')
    } else {
        ask_id("-Gn", ' ')
    }
}

/// The name of the account that runs this program.
pub fn person() -> Option<String> {
    ask_id("-un", '\n').pop()
}

fn ask_id(what: &str, between: char) -> Vec<String> {
    let answer = Command::new("id").arg(what).output();
    let answer = answer.map(|output| output.stdout).unwrap_or_default();
    let names = String::from_utf8_lossy(&answer);
    let names = names.split([between, '\n']).filter(|name| !name.is_empty());
    names.map(Into::into).collect()
}

/// Whether the disk with this folder has this much room. Some file systems don't say.
pub fn has_room(folder: &Path, bytes: u64) -> bool {
    rustix::fs::statvfs(folder).map_or(true, |disk| {
        disk.f_blocks == 0 || disk.f_bavail.saturating_mul(disk.f_frsize) >= bytes
    })
}

/// How people see a path.
pub fn written(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// The other way around.
pub fn path_of(written: &str) -> PathBuf {
    written.into()
}

/// The folders that are above all others. None if this isn't their place, or if there is only one,
/// which is like any other.
pub fn top_folders(_: &str) -> Option<Vec<String>> {
    None
}

/// Whether a file can have this name.
pub fn is_file_name(name: &str) -> bool {
    !name.contains(['/', '\0']) && !matches!(name, "" | "." | "..")
}

/// Opens a file to read it, and says where it really is.
pub fn open_to_read(path: &Path) -> io::Result<(File, PathBuf)> {
    use std::os::unix::ffi::OsStringExt;
    // Opening a pipe would wait for someone at its other end.
    let flags = rustix::fs::OFlags::NONBLOCK.bits() as i32;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(path)?;
    #[cfg(target_os = "linux")]
    let real = {
        use std::os::fd::AsRawFd;
        let known = format!("/proc/self/fd/{}", file.as_raw_fd());
        std::fs::read_link(known)?.into_os_string().into_vec()
    };
    #[cfg(target_os = "macos")]
    let real = rustix::fs::getpath(&file)?.into_bytes();
    Ok((file, OsString::from_vec(real).into()))
}
