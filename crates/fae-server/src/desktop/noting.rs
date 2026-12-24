//! Writes down for recordings which app is in front and what the screen says, so that people can
//! search them. It has all the time it needs: whatever people do comes first.

use super::Size;
use super::converting::SIDE;
use super::recordings::{Line, Screen};
use super::system::{InFront, stand_back};
use super::viewers::Viewers;
use fae_reading::{Pages, Picture, Place, Reader};
use image::imageops::FilterType;
use std::collections::HashMap;
use std::io::Cursor;
use std::ops::Range;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::{Duration, Instant};

/// What web browsers are for.
pub const WEB: &str = "Web";

/// How often to look which app is in front.
const LOOK: Duration = Duration::from_millis(500);

/// How often the title of a window can change. Some show how far something is with it.
const TITLES: Duration = Duration::from_secs(5);

/// How often to write down how much people do.
const BUSY: Duration = Duration::from_secs(5);

/// How large the icon of an app is, in pixels.
const ICON: u32 = 40;

/// How far apart two pictures are. What is the same in both is still, and worth reading.
pub const APART: Duration = Duration::from_secs(2);

/// How long it takes at most until a picture is in the recording.
const TAPING: Duration = Duration::from_millis(300);

/// How long to rest after reading, as a multiple of the time that it took. So it never takes more
/// than a quarter of one processor for long.
const REST: u32 = 3;

/// How many rows of blocks to look for text in at once, and how many of them the next ones have as
/// well. Lines at the edge would be cut otherwise.
const ROWS: usize = 30;
const SHARED: usize = 4;

/// The picture at a moment. Rows from the top, and each pixel is blue, green, red and an unused
/// byte.
pub struct Still {
    pub at: Instant,
    pub size: Size,
    pub pixels: Vec<u8>,
}

/// Reads until the desktop ends. Pictures only come while something is recorded.
pub fn start(viewers: Viewers, in_front: InFront) -> SyncSender<Still> {
    let (to, from) = sync_channel(1);
    let work = move || {
        stand_back();
        let mut in_front = in_front;
        while let Ok(first) = from.recv() {
            let mut noting = Noting {
                viewers: &viewers,
                in_front: &mut in_front,
                screen: Screen::default(),
                icons: HashMap::new(),
                told: None,
                reader: None,
                pages: None,
                is_unsorted: false,
                seen: None,
                new: Vec::new(),
                moving: Vec::new(),
                rests_until: Instant::now(),
            };
            noting.see(first);
            noting.until_the_recording_ends(&from);
        }
    };
    let thread = std::thread::Builder::new().name("noting".into());
    if let Err(reason) = thread.spawn(work) {
        log!("Recordings can't be searched: {reason}");
    }
    to
}

struct Noting<'a> {
    viewers: &'a Viewers,
    in_front: &'a mut InFront,
    /// What the recordings know.
    screen: Screen,
    /// Of all apps that were in front.
    icons: HashMap<String, Arc<[u8]>>,
    /// When it has told the recordings about a window.
    told: Option<Instant>,
    /// None until there is something to read.
    reader: Option<Reader>,
    /// None until a web browser is in front.
    pages: Option<Pages>,
    /// Whether to find out again what kind of page it is.
    is_unsorted: bool,
    seen: Option<Still>,
    /// The blocks of the picture that nobody has read yet.
    new: Vec<bool>,
    /// Those that differ from the picture before.
    moving: Vec<bool>,
    rests_until: Instant,
}

impl Noting<'_> {
    fn until_the_recording_ends(&mut self, from: &Receiver<Still>) {
        let mut since = Instant::now();
        self.viewers.hands().take();
        while self.viewers.is_taped() {
            if since.elapsed() >= BUSY {
                self.viewers.tell_tapes_busy(since);
                since = Instant::now();
            }
            self.look_in_front();
            match from.recv_timeout(LOOK) {
                Ok(still) => self.see(still),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let seen = self.seen.as_ref().map(|still| still.at.elapsed());
            // Another picture would have come if anything had moved since.
            if seen.is_some_and(|age| age > APART * 2) {
                self.moving.fill(false);
            }
            if Instant::now() >= self.rests_until && self.viewers.tapes_read_text() {
                let start = Instant::now();
                if let Err(reason) = self.read() {
                    log!("Can't read what is on the screen: {reason}");
                    self.new.fill(false);
                }
                self.rests_until = Instant::now() + start.elapsed() * REST;
            }
            self.sort_page();
        }
    }

    fn look_in_front(&mut self) {
        let front = self.in_front.now();
        let is_soon = self.told.is_some_and(|told| told.elapsed() < TITLES);
        let known = &self.screen.front;
        if front.app == known.app && (front.title == known.title || is_soon) {
            return;
        }
        let in_front = &self.in_front;
        let icon = self.icons.entry(front.app.clone());
        let icon = icon.or_insert_with(|| in_front.icon().and_then(small).unwrap_or_default());
        self.screen.icon = Arc::clone(icon);
        self.screen.front = front;
        self.told = Some(Instant::now());
        self.is_unsorted = true;
        self.tell(Instant::now());
    }

    /// A web browser is for everything, so what is on its page says more. Its title can change long
    /// before the page does, so this waits until both have settled.
    fn sort_page(&mut self) {
        let is_settled = self.told.is_some_and(|told| told.elapsed() > APART * 2);
        let mut blocks = self.new.iter().zip(&self.moving);
        if !self.is_unsorted || !is_settled || blocks.any(|(new, moving)| *new && !moving) {
            return;
        }
        let front = self.in_front.now();
        let known = &mut self.screen.front;
        if front.app != known.app || front.title != known.title {
            return;
        }
        self.is_unsorted = false;
        let Some(still) = self.seen.as_ref().filter(|_| front.kind == WEB) else {
            return;
        };
        let across = usize::from(still.size.width).div_ceil(SIDE);
        let area = self.in_front.area();
        let lines = self.screen.lines.iter().filter(|line| {
            let [x, y, width, height] = line.place.map(i32::from);
            let (x, y) = (x + width / 2, y + height / 2);
            let is_inside = area.is_none_or(|[left, top, right, bottom]| {
                (left..right).contains(&x) && (top..bottom).contains(&y)
            });
            // What has changed since then says nothing about this page.
            is_inside && !touches(as_place(line), &self.new, across)
        });
        let texts = lines.map(|line| line.text.as_str()).chain([&*front.title]);
        // It keeps what it was, such as when someone scrolls to where the page says less.
        let kind = self.pages.get_or_insert_default().kind(texts);
        if let Some(kind) = kind.filter(|kind| *kind != known.kind) {
            known.kind = kind.into();
            self.tell(Instant::now());
        }
    }

    fn tell(&self, since: Instant) {
        self.viewers
            .tell_tapes(since, &Arc::new(self.screen.clone()));
    }

    fn see(&mut self, still: Still) {
        let before = self.seen.take().filter(|before| before.size == still.size);
        let width = usize::from(still.size.width);
        let across = width.div_ceil(SIDE);
        let blocks = across * usize::from(still.size.height).div_ceil(SIDE);
        self.moving = vec![true; blocks];
        match before {
            Some(before) => {
                self.moving.fill(false);
                let rows = still.pixels.chunks_exact(width * 4);
                for (y, (row, old)) in rows.zip(before.pixels.chunks_exact(width * 4)).enumerate() {
                    let moving = &mut self.moving[y / SIDE * across..][..across];
                    let blocks = row.chunks(SIDE * 4).zip(old.chunks(SIDE * 4));
                    for (moving, (new, old)) in moving.iter_mut().zip(blocks) {
                        *moving |= new != old;
                    }
                }
                for (new, moving) in self.new.iter_mut().zip(&self.moving) {
                    *new |= moving;
                }
            }
            None => {
                self.new = vec![true; blocks];
                self.screen.lines.clear();
            }
        }
        self.seen = Some(still);
    }

    /// Reads the lines that are new and don't move any more.
    fn read(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        let Some(still) = &self.seen else {
            return Ok(());
        };
        let blocks = self.new.iter().zip(&self.moving);
        let ready: Vec<_> = blocks.map(|(new, moving)| *new && !moving).collect();
        if !ready.contains(&true) {
            return Ok(());
        }
        let width = usize::from(still.size.width);
        let height = usize::from(still.size.height);
        let across = width.div_ceil(SIDE);
        let picture = Picture {
            pixels: &still.pixels,
            width,
        };
        if self.reader.is_none() {
            self.reader = Some(Reader::new()?);
        }
        let reader = self.reader.as_ref().ok_or("there is one now")?;
        let mut lines = Vec::new();
        for (rows, own) in parts(&ready, across) {
            let rows = rows.start * SIDE..(rows.end * SIDE).min(height);
            for place in reader.find(picture, rows)? {
                let middle = usize::midpoint(place.top, place.bottom);
                if own.contains(&(middle / SIDE)) && touches(place, &ready, across) {
                    let text = reader.read(picture, place)?;
                    // The buttons of windows can look like a letter.
                    if text.chars().filter(|sign| sign.is_alphanumeric()).count() > 1 {
                        lines.push((place, text));
                    }
                }
            }
        }
        let is_new = |line: &Line| touches(as_place(line), &ready, across);
        self.screen.lines.retain(|line| !is_new(line));
        self.screen.lines.extend(lines.into_iter().map(as_line));
        self.is_unsorted = true;
        let at = still.at + TAPING;
        for (new, ready) in self.new.iter_mut().zip(ready) {
            *new &= !ready;
        }
        self.tell(at);
        Ok(())
    }
}

/// Recordings have it often.
fn small(icon: Vec<u8>) -> Option<Arc<[u8]>> {
    let icon = image::load_from_memory(&icon).ok()?;
    let mut file = Cursor::new(Vec::new());
    let icon = icon.resize(ICON, ICON, FilterType::Triangle);
    icon.write_to(&mut file, image::ImageFormat::Png).ok()?;
    Some(file.into_inner().into())
}

fn as_line((place, text): (Place, String)) -> Line {
    let size = (place.right - place.left, place.bottom - place.top);
    let place = [place.left, place.top, size.0, size.1];
    Line {
        text,
        place: place.map(|pixels| u16::try_from(pixels).unwrap_or(u16::MAX)),
    }
}

fn as_place(line: &Line) -> Place {
    let [left, top, width, height] = line.place.map(usize::from);
    Place {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

fn touches(place: Place, blocks: &[bool], across: usize) -> bool {
    let rows = place.top / SIDE..place.bottom.div_ceil(SIDE);
    let columns = place.left / SIDE..place.right.div_ceil(SIDE).min(across);
    let mut rows = rows.filter_map(|row| blocks.get(row * across..(row + 1) * across));
    rows.any(|row| row[columns.clone()].contains(&true))
}

/// The rows of blocks to look in, with some more around those that count. The second range has
/// the rows that no other part has.
fn parts(blocks: &[bool], across: usize) -> Vec<(Range<usize>, Range<usize>)> {
    let half = SHARED / 2;
    let rows: Vec<_> = blocks
        .chunks(across)
        .map(|row| row.contains(&true))
        .collect();
    let mut parts = Vec::new();
    let mut row = 0;
    while row < rows.len() {
        if !rows[row] {
            row += 1;
            continue;
        }
        // Up to a gap, or as far as one part goes. A line starts up to `half` before what is new.
        let start = row.saturating_sub(half);
        let last = (start + ROWS).min(rows.len());
        let gap =
            (row..last).find(|&row| !rows[row..(row + SHARED).min(rows.len())].contains(&true));
        let end = gap.map_or(last, |gap| (gap + half).min(rows.len()));
        let is_cut = gap.is_none() && end < rows.len();
        let own_end = if is_cut { end - half } else { end };
        let own_start = parts
            .last()
            .map_or(start, |(_, own): &(_, Range<usize>)| own.end.max(start));
        parts.push((start..end, own_start..own_end));
        row = own_end;
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_overlap_but_no_line_is_read_twice() {
        let blocks = |is_new: fn(usize) -> bool| -> Vec<bool> {
            let block = |block: usize| block % 3 == 1 && is_new(block / 3);
            (0..68 * 3).map(block).collect()
        };
        assert_eq!(parts(&blocks(|_| false), 3), []);
        assert_eq!(parts(&blocks(|row| row == 10), 3), [(8..13, 8..13)]);
        // Two that are close belong together.
        assert_eq!(
            parts(&blocks(|row| row == 0 || row == 3), 3),
            [(0..6, 0..6)]
        );
        let far = [(8..13, 8..13), (18..23, 18..23)];
        assert_eq!(parts(&blocks(|row| row == 10 || row == 20), 3), far);
        let all = [(0..30, 0..28), (26..56, 28..54), (52..68, 54..68)];
        assert_eq!(parts(&blocks(|_| true), 3), all);
    }
}
