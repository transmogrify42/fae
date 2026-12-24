//! A camera for the apps in the desktop. They load Fae's library, which talks to a socket here
//! instead of a device, so this needs neither root nor a kernel module. What it shows comes from
//! someone's own camera, and is black until they agree.

use super::sockets::Served;
use super::viewers::{Shot, Viewers};
use fae_camera::{WISH, Wish};
use rusty_h264::{Decoder, YuvFrame};
use std::cell::RefCell;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{mpsc, watch};
use tokio::time::{sleep, timeout};

/// How many pictures may wait for decoding.
const WAITING: usize = 16;

/// After this long without a picture, the camera is off.
const OFF: Duration = Duration::from_secs(1);

/// How long each black picture stays, so that apps don't believe that the camera is broken.
const BLACK: Duration = Duration::from_millis(100);

/// Films until it is dropped.
pub struct Camera {
    served: Served,
    library: PathBuf,
}

impl Camera {
    /// `folder` is one that only this person can open.
    pub fn start(folder: &Path, viewers: Viewers) -> io::Result<Self> {
        let library = folder.join("camera.so");
        // An app from the last desktop with this number could still use the old file.
        let _ = std::fs::remove_file(&library);
        std::fs::write(&library, fae_camera::LIBRARY)?;
        let serve = |listener| async {
            let (shots, arriving) = mpsc::channel(WAITING);
            let (shown, seen) = watch::channel(None);
            tokio::task::spawn_local(develop(arriving, shown));
            let studio = Studio {
                viewers,
                shots,
                seen,
                apps: RefCell::default(),
            };
            Rc::new(studio).accept(listener).await;
        };
        Ok(Self {
            served: Served::start(folder, "camera", serve)?,
            library,
        })
    }

    /// Gives it to the apps that `command` starts.
    pub fn prepare(&self, command: &mut Command) {
        let is_free = |number: &u32| !Path::new(&format!("/dev/video{number}")).exists();
        let number = (0..).find(is_free).unwrap_or_default();
        command.env(
            fae_camera::VARIABLE,
            fae_camera::variable(number, self.served.path()),
        );
        let mut libraries = OsString::from(&self.library);
        if let Some(others) = std::env::var_os("LD_PRELOAD") {
            libraries.push(":");
            libraries.push(others);
        }
        command.env("LD_PRELOAD", libraries);
        // Programs that were built to find mistakes in memory refuse to start otherwise.
        if std::env::var_os("ASAN_OPTIONS").is_none() {
            command.env("ASAN_OPTIONS", "verify_asan_link_order=0");
        }
    }
}

struct Studio {
    viewers: Viewers,
    shots: mpsc::Sender<Shot>,
    seen: watch::Receiver<Option<Rc<Picture>>>,
    /// Those that film, and what they want. The newest is last.
    apps: RefCell<Vec<(u64, String, Wish)>>,
}

impl Studio {
    async fn accept(self: Rc<Self>, listener: UnixListener) {
        let mut number = 0;
        while let Ok((stream, _)) = listener.accept().await {
            let studio = Rc::clone(&self);
            number += 1;
            tokio::task::spawn_local(async move {
                // Apps go whenever they want.
                let _ = studio.serve(number, stream).await;
            });
        }
    }

    async fn serve(&self, number: u64, mut stream: UnixStream) -> io::Result<()> {
        let mut wish = [0; WISH];
        stream.read_exact(&mut wish).await?;
        let Some(wish) = Wish::read(wish) else {
            return Ok(());
        };
        let name = name_of(&stream).unwrap_or_else(|| "An app".into());
        self.apps.borrow_mut().push((number, name, wish));
        self.tell_viewers();
        let (mut ended, mut pictures) = stream.split();
        let mut nothing = [0; 1];
        let result = tokio::select! {
            result = self.show(&mut pictures, wish) => result,
            // It sends nothing more, so this is the end.
            _ = ended.read(&mut nothing) => Ok(()),
        };
        self.apps.borrow_mut().retain(|(one, ..)| *one != number);
        self.tell_viewers();
        result
    }

    /// The question is about the app that came last. One camera has to do for all.
    fn tell_viewers(&self) {
        let apps = self.apps.borrow();
        let name = apps.last().map_or("", |(_, name, _)| name);
        let largest = apps.iter().map(|(.., wish)| *wish);
        let largest = largest.max_by_key(|wish| wish.bytes());
        let size = largest.map_or((0, 0), |wish| (wish.width, wish.height));
        self.viewers.want_camera(name, size, &self.shots);
    }

    async fn show(&self, to: &mut (impl AsyncWriteExt + Unpin), wish: Wish) -> io::Result<()> {
        let mut seen = self.seen.clone();
        let black = Picture::black(wish);
        loop {
            let picture = seen.borrow_and_update().clone();
            match picture {
                Some(picture) => {
                    to.write_all(&picture.fill(wish)).await?;
                    if seen.changed().await.is_err() {
                        return Ok(());
                    }
                }
                None => {
                    to.write_all(&black.data).await?;
                    sleep(BLACK).await;
                }
            }
        }
    }
}

/// Decodes what one person's camera sees at a time.
async fn develop(mut arriving: mpsc::Receiver<Shot>, shown: watch::Sender<Option<Rc<Picture>>>) {
    let mut now: Option<(u64, Decoder)> = None;
    loop {
        let shot = match timeout(OFF, arriving.recv()).await {
            Ok(Some(shot)) => shot,
            Ok(None) => return,
            Err(_) => {
                now = None;
                shown.send_if_modified(|picture| picture.take().is_some());
                continue;
            }
        };
        if now.is_none() && shot.is_whole {
            now = Some((shot.person, Decoder::new()));
        }
        let Some((person, decoder)) = &mut now else {
            continue;
        };
        if *person != shot.person {
            continue;
        }
        match decoder.decode(&shot.data) {
            Ok(Some(decoded)) => drop(shown.send(Picture::read(decoded).map(Rc::new))),
            Ok(None) => {}
            // The next whole one starts over.
            Err(_) => now = None,
        }
    }
}

/// The program's name, as people know it.
fn name_of(stream: &UnixStream) -> Option<String> {
    let process = stream.peer_cred().ok()?.pid()?;
    let program = std::fs::read_link(format!("/proc/{process}/exe")).ok()?;
    let name = program.file_name()?.to_str()?;
    // After an update.
    let name = name.trim_end_matches(" (deleted)");
    let mut letters = name.chars();
    let first = letters.next()?;
    Some(first.to_uppercase().chain(letters).collect())
}

/// Y, U and V one after the other, in 4:2:0.
struct Picture {
    size: Wish,
    data: Vec<u8>,
}

impl Picture {
    fn black(size: Wish) -> Self {
        let mut data = vec![128; size.bytes()];
        data[..size.bytes() * 2 / 3].fill(16);
        Self { size, data }
    }

    /// None if apps couldn't use one like this.
    fn read(decoded: YuvFrame) -> Option<Self> {
        let (width, height) = (decoded.width, decoded.height);
        if width < 16 || height < 16 || width % 2 == 1 || height % 2 == 1 {
            return None;
        }
        let size = Wish {
            width: u16::try_from(width).ok()?,
            height: u16::try_from(height).ok()?,
        };
        let mut data = decoded.y;
        data.extend(decoded.u);
        data.extend(decoded.v);
        Some(Self { size, data })
    }

    /// Makes it as large as an app wants. What doesn't fit is cut off on both sides.
    fn fill(&self, wish: Wish) -> Vec<u8> {
        if self.size == wish {
            return self.data.clone();
        }
        let mut filled = Vec::with_capacity(wish.bytes());
        let mut start = 0;
        for part in [1, 2, 2] {
            let half = |size: Wish| [size.width, size.height].map(|side| usize::from(side) / part);
            let (from, to) = (half(self.size), half(wish));
            let end = start + from[0] * from[1];
            stretch(&self.data[start..end], from, to, &mut filled);
            start = end;
        }
        filled
    }
}

/// Resizes one plane, with the four nearest pixels for each new one.
fn stretch(plane: &[u8], from: [usize; 2], to: [usize; 2], filled: &mut Vec<u8>) {
    // Places are in parts of a pixel this small.
    const ONE: usize = 1 << 8;
    let scale = f64::min(from[0] as f64 / to[0] as f64, from[1] as f64 / to[1] as f64);
    let places = |side: usize| {
        let cut = (from[side] as f64 - to[side] as f64 * scale) / 2.0;
        (0..to[side]).map(move |at| {
            let place = cut + (at as f64 + 0.5) * scale - 0.5;
            let place = (place * ONE as f64).clamp(0.0, ((from[side] - 1) * ONE) as f64) as usize;
            let first = place / ONE;
            (first, (first + 1).min(from[side] - 1), place % ONE)
        })
    };
    let columns: Vec<_> = places(0).collect();
    for (above, below, down) in places(1) {
        let above = &plane[above * from[0]..][..from[0]];
        let below = &plane[below * from[0]..][..from[0]];
        filled.extend(columns.iter().map(|&(left, right, across)| {
            let mix = |row: &[u8]| {
                usize::from(row[left]) * (ONE - across) + usize::from(row[right]) * across
            };
            let sum = mix(above) * (ONE - down) + mix(below) * down;
            ((sum + ONE * ONE / 2) / (ONE * ONE)) as u8
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_fill_what_apps_want() {
        let size = |width, height| Wish { width, height };
        let mut picture = Picture::black(size(64, 48));
        // Bright on the left, dark on the right.
        for (at, pixel) in picture.data[..64 * 48].iter_mut().enumerate() {
            *pixel = if at % 64 < 32 { 200 } else { 16 };
        }
        for wish in [size(64, 48), size(128, 72), size(32, 32), size(16, 48)] {
            let filled = picture.fill(wish);
            assert_eq!(filled.len(), wish.bytes());
            let width = usize::from(wish.width);
            assert_eq!((filled[0], filled[width - 1]), (200, 16), "{wish:?}");
            assert_eq!(filled.last(), Some(&128));
        }
    }
}
