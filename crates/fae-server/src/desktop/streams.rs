//! The desktop's picture, on its way to everyone who watches.

use super::Size;
use super::encoders::Pixels;
use super::encoding::Encoding;
use super::system::{Gpu, Source};
use super::timing::Timing;
use super::viewers::{Group, SLOWEST_SCREEN, Viewers};
use std::error::Error;
use std::time::{Duration, Instant};

struct Stream {
    group: Group,
    encoding: Encoding,
    /// Whether the picture has changed since the encoder last got it.
    changed: bool,
    /// The encoder was busy when there was a picture for it.
    waits: bool,
    /// When the encoder got the last one.
    offered: Option<Instant>,
}

impl Stream {
    /// The CPU encodes all but the main one, so those get no more pictures than usual.
    fn is_early(&self) -> bool {
        let offered = self.offered.filter(|_| self.group != Group::Main);
        // Pictures come at a steady pace, and a little too soon is not one too many.
        offered.is_some_and(|at| at.elapsed() < time_for(SLOWEST_SCREEN) * 3 / 4)
    }
}

pub struct Streams {
    pub gpu: Gpu,
    pub viewers: Viewers,
    pub drawing: Timing,
    /// One for each group. The main one is always there.
    streams: Vec<Stream>,
}

impl Streams {
    pub fn start(mut gpu: Gpu, viewers: Viewers) -> Result<Self, String> {
        let main = start(&mut gpu, &viewers, Group::Main)?;
        Ok(Self {
            gpu,
            viewers,
            drawing: Timing::default(),
            streams: vec![main],
        })
    }

    pub fn resize(&mut self, size: Size) -> Result<(), Box<dyn Error>> {
        self.gpu.resize(size)?;
        self.viewers.set_size(size);
        Ok(())
    }

    /// How long each picture is there at the moment.
    pub fn frame(&self) -> Duration {
        time_for(self.viewers.drawing_rate())
    }

    /// Whether a change is still to be sent because it came too early for someone.
    pub fn has_early(&self) -> bool {
        self.streams.iter().any(|s| s.changed && s.is_early())
    }

    /// Whether a picture is only waiting for its encoder. It would be lost if it had to wait for the
    /// next one.
    pub fn are_waiting(&self) -> bool {
        self.streams.iter().any(|stream| stream.waits)
    }

    pub fn picture_changed(&mut self) {
        for stream in &mut self.streams {
            // Nobody has got the one before, and now it is too late.
            if std::mem::replace(&mut stream.changed, true) {
                self.viewers.have_missed_one(stream.group);
            }
        }
    }

    /// Whether someone can take a picture now. They wake the desktop when that changes.
    pub fn are_wanted(&self) -> bool {
        let mut groups = self.viewers.groups().into_iter();
        self.viewers.is_looked_at()
            || groups.any(|(group, _)| self.viewers.whole_needed(group).is_some())
    }

    /// Sends the desktop's picture to the encoders if it changed and someone can take it.
    pub fn send(&mut self, picture: &Source) -> Result<(), Box<dyn Error>> {
        self.show(picture)?;
        let groups = self.viewers.groups();
        self.streams
            .retain(|stream| groups.iter().any(|(group, _)| *group == stream.group));
        let size = self.viewers.size();
        for (group, mark) in groups {
            let known = self.streams.iter().position(|stream| stream.group == group);
            let place = match known {
                Some(place) => place,
                None => {
                    let new = start(&mut self.gpu, &self.viewers, group)?;
                    self.streams.push(new);
                    self.streams.len() - 1
                }
            };
            let stream = &mut self.streams[place];
            let Some(whole) = self.viewers.whole_needed(group) else {
                continue;
            };
            if (stream.changed && !stream.is_early()) || whole || stream.encoding.is_broken() {
                let (gpu, timing) = (&mut self.gpu, &mut self.drawing);
                let taken = stream.encoding.offer(size, gpu, picture, mark, timing)?;
                stream.changed &= !taken;
                stream.waits = !taken;
                if taken {
                    stream.offered = Some(Instant::now());
                }
            }
        }
        Ok(())
    }
}

impl Streams {
    /// Gives the picture to agents that want to see it.
    fn show(&mut self, picture: &Source) -> Result<(), Box<dyn Error>> {
        let looks = self.viewers.looks();
        if looks.is_empty() {
            return Ok(());
        }
        let size = self.viewers.size();
        let bytes = usize::from(size.width) * usize::from(size.height) * 4;
        let mut pixels = Pixels::InMemory(vec![0; bytes].into());
        self.gpu.picture(picture, None, &mut pixels)?;
        let pixels = pixels.into_memory();
        for look in looks {
            // It may have stopped waiting.
            let _ = look.send((size, pixels.clone()));
        }
        Ok(())
    }
}

fn time_for(rate: u16) -> Duration {
    Duration::from_secs(1) / u32::from(rate)
}

fn start(gpu: &mut Gpu, viewers: &Viewers, group: Group) -> Result<Stream, String> {
    // Each picture has its own limit, so encoders needn't know when there are more of them.
    let rate = SLOWEST_SCREEN;
    let encoding = Encoding::start(viewers.size(), rate, gpu, viewers.clone(), group)?;
    Ok(Stream {
        group,
        encoding,
        changed: true,
        waits: false,
        offered: None,
    })
}
