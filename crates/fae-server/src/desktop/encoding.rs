//! Turns the desktop's frames into video, on a thread of its own.

use super::Size;
use super::encoders::{Connection, Encoder, Pixels, Video};
use super::mark::{Mark, Watermark};
use super::noting::{APART, Still};
use super::rate::{Budget, PLENTY};
use super::system::{Gpu, Source};
use super::timing::Timing;
use super::viewers::{Group, Viewers};
use fae_protocol::{Format, Picture};
use std::error::Error;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How long the desktop has to be still before its picture gets sharper. That happens in
/// strips from the top, which are small enough not to keep a connection busy.
const STILL: Duration = Duration::from_millis(150);

/// The quality it then has, from 0 (best) to 51.
const SHARP: u8 = 12;

/// A picture of something that moves gets as much data as if there were so many per second. Then there is
/// room for more than that.
const FEWEST: usize = 30;

struct Frame {
    size: Size,
    pixels: Pixels,
    /// Whose name is over the picture.
    mark: Option<Watermark>,
    /// The encoder for this and the next frames, if the last one doesn't fit anymore.
    encoder: Option<Encoder>,
}

impl Frame {
    fn new(
        size: Size,
        frames_per_second: u16,
        gpu: &mut Gpu,
        group: Group,
    ) -> Result<Self, String> {
        let (pixels, encoder) = match group {
            Group::Main => gpu.encoder(frames_per_second)?,
            Group::Slow(Format::Av1) | Group::Own(_, Format::Av1) => {
                log!("A slow connection gets AV1");
                Encoder::small(size, frames_per_second)?
            }
            // A GPU can encode only a few videos at once, so those are left to the others.
            Group::Slow(Format::H264) | Group::Own(_, Format::H264) => {
                let connection = match group {
                    Group::Slow(_) => Connection::Slow,
                    _ => Connection::Usual,
                };
                gpu.encoder_on_cpu(frames_per_second, connection)?
            }
        };
        Ok(Self {
            size,
            pixels,
            mark: None,
            encoder: Some(encoder),
        })
    }
}

/// Why the encoder has failed. None once there is another one.
#[derive(Clone, Default)]
struct Problem(Arc<Mutex<Option<String>>>);

impl Problem {
    fn get(&self) -> MutexGuard<'_, Option<String>> {
        self.0.lock().expect("nothing panics while it holds this")
    }
}

/// Hands frames to the thread that encodes them.
pub struct Encoding {
    /// Buffers that are free. While the encoder works on the only one, there is none.
    free: Receiver<Frame>,
    /// The buffer that is being filled. It stays here if that fails.
    buffer: Option<Frame>,
    frames_per_second: u16,
    group: Group,
    mark: Option<Arc<Mark>>,
    problem: Problem,
    /// Both are None only while it ends.
    frames: Option<SyncSender<Frame>>,
    thread: Option<JoinHandle<()>>,
}

/// Waits for the thread, so that it can print what it measured.
impl Drop for Encoding {
    fn drop(&mut self) {
        drop(self.frames.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Encoding {
    /// `size` is what the GPU draws.
    pub fn start(
        size: Size,
        frames_per_second: u16,
        gpu: &mut Gpu,
        viewers: Viewers,
        group: Group,
    ) -> Result<Self, String> {
        let (frames, new_frames) = sync_channel(1);
        let (give_back, free) = sync_channel(1);
        give_back
            .send(Frame::new(size, frames_per_second, gpu, group)?)
            .map_err(|reason| reason.to_string())?;
        let problem = Problem::default();
        let work = Work {
            problem: problem.clone(),
            size,
            mark: None,
            encoder: None,
            is_new: true,
            is_shown: false,
            shown: None,
            // Nothing to sharpen until there is a picture.
            sharp_rows: 0,
            strip: 0,
            rows: 0,
            is_finished: true,
            is_read: true,
            offered: Instant::now(),
            bytes_per_row: 0,
            budget: Budget::new(Instant::now()),
            viewers,
            group,
            pictures: 0,
            loading: Timing::default(),
            encoding: Timing::default(),
            effort: Effort::default(),
            bytes: 0,
        };
        let thread = std::thread::Builder::new()
            .name("encoding".into())
            .spawn(move || work.run(&new_frames, &give_back))
            .map_err(|reason| format!("Can't start encoding: {reason}"))?;
        Ok(Self {
            free,
            buffer: None,
            frames_per_second,
            group,
            mark: None,
            problem,
            frames: Some(frames),
            thread: Some(thread),
        })
    }

    /// If so, the picture has to be offered again, even if it hasn't changed.
    pub fn is_broken(&self) -> bool {
        self.problem.get().is_some()
    }

    /// Encodes this picture, with this watermark. Returns whether it was taken. It is not while
    /// the encoder is still busy with the last one.
    pub fn offer(
        &mut self,
        size: Size,
        gpu: &mut Gpu,
        picture: &Source,
        mark: Option<Watermark>,
        drawing: &mut Timing,
    ) -> Result<bool, Box<dyn Error>> {
        if self.buffer.is_none() {
            self.buffer = match self.free.try_recv() {
                Ok(buffer) => Some(buffer),
                Err(TryRecvError::Empty) => return Ok(false),
                Err(TryRecvError::Disconnected) => panic!("the encoding thread has crashed"),
            };
        }
        let problem = self.problem.get().clone();
        if let Some(buffer) = &mut self.buffer {
            let is_broken = problem.is_some();
            if let Some(reason) = problem.filter(|_| self.group == Group::Main) {
                gpu.give_up_encoding(reason);
            }
            if buffer.size != size || is_broken {
                *buffer = Frame::new(size, self.frames_per_second, gpu, self.group)?;
                *self.problem.get() = None;
            }
            self.mark = mark
                .as_ref()
                .map(|kind| Mark::renew(self.mark.take(), kind, size));
            buffer.mark = mark;
            let mark = self.mark.as_ref();
            let drawn = drawing.measure(|| gpu.picture(picture, mark, &mut buffer.pixels));
            if let Err(reason) = &drawn {
                *self.problem.get() = Some(reason.to_string());
            }
            drawn?;
        }
        let frames = self.frames.as_ref().expect("it has not ended");
        if let Some(buffer) = self.buffer.take() {
            frames
                .send(buffer)
                .expect("the encoding thread waits for frames");
        }
        Ok(true)
    }
}

/// Prints what it measured.
impl Drop for Work {
    fn drop(&mut self) {
        log!("Loading pictures: {}", self.loading);
        log!("Encoding: {}", self.encoding);
        let average = self.bytes / self.pictures.max(1) / 1024;
        let total = self.bytes / 1024;
        log!("Average video frame: {average} KB, all of them: {total} KB");
    }
}

struct Work {
    problem: Problem,
    size: Size,
    /// What is over the last picture.
    mark: Option<Watermark>,
    /// None until the first frame.
    encoder: Option<Encoder>,
    /// Nobody has a picture from this encoder yet, so its first one is whole.
    is_new: bool,
    /// Somebody has got the last picture.
    is_shown: bool,
    /// When something new was encoded.
    shown: Option<Instant>,
    /// How many of the encoder's rows are as sharp as they should be.
    sharp_rows: u32,
    /// The height of the last strip, in blocks. Zero before the first one.
    strip: u32,
    /// How many there are.
    rows: u32,
    /// Nothing about the picture can be improved until the next one.
    is_finished: bool,
    /// Whoever reads the text for recordings has the last picture.
    is_read: bool,
    /// When they were asked for the last time whether they want one.
    offered: Instant,
    /// How much that took for each row of the last strip.
    bytes_per_row: usize,
    budget: Budget,
    viewers: Viewers,
    group: Group,
    pictures: u64,
    loading: Timing,
    encoding: Timing,
    effort: Effort,
    bytes: u64,
}

/// How long encoding takes lately.
#[derive(Default)]
struct Effort {
    pictures: u32,
    seconds: f64,
}

impl Effort {
    /// With more than this for a picture, 20 of them don't fit into a second.
    const MOST: f64 = 0.05;
    /// So many pictures count, roughly. The first one is a whole one, which takes longer.
    const LATELY: u32 = 30;

    fn add(&mut self, took: Duration) {
        self.pictures = (self.pictures + 1).min(Self::LATELY);
        self.seconds += (took.as_secs_f64() - self.seconds) / f64::from(self.pictures);
    }

    fn is_too_much(&self) -> bool {
        self.pictures == Self::LATELY && self.seconds > Self::MOST
    }
}

impl Work {
    fn run(mut self, frames: &Receiver<Frame>, give_back: &SyncSender<Frame>) {
        let mut wait = STILL;
        loop {
            self.offer_to_read();
            let is_done = self.is_finished && (self.is_read || self.viewers.stills().is_none());
            let frame = if is_done {
                frames.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                frames.recv_timeout(wait)
            };
            match frame {
                Ok(mut frame) => {
                    self.mark = frame.mark.take();
                    if let Some(encoder) = frame.encoder.take() {
                        self.encoder = Some(encoder);
                        self.size = frame.size;
                        self.is_new = true;
                        if self.group == Group::Main {
                            let is_on_gpu = matches!(frame.pixels, Pixels::OnGpu(_));
                            self.viewers.encodes_on_gpu(is_on_gpu);
                        }
                    }
                    if let Some(encoder) = &mut self.encoder {
                        let loaded = self
                            .loading
                            .measure(|| encoder.load(&mut frame.pixels, Instant::now()));
                        match loaded {
                            Ok(()) => {
                                self.is_read = false;
                                self.show();
                            }
                            Err(reason) => self.give_up(&reason),
                        }
                    }
                    wait = STILL;
                    if give_back.send(frame).is_err() {
                        return;
                    }
                    self.viewers.wake();
                }
                Err(RecvTimeoutError::Timeout) if self.is_finished => {
                    wait = APART;
                }
                Err(RecvTimeoutError::Timeout) => {
                    let encoder = self.encoder.as_mut();
                    if encoder.is_some_and(|encoder| encoder.settle()) {
                        self.show();
                    } else {
                        self.sharpen();
                    }
                    wait = Budget::SAVED;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Now and then, whoever reads the text gets the picture.
    fn offer_to_read(&mut self) {
        let is_soon = self.offered.elapsed() < APART;
        if self.is_read || is_soon || self.group != Group::Main || self.mark.is_some() {
            return;
        }
        let Some((reader, encoder)) = self.viewers.stills().zip(self.encoder.as_mut()) else {
            return;
        };
        self.offered = Instant::now();
        // An error comes again as soon as the picture is needed for the video.
        if let Ok(pixels) = encoder.pixels() {
            let still = Still {
                at: self.offered,
                size: self.size,
                pixels: pixels.to_vec(),
            };
            // If they are still busy, they get the next one.
            self.is_read = reader.try_send(still).is_ok();
        }
    }

    /// Sends a new picture, unless nobody can take it.
    fn show(&mut self) {
        let before = (self.is_finished, self.sharp_rows, self.bytes_per_row);
        // Even if nobody gets it now, someone may soon.
        self.is_finished = false;
        self.is_shown = false;
        (self.sharp_rows, self.strip) = (0, 0);
        self.bytes_per_row = usize::from(self.size.width) / 2;
        let Some(next) = self.viewers.choose(self.group, self.mark.as_ref()) else {
            return;
        };
        let now = Instant::now();
        let rate = next.kilobits_per_second;
        // Pictures only get so small. More of them than the connection carries would wait on their way. AV1 needs
        // little for text that has moved a little, but as much as for a new page after a gap.
        let is_av1 = (self.encoder.as_ref()).is_some_and(|encoder| encoder.format() == Format::Av1);
        let can_wait = !next.whole && !self.is_new && !is_av1;
        if can_wait && self.budget.is_overdrawn(rate, now) {
            return;
        }
        let mut largest = self.budget.next(rate, now);
        // While something moves on a slow connection, a few large pictures would hold up those after them.
        if rate < PLENTY && self.shown.is_some_and(|shown| now - shown < STILL) {
            largest = largest.min(rate as usize * 125 / FEWEST);
        }
        if let Some(room) = next.room {
            // Half of what it carries in the time of a picture, so that it catches up.
            largest = largest.min(room.max(rate as usize * 125 / 120));
        }
        self.shown = Some(now);
        match (self.encoder.as_mut()).map(|encoder| encoder.suit(next.kilobits_per_second)) {
            Some(Ok(is_new)) => self.is_new |= is_new,
            Some(Err(reason)) => return self.give_up(&reason),
            None => {}
        }
        let whole = next.whole || self.is_new;
        self.send(whole, |encoder| {
            encoder.show(whole, largest, next.only_data, now).map(Some)
        });
        self.is_shown = true;
        let Some(encoder) = &self.encoder else {
            return;
        };
        self.rows = encoder.rows();
        if encoder.was_small() {
            (self.is_finished, self.sharp_rows, self.bytes_per_row) = before;
        }
    }

    /// Improves the next strip of the last picture, first in the video, and then with the
    /// original pixels.
    fn sharpen(&mut self) {
        let Some(next) = self.viewers.choose(self.group, self.mark.as_ref()) else {
            return;
        };
        // What nobody has seen yet comes in a quality that suits the connection first.
        if next.whole || self.is_new || !self.is_shown {
            return self.show();
        }
        let now = Instant::now();
        if self.budget.is_spent(next.kilobits_per_second, now) {
            return;
        }
        if self.sharp_rows >= self.rows {
            let largest = self.budget.next(next.for_still, now);
            let finished = self.send(false, |encoder| encoder.finish(largest));
            self.is_finished = finished.is_none();
            return;
        }
        let largest = self.budget.next(next.kilobits_per_second, now);
        // The next strip may be harder to encode than the last one, which can have been
        // empty or sharp already.
        let bytes_per_row = self.bytes_per_row.max(usize::from(self.size.width) / 16);
        let mut blocks = (largest / bytes_per_row / 16).clamp(1, 1024) as u32;
        // Text can follow after empty rows, which take next to nothing.
        if self.strip > 0 {
            blocks = blocks.min(self.strip * 2);
        }
        self.strip = blocks;
        let top = self.sharp_rows;
        let bottom = (top + blocks * 16).min(self.rows);
        let improved = self.send(false, |encoder| {
            encoder.improve(top..bottom, SHARP).map(Some)
        });
        if let Some(bytes) = improved {
            self.bytes_per_row = bytes / (bottom - top) as usize;
            self.sharp_rows = bottom;
        }
    }

    /// Asks for another encoder.
    fn give_up(&mut self, reason: &str) {
        log!("The video encoder failed: {reason}");
        self.encoder = None;
        self.is_finished = true;
        *self.problem.get() = Some(reason.into());
        // If the next one fails too, this must not keep the computer busy.
        std::thread::sleep(Duration::from_millis(100));
        self.viewers.wake();
    }

    /// Sends the frame that `encode` makes to those that were chosen. Returns its size, or
    /// None if there is none.
    fn send(
        &mut self,
        whole: bool,
        encode: impl FnOnce(&mut Encoder) -> Result<Option<Video<'_>>, String>,
    ) -> Option<usize> {
        let encoder = self.encoder.as_mut()?;
        let format = encoder.format();
        let start = Instant::now();
        let encoded = self.encoding.measure(|| encode(encoder));
        self.effort.add(start.elapsed());
        let video = match encoded {
            Ok(video) => video?,
            Err(reason) => {
                self.give_up(&reason);
                return None;
            }
        };
        let bytes = video.bytes();
        self.is_new = false;
        self.pictures += 1;
        self.bytes += bytes as u64;
        self.budget.spend(bytes);
        let picture = Picture {
            number: self.viewers.next_number(),
            whole,
            width: self.size.width,
            height: self.size.height,
            format,
            data: video.data,
            color: video.color,
            coarse: video.coarse,
            strips: video.strips,
            exact: video.exact,
        };
        self.viewers
            .send_picture(self.group, self.mark.as_ref(), &picture);
        if format == Format::Av1 && self.effort.is_too_much() {
            self.viewers.give_up_av1();
        }
        Some(bytes)
    }
}
