//! Decides when the color of each pixel is worth sending. It is a second video, which takes
//! as long as the first, and nobody can see it where something keeps moving.

use super::Size;
use fae_protocol::color::{Channel, count, split};
use std::ops::Range;
use std::time::{Duration, Instant};

/// Something that has changed this often in a row keeps moving. A row ends when it is still
/// for `STILL`, or everything is.
const MANY: u8 = 6;
const STILL: Duration = Duration::from_millis(500);

/// So often details can be sent at once, which keeps typing and clicks sharp. After that,
/// there has to be `PAUSE` in between.
const AT_ONCE: u32 = 6;
const PAUSE: Duration = Duration::from_millis(250);

/// Half the width and height of a block, in pixels. That is how large its details are in
/// each part of the second video.
const SIDE: usize = 8;

#[derive(Debug, Clone, Copy)]
struct Block {
    changed_at: Instant,
    /// How often in a row.
    changes: u8,
    /// `shown` has something older.
    is_coarse: bool,
}

pub struct Details {
    size: Size,
    /// From the top left to the bottom right.
    blocks: Vec<Block>,
    /// Those of the newest picture, and those of the one before.
    all: [Vec<u8>; 3],
    last: [Vec<u8>; 3],
    /// The second video's picture.
    pub shown: [Vec<u8>; 3],
    /// Which blocks are coarse, as the message has it.
    pub coarse: Vec<u8>,
    /// How often they can be sent at once from `since` on.
    at_once: u32,
    since: Instant,
}

impl Details {
    pub fn new(size: Size) -> Self {
        let pixels = usize::from(size.width) * usize::from(size.height);
        let planes = [pixels, pixels / 4, pixels / 4].map(|size| vec![128; size]);
        let (across, down) = (size.width.div_ceil(16), size.height.div_ceil(16));
        let now = Instant::now();
        let block = Block {
            changed_at: now,
            changes: 0,
            is_coarse: false,
        };
        Self {
            size,
            blocks: vec![block; usize::from(across) * usize::from(down)],
            all: planes.clone(),
            last: planes.clone(),
            shown: planes,
            coarse: Vec::new(),
            at_once: AT_ONCE,
            since: now,
        }
    }

    /// Splits the full U and V of the next picture.
    pub fn load(&mut self, full: [&[u8]; 2], averages: [&mut [u8]; 2], now: Instant) {
        std::mem::swap(&mut self.all, &mut self.last);
        let width = usize::from(self.size.width);
        let channels = [Channel::Blue, Channel::Red].into_iter();
        for ((channel, full), average) in channels.zip(full).zip(averages) {
            split(channel, full, width, average, &mut self.all);
        }
        let changed = self.changed();
        for (block, has_changed) in self.blocks.iter_mut().zip(changed) {
            if now.duration_since(block.changed_at) > STILL {
                block.changes = 0;
            }
            if has_changed {
                block.changed_at = now;
                block.changes = block.changes.saturating_add(1);
                block.is_coarse = true;
            }
        }
        self.count();
    }

    /// Brings `shown` up to date, apart from what keeps moving. Returns false if that isn't
    /// worth it now.
    pub fn show(&mut self, now: Instant) -> bool {
        let earned = now.duration_since(self.since).as_millis() / PAUSE.as_millis();
        if earned > 0 {
            self.at_once = (self.at_once.saturating_add(earned as u32)).min(AT_ONCE);
            self.since = now;
        }
        let is_due = |block: &Block| block.is_coarse && block.changes <= MANY;
        if self.at_once == 0 || !self.blocks.iter().any(is_due) {
            return false;
        }
        self.at_once -= 1;
        self.update(is_due);
        true
    }

    /// Brings all of `shown` up to date, because nothing moves anymore or someone has
    /// nothing yet. Returns false if it was already.
    pub fn show_all(&mut self) -> bool {
        let any = self.blocks.iter().any(|block| block.is_coarse);
        self.update(|block| block.is_coarse);
        for block in &mut self.blocks {
            block.changes = 0;
        }
        any
    }

    fn update(&mut self, is_due: impl Fn(&Block) -> bool) {
        for (plane, line, blocks) in self.lines() {
            let all = self.all[plane][line.clone()].chunks(SIDE);
            let shown = self.shown[plane][line].chunks_mut(SIDE);
            for ((all, shown), block) in all.zip(shown).zip(&self.blocks[blocks]) {
                if is_due(block) {
                    shown.copy_from_slice(all);
                }
            }
        }
        for block in &mut self.blocks {
            block.is_coarse &= !is_due(block);
        }
        self.count();
    }

    fn count(&mut self) {
        self.coarse = count(self.blocks.iter().map(|block| block.is_coarse));
    }

    /// Which blocks differ between the last two pictures.
    fn changed(&self) -> Vec<bool> {
        let mut changed = vec![false; self.blocks.len()];
        for (plane, line, blocks) in self.lines() {
            let all = &self.all[plane][line.clone()];
            let last = &self.last[plane][line];
            if all == last {
                continue;
            }
            let changed = &mut changed[blocks];
            let (all, all_end) = all.as_chunks::<SIDE>();
            let (last, last_end) = last.as_chunks::<SIDE>();
            for ((all, last), changed) in all.iter().zip(last).zip(&mut *changed) {
                *changed |= all != last;
            }
            if all_end != last_end {
                changed[all.len()] = true;
            }
        }
        changed
    }

    /// All lines of details that belong to one row of blocks: their plane, which bytes they
    /// are there, and which blocks these are.
    fn lines(&self) -> impl Iterator<Item = (usize, Range<usize>, Range<usize>)> + use<> {
        let half = usize::from(self.size.width) / 2;
        let rows = usize::from(self.size.height) / 2;
        let blocks = half.div_ceil(SIDE);
        // Plane, first byte and stride.
        let places = [
            (0, 0, half * 2),
            (0, half, half * 2),
            (0, half * 2 * rows, half * 2),
            (0, half * 2 * rows + half, half * 2),
            (1, 0, half),
            (2, 0, half),
        ];
        places.into_iter().flat_map(move |(plane, first, stride)| {
            (0..rows).map(move |y| {
                let start = first + y * stride;
                let block = y / SIDE * blocks;
                (plane, start..start + half, block..block + blocks)
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = Size {
        width: 330,
        height: 214,
    };

    /// Colored noise everywhere. That in one place differs for each `number`.
    fn picture(number: u32) -> Vec<u8> {
        let (width, height) = (u32::from(SIZE.width), u32::from(SIZE.height));
        let pixels = (0..width * height).map(|i| {
            let moves = i % width >= 160 && i / width >= 96;
            let seed = i + if moves { number * 7919 } else { 0 };
            let mixed = seed.wrapping_mul(2_654_435_761);
            ((mixed ^ (mixed >> 15)).wrapping_mul(2_246_822_519) >> 24) as u8
        });
        pixels.collect()
    }

    struct Test {
        details: Details,
        start: Instant,
        averages: [Vec<u8>; 2],
    }

    impl Test {
        fn new() -> Self {
            let average = vec![0; usize::from(SIZE.width) * usize::from(SIZE.height) / 4];
            Self {
                details: Details::new(SIZE),
                start: Instant::now(),
                averages: [average.clone(), average],
            }
        }

        /// Returns whether details were due.
        fn show(&mut self, number: u32, at: u64) -> bool {
            let full = picture(number);
            let now = self.start + Duration::from_millis(at);
            let averages = self.averages.each_mut().map(Vec::as_mut_slice);
            self.details.load([&full, &full], averages, now);
            self.details.show(now)
        }

        /// How many blocks are out of date. All others have to be right.
        fn coarse(&self) -> usize {
            let Details {
                all, shown, blocks, ..
            } = &self.details;
            for (plane, line, range) in self.details.lines() {
                let all = all[plane][line.clone()].chunks(SIDE);
                let shown = shown[plane][line].chunks(SIDE);
                for ((all, shown), block) in all.zip(shown).zip(&blocks[range]) {
                    assert!(block.is_coarse || all == shown);
                }
            }
            blocks.iter().filter(|block| block.is_coarse).count()
        }
    }

    /// Of the 21 by 14 blocks, those that move in `picture`.
    const MOVING: usize = 11 * 8;

    #[test]
    fn what_keeps_moving_is_coarse_until_it_stops() {
        let mut test = Test::new();
        // 60 pictures per second. The first ones are complete.
        for frame in 0..6 {
            assert!(test.show(frame, 1000 + u64::from(frame) * 16));
            assert_eq!(test.coarse(), 0, "{frame}");
        }
        for frame in 6..60 {
            assert!(!test.show(frame, 1000 + u64::from(frame) * 16), "{frame}");
            assert_eq!(test.coarse(), MOVING, "{frame}");
        }
        // It stops while something else goes on.
        assert!(!test.show(59, 2300));
        assert!(test.show(59, 2500));
        assert_eq!(test.coarse(), 0);

        // It moves again, and then everything stops.
        for frame in 60..90 {
            test.show(frame, 1600 + u64::from(frame) * 16);
        }
        assert_eq!(test.coarse(), MOVING);
        assert!(test.details.show_all());
        assert_eq!(test.coarse(), 0);
        assert!(!test.details.show_all());
    }

    #[test]
    fn what_changes_now_and_then_is_never_coarse() {
        let mut test = Test::new();
        for number in 0..20 {
            assert!(test.show(number, u64::from(number) * 600));
            assert_eq!(test.coarse(), 0);
        }
    }
}
