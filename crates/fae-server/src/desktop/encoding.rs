//! Turns the desktop's frames into video, on a thread of its own.

use super::Size;
use super::timing::Timing;
use super::viewers::Viewers;
use fae_protocol::{Picture as Message, ToClient};
use fae_x264::{Encoder, Picture, Settings};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError, sync_channel};
use std::thread::JoinHandle;
use std::time::Duration;
use yuv::{
    BufferStoreMut, YuvConversionMode, YuvPlanarImageMut, YuvRange, YuvStandardMatrix,
    bgra_to_yuv420,
};

/// How long the desktop has to be still before its picture is sent once more, sharper.
const STILL: Duration = Duration::from_millis(150);

/// The quality of that sharper picture, for connections that carry at least this many
/// kilobits per second. x264 counts from 0, the best, to 51.
const SHARP: [(u32, u8); 3] = [(20_000, 12), (5_000, 17), (0, 21)];

/// Hands frames to the thread that encodes them.
pub struct Encoding {
    /// Buffers that are free. While the encoder works on the only one, there is none.
    free: Receiver<Vec<u8>>,
    /// The buffer that is being filled. It stays here if that fails.
    buffer: Option<Vec<u8>>,
    /// Both are None only while it ends.
    frames: Option<SyncSender<Vec<u8>>>,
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
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        let encoder = Encoder::new(Settings {
            width: size.width,
            height: size.height,
            full_color: false,
            frames_per_second,
            threads: threads.min(8) as u16,
        })
        .ok_or("The video encoder refused this desktop's size")?;

        let (frames, new_frames) = sync_channel(1);
        let (give_back, free) = sync_channel(1);
        let bytes = usize::from(size.width) * usize::from(size.height) * 4;
        give_back
            .send(vec![0; bytes])
            .map_err(|reason| reason.to_string())?;
        let work = Work {
            size,
            encoder,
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

    /// Encodes the frame that `fill` writes, as rows from the top. Each pixel is
    /// blue, green, red and an unused byte. Returns whether it
    /// was taken. It is not while the encoder is still busy with the last one.
    pub fn offer<E>(&mut self, fill: impl FnOnce(&mut [u8]) -> Result<(), E>) -> Result<bool, E> {
        if self.buffer.is_none() {
            self.buffer = match self.free.try_recv() {
                Ok(buffer) => Some(buffer),
                Err(TryRecvError::Empty) => return Ok(false),
                Err(TryRecvError::Disconnected) => panic!("the encoding thread has crashed"),
            };
        }
        if let Some(buffer) = &mut self.buffer {
            fill(buffer)?;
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
        eprintln!("Converting color: {}", self.converting);
        eprintln!("Encoding: {}", self.encoding);
        let average = self.bytes / self.number.max(1) / 1024;
        eprintln!("Average video frame: {average} KB");
    }
}

struct Work {
    size: Size,
    encoder: Encoder,
    viewers: Viewers,
    number: u64,
    converting: Timing,
    encoding: Timing,
    bytes: u64,
}

impl Work {
    fn run(mut self, frames: &Receiver<Vec<u8>>, give_back: &SyncSender<Vec<u8>>) {
        let (width, height) = (self.size.width.into(), self.size.height.into());
        let mut picture =
            YuvPlanarImageMut::alloc(width, height, yuv::YuvChromaSubsampling::Yuv420);
        // Nothing to sharpen until there is a picture.
        let mut is_sharp = true;
        loop {
            let frame = if is_sharp {
                frames.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                frames.recv_timeout(STILL)
            };
            match frame {
                Ok(frame) => {
                    let converted = self.converting.measure(|| {
                        bgra_to_yuv420(
                            &mut picture,
                            &frame,
                            width * 4,
                            YuvRange::Limited,
                            YuvStandardMatrix::Bt709,
                            YuvConversionMode::Balanced,
                        )
                    });
                    converted.expect("the frame has the size of the desktop");
                    self.encode(&picture, false);
                    is_sharp = false;
                    if give_back.send(frame).is_err() {
                        return;
                    }
                    self.viewers.wake();
                }
                Err(RecvTimeoutError::Timeout) => is_sharp = self.encode(&picture, true),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Returns false if nobody could take the picture.
    fn encode(&mut self, picture: &YuvPlanarImageMut<u8>, sharp: bool) -> bool {
        let Some(next) = self.viewers.choose() else {
            return false;
        };
        let (whole, rate) = (next.whole, next.kilobits_per_second);
        let quality = SHARP.iter().find(|(from, _)| rate >= *from);
        let quality = quality.filter(|_| sharp).map(|(_, quality)| *quality);
        let strides = [picture.y_stride, picture.u_stride, picture.v_stride];
        let picture = Picture {
            planes: [&picture.y_plane, &picture.u_plane, &picture.v_plane]
                .map(BufferStoreMut::borrow),
            strides: strides.map(|stride| stride as usize),
        };
        let encoder = &mut self.encoder;
        let encoded = self
            .encoding
            .measure(|| encoder.encode(picture, whole, quality, rate));
        let Some(data) = encoded else {
            eprintln!("The video encoder failed on a frame");
            return false;
        };
        self.number += 1;
        self.bytes += data.len() as u64;
        let message = ToClient::Picture(Message {
            number: self.number,
            whole,
            width: self.size.width,
            height: self.size.height,
            data,
        });
        self.viewers
            .send_picture(self.number, whole, message.to_bytes().into());
        true
    }
}
