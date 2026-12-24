//! Files that go between a person's computer and the desktop.

use crate::messages_capnp::{self, file_part, file_progress, files_told, files_wanted, folder};
use capnp::Error;
use std::borrow::Cow;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How large a part of a file is, at most.
pub const PART: usize = 32 << 10;

/// What a client wants.
#[derive(Debug, Clone, PartialEq)]
pub enum FilesWanted<'a> {
    /// What is in a folder. Empty for the home folder.
    List(&'a str),
    /// To the desktop, into the folder in `path`, or into the one for downloads if that is empty.
    Send(FileInfo<'a>),
    Part(FilePart<'a>),
    /// From the desktop.
    Get(FileInfo<'a>),
    /// What `Printed` said, with the same path.
    GetPrinted(FileInfo<'a>),
    Received(FileProgress),
    Stop(u64),
}

/// What the desktop answers.
#[derive(Debug, Clone, PartialEq)]
pub enum FilesTold<'a> {
    MayUse(MayUseFiles),
    Folder(Folder<'a>),
    /// The parts follow.
    Opened(FileInfo<'a>),
    Part(FilePart<'a>),
    Received(FileProgress),
    /// This person has printed something, as PDF. The path is only to find it again.
    Printed(FileInfo<'a>),
    /// A whole file has arrived in the desktop. This is where it is.
    Done(FileInfo<'a>),
    Stopped {
        number: u64,
        reason: &'a str,
    },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FileInfo<'a> {
    /// The client chooses it, and never uses one again.
    pub number: u64,
    pub path: Cow<'a, str>,
    pub name: Cow<'a, str>,
    pub size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FilePart<'a> {
    pub number: u64,
    pub data: &'a [u8],
}

/// How much of a file has arrived.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FileProgress {
    pub number: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MayUseFiles {
    pub send: bool,
    pub get: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Folder<'a> {
    pub path: Cow<'a, str>,
    /// Why it can't be shown, or empty.
    pub problem: Cow<'a, str>,
    pub entries: Vec<Entry<'a>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry<'a> {
    pub name: Cow<'a, str>,
    pub is_folder: bool,
    pub size: u64,
    /// In seconds since 1970.
    pub changed: u64,
}

impl Folder<'_> {
    pub fn into_owned(self) -> Folder<'static> {
        let entries = self.entries.into_iter().map(|entry| Entry {
            name: entry.name.into_owned().into(),
            is_folder: entry.is_folder,
            size: entry.size,
            changed: entry.changed,
        });
        Folder {
            path: self.path.into_owned().into(),
            problem: self.problem.into_owned().into(),
            entries: entries.collect(),
        }
    }
}

impl FileInfo<'_> {
    pub fn into_owned(self) -> FileInfo<'static> {
        FileInfo {
            path: self.path.into_owned().into(),
            name: self.name.into_owned().into(),
            ..self
        }
    }
}

impl<'a> FileInfo<'a> {
    fn read(from: messages_capnp::file::Reader<'a>) -> Result<Self, Error> {
        Ok(Self {
            number: from.get_number(),
            path: from.get_path()?.to_str()?.into(),
            name: from.get_name()?.to_str()?.into(),
            size: from.get_size(),
        })
    }

    fn write(&self, mut to: messages_capnp::file::Builder) {
        to.set_number(self.number);
        to.set_path(&*self.path);
        to.set_name(&*self.name);
        to.set_size(self.size);
    }

    fn bytes(&self) -> usize {
        self.path.len() + self.name.len()
    }
}

impl<'a> FilePart<'a> {
    fn read(from: file_part::Reader<'a>) -> Result<Self, Error> {
        Ok(Self {
            number: from.get_number(),
            data: from.get_data()?,
        })
    }

    fn write(&self, mut to: file_part::Builder) {
        to.set_number(self.number);
        to.set_data(self.data);
    }
}

impl FileProgress {
    fn read(from: file_progress::Reader) -> Self {
        Self {
            number: from.get_number(),
            bytes: from.get_bytes(),
        }
    }

    fn write(self, mut to: file_progress::Builder) {
        to.set_number(self.number);
        to.set_bytes(self.bytes);
    }
}

impl<'a> Folder<'a> {
    fn read(from: folder::Reader<'a>) -> Result<Self, Error> {
        let entry = |entry: folder::entry::Reader<'a>| {
            Ok(Entry {
                name: entry.get_name()?.to_str()?.into(),
                is_folder: entry.get_is_folder(),
                size: entry.get_size(),
                changed: entry.get_changed(),
            })
        };
        let entries = from.get_entries()?.iter().map(entry);
        Ok(Self {
            path: from.get_path()?.to_str()?.into(),
            problem: from.get_problem()?.to_str()?.into(),
            entries: entries.collect::<Result<_, Error>>()?,
        })
    }

    fn write(&self, mut to: folder::Builder) {
        to.set_path(&*self.path);
        to.set_problem(&*self.problem);
        let mut entries = to.init_entries(self.entries.len() as u32);
        for (index, entry) in self.entries.iter().enumerate() {
            let mut to = entries.reborrow().get(index as u32);
            to.set_name(&*entry.name);
            to.set_is_folder(entry.is_folder);
            to.set_size(entry.size);
            to.set_changed(entry.changed);
        }
    }
}

impl<'a> FilesWanted<'a> {
    /// None if this version doesn't know it.
    pub(crate) fn read(from: files_wanted::Reader<'a>) -> Result<Option<Self>, Error> {
        use files_wanted::Which;
        let Ok(which) = from.which() else {
            return Ok(None);
        };
        Ok(Some(match which {
            Which::List(folder) => Self::List(folder?.to_str()?),
            Which::Send(file) => Self::Send(FileInfo::read(file?)?),
            Which::Part(part) => Self::Part(FilePart::read(part?)?),
            Which::Get(file) => Self::Get(FileInfo::read(file?)?),
            Which::GetPrinted(file) => Self::GetPrinted(FileInfo::read(file?)?),
            Which::Received(progress) => Self::Received(FileProgress::read(progress?)),
            Which::Stop(number) => Self::Stop(number),
        }))
    }

    pub(crate) fn write(&self, mut to: files_wanted::Builder) {
        match self {
            Self::List(folder) => to.set_list(folder),
            Self::Send(file) => file.write(to.init_send()),
            Self::Part(part) => part.write(to.init_part()),
            Self::Get(file) => file.write(to.init_get()),
            Self::GetPrinted(file) => file.write(to.init_get_printed()),
            Self::Received(progress) => progress.write(to.init_received()),
            Self::Stop(number) => to.set_stop(*number),
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        match self {
            Self::List(folder) => folder.len(),
            Self::Send(file) | Self::Get(file) | Self::GetPrinted(file) => file.bytes(),
            Self::Part(part) => part.data.len(),
            Self::Received(_) | Self::Stop(_) => 0,
        }
    }
}

impl<'a> FilesTold<'a> {
    /// None if this version doesn't know it.
    pub(crate) fn read(from: files_told::Reader<'a>) -> Result<Option<Self>, Error> {
        use files_told::Which;
        let Ok(which) = from.which() else {
            return Ok(None);
        };
        Ok(Some(match which {
            Which::MayUse(may) => {
                let may = may?;
                Self::MayUse(MayUseFiles {
                    send: may.get_send(),
                    get: may.get_get(),
                })
            }
            Which::Folder(folder) => Self::Folder(Folder::read(folder?)?),
            Which::Opened(file) => Self::Opened(FileInfo::read(file?)?),
            Which::Part(part) => Self::Part(FilePart::read(part?)?),
            Which::Received(progress) => Self::Received(FileProgress::read(progress?)),
            Which::Done(file) => Self::Done(FileInfo::read(file?)?),
            Which::Printed(file) => Self::Printed(FileInfo::read(file?)?),
            Which::Stopped(stopped) => {
                let stopped = stopped?;
                Self::Stopped {
                    number: stopped.get_number(),
                    reason: stopped.get_reason()?.to_str()?,
                }
            }
        }))
    }

    pub(crate) fn write(&self, to: files_told::Builder) {
        match self {
            Self::MayUse(may) => {
                let mut to = to.init_may_use();
                to.set_send(may.send);
                to.set_get(may.get);
            }
            Self::Folder(folder) => folder.write(to.init_folder()),
            Self::Opened(file) => file.write(to.init_opened()),
            Self::Part(part) => part.write(to.init_part()),
            Self::Received(progress) => progress.write(to.init_received()),
            Self::Done(file) => file.write(to.init_done()),
            Self::Printed(file) => file.write(to.init_printed()),
            Self::Stopped { number, reason } => {
                let mut to = to.init_stopped();
                to.set_number(*number);
                to.set_reason(reason);
            }
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        match self {
            Self::Folder(folder) => {
                let entries = folder.entries.iter().map(|entry| entry.name.len() + 48);
                folder.path.len() + folder.problem.len() + entries.sum::<usize>()
            }
            Self::Opened(file) | Self::Done(file) | Self::Printed(file) => file.bytes(),
            Self::Part(part) => part.data.len(),
            Self::Stopped { reason, .. } => reason.len(),
            Self::MayUse(_) | Self::Received(_) => 0,
        }
    }
}

/// The least and the most of a file that is on its way, in bytes. The other side has room for the
/// most.
const LEAST: f64 = PART as f64;
const MOST: f64 = (4 << 20) as f64;

/// How much longer a part may take than the quickest one. More means that it waits in a queue, and
/// everything else waits behind it.
const SLACK: Duration = Duration::from_millis(30);

/// How much of what has arrived makes room for more.
const CARE: f64 = 0.1;

/// Decides how much of a file is on its way, so that the connection is busy but nothing has to
/// wait. Whoever sends has one for each file.
#[derive(Debug)]
pub struct Pace {
    window: f64,
    quickest: Duration,
    sent: u64,
    arrived: u64,
    /// Up to where each part goes, and when it was sent.
    parts: VecDeque<(u64, Instant)>,
    /// What was on its way when the window last got smaller has to arrive before that can help.
    settled: u64,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            window: 2.0 * LEAST,
            quickest: Duration::MAX,
            sent: 0,
            arrived: 0,
            parts: VecDeque::new(),
            settled: 0,
        }
    }
}

impl Pace {
    /// Whether another part may go now.
    pub fn has_room(&self) -> bool {
        self.sent == self.arrived || ((self.sent - self.arrived) as f64) + LEAST <= self.window
    }

    /// How many parts are on their way.
    pub(crate) fn count(&self) -> usize {
        self.parts.len()
    }

    pub fn sent(&mut self, bytes: usize, now: Instant) {
        self.sent += bytes as u64;
        self.parts.push_back((self.sent, now));
    }

    /// `bytes` is how much has arrived in all.
    pub fn arrived(&mut self, bytes: u64, now: Instant) {
        let bytes = bytes.min(self.sent);
        let mut took = None;
        while let Some(&(end, at)) = self.parts.front()
            && end <= bytes
        {
            took = Some(now.saturating_duration_since(at));
            self.parts.pop_front();
        }
        let new = bytes.saturating_sub(self.arrived);
        self.arrived = self.arrived.max(bytes);
        let Some(took) = took else { return };
        self.quickest = self.quickest.min(took);
        if took <= self.quickest + SLACK {
            // Quickly until it was too much once, and then with care.
            let share = if self.settled == 0 { 1.0 } else { CARE };
            self.window = (self.window + new as f64 * share).min(MOST);
        } else if self.arrived >= self.settled {
            self.window = (self.window * 0.6).max(LEAST);
            self.settled = self.sent;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How much is on its way at the end, over a link that carries so many bytes in a second.
    fn settle(per_second: f64, delay: Duration) -> (f64, Duration) {
        let mut pace = Pace::default();
        let mut now = Instant::now();
        let mut free = now;
        let mut arriving = VecDeque::new();
        let (mut worst, mut sent) = (Duration::ZERO, 0);
        for step in 0..3000 {
            while pace.has_room() {
                pace.sent(PART, now);
                sent += PART as u64;
                free = free.max(now) + Duration::from_secs_f64(PART as f64 / per_second);
                arriving.push_back((sent, free + delay));
                if step > 1000 {
                    worst = worst.max(free - now);
                }
            }
            let (bytes, at) = arriving.pop_front().unwrap();
            now = now.max(at);
            pace.arrived(bytes, now);
        }
        (pace.window, worst)
    }

    #[test]
    fn files_use_the_connection_without_making_others_wait() {
        // 100 Mbit/s and 40 ms there and back: 500 kB fill that.
        let (window, worst) = settle(12.5e6, Duration::from_millis(40));
        assert!(window > 400_000.0, "{window}");
        assert!(worst < Duration::from_millis(60), "{worst:?}");
        // 10 Mbit/s: a part alone takes 26 ms.
        let (_, worst) = settle(1.25e6, Duration::from_millis(20));
        assert!(worst < Duration::from_millis(110), "{worst:?}");
    }

    #[test]
    fn someone_who_says_that_too_much_has_arrived_changes_nothing() {
        let mut pace = Pace::default();
        let now = Instant::now();
        pace.sent(PART, now);
        pace.arrived(u64::MAX, now);
        pace.arrived(0, now);
        assert!(pace.has_room() && pace.arrived == PART as u64);
    }
}
