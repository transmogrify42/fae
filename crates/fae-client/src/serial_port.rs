//! One of this computer's serial ports, for programs in the desktop.

use crate::device::{Using, Wanted};
use crate::session::Remote;
use fae_protocol::{BREAK, CD, CTS, DSR, DTR, RI, RTS, SerialEvent, SerialSettings, ToServer};
use fae_protocol::{FlowControl, Parity, Serial};
use serial2::{CharSize, SerialPort, Settings, StopBits};
use std::collections::VecDeque;
use std::error::Error;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// How often to look at the lines that aren't data.
const MOMENT: Duration = Duration::from_millis(20);

/// The most that goes to the desktop at once.
const PIECE: usize = 4096;

/// What the desktop wants there.
#[derive(Debug)]
pub enum Wish {
    Open(SerialSettings),
    Close,
    Data(Vec<u8>),
    Lines(u8),
}

impl Wish {
    /// None for what the desktop doesn't send.
    pub fn new(what: &SerialEvent) -> Option<Self> {
        Some(match *what {
            SerialEvent::Open(settings) => Self::Open(settings),
            SerialEvent::Close => Self::Close,
            SerialEvent::Data(data) => Self::Data(data.to_vec()),
            SerialEvent::Lines(lines) => Self::Lines(lines),
            SerialEvent::Taken(_) => return None,
        })
    }
}

/// Does what comes from this until its other side is dropped. `on_gone` is called when someone unplugs
/// the port. `number` is what the desktop knows it by.
pub fn offer(
    path: PathBuf,
    number: u8,
    remote: Remote,
    on_gone: impl Fn() + Send + Sync + 'static,
) -> Sender<Wish> {
    let (wishes, coming) = channel();
    let port = Port {
        path,
        number,
        remote,
        on_gone: Arc::new(on_gone),
        coming,
        waiting: VecDeque::new(),
        lines: 0,
        open: None,
    };
    std::thread::spawn(move || port.serve());
    wishes
}

struct Port {
    path: PathBuf,
    number: u8,
    remote: Remote,
    on_gone: Arc<dyn Fn() + Send + Sync>,
    coming: Receiver<Wish>,
    /// What came while it wrote.
    waiting: VecDeque<Wish>,
    lines: u8,
    /// Another thread reads there.
    open: Option<(SerialPort, Using)>,
}

impl Port {
    fn serve(mut self) {
        while let Some(wish) = self.waiting.pop_front().or_else(|| self.coming.recv().ok()) {
            match wish {
                Wish::Open(settings) => {
                    if let Err(reason) = self.open(settings) {
                        eprintln!("{} can\u{2019}t be used: {reason}", self.path.display());
                        self.tell(SerialEvent::Close);
                    }
                }
                Wish::Close => self.open = None,
                Wish::Lines(lines) => {
                    self.lines = lines;
                    self.set_lines();
                }
                Wish::Data(data) => {
                    self.write(&data);
                    self.tell(SerialEvent::Taken(data.len() as u32));
                }
            }
        }
    }

    fn tell(&self, what: SerialEvent) {
        tell(&self.remote, self.number, what);
    }

    /// Or changes the settings, if it is open.
    fn open(&mut self, wanted: SerialSettings) -> io::Result<()> {
        let change = |mut settings: Settings| {
            apply(wanted, &mut settings)?;
            Ok(settings)
        };
        if let Some((port, _)) = &self.open {
            return port.set_configuration(&change(port.get_configuration()?)?);
        }
        let mut port = SerialPort::open(&self.path, change)?;
        port.set_write_timeout(MOMENT)?;
        port.set_read_timeout(MOMENT)?;
        let reader = port.try_clone()?;
        let (remote, number) = (self.remote.clone(), self.number);
        let on_gone = Arc::clone(&self.on_gone);
        let read = move |wanted: &Wanted| read(&reader, &remote, number, wanted);
        self.tell(SerialEvent::Lines(lines_of(&port)));
        self.open = Some((port, Using::start(read, move || on_gone())));
        self.set_lines();
        Ok(())
    }

    fn set_lines(&self) {
        if let Some((port, _)) = &self.open {
            // Some ports have only a part of them, or none.
            let _ = port.set_dtr(self.lines & DTR != 0);
            let _ = port.set_rts(self.lines & RTS != 0);
            let _ = port.set_break(self.lines & BREAK != 0);
        }
    }

    fn write(&mut self, mut data: &[u8]) {
        let Some((port, _)) = &self.open else { return };
        while !data.is_empty() {
            match port.write(data) {
                Ok(length) => data = &data[length..],
                Err(reason) if reason.kind() == ErrorKind::Interrupted => {}
                // The device may want nothing now. That ends when the program does.
                Err(reason) if is_timeout(&reason) => {
                    self.waiting.extend(self.coming.try_iter());
                    if self.waiting.iter().any(|wish| matches!(wish, Wish::Close)) {
                        return;
                    }
                }
                // The thread that reads notices this too.
                Err(_) => return,
            }
        }
    }
}

fn is_timeout(reason: &io::Error) -> bool {
    matches!(reason.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock)
}

fn tell(remote: &Remote, device: u8, what: SerialEvent) {
    remote.send(ToServer::Serial(Serial { device, what }));
}

fn read(
    port: &SerialPort,
    remote: &Remote,
    number: u8,
    wanted: &Wanted,
) -> Result<(), Box<dyn Error>> {
    let mut lines = lines_of(port);
    let mut looked = Instant::now();
    let mut piece = [0; PIECE];
    while wanted.is_wanted() {
        match port.read(&mut piece) {
            Ok(0) => return Err("The serial port is gone.".into()),
            Ok(length) => tell(remote, number, SerialEvent::Data(&piece[..length])),
            Err(reason) if is_timeout(&reason) || reason.kind() == ErrorKind::Interrupted => {}
            Err(reason) => return Err(reason.into()),
        }
        if looked.elapsed() >= MOMENT {
            looked = Instant::now();
            let now = lines_of(port);
            if now != lines {
                lines = now;
                tell(remote, number, SerialEvent::Lines(lines));
            }
        }
    }
    Ok(())
}

/// Those that the device has turned on. Some ports don't know.
fn lines_of(port: &SerialPort) -> u8 {
    let lines = [
        (port.read_cts(), CTS),
        (port.read_dsr(), DSR),
        (port.read_ri(), RI),
        (port.read_cd(), CD),
    ];
    let on = lines
        .into_iter()
        .filter(|(line, _)| matches!(line, Ok(true)));
    on.map(|(_, line)| line).sum()
}

fn apply(wanted: SerialSettings, settings: &mut Settings) -> io::Result<()> {
    settings.set_raw();
    settings.set_baud_rate(wanted.speed)?;
    settings.set_char_size(match wanted.bits {
        5 => CharSize::Bits5,
        6 => CharSize::Bits6,
        7 => CharSize::Bits7,
        _ => CharSize::Bits8,
    });
    settings.set_stop_bits(match wanted.stop_bits {
        2 => StopBits::Two,
        _ => StopBits::One,
    });
    settings.set_parity(match wanted.parity {
        Parity::None => serial2::Parity::None,
        Parity::Odd => serial2::Parity::Odd,
        Parity::Even => serial2::Parity::Even,
    });
    settings.set_flow_control(match wanted.flow {
        FlowControl::None => serial2::FlowControl::None,
        FlowControl::Software => serial2::FlowControl::XonXoff,
        FlowControl::Hardware => serial2::FlowControl::RtsCts,
    });
    Ok(())
}

/// A serial port of this computer.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub path: PathBuf,
    pub name: String,
    /// The numbers from USB, or zero.
    pub vendor: u16,
    pub product: u16,
}

/// Those that have nothing to do with devices.
#[cfg(target_os = "macos")]
const OTHERS: [&str; 2] = ["cu.Bluetooth-Incoming-Port", "cu.debug-console"];

/// All that there are.
pub fn find() -> Vec<Found> {
    let mut paths = SerialPort::available_ports().unwrap_or_default();
    // Each has two names there, and this is the one for programs that call.
    #[cfg(target_os = "macos")]
    paths.retain(|path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        name.starts_with("cu.") && !OTHERS.contains(&&*name)
    });
    #[cfg(target_os = "linux")]
    paths.retain(|path| is_there(path));
    paths.sort();
    paths.into_iter().map(describe).collect()
}

/// Linux has names for more ports than there are. Some are only for programs, and the type of
/// those that no chip has is zero.
#[cfg(target_os = "linux")]
fn is_there(path: &Path) -> bool {
    let about = Path::new("/sys/class/tty").join(path.file_name().unwrap_or_default());
    let kind = std::fs::read_to_string(about.join("type"));
    about.join("device").exists() && kind.map_or(true, |kind| kind.trim() != "0")
}

fn describe(path: PathBuf) -> Found {
    let own = path.file_name().unwrap_or(path.as_os_str());
    let own = own.to_string_lossy().into_owned();
    let usb = about_usb(&own);
    let number = |name| {
        let text = std::fs::read_to_string(usb.as_ref()?.join(name)).ok()?;
        u16::from_str_radix(text.trim(), 16).ok()
    };
    let product = usb.as_ref().and_then(|folder| {
        let text = std::fs::read_to_string(folder.join("product")).ok()?;
        Some(text.trim().to_owned()).filter(|text| !text.is_empty())
    });
    Found {
        vendor: number("idVendor").unwrap_or_default(),
        product: number("idProduct").unwrap_or_default(),
        name: product.unwrap_or(own),
        path,
    }
}

/// Where Linux says which USB device this is a part of. None on other systems.
fn about_usb(name: &str) -> Option<PathBuf> {
    let part = Path::new("/sys/class/tty").join(name).join("device");
    let part = part.canonicalize().ok()?;
    let mut folders = part.ancestors();
    let device = folders.find(|folder| folder.join("idVendor").exists());
    device.map(Path::to_owned)
}
