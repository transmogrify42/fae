//! How to connect to an X server on this computer, as any app does.

use std::collections::HashMap;
use std::error::Error;
use std::ffi::OsString;
use std::io;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use x11rb::rust_connection::{DefaultStream, RustConnection};

/// The only way to show the secret that everyone uses.
pub const KIND: &[u8] = b"MIT-MAGIC-COOKIE-1";

/// Something named X11 can be asked for in an Xauthority file for any computer.
const ANY: u16 = 0xffff;

#[derive(Debug, Clone, PartialEq)]
pub struct XDisplay {
    number: u32,
    /// None if it lets this person in without.
    secret: Option<Vec<u8>>,
}

impl XDisplay {
    pub fn new(number: u32, secret: Option<Vec<u8>>) -> Self {
        Self { number, secret }
    }

    /// The secret is in this file.
    pub fn with_file(number: u32, file: &std::path::Path) -> Result<Self, Box<dyn Error>> {
        let secret = find_secret(&std::fs::read(file)?, number);
        Ok(Self { number, secret })
    }

    pub fn number(&self) -> u32 {
        self.number
    }

    pub fn connect(&self) -> Result<RustConnection, Box<dyn Error>> {
        let (stream, _) = DefaultStream::from_unix_stream(open_socket(self.number)?)?;
        let (kind, secret) = match &self.secret {
            Some(secret) => (KIND.to_vec(), secret.clone()),
            None => (Vec::new(), Vec::new()),
        };
        Ok(RustConnection::connect_to_stream_with_auth_info(
            stream, 0, kind, secret,
        )?)
    }

    /// What the desktop there calls itself.
    pub fn desktop(&self) -> String {
        let programs = programs_on(self.number);
        let name = |variables: &HashMap<String, OsString>| {
            let name = variables.get("XDG_CURRENT_DESKTOP")?;
            // Such as `ubuntu:GNOME`, with the most special one first.
            let name = name.to_str()?.split(':').next_back()?;
            (!name.is_empty()).then(|| name.to_owned())
        };
        programs
            .iter()
            .find_map(name)
            .unwrap_or_else(|| "X11".into())
    }

    /// Finds the way into a display that someone has started otherwise.
    pub fn find(number: u32) -> Result<(Self, RustConnection), Box<dyn Error>> {
        let mut secrets = vec![None];
        let mut files: Vec<PathBuf> = programs_on(number)
            .into_iter()
            .filter_map(|mut variables| variables.remove("XAUTHORITY").map(Into::into))
            .collect();
        files.extend(std::env::var_os("XAUTHORITY").map(Into::into));
        files.extend(std::env::home_dir().map(|home| home.join(".Xauthority")));
        files.sort();
        files.dedup();
        for file in files {
            let entries = std::fs::read(file).unwrap_or_default();
            secrets.extend(find_secret(&entries, number).map(Some));
        }
        let mut problem = "nobody listens there".into();
        // The first is for displays that need none.
        for secret in secrets.into_iter().rev() {
            let display = Self { number, secret };
            match display.connect() {
                Ok(connection) => return Ok((display, connection)),
                Err(reason) => problem = reason,
            }
        }
        Err(problem)
    }
}

pub fn open_socket(display: u32) -> io::Result<UnixStream> {
    UnixStream::connect(format!("/tmp/.X11-unix/X{display}"))
}

/// The variables of this person's programs that run on a display. Sessions keep their secrets in
/// many places, and their programs know where.
pub fn programs_on(display: u32) -> Vec<HashMap<String, OsString>> {
    let me = rustix::process::getuid().as_raw();
    let programs = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    let is_mine = |program: &std::fs::DirEntry| program.metadata().is_ok_and(|is| is.uid() == me);
    let variables = programs.filter(is_mine).filter_map(|program| {
        let text = std::fs::read(program.path().join("environ")).ok()?;
        let variables: HashMap<_, _> = text
            .split(|byte| *byte == 0)
            .filter_map(|line| {
                let middle = line.iter().position(|byte| *byte == b'=')?;
                let name = String::from_utf8_lossy(&line[..middle]).into_owned();
                Some((name, OsString::from_vec(line[middle + 1..].to_vec())))
            })
            .collect();
        let name = variables.get("DISPLAY")?.to_str()?;
        let number = name.strip_prefix(':')?.split('.').next()?;
        (number.parse() == Ok(display)).then_some(variables)
    });
    variables.collect()
}

/// Reads an Xauthority file: for each display a kind of address, then the address, the display's
/// number, the kind of secret and the secret, each after its length.
fn find_secret(mut file: &[u8], display: u32) -> Option<Vec<u8>> {
    fn number(file: &mut &[u8]) -> Option<u16> {
        let (bytes, rest) = file.split_first_chunk()?;
        *file = rest;
        Some(u16::from_be_bytes(*bytes))
    }
    fn part<'a>(file: &mut &'a [u8]) -> Option<&'a [u8]> {
        let length = number(file)?;
        let (part, rest) = file.split_at_checked(length.into())?;
        *file = rest;
        Some(part)
    }
    /// A Unix socket on this computer.
    const LOCAL: u16 = 256;
    let wanted = display.to_string();
    loop {
        let place = number(&mut file)?;
        let [_, number, kind, secret] = [(); 4].map(|()| part(&mut file));
        let (number, kind, secret) = (number?, kind?, secret?);
        let is_here = number.is_empty() || number == wanted.as_bytes();
        if matches!(place, LOCAL | ANY) && is_here && kind == KIND {
            return Some(secret.to_vec());
        }
    }
}

/// An Xauthority file for any address and any display.
pub fn write_secret(secret: &[u8]) -> Vec<u8> {
    let mut entry = ANY.to_be_bytes().to_vec();
    for part in [&[], &[], KIND, secret] {
        entry.extend((part.len() as u16).to_be_bytes());
        entry.extend(part);
    }
    entry
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_found_for_the_right_display() {
        let entry = |place: u16, number: &str, secret: &[u8]| {
            let mut entry = place.to_be_bytes().to_vec();
            for part in [b"here".as_slice(), number.as_bytes(), KIND, secret] {
                entry.extend((part.len() as u16).to_be_bytes());
                entry.extend(part);
            }
            entry
        };
        let file = [
            entry(0, "0", b"net"),
            entry(256, "1", b"one"),
            entry(256, "0", b"zero"),
        ];
        assert_eq!(find_secret(&file.concat(), 0), Some(b"zero".to_vec()));
        assert_eq!(find_secret(&file.concat(), 2), None);
        assert_eq!(find_secret(&write_secret(b"any"), 7), Some(b"any".to_vec()));
        assert_eq!(find_secret(&file.concat()[..9], 0), None);
    }
}
