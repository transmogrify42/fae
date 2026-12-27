//! Password managers mark what they copy as secret, in a different way on each system.

#[cfg(target_os = "linux")]
pub fn is_there() -> bool {
    let hint = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        on_wayland()
    } else {
        on_x11()
    };
    hint.is_some_and(|hint| hint.trim_ascii() == b"secret")
}

/// What the password managers of KDE began, and others do too.
#[cfg(target_os = "linux")]
const HINT: &str = "x-kde-passwordManagerHint";

#[cfg(target_os = "linux")]
fn on_wayland() -> Option<Vec<u8>> {
    use std::io::Read;
    use wl_clipboard_rs::paste::{ClipboardType, MimeType, Seat, get_contents};
    let hint = MimeType::Specific(HINT);
    let (pipe, _) = get_contents(ClipboardType::Regular, Seat::Unspecified, hint).ok()?;
    let mut text = Vec::new();
    pipe.take(64).read_to_end(&mut text).ok()?;
    Some(text)
}

#[cfg(target_os = "linux")]
fn on_x11() -> Option<Vec<u8>> {
    use std::time::{Duration, Instant};
    use x11rb::connection::Connection;
    use x11rb::protocol::Event;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, CreateWindowAux, WindowClass};

    let (x, screen) = x11rb::connect(None).ok()?;
    let root = x.setup().roots[screen].root;
    let atom = |name: &str| {
        Some(
            x.intern_atom(false, name.as_bytes())
                .ok()?
                .reply()
                .ok()?
                .atom,
        )
    };
    let (clipboard, hint) = (atom("CLIPBOARD")?, atom(HINT)?);
    let window = x.generate_id().ok()?;
    let (kind, aux) = (WindowClass::INPUT_ONLY, CreateWindowAux::new());
    x.create_window(0, window, root, 0, 0, 1, 1, 0, kind, 0, &aux)
        .ok()?;
    x.convert_selection(window, clipboard, hint, hint, x11rb::CURRENT_TIME)
        .ok()?;
    x.flush().ok()?;
    // A program that hangs shouldn't hold up everything else.
    let end = Instant::now() + Duration::from_millis(300);
    while Instant::now() < end {
        match x.poll_for_event().ok()? {
            Some(Event::SelectionNotify(event)) if event.property != x11rb::NONE => {
                let value = x.get_property(false, window, hint, AtomEnum::ANY, 0, 16);
                return Some(value.ok()?.reply().ok()?.value);
            }
            Some(Event::SelectionNotify(_)) => return None,
            Some(_) => {}
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    None
}

/// See nspasteboard.org. What is only there for a moment isn't for a history either.
#[cfg(target_os = "macos")]
pub fn is_there() -> bool {
    const MARKS: [&str; 2] = [
        "org.nspasteboard.ConcealedType",
        "org.nspasteboard.TransientType",
    ];
    let board = objc2_app_kit::NSPasteboard::generalPasteboard();
    let types = board.types();
    types.is_some_and(|types| {
        types
            .iter()
            .any(|one| MARKS.contains(&one.to_string().as_str()))
    })
}

#[cfg(windows)]
pub fn is_there() -> bool {
    use clipboard_win::{formats::RawData, get_clipboard, raw};
    let format = |name| raw::register_format(name).map(|format| format.get());
    let is_excluded =
        format("ExcludeClipboardContentFromMonitorProcessing").is_some_and(raw::is_format_avail);
    // This one says it with a zero.
    let is_kept_out = format("CanIncludeInClipboardHistory")
        .filter(|format| raw::is_format_avail(*format))
        .and_then(|format| get_clipboard::<Vec<u8>, _>(RawData(format)).ok())
        .is_some_and(|value| value.iter().all(|byte| *byte == 0));
    is_excluded || is_kept_out
}
