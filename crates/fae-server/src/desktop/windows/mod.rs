//! The desktop that is open on a Windows computer.

mod cursor;
mod door;
mod duplication;
mod in_front;
mod keyboard;
mod screen;

pub use super::attached::*;
pub use door::{Door, Local, LocalTask, connect};
pub use in_front::InFront;
pub use screen::Windows as This;

use super::records::Record;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsHandle, AsRawHandle, IntoRawHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::net::TcpStream;
use windows::Win32::Foundation::{
    CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation,
};
use windows::Win32::Storage::FileSystem::{
    FILE_NAME_NORMALIZED, GetDiskFreeSpaceExW, GetFinalPathNameByHandleW, GetLogicalDrives,
};
use windows::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
};
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, DETACHED_PROCESS, GetCurrentThread,
    SetThreadPriority, THREAD_PRIORITY_IDLE,
};
use windows::core::{Free, PCWSTR};

/// Where an administrator says who may do what. Only administrators can write there.
pub const POLICY: &str = r"C:\Program Files\Fae\policy.cedar";

/// What the administrator decides about recordings.
pub const RECORDINGS: &str = r"C:\Program Files\Fae\recordings.toml";

/// What the administrator decides about video.
pub const VIDEO: &str = r"C:\Program Files\Fae\video.toml";

/// Someone who wants a desktop to end leaves a file with this name in its folder. Windows has no
/// signals, and its named events aren't the same over SSH.
const END: &str = "end";

/// How often to look for it.
const LOOK: Duration = Duration::from_millis(200);

/// Every computer with Windows 10 or later has what Fae needs.
pub fn check() -> Result<(), String> {
    Ok(())
}

/// Fae is only for one person here.
pub fn is_administrator() -> bool {
    false
}

pub fn let_everyone_read(_: &std::fs::File) -> io::Result<()> {
    Ok(())
}

/// The folder of the person's profile is private already, and what is in it too.
pub fn private_file() -> OpenOptions {
    OpenOptions::new()
}

pub fn make_private_folder(folder: &Path) -> io::Result<()> {
    std::fs::create_dir_all(folder)
}

/// How many bytes this account can still write there. None if nobody knows.
pub fn free_space(folder: &Path) -> Option<u64> {
    let name: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0;
    // SAFETY: the name ends with a zero, and `free` outlives the call.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(name.as_ptr()), Some(&raw mut free), None, None) }.ok()?;
    Some(free)
}

/// Where Fae keeps track of desktops.
pub fn state_folder() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("fae"))
}

/// Where someone's own settings are.
pub fn settings_folder() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("fae"))
}

/// Lets a program run on without the terminal that starts it.
pub fn detach(command: &mut Command) {
    // It would get these too, and whoever reads them would wait until it ends.
    for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: this only changes what programs get that start from now on. It fails for a
        // program without any, which is fine.
        unsafe {
            if let Ok(handle) = GetStdHandle(which) {
                let _ = SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0));
            }
        }
    }
    command.creation_flags(DETACHED_PROCESS.0 | CREATE_NEW_PROCESS_GROUP.0);
}

/// `stopping` is set when someone asks this desktop to end.
pub fn run_in_background(stopping: &Arc<AtomicBool>, record: &Record) -> io::Result<()> {
    let (stopping, end) = (Arc::clone(stopping), record.folder.join(END));
    // The last desktop could have ended before it saw this.
    let _ = std::fs::remove_file(&end);
    let look = move || {
        while !end.exists() {
            std::thread::sleep(LOOK);
        }
        let _ = std::fs::remove_file(&end);
        stopping.store(true, Ordering::Relaxed);
    };
    let look = std::thread::Builder::new()
        .name("ending".into())
        .spawn(look);
    look.map(drop)
}

pub fn ask_to_end(_: u32, record: &Record) -> io::Result<()> {
    record.create(END).map(drop).map_err(io::Error::other)
}

/// Where this program's errors go now.
pub fn errors() -> io::Result<File> {
    Ok(io::stderr().as_handle().try_clone_to_owned()?.into())
}

/// Sends this program's errors there.
pub fn send_errors_to(file: File) -> io::Result<()> {
    set(STD_ERROR_HANDLE, HANDLE(file.into_raw_handle()))
}

/// Sends what this program prints to where its errors go.
pub fn send_output_to_errors() -> io::Result<()> {
    // SAFETY: this only asks. The last answer to `start` is out, so nothing else uses it.
    let old = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) }?;
    set(STD_OUTPUT_HANDLE, HANDLE(errors()?.into_raw_handle()))?;
    // Whoever has started this waits until it is closed.
    // SAFETY: it was just replaced.
    Ok(unsafe { CloseHandle(old) }?)
}

fn set(which: STD_HANDLE, handle: HANDLE) -> io::Result<()> {
    // SAFETY: the handle stays open from now on.
    Ok(unsafe { SetStdHandle(which, handle) }?)
}

/// This computer's name for itself.
pub fn computer() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "windows".into())
}

/// The name of the account that runs this program.
pub fn person() -> Option<String> {
    std::env::var("USERNAME").ok()
}

/// The person's groups, without the domain in front.
pub fn groups() -> Vec<String> {
    let mut ask = Command::new("whoami");
    ask.args(["/groups", "/fo", "csv", "/nh"]);
    let answer = ask.creation_flags(CREATE_NO_WINDOW.0).output();
    let answer = answer.map(|output| output.stdout).unwrap_or_default();
    let lines = String::from_utf8_lossy(&answer);
    let names = lines.lines().filter_map(|line| line.split('"').nth(1));
    let names = names.map(|name| name.rsplit('\\').next().unwrap_or(name));
    names.map(Into::into).collect()
}

/// From now on, this thread only runs when nothing else needs the processor.
pub fn stand_back() {
    // SAFETY: this handle always means the thread that asks.
    let done = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_IDLE) };
    if let Err(reason) = done {
        log!("Reading the screen can't stand back: {reason}");
    }
}

pub fn speed_up(_: &TcpStream) {}

/// Tells when something new is on the clipboard.
pub fn clipboard_changes() -> u64 {
    // SAFETY: this only asks for a number.
    unsafe { GetClipboardSequenceNumber() }.into()
}

/// A program that stops when this is dropped, along with everything that it has started.
pub struct Program {
    child: Child,
    _job: Job,
}

struct Job(HANDLE);

// SAFETY: handles belong to the whole process.
unsafe impl Send for Job {}

impl Drop for Job {
    fn drop(&mut self) {
        // This ends everything in it.
        // SAFETY: nothing else has this handle.
        unsafe { self.0.free() };
    }
}

impl Job {
    fn new() -> windows::core::Result<Self> {
        // SAFETY: it needs neither a name nor special rights.
        let job = Self(unsafe { CreateJobObjectW(None, None) }?);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = size_of_val(&limits) as u32;
        let kind = JobObjectExtendedLimitInformation;
        // SAFETY: these are the limits that this kind stands for.
        unsafe { SetInformationJobObject(job.0, kind, (&raw const limits).cast(), size) }?;
        Ok(job)
    }
}

impl Program {
    pub fn start(command: &mut Command) -> Result<Self, String> {
        let name = command.get_program().display().to_string();
        let problem = |reason: String| format!("Can't start {name}: {reason}");
        let job = Job::new().map_err(|reason| problem(reason.to_string()))?;
        let child = command.creation_flags(CREATE_NO_WINDOW.0).spawn();
        let child = child.map_err(|reason| problem(reason.to_string()))?;
        // SAFETY: both handles are open.
        let joined = unsafe { AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle())) };
        joined.map_err(|reason| problem(reason.to_string()))?;
        Ok(Self { child, _job: job })
    }

    /// Its input and output, if both were piped.
    pub fn pipes(&mut self) -> Option<(std::process::ChildStdin, std::process::ChildStdout)> {
        Some((self.child.stdin.take()?, self.child.stdout.take()?))
    }
}

/// For Windows, with a zero at the end.
fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// Whether the disk with this folder has this much room.
pub fn has_room(folder: &Path, bytes: u64) -> bool {
    let folder = wide(folder);
    let mut free = 0;
    // SAFETY: the name ends with a zero, and the number has room for the answer.
    let asked =
        unsafe { GetDiskFreeSpaceExW(PCWSTR(folder.as_ptr()), Some(&mut free), None, None) };
    asked.is_err() || free >= bytes
}

/// Opens a file to read it, and says where it really is.
pub fn open_to_read(path: &Path) -> io::Result<(File, PathBuf)> {
    let file = File::open(path)?;
    let mut name = vec![0; 1 << 15];
    // SAFETY: the file is open.
    let length = unsafe {
        GetFinalPathNameByHandleW(
            HANDLE(file.as_raw_handle()),
            &mut name,
            FILE_NAME_NORMALIZED,
        )
    };
    match name.get(..length as usize) {
        Some(name) if length > 0 => Ok((file, String::from_utf16_lossy(name).into())),
        _ => Err(io::Error::last_os_error()),
    }
}

/// How people see a path, such as `/C:/Users/anna`. With one folder that has all drives, it is
/// like those of other systems.
pub fn written(path: &Path) -> String {
    let path = path.to_string_lossy();
    // How Windows writes paths itself when they may be long.
    let path = match path.strip_prefix(r"\\?\") {
        Some(rest) => match rest.strip_prefix(r"UNC\") {
            Some(share) => format!(r"\\{share}"),
            None => rest.to_owned(),
        },
        None => path.into_owned(),
    };
    let path = path.replace('\\', "/");
    let path = path.trim_end_matches('/');
    format!("/{path}")
}

/// The other way around.
pub fn path_of(written: &str) -> PathBuf {
    let path = written.strip_prefix('/').unwrap_or(written);
    let path = path.replace('/', r"\");
    // `C:` alone would mean the folder that some program used last there.
    if path.ends_with(':') {
        path + r"\"
    } else {
        path
    }
    .into()
}

/// What is above all other folders: the drives. None if this isn't their place.
pub fn top_folders(written: &str) -> Option<Vec<String>> {
    // SAFETY: this only asks.
    let there = unsafe { GetLogicalDrives() };
    let drives = ('A'..='Z')
        .enumerate()
        .filter(|(bit, _)| there >> bit & 1 == 1);
    (written == "/").then(|| drives.map(|(_, letter)| format!("{letter}:")).collect())
}

/// Whether a file can have this name. Some characters would mean another place or another part of
/// a file.
pub fn is_file_name(name: &str) -> bool {
    let is_odd = |letter: char| letter.is_control() || r#"<>:"/\|?*"#.contains(letter);
    !name.contains(is_odd) && !name.ends_with(['.', ' ']) && !name.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_look_like_those_of_other_systems() {
        for (own, seen) in [
            (r"C:\Users\anna", "/C:/Users/anna"),
            (r"C:\", "/C:"),
            (r"\\server\share\a", "///server/share/a"),
        ] {
            assert_eq!(written(Path::new(own)), seen);
            assert_eq!(path_of(seen), Path::new(own));
        }
        assert_eq!(written(Path::new(r"\\?\C:\a")), "/C:/a");
        assert_eq!(written(Path::new(r"\\?\UNC\server\a")), "///server/a");
        for wrong in ["", "..", "a:b", r"a\b", "a/b", "a ", "a."] {
            assert!(!is_file_name(wrong), "{wrong}");
        }
        assert!(is_file_name("a b.txt"));
    }
}
