//! Someone's part of the shared folder.

use super::home::Home;
use super::{Entry, Version};
use aws_lc_rs::digest::{Context, SHA256};
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// Shared storage answers slowly, but many at once.
const AT_ONCE: usize = 16;

/// A file that no version needs could be for one that another server is writing.
const WRITING: Duration = Duration::from_secs(24 * 60 * 60);

pub struct Store {
    pub folder: PathBuf,
    kept: usize,
}

impl Store {
    pub fn new(folder: PathBuf, kept: usize) -> Self {
        Self { folder, kept }
    }

    fn versions(&self) -> PathBuf {
        self.folder.join("versions")
    }

    fn file(&self, hash: &str) -> PathBuf {
        let (start, rest) = hash.split_at(hash.len().min(2));
        self.folder.join("files").join(start).join(rest)
    }

    /// The versions that are there, the oldest first.
    pub fn numbers(&self) -> io::Result<Vec<u64>> {
        // Without this folder nobody could tell an empty one from storage that isn't there.
        fs::metadata(&self.folder)?;
        let files = match fs::read_dir(self.versions()) {
            Err(reason) if reason.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            other => other?,
        };
        let mut numbers = Vec::new();
        for file in files {
            let name = file?.file_name();
            let number = name.to_str().and_then(|name| name.strip_suffix(".json.gz"));
            numbers.extend(number.and_then(|number| number.parse::<u64>().ok()));
        }
        numbers.sort_unstable();
        Ok(numbers)
    }

    pub fn read(&self, number: u64) -> io::Result<Version> {
        unpack(&self.versions().join(format!("{number}.json.gz")))
    }

    /// An empty one if there is none yet.
    pub fn newest(&self) -> io::Result<Version> {
        match self.numbers()?.last() {
            Some(number) => self.read(*number),
            None => Ok(Version::default()),
        }
    }

    /// Writes the next version. Fails if another server has written this one.
    pub fn publish(&self, number: u64, mut version: Version) -> io::Result<()> {
        version.number = number;
        fs::create_dir_all(self.versions())?;
        // Its files have to be there first, also if the power fails.
        rustix::fs::syncfs(File::open(&self.folder)?)?;
        let temporary = self.temporary("version");
        pack(&temporary, &version)?;
        let file = self.versions().join(format!("{number}.json.gz"));
        // Unlike renaming, this never replaces one.
        let published = fs::hard_link(&temporary, file);
        let _ = fs::remove_file(&temporary);
        published?;
        if let Err(reason) = self.sweep() {
            log!("Can't remove old versions: {reason}");
        }
        Ok(())
    }

    fn temporary(&self, name: &str) -> PathBuf {
        let mut number = [0; 8];
        // Without it, two servers could still not have the same name and process.
        let _ = rustix::rand::getrandom(&mut number, rustix::rand::GetRandomFlags::empty());
        let number = u64::from_ne_bytes(number);
        self.folder.join(format!("{name}.{number:x}.part"))
    }

    /// Adds these files of the home, unless they are there.
    pub fn add(&self, home: &Home, files: &[(&str, &Entry)]) -> io::Result<()> {
        let hashes = files.iter().filter_map(|(path, entry)| match entry {
            Entry::File { hash, .. } => Some((*path, hash)),
            _ => None,
        });
        at_once(hashes.collect(), |(path, hash)| {
            let file = self.file(hash);
            if let Ok(there) = File::open(&file) {
                // Otherwise it could go before the new version needs it.
                return there.set_modified(SystemTime::now());
            }
            fs::create_dir_all(file.parent().expect("it is in a folder"))?;
            let temporary = self.temporary("file");
            let copied = copy(&home.path(path), &temporary, 0o600);
            let result = copied.and_then(|copied| {
                if copied == *hash {
                    fs::rename(&temporary, &file)
                } else {
                    Err(io::Error::other(format!("{path} changes all the time")))
                }
            });
            if result.is_err() {
                let _ = fs::remove_file(&temporary);
            }
            result
        })
    }

    /// Copies the contents with this hash to a new file.
    pub fn get(&self, hash: &str, to: &Path, mode: u32) -> io::Result<()> {
        if copy(&self.file(hash), to, mode)? == hash {
            Ok(())
        } else {
            let file = self.file(hash);
            Err(io::Error::other(format!("{} is damaged", file.display())))
        }
    }

    /// Removes versions that are too old, and what only they need.
    fn sweep(&self) -> io::Result<()> {
        let numbers = self.numbers()?;
        let Some(old) = numbers.len().checked_sub(self.kept).filter(|&old| old > 0) else {
            return Ok(());
        };
        let mut needed = HashSet::new();
        for number in &numbers[old..] {
            // If one can't be read, nothing goes.
            for entry in self.read(*number)?.files.into_values() {
                if let Entry::File { hash, .. } = entry {
                    needed.insert(self.file(&hash));
                }
            }
        }
        for number in &numbers[..old] {
            fs::remove_file(self.versions().join(format!("{number}.json.gz")))?;
        }
        let remove_old = |file: fs::DirEntry| -> io::Result<()> {
            let modified = file.metadata()?.modified()?;
            if modified.elapsed().is_ok_and(|age| age > WRITING) {
                fs::remove_file(file.path())?;
            }
            Ok(())
        };
        for file in fs::read_dir(&self.folder)?.flatten() {
            if file.path().extension().is_some_and(|end| end == "part") {
                remove_old(file)?;
            }
        }
        for folder in fs::read_dir(self.folder.join("files"))?.flatten() {
            for file in fs::read_dir(folder.path())?.flatten() {
                if !needed.contains(&file.path()) {
                    remove_old(file)?;
                }
            }
        }
        Ok(())
    }
}

/// Does this with all of them, several at once. Returns the first problem.
pub fn at_once<T: Send>(all: Vec<T>, work: impl Fn(T) -> io::Result<()> + Sync) -> io::Result<()> {
    let workers = all.len().min(AT_ONCE);
    let next = Mutex::new((all.into_iter(), None));
    let take = || {
        let (all, problem) = &mut *next.lock().expect("nothing panics");
        problem.is_none().then(|| all.next()).flatten()
    };
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some(one) = take() {
                    if let Err(reason) = work(one) {
                        let mut next = next.lock().expect("nothing panics");
                        next.1.get_or_insert(reason);
                    }
                }
            });
        }
    });
    let (_, problem) = next.into_inner().expect("nothing panics");
    problem.map_or(Ok(()), Err)
}

/// Copies a file, and returns the hash of what it had.
fn copy(from: &Path, to: &Path, mode: u32) -> io::Result<String> {
    let mut options = OpenOptions::new();
    let to = options.write(true).create_new(true).mode(mode).open(to)?;
    hash_while(File::open(from)?, to)
}

pub fn hash_of_file(path: &Path) -> io::Result<String> {
    hash_while(File::open(path)?, io::sink())
}

fn hash_while(mut from: impl Read, mut to: impl Write) -> io::Result<String> {
    let mut context = Context::new(&SHA256);
    let mut buffer = vec![0; 256 << 10];
    loop {
        match from.read(&mut buffer)? {
            0 => break,
            length => {
                context.update(&buffer[..length]);
                to.write_all(&buffer[..length])?;
            }
        }
    }
    let hash = context.finish();
    let hash = hash.as_ref().iter();
    Ok(hash.map(|byte| format!("{byte:02x}")).collect())
}

/// Writes something so that the old file stays if this fails.
pub fn pack(path: &Path, what: &impl Serialize) -> io::Result<()> {
    let mut packed = GzEncoder::new(Vec::new(), Compression::fast());
    serde_json::to_writer(&mut packed, what)?;
    let packed = packed.finish()?;
    let temporary = path.with_extension("new");
    let written = File::create(&temporary).and_then(|mut file| {
        file.write_all(&packed)?;
        file.sync_all()?;
        fs::rename(&temporary, path)
    });
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

pub fn unpack<T: DeserializeOwned>(path: &Path) -> io::Result<T> {
    let mut text = Vec::new();
    GzDecoder::new(File::open(path)?).read_to_end(&mut text)?;
    Ok(serde_json::from_slice(&text)?)
}
