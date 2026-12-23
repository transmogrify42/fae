//! Turns the desktop's frames into video, on a thread of its own.

use super::Size;
use super::encoders::{Encoder, Pixels, Video};
use super::gpu::Gpu;
use super::rate::Budget;
use super::timing::Timing;
use super::viewers::Viewers;
use fae_protocol::Picture;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use std::error::Error;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError, sync_channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How long the desktop has to be still before its picture gets sharper. That happens in
/// strips from the top, which are small enough not to keep a connection busy.
const STILL: Duration = Duration::from_millis(150);

/// The quality it then has, from 0 (best) to 51.
const SHARP: u8 = 12;

struct Frame {
    size: Size,
    pixels: Pixels,
    /// The encoder for this and the next frames, if the last one doesn't fit anymore.
    encoder: Option<Box<dyn Encoder>>,
}

impl Frame {
    fn new(size: Size, frames_per_second: u16, gpu: &mut Gpu) -> Result<Self, String> {
        let (pixels, encoder) = gpu.encoder(frames_per_second)?;
        Ok(Self {
            size,
            pixels,
            encoder: Some(encoder),
        })
    }
}

/// Hands frames to the thread that encodes them.
pub struct Encoding {
    /// Buffers that are free. While the encoder works on the only one, there is none.
    free: Receiver<Frame>,
    /// The buffer that is being filled. It stays here if that fails.
    buffer: Option<Frame>,
    frames_per_second: u16,
    /// The encoder has failed, and needs another one in its place.
    is_broken: Arc<AtomicBool>,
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
    ) -> Result<Self, String> {
        let (frames, new_frames) = sync_channel(1);
        let (give_back, free) = sync_channel(1);
        give_back
            .send(Frame::new(size, frames_per_second, gpu)?)
            .map_err(|reason| reason.to_string())?;
        let is_broken = Arc::new(AtomicBool::new(false));
        let work = Work {
            is_broken: Arc::clone(&is_broken),
            size,
            encoder: None,
            is_new: true,
            // Nothing to sharpen until there is a picture.
            sharp_rows: 0,
            rows: 0,
            is_finished: true,
            bytes_per_row: 0,
            budget: Budget::new(Instant::now()),
            viewers,
            number: 0,
            loading: Timing::default(),
            encoding: Timing::default(),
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
            is_broken,
            frames: Some(frames),
            thread: Some(thread),
        })
    }

    /// If so, the picture has to be offered again, even if it hasn't changed.
    pub fn is_broken(&self) -> bool {
        self.is_broken.load(Relaxed)
    }

    /// Encodes a picture of these windows. Returns whether it was taken. It is not while
    /// the encoder is still busy with the last one.
    pub fn offer(
        &mut self,
        size: Size,
        gpu: &mut Gpu,
        windows: &[WlSurface],
        drawing: &mut Timing,
    ) -> Result<bool, Box<dyn Error>> {
        if self.buffer.is_none() {
            self.buffer = match self.free.try_recv() {
                Ok(buffer) => Some(buffer),
                Err(TryRecvError::Empty) => return Ok(false),
                Err(TryRecvError::Disconnected) => panic!("the encoding thread has crashed"),
            };
        }
        let is_broken = self.is_broken();
        if let Some(buffer) = &mut self.buffer {
            if is_broken {
                gpu.give_up_encoding();
            }
            if buffer.size != size || is_broken {
                *buffer = Frame::new(size, self.frames_per_second, gpu)?;
                self.is_broken.store(false, Relaxed);
            }
            let drawn = drawing.measure(|| gpu.picture(windows, &mut buffer.pixels));
            if drawn.is_err() {
                self.is_broken.store(true, Relaxed);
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
        let average = self.bytes / self.number.max(1) / 1024;
        let total = self.bytes / 1024;
        log!("Average video frame: {average} KB, all of them: {total} KB");
    }
}

struct Work {
    is_broken: Arc<AtomicBool>,
    size: Size,
    /// None until the first frame.
    encoder: Option<Box<dyn Encoder>>,
    /// Nobody has a picture from this encoder yet, so its first one is whole.
    is_new: bool,
    /// How many of the encoder's rows are as sharp as they should be.
    sharp_rows: u32,
    /// How many there are.
    rows: u32,
    /// Nothing about the picture can be improved until the next one.
    is_finished: bool,
    /// How much that took for each row of the last strip.
    bytes_per_row: usize,
    budget: Budget,
    viewers: Viewers,
    number: u64,
    loading: Timing,
    encoding: Timing,
    bytes: u64,
}

impl Work {
    fn run(mut self, frames: &Receiver<Frame>, give_back: &SyncSender<Frame>) {
        let mut wait = STILL;
        loop {
            let frame = if self.is_finished {
                frames.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                frames.recv_timeout(wait)
            };
            match frame {
                Ok(mut frame) => {
                    if let Some(encoder) = frame.encoder.take() {
                        self.encoder = Some(encoder);
                        self.size = frame.size;
                        self.is_new = true;
                    }
                    if let Some(encoder) = &mut self.encoder {
                        let loaded = self.loading.measure(|| encoder.load(&frame.pixels));
                        match loaded {
                            Ok(()) => self.show(),
                            Err(reason) => self.give_up(&reason),
                        }
                    }
                    wait = STILL;
                    if give_back.send(frame).is_err() {
                        return;
                    }
                    self.viewers.wake();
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

    /// Sends a new picture, unless nobody can take it.
    fn show(&mut self) {
        // Even if nobody gets it now, someone may soon.
        self.is_finished = false;
        self.sharp_rows = 0;
        self.bytes_per_row = usize::from(self.size.width) / 2;
        let Some(next) = self.viewers.choose() else {
            return;
        };
        let largest = self.budget.next(next.kilobits_per_second, Instant::now());
        let whole = next.whole || self.is_new;
        self.send(whole, |encoder| {
            encoder.show(whole, largest, next.only_data).map(Some)
        });
        let rows = self.encoder.as_ref().map_or(0, |encoder| encoder.rows());
        let picture = u32::from(self.size.height).next_multiple_of(16);
        self.rows = if next.only_data {
            rows.min(picture)
        } else {
            rows
        };
    }

    /// Improves the next strip of the last picture, first in the video, and then with the
    /// original pixels.
    fn sharpen(&mut self) {
        let Some(next) = self.viewers.choose() else {
            return;
        };
        if next.whole || self.is_new {
            return self.show();
        }
        let largest = self.budget.next(next.kilobits_per_second, Instant::now());
        if self.sharp_rows >= self.rows && next.only_data {
            self.is_finished = true;
            return;
        }
        if self.sharp_rows >= self.rows {
            let finished = self.send(false, |encoder| encoder.finish(largest));
            self.is_finished = finished.is_none();
            return;
        }
        // The next strip may be harder to encode than the last one, which can have been
        // empty or sharp already.
        let bytes_per_row = self.bytes_per_row.max(usize::from(self.size.width) / 16);
        let blocks = (largest / bytes_per_row / 16).clamp(1, 1024) as u32;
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
        self.is_broken.store(true, Relaxed);
        // If the next one fails too, this must not keep the computer busy.
        std::thread::sleep(Duration::from_millis(100));
        self.viewers.wake();
    }

    /// Sends the frame that `encode` makes to those that were chosen. Returns its size, or
    /// None if there is none.
    fn send(
        &mut self,
        whole: bool,
        encode: impl FnOnce(&mut dyn Encoder) -> Result<Option<Video<'_>>, String>,
    ) -> Option<usize> {
        let encoder = self.encoder.as_mut()?;
        let video = match self.encoding.measure(|| encode(encoder.as_mut())) {
            Ok(video) => video?,
            Err(reason) => {
                self.give_up(&reason);
                return None;
            }
        };
        let bytes = video.bytes();
        self.is_new = false;
        self.number += 1;
        self.bytes += bytes as u64;
        self.budget.spend(bytes);
        let picture = Picture {
            number: self.number,
            whole,
            width: self.size.width,
            height: self.size.height,
            data: video.data,
            color: video.color,
            coarse: video.coarse,
            strips: video.strips,
            exact: video.exact,
        };
        self.viewers.send_picture(&picture);
        Some(bytes)
    }
}
