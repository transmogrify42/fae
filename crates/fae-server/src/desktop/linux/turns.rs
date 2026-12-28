//! Two programs that share a picture on the GPU have to take turns with it. Some drivers do that by
//! themselves, but NVIDIA's doesn't.

use rustix::time::{ClockId, clock_gettime};
use smithay::reexports::drm;
use std::fs::File;
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::path::Path;
use std::time::Duration;

/// The points in a picture's timeline when the other program has drawn it, and when this one no
/// longer needs it.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Points {
    flags: u32,
    padding: u32,
    drawn: u64,
    free: u64,
}

/// The GPU that knows the timelines.
pub struct Turns(File);

impl AsFd for Turns {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

impl drm::Device for Turns {}
impl drm::control::Device for Turns {}

impl Turns {
    /// None if this GPU's driver has no timelines.
    pub fn open(render_node: &Path) -> Option<Self> {
        let file = File::options().read(true).write(true).open(render_node);
        let turns = Self(file.ok()?);
        let has =
            drm::Device::get_driver_capability(&turns, drm::DriverCapability::TimelineSyncObj);
        has.is_ok_and(|has| has > 0).then_some(turns)
    }

    /// Waits until the other program has drawn the picture.
    pub fn wait(&self, timeline: BorrowedFd, points: Points, at_most: Duration) -> io::Result<()> {
        use drm::control::Device;
        // The kernel wants to know when to give up, not after how long.
        let now = Duration::try_from(clock_gettime(ClockId::Monotonic)).unwrap_or_default();
        let until = i64::try_from((now + at_most).as_nanos()).unwrap_or(i64::MAX);
        let timeline = self.fd_to_syncobj(timeline, false)?;
        let result =
            self.syncobj_timeline_wait(&[timeline], &[points.drawn], until, true, true, false);
        self.destroy_syncobj(timeline)?;
        result.map(|_| ())
    }

    /// Tells the other program that it may draw over the picture.
    pub fn pass_on(&self, timeline: BorrowedFd, points: Points) -> io::Result<()> {
        use drm::control::Device;
        let timeline = self.fd_to_syncobj(timeline, false)?;
        let result = self.syncobj_timeline_signal(&[timeline], &[points.free]);
        self.destroy_syncobj(timeline)?;
        result
    }
}
