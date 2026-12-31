//! Turns pictures of the desktop into what the encoders need, but only where they changed.

use super::Size;
use fae_protocol::color::{Channel, split};
use std::ops::Range;
use std::thread::ScopedJoinHandle;
use yuv::{
    BufferStoreMut, YuvConversionMode, YuvPlanarImageMut, YuvRange, YuvStandardMatrix,
    bgra_to_yuv420, bgra_to_yuv444,
};

/// Blocks have this many pixels on each side.
pub const SIDE: usize = 16;

/// How many threads to use for a large picture. More hardly helped.
const THREADS: usize = 4;
/// For fewer pixels than this, more threads take more of the CPU, and pictures don't come sooner. That
/// is a screen with 1920 x 1080 pixels.
const FOR_EACH_THREAD: usize = 1920 * 1088;

/// A picture as programs draw it.
pub struct InMemory {
    /// Rows from the top. Each pixel is blue, green, red and an unused byte.
    pub pixels: Vec<u8>,
    /// For each row of blocks. Where two pictures of a desktop have the same number, they have the
    /// same pixels, unless it is `UNKNOWN`.
    pub versions: Vec<u64>,
    /// Where the picture really is, if it isn't in `pixels`. The program gets that memory back when this
    /// is dropped.
    shared: Option<Box<dyn Shared>>,
}

/// A picture in the memory of a program, with as many pixels per row as the desktop.
pub trait Shared: Send + Sync {
    /// Copies as many rows as fit there, from `first` on. Returns false if they are gone.
    fn read(&self, first: usize, rows: &mut [u8]) -> bool;
}

/// Nobody has said whether it has changed.
pub const UNKNOWN: u64 = 0;

impl From<Vec<u8>> for InMemory {
    fn from(pixels: Vec<u8>) -> Self {
        Self {
            pixels,
            versions: Vec::new(),
            shared: None,
        }
    }
}

impl InMemory {
    /// For another picture of which nothing is known.
    pub fn replace(&mut self) -> &mut [u8] {
        self.versions.clear();
        self.shared = None;
        &mut self.pixels
    }

    /// Takes a picture where a program has it.
    pub fn share(&mut self, picture: Box<dyn Shared>, versions: &[u64]) {
        self.shared = Some(picture);
        self.versions = versions.into();
    }

    /// The pixels themselves, wherever they are.
    pub fn into_pixels(mut self) -> Vec<u8> {
        if let Some(shared) = self.shared {
            shared.read(0, &mut self.pixels);
        }
        self.pixels
    }
}

/// The newest picture. No plane has gaps between its rows. Blocks are counted from the top
/// left to the bottom right.
pub struct Converted {
    width: usize,
    /// Each pixel is blue, green, red and an unused byte.
    pub pixels: Vec<u8>,
    versions: Vec<u64>,
    /// Y, U and V of the first video. U and V have a quarter of the pixels, or all of them.
    /// Empty if the GPU makes them.
    pub planes: [Vec<u8>; 3],
    /// The same for the second one, which `fae_protocol::Picture::color` describes. Empty if
    /// `planes` has everything.
    details: [Vec<u8>; 3],
    /// In which rows of blocks `details` are older. They are rarely needed while something moves.
    are_older: Vec<bool>,
    /// Which blocks differ from the picture before.
    pub changed: Vec<bool>,
}

/// The same for pictures from the GPU, but brought up to date only when that is needed.
pub struct Later {
    width: usize,
    /// Which blocks differ from the picture before.
    pub changed: Vec<bool>,
    /// The lines that may be out of date in `converted`.
    behind: Range<usize>,
    /// Only what has been copied from the GPU, which is right in `behind` while converting.
    pixels: InMemory,
    converted: Converted,
}

impl Later {
    /// Starts with a black picture.
    pub fn new(size: Size) -> Self {
        let converted = Converted {
            planes: Default::default(),
            ..Converted::new(size)
        };
        Self {
            width: size.width.into(),
            changed: converted.changed.clone(),
            behind: 0..0,
            pixels: converted.pixels.clone().into(),
            converted,
        }
    }

    /// Notes which blocks have changed in a new picture. For those, it isn't zero.
    pub fn load(&mut self, changed: &[u8]) {
        let blocks = self.changed.chunks_mut(self.width.div_ceil(SIDE));
        let lines = self.pixels.pixels.len() / 4 / self.width;
        for (row, blocks) in blocks.enumerate() {
            let first = row * blocks.len();
            for (block, changed) in blocks.iter_mut().zip(&changed[first..]) {
                *block = *changed != 0;
            }
            if blocks.contains(&true) {
                let end = (row * SIDE + SIDE).min(lines);
                if self.behind.is_empty() {
                    self.behind = row * SIDE..end;
                }
                self.behind.start = self.behind.start.min(row * SIDE);
                self.behind.end = self.behind.end.max(end);
            }
        }
    }

    /// The last picture. `copy` gets these lines of it from the GPU.
    pub fn converted(
        &mut self,
        copy: impl FnOnce(Range<usize>, &mut [u8]) -> Result<(), String>,
    ) -> Result<&mut Converted, String> {
        if !self.behind.is_empty() {
            let line = self.width * 4;
            let lines = self.behind.start * line..self.behind.end * line;
            copy(self.behind.clone(), &mut self.pixels.pixels[lines.clone()])?;
            self.converted.load(&mut self.pixels)?;
            // Those are the ones before, and only the next changes come from the GPU.
            self.pixels.pixels[lines.clone()].copy_from_slice(&self.converted.pixels[lines]);
            self.behind = 0..0;
        }
        Ok(&mut self.converted)
    }
}

/// A row of blocks in a new picture.
struct Row<'a> {
    index: usize,
    new: &'a [u8],
    old: &'a mut [u8],
    planes: [&'a mut [u8]; 3],
    changed: &'a mut [bool],
    are_older: &'a mut bool,
}

/// A row of blocks whose details are needed.
struct RowOfDetails<'a> {
    pixels: &'a [u8],
    /// Across and down, each with the details of U on the left and V on the right.
    places: [&'a mut [u8]; 2],
    diagonals: [&'a mut [u8]; 2],
}

impl Converted {
    /// Starts with a black picture. Its color is in both videos.
    pub fn new(size: Size) -> Self {
        Self::with(size, false)
    }

    /// The same for an encoder that needs only one video, with a color for each pixel.
    pub fn in_one(size: Size) -> Self {
        Self::with(size, true)
    }

    fn with(size: Size, in_one: bool) -> Self {
        let width = usize::from(size.width);
        let pixels = width * usize::from(size.height);
        let planes = |first, y, color| {
            [(y, first), (color, 128), (color, 128)].map(|(size, value)| vec![value; size])
        };
        let (planes, details) = if in_one {
            (planes(16, pixels, pixels), planes(128, 0, 0))
        } else {
            let half = |first| planes(first, pixels, pixels / 4);
            (half(16), half(128))
        };
        let rows = usize::from(size.height).div_ceil(SIDE);
        let blocks = width.div_ceil(SIDE) * rows;
        Self {
            width,
            pixels: vec![0; pixels * 4],
            versions: Vec::new(),
            planes,
            details,
            are_older: vec![false; rows],
            changed: vec![false; blocks],
        }
    }

    /// Takes the next picture, which has pixels like `pixels`.
    pub fn load(&mut self, new: &mut InMemory) -> Result<(), String> {
        let width = self.width;
        self.changed.fill(false);
        let [y, u, v] = self.planes.each_mut();
        let color = width * SIDE * u.len() / y.len().max(1);
        let mut old = self.pixels.chunks_mut(width * SIDE * 4);
        let mut planes = [(y, width * SIDE), (u, color), (v, color)]
            .map(|(plane, row)| plane.chunks_mut(row.max(1)));
        let mut changed = self.changed.chunks_mut(width.div_ceil(SIDE));
        let mut are_older = self.are_older.iter_mut();
        let mut rows = Vec::new();
        let version = |versions: &[u64], row| versions.get(row).copied().unwrap_or(UNKNOWN);
        for (index, pixels) in new.pixels.chunks(width * SIDE * 4).enumerate() {
            let next = "both pictures have the same size";
            let [now, before] = [&new.versions, &self.versions].map(|all| version(all, index));
            let row = Row {
                index,
                new: pixels,
                old: old.next().expect(next),
                planes: planes
                    .each_mut()
                    .map(|plane| plane.next().unwrap_or_default()),
                changed: changed.next().expect(next),
                are_older: are_older.next().expect(next),
            };
            if now == UNKNOWN || now != before {
                rows.push(row);
            }
        }
        let shared = new.shared.take();
        in_threads(&mut rows, width, |rows| {
            convert(rows, width, shared.as_deref())
        })?;
        if shared.is_none() {
            std::mem::swap(&mut self.pixels, &mut new.pixels);
        }
        std::mem::swap(&mut self.versions, &mut new.versions);
        Ok(())
    }

    /// Y, U and V of the second video, for the newest picture.
    pub fn details(&mut self) -> Result<&[Vec<u8>; 3], String> {
        let width = self.width;
        let [places, blue, red] = self.details.each_mut();
        if !places.is_empty() {
            let half = places.len() / 2;
            let (across, down) = places.split_at_mut(half);
            let places = across.chunks_mut(width * SIDE / 2);
            let places = places.zip(down.chunks_mut(width * SIDE / 2));
            let diagonals = blue.chunks_mut(width * SIDE / 4);
            let diagonals = diagonals.zip(red.chunks_mut(width * SIDE / 4));
            let rows = self.pixels.chunks(width * SIDE * 4);
            let rows = rows.zip(places.zip(diagonals)).zip(&self.are_older);
            let mut rows: Vec<_> = rows
                .filter(|(_, is_older)| **is_older)
                .map(|((pixels, (places, diagonals)), _)| RowOfDetails {
                    pixels,
                    places: places.into(),
                    diagonals: diagonals.into(),
                })
                .collect();
            in_threads(&mut rows, width, |rows| detail(rows, width))?;
        }
        self.are_older.fill(false);
        Ok(&self.details)
    }
}

fn in_threads<T: Send>(
    rows: &mut [T],
    width: usize,
    work: impl Fn(&mut [T]) -> Result<(), String> + Sync,
) -> Result<(), String> {
    let pixels = rows.len() * SIDE * width;
    let threads = pixels.div_ceil(FOR_EACH_THREAD).min(THREADS);
    if threads <= 1 {
        return work(rows);
    }
    let for_each = rows.len().div_ceil(threads);
    std::thread::scope(|scope| {
        let threads: Vec<_> = rows
            .chunks_mut(for_each)
            .map(|rows| scope.spawn(|| work(rows)))
            .collect();
        let mut results = threads.into_iter().map(ScopedJoinHandle::join);
        results.try_for_each(|result| result.expect("converting doesn't panic"))
    })
}

/// What is `shared` becomes the old picture for the next time.
fn convert(rows: &mut [Row], width: usize, shared: Option<&dyn Shared>) -> Result<(), String> {
    // The program may write to its memory at any time, so everything is done with one copy. It is so
    // small that it stays in the CPU's cache.
    let mut copy = Vec::new();
    for row in rows {
        let new = match shared {
            None => row.new,
            Some(shared) => {
                copy.resize(row.new.len(), 0);
                if !shared.read(row.index * SIDE, &mut copy) {
                    return Err("The desktop's picture is gone".into());
                }
                &copy
            }
        };
        if differ(row.old, new, width * 4, row.changed) {
            *row.are_older = true;
            if !row.planes[0].is_empty() {
                to_yuv(new, width, row.planes.each_mut().map(|plane| &mut **plane))?;
            }
            if shared.is_some() {
                row.old.copy_from_slice(new);
            }
        }
    }
    Ok(())
}

fn detail(rows: &mut [RowOfDetails], width: usize) -> Result<(), String> {
    // With a color for each pixel. Only what differs from the average is needed.
    let mut full = [0; 3].map(|zero| vec![zero; width * SIDE]);
    let mut average = vec![0; width * SIDE / 4];
    for row in rows {
        let pixels = row.pixels.len() / 4;
        let planes = full.each_mut().map(|plane| &mut plane[..pixels]);
        to_yuv(row.pixels, width, planes)?;
        let [across, down] = row.places.each_mut().map(|part| &mut **part);
        let [_, blue, red] = &full;
        let channels = [(Channel::Blue, blue), (Channel::Red, red)].into_iter();
        for ((channel, full), diagonal) in channels.zip(&mut row.diagonals) {
            let average = &mut average[..pixels / 4];
            let details = [&mut *across, &mut *down, diagonal];
            split(channel, &full[..pixels], width, average, details);
        }
    }
    Ok(())
}

/// Notes which blocks of pixels differ. Returns whether anything does.
fn differ(old: &[u8], new: &[u8], line: usize, changed: &mut [bool]) -> bool {
    const BYTES: usize = SIDE * 4;
    let mut any = false;
    for (old, new) in old.chunks_exact(line).zip(new.chunks_exact(line)) {
        if old == new {
            continue;
        }
        any = true;
        let (old_blocks, old_end) = old.as_chunks::<BYTES>();
        let (new_blocks, new_end) = new.as_chunks::<BYTES>();
        for ((old, new), changed) in old_blocks.iter().zip(new_blocks).zip(&mut *changed) {
            *changed |= old != new;
        }
        if old_end != new_end {
            changed[old_blocks.len()] = true;
        }
    }
    any
}

/// Converts pixels to Y, U and V, with a color for each pixel or for four of them.
pub fn to_yuv(pixels: &[u8], width: usize, [y, u, v]: [&mut [u8]; 3]) -> Result<(), String> {
    let height = (y.len() / width) as u32;
    let (convert, across): (fn(_, _, _, _, _, _) -> _, _) = if u.len() < y.len() {
        (bgra_to_yuv420, width / 2)
    } else {
        (bgra_to_yuv444, width)
    };
    let (width, across) = (width as u32, across as u32);
    let mut converted = YuvPlanarImageMut {
        width,
        height,
        y_plane: BufferStoreMut::Borrowed(y),
        y_stride: width,
        u_plane: BufferStoreMut::Borrowed(u),
        u_stride: across,
        v_plane: BufferStoreMut::Borrowed(v),
        v_stride: across,
    };
    convert(
        &mut converted,
        pixels,
        width * 4,
        YuvRange::Limited,
        YuvStandardMatrix::Bt709,
        YuvConversionMode::Balanced,
    )
    .map_err(|reason| reason.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = Size {
        width: 330,
        height: 214,
    };

    fn noise() -> Vec<u8> {
        let mixed = (0..330 * 214 * 4_u32).map(|i| {
            let mixed = i.wrapping_mul(2_654_435_761);
            ((mixed ^ (mixed >> 15)).wrapping_mul(2_246_822_519) >> 24) as u8
        });
        mixed.collect()
    }

    #[test]
    fn a_change_gives_the_same_as_a_new_picture() {
        let mut picture = noise();
        let mut changing = Converted::new(SIZE);
        changing.load(&mut picture.clone().into()).unwrap();
        assert!(changing.changed.iter().all(|&changed| changed));
        changing.load(&mut picture.clone().into()).unwrap();
        assert!(!changing.changed.contains(&true));

        // The last pixel, and one in the second row of blocks.
        for pixel in [330 * 214 - 1, 330 * 20 + 40] {
            picture[pixel * 4] ^= 255;
        }
        changing.load(&mut picture.clone().into()).unwrap();
        let mut new = Converted::new(SIZE);
        new.load(&mut picture.clone().into()).unwrap();
        assert!(changing.pixels == new.pixels);
        assert!(changing.planes == new.planes);
        assert!(changing.details().unwrap() == new.details().unwrap());
        let changed = (0..).zip(&changing.changed);
        let changed: Vec<usize> = changed.filter(|(_, it)| **it).map(|(i, _)| i).collect();
        assert_eq!(changed, [21 + 2, 21 * 14 - 1]);
    }

    #[test]
    fn rows_with_the_same_version_are_left_as_they_are() {
        let rows = usize::from(SIZE.height).div_ceil(SIDE);
        let mut converted = Converted::new(SIZE);
        let mut next = InMemory::from(noise());
        next.versions = vec![1; rows];
        converted.load(&mut next).unwrap();
        // It has the picture from before.
        assert!(next.versions.is_empty() && !next.pixels.contains(&1));
        let mut next = InMemory::from(noise());
        next.pixels.iter_mut().for_each(|value| *value ^= 255);
        next.versions = vec![1; rows];
        next.versions[2] = 2;
        converted.load(&mut next).unwrap();
        for (row, changed) in converted.changed.chunks(21).enumerate() {
            assert!(changed.iter().all(|changed| *changed == (row == 2)));
        }
    }

    struct Window(Vec<u8>);

    impl Shared for Window {
        fn read(&self, first: usize, rows: &mut [u8]) -> bool {
            rows.copy_from_slice(&self.0[first * 330 * 4..][..rows.len()]);
            true
        }
    }

    #[test]
    fn a_picture_of_a_program_gives_the_same_as_a_copy() {
        let [mut converted, mut expected] = [(); 2].map(|()| Converted::new(SIZE));
        let rows = usize::from(SIZE.height).div_ceil(SIDE);
        let mut next = InMemory::from(vec![0; 330 * 214 * 4]);
        let mut picture = noise();
        for version in 1..4 {
            next.share(Box::new(Window(picture.clone())), &vec![version; rows]);
            converted.load(&mut next).unwrap();
            assert!(next.shared.is_none());
            expected.load(&mut picture.clone().into()).unwrap();
            assert!(converted.pixels == expected.pixels);
            assert!(converted.planes == expected.planes);
            assert_eq!(converted.changed, expected.changed);
            picture[(330 * 214 - 1) * 4] ^= 255;
        }
        next.share(Box::new(Window(picture.clone())), &[]);
        assert!(next.into_pixels() == picture);
    }

    #[test]
    fn the_first_picture_is_black() {
        for new in [Converted::new, Converted::in_one] {
            let mut black = new(SIZE);
            let mut converted = new(SIZE);
            // So that everything is converted.
            converted.load(&mut noise().into()).unwrap();
            converted.load(&mut black.pixels.clone().into()).unwrap();
            assert!(converted.planes == black.planes);
            black.are_older.fill(true);
            assert!(converted.details().unwrap() == black.details().unwrap());
        }
    }

    #[test]
    fn one_video_has_the_color_of_each_pixel() {
        // In the second row of blocks.
        let pixel = 330 * 20 + 41;
        let mut picture = vec![0; 330 * 214 * 4];
        picture[pixel * 4] = 255;
        let mut converted = Converted::in_one(SIZE);
        converted.load(&mut picture.clone().into()).unwrap();
        let [_, blue, _] = &converted.planes;
        assert!(blue[pixel] > 230 && blue[pixel - 1] == 128 && blue[pixel + 1] == 128);
        assert_eq!(
            converted.changed.iter().filter(|changed| **changed).count(),
            1
        );
    }
}
