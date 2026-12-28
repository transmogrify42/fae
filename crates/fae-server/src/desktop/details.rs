//! Decides when the color of each pixel is worth sending. It is a second video, which takes
//! as long as the first, and nobody can see it where something keeps moving.

use super::Size;
use fae_protocol::color::count;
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
    /// `shown` has something older, or the viewers don't have that well enough.
    is_coarse: bool,
    /// The last `show` changed this.
    is_new: bool,
    /// The viewers know that it has changed.
    is_told: bool,
}

impl Block {
    fn is_due(&self) -> bool {
        self.is_coarse && self.changes <= MANY
    }
}

pub struct Details {
    size: Size,
    /// From the top left to the bottom right.
    blocks: Vec<Block>,
    /// The second video's picture.
    pub shown: [Vec<u8>; 3],
    /// Which blocks are coarse, as the message has it.
    pub coarse: Vec<u8>,
    /// `shown` has to be sent again even if it stays the same.
    is_rejected: bool,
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
            is_new: false,
            is_told: false,
        };
        Self {
            size,
            blocks: vec![block; usize::from(across) * usize::from(down)],
            shown: planes,
            coarse: Vec::new(),
            is_rejected: false,
            at_once: AT_ONCE,
            since: now,
        }
    }

    /// Notes which blocks have changed in a new picture.
    pub fn load(&mut self, changed: &[bool], now: Instant) {
        for (block, has_changed) in self.blocks.iter_mut().zip(changed) {
            if now.duration_since(block.changed_at) > STILL {
                block.changes = 0;
            }
            if *has_changed {
                block.changed_at = now;
                block.changes = block.changes.saturating_add(1);
                block.is_coarse = true;
                block.is_told = false;
            }
        }
        self.count();
    }

    /// Whether it is worth it to call `show` now, which must follow then.
    pub fn is_due(&mut self, now: Instant) -> bool {
        let earned = now.duration_since(self.since).as_millis() / PAUSE.as_millis();
        if earned > 0 {
            self.at_once = (self.at_once.saturating_add(earned as u32)).min(AT_ONCE);
            self.since = now;
        }
        let is_due = self.at_once > 0 && self.blocks.iter().any(Block::is_due);
        self.at_once -= u32::from(is_due);
        is_due
    }

    /// Brings `shown` up to date with `all`, apart from what keeps moving. Returns whether
    /// it has to be sent.
    pub fn show(&mut self, all: &[Vec<u8>; 3]) -> bool {
        let mut differs = std::mem::take(&mut self.is_rejected);
        for (plane, line, blocks) in self.lines() {
            let all = all[plane][line.clone()].chunks(SIDE);
            let shown = self.shown[plane][line].chunks_mut(SIDE);
            for ((all, shown), block) in all.zip(shown).zip(&self.blocks[blocks]) {
                if block.is_due() && shown != all {
                    differs = true;
                    shown.copy_from_slice(all);
                }
            }
        }
        for block in &mut self.blocks {
            // Without a new color, being coarse for a picture is how viewers know that this has changed.
            // They would show it later than what is around it otherwise.
            let is_quiet = block.is_due() && !differs && !block.is_told;
            block.is_told |= is_quiet;
            block.is_new = block.is_due() && !is_quiet;
            block.is_coarse &= !block.is_new;
        }
        self.count();
        differs
    }

    /// There wasn't enough room to encode what `show` changed. The viewers could still see
    /// colors from the picture before, so those blocks stay coarse until the next time.
    pub fn reject(&mut self) {
        for block in &mut self.blocks {
            block.is_coarse |= block.is_new;
        }
        self.is_rejected = true;
        self.count();
    }

    /// Nothing moves anymore. Returns whether `show` has to follow.
    pub fn settle(&mut self) -> bool {
        for block in &mut self.blocks {
            block.changes = 0;
            block.is_told = true;
        }
        self.blocks.iter().any(Block::is_due)
    }

    fn count(&mut self) {
        self.coarse = count(self.blocks.iter().map(|block| block.is_coarse));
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
    use super::super::converting::Converted;
    use super::*;

    const SIZE: Size = Size {
        width: 330,
        height: 214,
    };

    /// Colored noise everywhere. That in one place differs for each `number`.
    fn picture(number: u32) -> Vec<u8> {
        let (width, height) = (u32::from(SIZE.width), u32::from(SIZE.height));
        let bytes = (0..width * height * 4).map(|i| {
            let (x, y) = (i / 4 % width, i / 4 / width);
            let moves = x >= 160 && y >= 96;
            let seed = i + if moves { number * 7919 } else { 0 };
            let mixed = seed.wrapping_mul(2_654_435_761);
            ((mixed ^ (mixed >> 15)).wrapping_mul(2_246_822_519) >> 24) as u8
        });
        bytes.collect()
    }

    struct Test {
        details: Details,
        converted: Converted,
        start: Instant,
    }

    impl Test {
        fn new() -> Self {
            Self {
                details: Details::new(SIZE),
                converted: Converted::new(SIZE),
                start: Instant::now(),
            }
        }

        /// Returns whether details were due.
        fn show(&mut self, number: u32, at: u64) -> bool {
            let now = self.start + Duration::from_millis(at);
            self.converted.load(&mut picture(number).into()).unwrap();
            self.details.load(&self.converted.changed, now);
            self.details.is_due(now) && self.details.show(self.converted.details().unwrap())
        }

        /// How many blocks are out of date. All others have to be right.
        fn coarse(&mut self) -> usize {
            let Details { shown, blocks, .. } = &self.details;
            let all = self.converted.details().unwrap();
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
        assert!(test.details.settle());
        assert!(test.details.show(test.converted.details().unwrap()));
        assert_eq!(test.coarse(), 0);
        assert!(!test.details.settle());
    }

    #[test]
    fn what_has_no_room_is_coarse_until_it_was_sent_again() {
        let mut test = Test::new();
        assert!(test.show(1, 600));
        assert!(test.show(2, 1200));
        test.details.reject();
        assert_eq!(test.coarse(), MOVING);
        // Nothing has changed since then.
        assert!(test.show(2, 1250));
        assert_eq!(test.coarse(), 0);
        assert!(!test.show(2, 1300));
    }

    #[test]
    fn viewers_hear_of_what_changes_without_its_color() {
        let mut test = Test::new();
        assert!(test.show(1, 600));
        // As if some blocks had only got brighter.
        let changed: Vec<bool> = (0..21 * 14).map(|block| block < 3).collect();
        let now = test.start + Duration::from_millis(1200);
        test.details.load(&changed, now);
        for left in [3, 0] {
            assert!(test.details.is_due(now));
            assert!(!test.details.show(test.converted.details().unwrap()));
            assert_eq!(test.coarse(), left);
        }
        assert!(!test.details.is_due(now));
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
