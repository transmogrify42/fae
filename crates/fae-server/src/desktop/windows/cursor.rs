//! What the mouse looks like.

use super::super::attached::Image;
use std::mem::size_of;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HBITMAP, ReleaseDC,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSORINFO, GetCursorInfo, GetIconInfo, HICON, ICONINFO, IDC_ARROW, LoadCursorW,
};

/// The last one.
#[derive(Default)]
pub struct Seen(Option<isize>);

impl Seen {
    /// None if it is the same as the last time.
    pub fn look(&mut self) -> Option<Image> {
        let mut about = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..CURSORINFO::default()
        };
        // SAFETY: it has room for the answer.
        unsafe { GetCursorInfo(&mut about) }.ok()?;
        let is_there = about.flags == CURSOR_SHOWING;
        let now = if is_there {
            about.hCursor.0 as isize
        } else {
            0
        };
        if self.0.replace(now) == Some(now) {
            return None;
        }
        // An empty one hides it.
        let shown = is_there.then(|| read(about.hCursor.into()).or_else(arrow));
        Some(shown.flatten().unwrap_or_default())
    }
}

/// For when a program's own one can't be read. That is better than none.
fn arrow() -> Option<Image> {
    // SAFETY: this is one of the system's own, which nobody has to free.
    let arrow = unsafe { LoadCursorW(None, IDC_ARROW) }.ok()?;
    read(arrow.into())
}

/// Frees both pictures at the end.
struct Pictures(ICONINFO);

impl Drop for Pictures {
    fn drop(&mut self) {
        for picture in [self.0.hbmColor, self.0.hbmMask] {
            // SAFETY: whoever asks for them has to free them. It fails for one that isn't there.
            let _ = unsafe { DeleteObject(picture.into()) };
        }
    }
}

fn read(cursor: HICON) -> Option<Image> {
    let mut about = ICONINFO::default();
    // SAFETY: it has room for the answer.
    unsafe { GetIconInfo(cursor, &mut about) }.ok()?;
    let about = Pictures(about);
    let (width, rows, mask) = pixels(about.0.hbmMask)?;
    let is_black = about.0.hbmColor.is_invalid();
    // Those without colors have a second mask below the first.
    let height = if is_black { rows / 2 } else { rows };
    let (first, second) = mask.split_at_checked(width * height)?;
    let pixels: Vec<[u8; 4]> = if is_black {
        let both = first.iter().zip(second);
        both.map(|(&[hides, ..], &[light, ..])| match (hides, light) {
            (0, light) => [light, light, light, 255],
            (_, 0) => [0; 4],
            // This turns what is behind it around. Black can be seen on most things.
            _ => [0, 0, 0, 255],
        })
        .collect()
    } else {
        let (_, _, color) = pixels(about.0.hbmColor)?;
        // Old ones have no alpha.
        let has_alpha = color.iter().any(|&[.., alpha]| alpha != 0);
        let both = color.iter().zip(first);
        both.map(|(&[blue, green, red, alpha], &[hides, ..])| {
            let alpha = match (has_alpha, hides) {
                (true, _) => alpha,
                (false, 0) => 255,
                (false, _) => 0,
            };
            [red, green, blue, alpha]
        })
        .collect()
    };
    Some(Image {
        width: width as u16,
        height: height as u16,
        hotspot: (about.0.xHotspot as u16, about.0.yHotspot as u16),
        pixels: pixels.into_flattened(),
    })
}

/// The width, the height and the pixels from the top: blue, green, red and alpha.
fn pixels(picture: HBITMAP) -> Option<(usize, usize, Vec<[u8; 4]>)> {
    let mut about = BITMAP::default();
    let size = size_of::<BITMAP>() as i32;
    // SAFETY: it has room for the answer.
    unsafe { GetObjectW(picture.into(), size, Some((&raw mut about).cast())) };
    let (width, height) = (about.bmWidth, about.bmHeight);
    // Larger ones would be a mistake.
    if !(1..=512).contains(&width) || !(1..=1024).contains(&height) {
        return None;
    }
    let mut format = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..BITMAPINFOHEADER::default()
        },
        ..BITMAPINFO::default()
    };
    let mut pixels = vec![[0; 4]; width as usize * height as usize];
    // SAFETY: the format says what `pixels` has room for.
    let rows = unsafe {
        let screen = GetDC(None);
        let to = Some(pixels.as_mut_ptr().cast());
        let rows = GetDIBits(
            screen,
            picture,
            0,
            height as u32,
            to,
            &mut format,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, screen);
        rows
    };
    (rows == height).then_some((width as usize, height as usize, pixels))
}
