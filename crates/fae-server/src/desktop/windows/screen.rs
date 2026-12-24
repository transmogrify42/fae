//! What the monitors show, and what someone's hands do.

use super::super::attached::{Canvas, Computer, Image, Wake};
use super::cursor;
use super::duplication::Duplication;
use super::keyboard;
use fae_protocol::Monitor;
use std::error::Error;
use std::ffi::c_void;
use std::mem::size_of;
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, EnumDisplayMonitors, GdiFlush, GetDC, HBITMAP, HDC,
    HMONITOR, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL,
    MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK,
    MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT, SendInput,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_SWAPBUTTON, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN,
};
use windows::core::BOOL;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

pub struct Windows {
    /// None if that doesn't work here, for example because a monitor is turned.
    duplication: Option<Duplication>,
    /// Where all monitors are.
    area: Area,
    /// It doesn't fit to the monitors any more.
    is_stale: bool,
    copy: Option<Copy>,
    cursor: cursor::Seen,
}

/// The top left can be less than zero, because the main monitor starts there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Area {
    fn now() -> Self {
        // SAFETY: these only ask for numbers.
        let ask = |what| unsafe { GetSystemMetrics(what) };
        Self {
            x: ask(SM_XVIRTUALSCREEN),
            y: ask(SM_YVIRTUALSCREEN),
            width: ask(SM_CXVIRTUALSCREEN),
            height: ask(SM_CYVIRTUALSCREEN),
        }
    }
}

impl Computer for Windows {
    const NAME: &str = "Windows";

    fn open() -> Result<Self> {
        // Otherwise Windows pretends that sharp monitors have fewer pixels.
        // SAFETY: this program has no windows yet. It only fails if this was said already.
        let _ =
            unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let area = Area::now();
        if area.width <= 0 || area.height <= 0 {
            return Err(
                "There is no desktop to see. Run this where you are signed in at the \
                        computer, not over SSH"
                    .into(),
            );
        }
        Ok(Self {
            duplication: None,
            area,
            is_stale: true,
            copy: None,
            cursor: cursor::Seen::default(),
        })
    }

    /// Windows can only be asked.
    fn watch(&mut self, _: Wake) -> Result<()> {
        Ok(())
    }

    fn monitors(&mut self) -> Vec<Monitor> {
        let area = Area::now();
        let mut places: Vec<RECT> = Vec::new();
        let to = LPARAM(&raw mut places as isize);
        // SAFETY: `add` gets the list only while this runs.
        let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), to) };
        // The main one comes first.
        places.sort_by_key(|place| (place.left != 0 || place.top != 0, place.left, place.top));
        if self.area != area {
            self.area = area;
            self.is_stale = true;
        }
        let number = |number: i32| u16::try_from(number).unwrap_or(0);
        let monitors = places.iter().map(|place| Monitor {
            x: number(place.left - area.x),
            y: number(place.top - area.y),
            width: number(place.right - place.left),
            height: number(place.bottom - place.top),
        });
        monitors.collect()
    }

    fn look(&mut self, canvas: &mut Canvas) -> Result<bool> {
        if std::mem::take(&mut self.is_stale) {
            self.copy = None;
            self.duplication = Duplication::new(self.area)
                .inspect_err(|reason| log!("Fae copies the whole picture each time: {reason}"))
                .ok();
        }
        let Some(duplication) = &mut self.duplication else {
            return self.copy(canvas);
        };
        match duplication.look(canvas) {
            Ok(is_new) => Ok(is_new),
            Err(reason) => {
                // This also happens when the screen is locked, or when a game takes all of it.
                self.is_stale = true;
                Err(reason.into())
            }
        }
    }

    fn cursor(&mut self) -> Option<Image> {
        self.cursor.look()
    }

    fn key_for(&mut self, character: char) -> Option<(u16, u8)> {
        keyboard::key_for(character)
    }

    fn press(&mut self, code: u16, down: bool) -> Result<()> {
        keyboard::press(code, down)
    }

    fn write(&mut self, text: &str) -> Result<()> {
        keyboard::write(text)
    }

    fn move_to(&mut self, x: i32, y: i32) -> Result<()> {
        // Windows counts the whole width as 65536, and rounds down.
        let part = |place: i32, size: i32| {
            let size = i64::from(size.max(1));
            ((i64::from(place) * 65536 + size - 1) / size) as i32
        };
        send(&[mouse(
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
            (part(x, self.area.width), part(y, self.area.height)),
            0,
        )])
    }

    fn click(&mut self, button: u16, down: bool) -> Result<()> {
        // Windows swaps them itself for people who use the left hand, but so has the person's own
        // computer.
        // SAFETY: this only asks for a number.
        let is_swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
        let left = (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP);
        let right = (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP);
        let (left, right) = if is_swapped {
            (right, left)
        } else {
            (left, right)
        };
        let side = (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP);
        let ((press, release), which) = match button {
            0x110 => (left, 0),
            0x111 => (right, 0),
            0x112 => ((MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP), 0),
            0x113 => (side, 1),
            0x114 => (side, 2),
            _ => return Ok(()),
        };
        send(&[mouse(if down { press } else { release }, (0, 0), which)])
    }

    fn scroll(&mut self, x: i32, y: i32) -> Result<()> {
        let turns = [(MOUSEEVENTF_HWHEEL, x), (MOUSEEVENTF_WHEEL, -y)];
        let turns = turns.into_iter().filter(|(_, amount)| *amount != 0);
        let turns: Vec<_> = turns
            .map(|(way, amount)| mouse(way, (0, 0), amount))
            .collect();
        send(&turns)
    }
}

/// Adds where a monitor is to the list behind `to`.
unsafe extern "system" fn add(_: HMONITOR, _: HDC, place: *mut RECT, to: LPARAM) -> BOOL {
    // SAFETY: `monitors` passes the list, and Windows the place.
    unsafe { (*(to.0 as *mut Vec<RECT>)).push(*place) };
    true.into()
}

fn mouse(what: MOUSE_EVENT_FLAGS, (x, y): (i32, i32), amount: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: x,
                dy: y,
                mouseData: amount as u32,
                dwFlags: what,
                ..MOUSEINPUT::default()
            },
        },
    }
}

/// Does this as if someone's hands did.
pub fn send(steps: &[INPUT]) -> Result<()> {
    if steps.is_empty() {
        return Ok(());
    }
    // SAFETY: all of them are complete.
    let done = unsafe { SendInput(steps, size_of::<INPUT>() as i32) };
    if done as usize == steps.len() {
        return Ok(());
    }
    Err(
        "Windows refused it. That happens on the lock screen and in programs that run as an \
         administrator"
            .into(),
    )
}

impl Windows {
    /// Copies the whole picture. That is slower, but always works.
    fn copy(&mut self, canvas: &mut Canvas) -> Result<bool> {
        if self.copy.is_none() {
            self.copy = Some(Copy::new(self.area)?);
        }
        let copy = self.copy.as_ref().expect("it was just made");
        let rows = copy.look()?.chunks_exact(self.area.width as usize * 4);
        let mut is_new = false;
        for (y, row) in rows.enumerate() {
            is_new |= canvas.put(0, y as i32, row);
        }
        Ok(is_new)
    }
}

/// A picture that Windows can draw to.
struct Copy {
    area: Area,
    context: HDC,
    bitmap: HBITMAP,
    pixels: *const u8,
}

impl Copy {
    fn new(area: Area) -> Result<Self> {
        let about = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: area.width,
                // The first row is at the top.
                biHeight: -area.height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..BITMAPINFOHEADER::default()
            },
            ..BITMAPINFO::default()
        };
        let mut pixels: *mut c_void = std::ptr::null_mut();
        // SAFETY: `about` describes the picture completely, and `Drop` frees both.
        unsafe {
            let bitmap = CreateDIBSection(None, &about, DIB_RGB_COLORS, &mut pixels, None, 0)?;
            let context = CreateCompatibleDC(None);
            SelectObject(context, bitmap.into());
            Ok(Self {
                area,
                context,
                bitmap,
                pixels: pixels.cast(),
            })
        }
    }

    fn look(&self) -> Result<&[u8]> {
        let Area {
            x,
            y,
            width,
            height,
        } = self.area;
        // SAFETY: the picture is as large as this, and nothing draws after `GdiFlush`.
        unsafe {
            let screen = GetDC(None);
            let how = SRCCOPY | CAPTUREBLT;
            let copied = BitBlt(self.context, 0, 0, width, height, Some(screen), x, y, how);
            ReleaseDC(None, screen);
            copied?;
            let _ = GdiFlush();
            let size = width as usize * height as usize * 4;
            Ok(std::slice::from_raw_parts(self.pixels, size))
        }
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        // SAFETY: nothing else uses these.
        unsafe {
            let _ = DeleteDC(self.context);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}
