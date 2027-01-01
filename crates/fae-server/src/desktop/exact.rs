//! Sends the original pixels of what is still, because video is never quite like them.

use super::Size;
use super::converting::SIDE;
use fae_protocol::Strip;
use fae_protocol::color::count;
use fae_strips::Packer;
use std::time::{Duration, Instant};

/// A new picture has to wait while strips are made, so make no more after this.
const LONG: Duration = Duration::from_millis(8);

/// A block has stopped if it stays the same for so many pictures. If it moves again after that, it has
/// to wait four times as long the next time, and up to `LONGEST_REST`: much of a film rests until its next key frame.
const RESTED: u16 = 30;
const LONGEST_REST: u16 = 600;
/// After so many it counts as new.
const FORGOTTEN: u16 = 1800;

/// Those that have stopped are sent together, once in so many pictures. Browsers draw everything again
/// for the smallest change.
const TOGETHER: u8 = 15;

/// How many threads pack what doesn't fit into a few rows.
const THREADS: usize = 4;

/// Knows which blocks of the picture the viewers have exactly.
pub struct Exact {
    width: usize,
    /// How many blocks are in a row.
    across: usize,
    is_exact: Vec<bool>,
    /// Which ones have changed since the viewers got a picture.
    is_unsent: Vec<bool>,
    /// For how many pictures each has stayed the same.
    still: Vec<u16>,
    /// How long each has to stay the same until it has stopped.
    patience: Vec<u16>,
    /// Counts pictures, up to `TOGETHER`.
    turn: u8,
    /// One for each thread.
    packers: [Packer; THREADS],
    /// How long `strips` may take.
    longest: Duration,
    /// The same, as the message has it.
    pub counts: Vec<u8>,
}

impl Exact {
    pub fn new(size: Size) -> Self {
        let (width, height) = (usize::from(size.width), usize::from(size.height));
        let across = width.div_ceil(SIDE);
        let blocks = across * height.div_ceil(SIDE);
        Self {
            width,
            across,
            is_exact: vec![false; blocks],
            is_unsent: vec![false; blocks],
            still: vec![0; blocks],
            patience: vec![RESTED; blocks],
            turn: 0,
            packers: Default::default(),
            longest: LONG,
            counts: Vec::new(),
        }
    }

    /// The viewers don't have those blocks anymore that differ in a new picture.
    pub fn load(&mut self, changed: &[bool]) {
        self.turn = (self.turn + 1) % TOGETHER;
        let sent = self.is_exact.iter_mut().zip(&mut self.is_unsent);
        let rests = self.still.iter_mut().zip(&mut self.patience);
        for (((is_exact, is_unsent), (still, patience)), changed) in sent.zip(rests).zip(changed) {
            if *changed {
                *patience = match *still {
                    FORGOTTEN.. => RESTED,
                    RESTED.. if *is_exact => (*patience * 4).min(LONGEST_REST),
                    _ => *patience,
                };
            }
            *is_exact &= !changed;
            *is_unsent |= changed;
            *still = if *changed { 0 } else { still.saturating_add(1) };
        }
        self.count();
    }

    /// The viewers have nothing anymore.
    pub fn forget(&mut self) {
        self.is_exact.fill(false);
        self.count();
    }

    fn count(&mut self) {
        self.counts = count(self.is_exact.iter().copied());
    }

    /// How many blocks have changed since the viewers got a picture.
    pub fn unsent(&self) -> usize {
        self.is_unsent
            .iter()
            .filter(|is_unsent| **is_unsent)
            .count()
    }

    /// The viewers get a picture now that has everything.
    pub fn sent(&mut self) {
        self.is_unsent.fill(false);
    }

    /// Makes strips of all blocks that have changed since the viewers got a picture. None if they have more bytes
    /// than this.
    pub fn changes(
        &mut self,
        pixels: &[u8],
        largest: usize,
    ) -> Result<Option<Vec<Strip<'static>>>, String> {
        let width = self.width;
        let rows = pixels.chunks(width * 4 * SIDE);
        let rows = (0..).zip(rows.zip(self.is_unsent.chunks_exact(self.across)));
        let rows: Vec<_> = rows
            .filter(|(_, (_, wanted))| wanted.contains(&true))
            .collect();
        // Someone waits for these, such as after a key.
        let for_each = rows.len().div_ceil(THREADS).max(1);
        let strips = std::thread::scope(|scope| {
            let parts = rows.chunks(for_each).zip(&mut self.packers);
            let threads: Vec<_> = parts
                .map(|(rows, packer)| {
                    scope.spawn(move || {
                        let strips = rows.iter().map(|(row, (pixels, wanted))| {
                            pack(packer, *row, pixels, width, wanted)
                        });
                        strips.collect::<Result<Vec<_>, _>>()
                    })
                })
                .collect();
            let parts = threads
                .into_iter()
                .map(|thread| thread.join().expect("packing doesn't panic"));
            parts.collect::<Result<Vec<_>, _>>()
        })?;
        let strips = strips.concat();
        let bytes: usize = strips.iter().map(|strip| strip.pixels.len()).sum();
        if bytes > largest {
            return Ok(None);
        }
        for (is_exact, is_unsent) in self.is_exact.iter_mut().zip(&self.is_unsent) {
            *is_exact |= is_unsent;
        }
        self.count();
        self.sent();
        Ok(Some(strips))
    }

    /// Whether there are blocks that have stopped while others still move, and that the viewers don't
    /// have exactly.
    pub fn has_rested(&self) -> bool {
        self.turn == 0 && self.rested().any(|has_rested| has_rested)
    }

    fn rested(&self) -> impl Iterator<Item = bool> {
        let rests = self.still.iter().zip(&self.patience);
        let blocks = self.is_exact.iter().zip(rests);
        blocks.map(|(is_exact, (still, patience))| !is_exact && still >= patience)
    }

    /// Makes strips of the next ones of those, with about this many bytes.
    pub fn rest(&mut self, pixels: &[u8], largest: usize) -> Result<Vec<Strip<'static>>, String> {
        let wanted: Vec<_> = self.rested().collect();
        self.make(pixels, &wanted, largest, self.longest)
    }

    /// Makes strips of the next blocks that the viewers don't have, with about this many
    /// bytes. Empty if they have all.
    pub fn strips(&mut self, pixels: &[u8], largest: usize) -> Result<Vec<Strip<'static>>, String> {
        let wanted: Vec<_> = self.is_exact.iter().map(|is_exact| !is_exact).collect();
        self.make(pixels, &wanted, largest, self.longest)
    }

    /// Each pixel is blue, green, red and an unused byte.
    fn make(
        &mut self,
        pixels: &[u8],
        wanted: &[bool],
        largest: usize,
        longest: Duration,
    ) -> Result<Vec<Strip<'static>>, String> {
        let start = Instant::now();
        let mut strips = Vec::new();
        let mut bytes = 0;
        let rows = pixels.chunks(self.width * 4 * SIDE);
        let blocks = self.is_exact.chunks_exact_mut(self.across);
        let blocks = blocks.zip(wanted.chunks_exact(self.across));
        for (row, (pixels, (is_exact, wanted))) in (0..).zip(rows.zip(blocks)) {
            if !wanted.contains(&true) {
                continue;
            }
            // Nothing at all would mean that there are no more.
            let has_some = !strips.is_empty();
            if has_some && (bytes >= largest || start.elapsed() > longest) {
                break;
            }
            let strip = pack(&mut self.packers[0], row, pixels, self.width, wanted)?;
            bytes += strip.pixels.len();
            strips.push(strip);
            for (is_exact, wanted) in is_exact.iter_mut().zip(wanted) {
                *is_exact |= wanted;
            }
        }
        self.count();
        Ok(strips)
    }
}

fn pack(
    packer: &mut Packer,
    row: u16,
    pixels: &[u8],
    width: usize,
    wanted: &[bool],
) -> Result<Strip<'static>, String> {
    Ok(Strip {
        row,
        blocks: count(wanted.iter().copied()).into(),
        pixels: packer.pack(pixels, width, wanted)?.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = Size {
        width: 330,
        height: 214,
    };

    fn blocks(strips: &[Strip]) -> Vec<(u16, Vec<u8>)> {
        let blocks = strips
            .iter()
            .map(|strip| (strip.row, strip.blocks.to_vec()));
        blocks.collect()
    }

    #[test]
    fn only_blocks_that_changed_are_sent_again() {
        let mut exact = Exact::new(SIZE);
        // However busy this computer is.
        exact.longest = Duration::ZERO;
        let picture = vec![7; 330 * 214 * 4];
        let mut rows = 0;
        while let strips = exact.strips(&picture, 1)
            && !strips.as_ref().unwrap().is_empty()
        {
            assert_eq!(blocks(&strips.unwrap()), [(rows, vec![0, 21])]);
            rows += 1;
        }
        assert_eq!(rows, 14);
        // 294 blocks.
        assert_eq!(exact.counts, [0, 255, 0, 39]);
        assert!(exact.strips(&picture, usize::MAX).unwrap().is_empty());

        let mut changed = [false; 294];
        (changed[23], changed[293]) = (true, true);
        exact.load(&changed);
        assert_eq!(exact.counts, [0, 23, 1, 255, 0, 14]);
        exact.longest = Duration::MAX;
        let strips = exact.strips(&picture, usize::MAX).unwrap();
        assert_eq!(blocks(&strips), [(1, vec![2, 1]), (13, vec![20, 1])]);

        exact.forget();
        assert!(!exact.strips(&picture, 1).unwrap().is_empty());
    }

    #[test]
    fn what_has_changed_and_what_has_stopped_comes_alone() {
        let mut exact = Exact::new(SIZE);
        let picture = vec![7; 330 * 214 * 4];
        let changed = |block: usize| (0..294).map(|i| i == block).collect::<Vec<_>>();
        exact.load(&changed(23));
        exact.load(&changed(293));
        assert_eq!(exact.unsent(), 2);
        assert!(exact.changes(&picture, 1).unwrap().is_none());
        assert_eq!(exact.unsent(), 2);
        let strips = exact.changes(&picture, usize::MAX).unwrap().unwrap();
        assert_eq!(blocks(&strips), [(1, vec![2, 1]), (13, vec![20, 1])]);
        assert_eq!((exact.unsent(), exact.has_rested()), (0, false));

        // Two blocks move, and then only one of them.
        exact.load(&(0..294).map(|i| i < 2).collect::<Vec<_>>());
        exact.sent();
        exact.is_exact[2..].fill(true);
        let waits = |exact: &mut Exact| {
            let still = |_: &u32| {
                exact.load(&changed(0));
                exact.has_rested()
            };
            (1..=1000).find(still).unwrap()
        };
        let first = waits(&mut exact);
        assert!(first >= u32::from(RESTED) && first < u32::from(RESTED + u16::from(TOGETHER)));
        let strips = exact.rest(&picture, usize::MAX).unwrap();
        assert_eq!(blocks(&strips), [(0, vec![1, 1])]);
        assert!(!exact.has_rested());
        // It didn't rest for long, so it has to wait longer now.
        exact.load(&changed(1));
        assert!(waits(&mut exact) >= u32::from(RESTED) * 4);
    }
}
