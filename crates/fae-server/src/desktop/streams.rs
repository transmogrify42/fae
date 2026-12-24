//! The desktop's picture, on its way to everyone who watches.

use super::Size;
use super::encoding::Encoding;
use super::gpu::{Gpu, Source};
use super::timing::Timing;
use super::viewers::{Group, Viewers};
use std::error::Error;
use std::time::Duration;

pub const FRAMES_PER_SECOND: u32 = 60;
pub const FRAME: Duration = Duration::from_nanos(1_000_000_000 / FRAMES_PER_SECOND as u64);

struct Stream {
    encoding: Encoding,
    /// Whether the picture has changed since the encoder last got it.
    changed: bool,
}

pub struct Streams {
    pub gpu: Gpu,
    pub viewers: Viewers,
    pub drawing: Timing,
    /// For most viewers.
    main: Stream,
    /// For those with a much worse connection, while there are any.
    slow: Option<Stream>,
}

impl Streams {
    pub fn start(mut gpu: Gpu, viewers: Viewers) -> Result<Self, String> {
        let main = start(&mut gpu, &viewers, Group::Main)?;
        Ok(Self {
            gpu,
            viewers,
            drawing: Timing::default(),
            main,
            slow: None,
        })
    }

    pub fn resize(&mut self, size: Size) -> Result<(), Box<dyn Error>> {
        self.gpu
            .resize((size.width.into(), size.height.into()).into())?;
        self.viewers.set_size(size);
        Ok(())
    }

    pub fn picture_changed(&mut self) {
        for stream in self.slow.iter_mut().chain([&mut self.main]) {
            stream.changed = true;
        }
    }

    /// Whether someone can take a picture now. They wake the desktop when that changes.
    pub fn are_wanted(&self) -> bool {
        let groups = [Group::Main, Group::Slow];
        let mut wanted = groups
            .map(|group| self.viewers.whole_needed(group))
            .into_iter();
        wanted.any(|whole| whole.is_some())
    }

    /// Sends the desktop's picture to the encoders if it changed and someone can take it.
    pub fn send(&mut self, picture: &Source) -> Result<(), Box<dyn Error>> {
        if !self.viewers.have_slow() {
            self.slow = None;
        } else if self.slow.is_none() {
            self.slow = Some(start(&mut self.gpu, &self.viewers, Group::Slow)?);
        }
        let size = self.viewers.size();
        let streams = [
            (Group::Main, Some(&mut self.main)),
            (Group::Slow, self.slow.as_mut()),
        ];
        for (group, stream) in streams {
            let Some((stream, whole)) = stream.zip(self.viewers.whole_needed(group)) else {
                continue;
            };
            if stream.changed || whole || stream.encoding.is_broken() {
                let (gpu, timing) = (&mut self.gpu, &mut self.drawing);
                let taken = stream.encoding.offer(size, gpu, picture, timing)?;
                stream.changed &= !taken;
            }
        }
        Ok(())
    }
}

fn start(gpu: &mut Gpu, viewers: &Viewers, group: Group) -> Result<Stream, String> {
    let rate = FRAMES_PER_SECOND as u16;
    let encoding = Encoding::start(viewers.size(), rate, gpu, viewers.clone(), group)?;
    Ok(Stream {
        encoding,
        changed: true,
    })
}
