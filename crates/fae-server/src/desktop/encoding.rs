//! Turns the desktop's frames into video, on a thread of its own.

use super::Size;
use super::viewers::Viewers;
use fae_protocol::{Picture as Message, ToClient};
use fae_x264::{Encoder, Picture, Settings};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError, sync_channel};
use std::time::Duration;
use yuv::{
    BufferStoreMut, YuvConversionMode, YuvPlanarImageMut, YuvRange, YuvStandardMatrix,
    rgba_to_yuv420,
};

/// How long the desktop has to be still before its picture is sent once more, sharper.
const STILL: Duration = Duration::from_millis(150);

/// The quality of that sharper picture. x264 counts from 0, the best, to 51.
const SHARP: u8 = 12;

/// The most video to send. Above this, moving pictures get less sharp.
const KILOBITS_PER_SECOND: u32 = 50_000;

/// Hands frames to the thread that encodes them.
pub struct Encoding {
    /// Buffers that are free. While the encoder works on the only one, there is none.
    free: Receiver<Vec<u8>>,
    frames: SyncSender<Vec<u8>>,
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
            kilobits_per_second: KILOBITS_PER_SECOND,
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
        };
        std::thread::Builder::new()
            .name("encoding".into())
            .spawn(move || work.run(&new_frames, &give_back))
            .map_err(|reason| format!("Can't start encoding: {reason}"))?;
        Ok(Self { free, frames })
    }

    /// Encodes the frame that `fill` writes, as RGBA rows from the top. Returns whether it
    /// was taken. It is not while the encoder is still busy with the last one.
    pub fn offer<E>(&self, fill: impl FnOnce(&mut [u8]) -> Result<(), E>) -> Result<bool, E> {
        let mut buffer = match self.free.try_recv() {
            Ok(buffer) => buffer,
            Err(TryRecvError::Empty) => return Ok(false),
            Err(TryRecvError::Disconnected) => panic!("the encoding thread has crashed"),
        };
        fill(&mut buffer)?;
        self.frames
            .send(buffer)
            .expect("the encoding thread waits for frames");
        Ok(true)
    }
}

struct Work {
    size: Size,
    encoder: Encoder,
    viewers: Viewers,
    number: u64,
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
                    let converted = rgba_to_yuv420(
                        &mut picture,
                        &frame,
                        width * 4,
                        YuvRange::Limited,
                        YuvStandardMatrix::Bt709,
                        YuvConversionMode::Balanced,
                    );
                    converted.expect("the frame has the size of the desktop");
                    self.encode(&picture, None);
                    is_sharp = false;
                    if give_back.send(frame).is_err() {
                        return;
                    }
                }
                Err(RecvTimeoutError::Timeout) => is_sharp = self.encode(&picture, Some(SHARP)),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Returns false if nobody could take the picture.
    fn encode(&mut self, picture: &YuvPlanarImageMut<u8>, quality: Option<u8>) -> bool {
        let Some(whole) = self.viewers.whole_needed() else {
            return false;
        };
        let strides = [picture.y_stride, picture.u_stride, picture.v_stride];
        let picture = Picture {
            planes: [&picture.y_plane, &picture.u_plane, &picture.v_plane]
                .map(BufferStoreMut::borrow),
            strides: strides.map(|stride| stride as usize),
        };
        let Some(data) = self.encoder.encode(picture, whole, quality) else {
            eprintln!("The video encoder failed on a frame");
            return false;
        };
        self.number += 1;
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
