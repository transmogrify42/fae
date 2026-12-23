//! Turns the desktop's frames into video, on a thread of its own.

use super::Size;
use super::rate::Budget;
use super::timing::Timing;
use super::viewers::Viewers;
use fae_protocol::{Picture as Message, ToClient};
use fae_x264::{Aim, Encoder, Picture, Settings};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError, sync_channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use yuv::{
    BufferStoreMut, YuvChromaSubsampling, YuvConversionMode, YuvPlanarImageMut, YuvRange,
    YuvStandardMatrix, bgra_to_yuv420,
};

/// How long the desktop has to be still before its picture gets sharper. That happens in
/// strips from the top, which are small enough not to keep a connection busy.
const STILL: Duration = Duration::from_millis(150);

/// The quality it then has. x264 counts from 0, the best, to 51.
const SHARP: u8 = 12;

struct Frame {
    size: Size,
    pixels: Vec<u8>,
}

/// Hands frames to the thread that encodes them.
pub struct Encoding {
    /// Buffers that are free. While the encoder works on the only one, there is none.
    free: Receiver<Frame>,
    /// The buffer that is being filled. It stays here if that fails.
    buffer: Option<Frame>,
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
    pub fn start(size: Size, frames_per_second: u16, viewers: Viewers) -> Result<Self, String> {
        let encoder = Self::encoder(size, frames_per_second)?;

        let (frames, new_frames) = sync_channel(1);
        let (give_back, free) = sync_channel(1);
        let pixels = Vec::new();
        give_back
            .send(Frame { size, pixels })
            .map_err(|reason| reason.to_string())?;
        let work = Work {
            size,
            frames_per_second,
            encoder,
            is_new: true,
            // Nothing to sharpen until there is a picture.
            sharp_rows: size.height,
            bytes_per_row: 0,
            budget: Budget::new(Instant::now()),
            viewers,
            number: 0,
            converting: Timing::default(),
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
            frames: Some(frames),
            thread: Some(thread),
        })
    }

    fn encoder(size: Size, frames_per_second: u16) -> Result<Encoder, String> {
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        let encoder = Encoder::new(Settings {
            width: size.width,
            height: size.height,
            full_color: false,
            frames_per_second,
            threads: threads.min(8) as u16,
        });
        encoder.ok_or_else(|| "The video encoder refused the desktop's size".into())
    }

    /// Encodes the frame that `fill` writes, as rows from the top. Each pixel is blue,
    /// green, red and an unused byte. Returns whether it was taken. It is not while the
    /// encoder is still busy with the last one.
    pub fn offer<E>(
        &mut self,
        size: Size,
        fill: impl FnOnce(&mut [u8]) -> Result<(), E>,
    ) -> Result<bool, E> {
        if self.buffer.is_none() {
            self.buffer = match self.free.try_recv() {
                Ok(buffer) => Some(buffer),
                Err(TryRecvError::Empty) => return Ok(false),
                Err(TryRecvError::Disconnected) => panic!("the encoding thread has crashed"),
            };
        }
        if let Some(buffer) = &mut self.buffer {
            let pixels = usize::from(size.width) * usize::from(size.height);
            buffer.size = size;
            buffer.pixels.resize(pixels * 4, 0);
            fill(&mut buffer.pixels)?;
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

fn new_picture(size: Size) -> YuvPlanarImageMut<'static, u8> {
    let (width, height) = (size.width.into(), size.height.into());
    YuvPlanarImageMut::alloc(width, height, YuvChromaSubsampling::Yuv420)
}

/// Prints what it measured.
impl Drop for Work {
    fn drop(&mut self) {
        eprintln!("Converting color: {}", self.converting);
        eprintln!("Encoding: {}", self.encoding);
        let average = self.bytes / self.number.max(1) / 1024;
        eprintln!("Average video frame: {average} KB");
    }
}

struct Work {
    size: Size,
    frames_per_second: u16,
    encoder: Encoder,
    /// Nobody has a picture from this encoder yet, so its first one is whole.
    is_new: bool,
    /// How many rows from the top are as sharp as they should be.
    sharp_rows: u16,
    /// How much that took for each row of the last strip.
    bytes_per_row: usize,
    budget: Budget,
    viewers: Viewers,
    number: u64,
    converting: Timing,
    encoding: Timing,
    bytes: u64,
}

impl Work {
    fn run(mut self, frames: &Receiver<Frame>, give_back: &SyncSender<Frame>) {
        let mut picture = new_picture(self.size);
        let mut wait = STILL;
        loop {
            let frame = if self.sharp_rows >= self.size.height {
                frames.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                frames.recv_timeout(wait)
            };
            match frame {
                Ok(frame) => {
                    if frame.size != self.size {
                        match Encoding::encoder(frame.size, self.frames_per_second) {
                            Ok(encoder) => self.encoder = encoder,
                            Err(reason) => {
                                eprintln!("{reason}");
                                return;
                            }
                        }
                        self.size = frame.size;
                        self.is_new = true;
                        picture = new_picture(self.size);
                    }
                    let converted = self.converting.measure(|| {
                        bgra_to_yuv420(
                            &mut picture,
                            &frame.pixels,
                            u32::from(self.size.width) * 4,
                            YuvRange::Limited,
                            YuvStandardMatrix::Bt709,
                            YuvConversionMode::Balanced,
                        )
                    });
                    converted.expect("the frame has the size of the desktop");
                    self.show(&picture);
                    wait = STILL;
                    if give_back.send(frame).is_err() {
                        return;
                    }
                    self.viewers.wake();
                }
                Err(RecvTimeoutError::Timeout) => {
                    self.sharpen(&picture);
                    wait = Budget::SAVED;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Sends a new picture, unless nobody can take it.
    fn show(&mut self, picture: &YuvPlanarImageMut<u8>) {
        // Even if nobody gets it now, someone may soon.
        self.sharp_rows = 0;
        self.bytes_per_row = usize::from(self.size.width) / 2;
        let Some(next) = self.viewers.choose() else {
            return;
        };
        let largest = self.budget.next(next.kilobits_per_second, Instant::now());
        self.encode(picture, next.whole || self.is_new, &Aim::Size(largest));
    }

    /// Improves the next strip of the last picture.
    fn sharpen(&mut self, picture: &YuvPlanarImageMut<u8>) {
        let Some(next) = self.viewers.choose() else {
            return;
        };
        if next.whole || self.is_new {
            return self.show(picture);
        }
        let largest = self.budget.next(next.kilobits_per_second, Instant::now());
        // The next strip may be harder to encode than the last one, which can have been
        // empty or sharp already.
        let bytes_per_row = self.bytes_per_row.max(usize::from(self.size.width) / 16);
        let blocks = (largest / bytes_per_row / 16).clamp(1, 1024) as u16;
        let top = self.sharp_rows;
        let bottom = (top + blocks * 16).min(self.size.height);
        let aim = Aim::Rows {
            rows: top..bottom,
            quantizer: SHARP,
        };
        if let Some(bytes) = self.encode(picture, false, &aim) {
            self.bytes_per_row = bytes / usize::from(bottom - top);
            self.sharp_rows = bottom;
        }
    }

    /// Encodes a picture and sends it to those that were chosen. Returns its size.
    fn encode(&mut self, picture: &YuvPlanarImageMut<u8>, whole: bool, aim: &Aim) -> Option<usize> {
        let strides = [picture.y_stride, picture.u_stride, picture.v_stride];
        let picture = Picture {
            planes: [&picture.y_plane, &picture.u_plane, &picture.v_plane]
                .map(BufferStoreMut::borrow),
            strides: strides.map(|stride| stride as usize),
        };
        let encoder = &mut self.encoder;
        let encoded = self
            .encoding
            .measure(|| encoder.encode(picture, whole, aim));
        let Some(data) = encoded else {
            eprintln!("The video encoder failed on a frame");
            return None;
        };
        self.is_new = false;
        self.number += 1;
        self.bytes += data.len() as u64;
        self.budget.spend(data.len());
        let message = ToClient::Picture(Message {
            number: self.number,
            whole,
            width: self.size.width,
            height: self.size.height,
            data,
        });
        self.viewers
            .send_picture(self.number, whole, message.to_bytes().into());
        Some(data.len())
    }
}
