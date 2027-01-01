//! What this client remembers in the person's settings folder: the desktops they have opened
//! lately, what those looked like, what wakes the computers there, and what they have chosen in the settings.
//!
//! This is a convenience. If the files can't be read or written, everything else still works.

use crate::keychain;
use crate::numbers::Metrics;
use crate::settings::{ChatPlace, Choices, Corner, Place, Scrolling};
use crate::themes::Theme;
use aws_lc_rs::digest::{SHA256, digest};
use fae_clippings::Shelf;
use fae_protocol::Look;
use fae_protocol::link;
use fae_protocol::names::Address;
use std::io::Write;
use std::path::PathBuf;

/// How many desktops are in the list.
const MOST: usize = 8;

pub fn folder() -> Result<PathBuf, String> {
    let variable = |name| std::env::var_os(name).map(PathBuf::from);
    let home = || variable("HOME");
    let folder = if cfg!(windows) {
        variable("APPDATA")
    } else if cfg!(target_os = "macos") {
        home().map(|home| home.join("Library/Application Support"))
    } else {
        variable("XDG_CONFIG_HOME")
            .filter(|path| path.is_absolute())
            .or_else(|| home().map(|home| home.join(".config")))
    };
    let folder = folder.ok_or("Fae can't find your settings folder")?;
    Ok(folder.join("fae"))
}

/// A desktop that this person has opened.
#[derive(Debug, Clone, PartialEq)]
pub struct Recent {
    /// What they have typed.
    pub address: String,
    pub title: String,
}

impl Recent {
    /// The address without the secret of a link.
    pub fn place(&self) -> &str {
        without_secret(&self.address)
    }

    /// Where it is, in words that fit under the title.
    pub fn about(&self) -> &str {
        match self.address.parse() {
            Ok(Address::Here(_)) => "On this computer",
            _ => self.place(),
        }
    }
}

pub fn without_secret(address: &str) -> &str {
    let is_link = address.starts_with(link::START);
    let end = address.find("/#").filter(|_| is_link);
    &address[..end.unwrap_or(address.len())]
}

/// The last one first.
pub fn recent() -> Vec<Recent> {
    read("recent").map_or_else(Vec::new, |text| parse(&text))
}

/// Puts one at the top.
pub fn remember(address: &str, title: &str) {
    let before = recent();
    let now = with(before.clone(), address, title);
    write_recent(&now);
    tidy(&before, &now);
}

pub fn forget(address: &str) {
    let before = recent();
    let mut now = before.clone();
    now.retain(|one| one.address != address);
    write_recent(&now);
    tidy(&before, &now);
}

/// Removes the keys of desktops that aren't in the list any more.
fn tidy(before: &[Recent], now: &[Recent]) {
    for one in gone(before, now) {
        let place = match one.address.parse() {
            Ok(Address::Link(link)) => Some(link.place),
            Ok(address) => address.own_port(),
            Err(_) => None,
        };
        if let Some(place) = place {
            keychain::forget(place.to_string());
        }
        forget_preview(&one.address);
    }
}

fn gone<'a>(before: &'a [Recent], now: &[Recent]) -> impl Iterator<Item = &'a Recent> {
    let is_gone = |one: &&Recent| now.iter().all(|other| other.place() != one.place());
    before.iter().filter(is_gone)
}

fn with(mut all: Vec<Recent>, address: &str, title: &str) -> Vec<Recent> {
    // Another link to the same desktop replaces the old one, which no longer works.
    let place = without_secret(address);
    all.retain(|one| one.place() != place);
    let line = |text: &str| text.replace(char::is_control, " ");
    let first = Recent {
        address: line(address),
        title: line(title),
    };
    all.insert(0, first);
    all.truncate(MOST);
    all
}

fn parse(text: &str) -> Vec<Recent> {
    let lines = text.lines().filter_map(|line| line.split_once('\t'));
    let all = lines.map(|(address, title)| Recent {
        address: address.into(),
        title: title.into(),
    });
    all.take(MOST).collect()
}

fn write_recent(all: &[Recent]) {
    let lines = all
        .iter()
        .map(|one| format!("{}\t{}\n", one.address, one.title));
    write("recent", lines.collect::<String>());
}

/// What a desktop looked like when this person left it.
pub fn preview(address: &str) -> Option<Vec<u8>> {
    std::fs::read(folder().ok()?.join(preview_name(address))).ok()
}

pub fn keep_preview(address: &str, file: &[u8]) {
    write(&preview_name(address), file);
}

pub fn forget_preview(address: &str) {
    if let Ok(folder) = folder() {
        let _ = std::fs::remove_file(folder.join(preview_name(address)));
    }
}

/// Addresses have letters that files can't have in their names.
fn preview_name(address: &str) -> String {
    let hash = digest(&SHA256, without_secret(address).as_bytes());
    let digits: String = hash.as_ref()[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("preview-{digits}")
}

pub fn theme() -> &'static Theme {
    Theme::named(read("theme").unwrap_or_default().trim())
}

pub fn keep_theme(theme: &Theme) {
    write("theme", theme.name);
}

/// The history of the clipboard on this computer.
pub fn clipboard_history() -> Option<Shelf> {
    let folder = folder().ok()?;
    Some(Shelf::new(
        folder.join("clipboard"),
        folder.join("clipboard-keys"),
    ))
}

/// Whether this person wants that one, instead of one on each server.
pub fn keeps_clipboard_here() -> bool {
    read("clipboard-place").is_some_and(|place| place.trim() == "here")
}

pub fn keep_clipboard_here(is_here: bool) {
    write("clipboard-place", if is_here { "here" } else { "server" });
}

/// The key of this computer for sealed histories, if there is no keychain for it.
pub fn device_key() -> Option<Vec<u8>> {
    std::fs::read(folder().ok()?.join("device-key")).ok()
}

pub fn keep_device_key(key: &[u8]) {
    write("device-key", key);
}

/// The addresses of a computer's network cards, with six bytes each. Empty if they aren't known.
pub fn cards(computer: &str) -> Vec<u8> {
    let all = read("cards").unwrap_or_default();
    let mut lines = all.lines().filter_map(|line| line.split_once('\t'));
    let line = lines.find(|(name, _)| *name == computer);
    let digits = line.map_or("", |(_, cards)| cards).as_bytes();
    let digits = digits.as_chunks::<2>().0.iter();
    let byte = |digits: &[u8; 2]| u8::from_str_radix(str::from_utf8(digits).ok()?, 16).ok();
    digits.map_while(byte).collect()
}

pub fn remember_cards(computer: &str, new: &[u8]) {
    if cards(computer) == new || computer.contains(char::is_control) {
        return;
    }
    let digits: String = new.iter().map(|byte| format!("{byte:02x}")).collect();
    let all = read("cards").unwrap_or_default();
    let others = all.lines().filter(|line| {
        let name = line.split_once('\t').map_or("", |(name, _)| name);
        name != computer
    });
    // Old ones are of no use, but there are never many.
    let first = format!("{computer}\t{digits}");
    let lines = std::iter::once(first.as_str()).chain(others).take(100);
    write(
        "cards",
        lines.map(|line| format!("{line}\n")).collect::<String>(),
    );
}

pub fn choices() -> Choices {
    read("choices").map_or_else(Choices::default, |text| parse_choices(&text))
}

pub fn keep_choices(choices: &Choices) {
    write("choices", print_choices(choices));
}

fn parse_choices(text: &str) -> Choices {
    let mut choices = Choices::default();
    for line in text.lines() {
        match line.split_once(' ') {
            Some(("resolution", size)) => {
                let size = size.split_once('x');
                choices.size = size
                    .and_then(|(width, height)| Some((width.parse().ok()?, height.parse().ok()?)));
            }
            Some(("pixels", "all")) => choices.all_pixels = true,
            Some(("limit", limit)) => choices.limit = limit.parse().unwrap_or(0),
            Some(("video-bitrate", rate)) => choices.video.ideal = rate.parse().unwrap_or(0),
            Some(("highest-video-bitrate", rate)) => {
                choices.video.most = rate.parse().unwrap_or(0);
            }
            Some(("less-data", "yes")) => choices.less_data = true,
            Some(("numbers", "show")) => choices.shows_numbers = true,
            Some(("metrics", chosen)) => choices.metrics = Metrics::parse(chosen),
            Some(("scrolling", speed)) => {
                choices.scrolling = Scrolling::new(speed.parse().unwrap_or(0));
            }
            Some(("sound", "off")) => choices.is_muted = true,
            Some(("panel", "dock")) => choices.place = Place::Dock,
            Some(("panel", "hide")) => choices.place = Place::Hide,
            Some(("chat", "left")) => choices.chat = ChatPlace::Left,
            Some(("chat", "bottom")) => choices.chat = ChatPlace::Bottom,
            Some(("chat", "window")) => choices.chat = ChatPlace::Window,
            Some(("pointer", "arrow")) => choices.look = Look::Arrow,
            Some(("pointer", "dot")) => choices.look = Look::Dot,
            Some(("call-corner", corner)) => {
                choices.corner = Corner {
                    is_left: corner.ends_with("left"),
                    is_bottom: corner.starts_with("bottom"),
                };
            }
            Some(("panel-side", side)) => {
                let side = side.parse().ok().filter(|side: &f32| side.is_finite());
                choices.side = side.unwrap_or(0.0).clamp(-1.0, 1.0);
            }
            // Something from a newer version.
            _ => {}
        }
    }
    choices
}

fn print_choices(choices: &Choices) -> String {
    let mut text = String::new();
    if let Some((width, height)) = choices.size {
        text += &format!("resolution {width}x{height}\n");
    }
    if choices.all_pixels {
        text += "pixels all\n";
    }
    if choices.limit > 0 {
        text += &format!("limit {}\n", choices.limit);
    }
    if choices.video.ideal > 0 {
        text += &format!("video-bitrate {}\n", choices.video.ideal);
    }
    if choices.video.most > 0 {
        text += &format!("highest-video-bitrate {}\n", choices.video.most);
    }
    if choices.less_data {
        text += "less-data yes\n";
    }
    if choices.shows_numbers {
        text += "numbers show\n";
    }
    if choices.metrics != Metrics::default() {
        text += &format!("metrics {}\n", choices.metrics.print());
    }
    if choices.scrolling != Scrolling::default() {
        text += &format!("scrolling {}\n", choices.scrolling.speed());
    }
    if choices.is_muted {
        text += "sound off\n";
    }
    text += match choices.place {
        Place::Float => "",
        Place::Dock => "panel dock\n",
        Place::Hide => "panel hide\n",
    };
    text += match choices.chat {
        ChatPlace::Right => "",
        ChatPlace::Left => "chat left\n",
        ChatPlace::Bottom => "chat bottom\n",
        ChatPlace::Window => "chat window\n",
    };
    text += match choices.look {
        Look::Name => "",
        Look::Arrow => "pointer arrow\n",
        Look::Dot => "pointer dot\n",
    };
    if choices.corner != Corner::default() {
        let Corner { is_left, is_bottom } = choices.corner;
        let down = if is_bottom { "bottom" } else { "top" };
        let across = if is_left { "left" } else { "right" };
        text += &format!("call-corner {down} {across}\n");
    }
    if choices.side != 0.0 {
        text += &format!("panel-side {}\n", choices.side);
    }
    text
}

fn read(name: &str) -> Option<String> {
    std::fs::read_to_string(folder().ok()?.join(name)).ok()
}

/// Only for this person, because links and what was on their desktops are in there.
fn write(name: &str, content: impl AsRef<[u8]>) {
    let Ok(folder) = folder() else { return };
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let new = folder.join(format!("{name}.new"));
    // Whoever reads it meanwhile gets the old one.
    let _ = std::fs::create_dir_all(&folder)
        .and_then(|()| options.open(&new)?.write_all(content.as_ref()))
        .and_then(|()| std::fs::rename(&new, folder.join(name)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use fae_protocol::VideoRate;
    use fae_protocol::link::{Link, Place as Address};

    #[test]
    fn the_last_desktop_is_first_and_only_once() {
        let all = with(Vec::new(), "fae://server:8032/#old", "work");
        let all = with(all, "server:32", "two\nlines");
        let all = with(all, "fae://server:8032/#new", "work");
        let places: Vec<_> = all.iter().map(Recent::place).collect();
        assert_eq!(places, ["fae://server:8032", "server:32"]);
        assert_eq!(all[0].address, "fae://server:8032/#new");
        assert_eq!(all[1].title, "two lines");
        let all = (0..20).fold(all, |all, number| with(all, &format!("a:{number}"), ""));
        assert_eq!((all.len(), all[0].place()), (MOST, "a:19"));
    }

    #[test]
    fn only_desktops_that_left_the_list_lose_their_key() {
        let link = |port| Link {
            place: Address {
                computer: "server".into(),
                port,
            },
            secret: [1; 16],
            fingerprint: [2; 32],
        };
        let before = with(Vec::new(), "server:32", "over SSH");
        let before = with(before, &link(8032).to_string(), "work");
        let before = with(before, &link(8033).to_string(), "play");
        assert_eq!(gone(&before, &before).count(), 0);
        let now = with(Vec::new(), "fae://server:8033", "play");
        let gone: Vec<_> = gone(&before, &now).map(Recent::place).collect();
        assert_eq!(gone, ["fae://server:8032", "server:32"]);
    }

    #[test]
    fn choices_come_back() {
        let choices = Choices {
            size: Some((1920, 1080)),
            all_pixels: true,
            limit: 5000,
            video: VideoRate {
                ideal: 8000,
                most: 14_000,
            },
            less_data: true,
            shows_numbers: true,
            metrics: Metrics::parse("delay,cpu"),
            scrolling: Scrolling::new(-30),
            is_muted: true,
            full_screen: false,
            one_monitor: false,
            place: Place::Dock,
            chat: ChatPlace::Bottom,
            side: -0.25,
            corner: Corner {
                is_left: true,
                is_bottom: false,
            },
            look: Look::Dot,
        };
        assert_eq!(parse_choices(&print_choices(&choices)), choices);
        assert_eq!(parse_choices("sound loud\nlimit much"), Choices::default());
    }
}
