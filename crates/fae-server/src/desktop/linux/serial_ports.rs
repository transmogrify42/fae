//! Serial ports for the programs in the desktop. Behind each is a terminal that Fae makes, which needs
//! no root, and what goes through it goes to a port of the computer where someone sits.
//!
//! Fae's library in the programs asks here for the terminal, and tells about what terminals don't
//! have: speeds, parity, and the lines that aren't data.

use super::offered::Offered;
use super::sockets::{Served, receive};
use super::viewers::{Connected, Kind, News, PortNews, Viewers};
use fae_devices::{EVEN, HARDWARE, ODD, PORT_REQUEST, PortRequest, SOFTWARE, TWO_STOPS};
use fae_protocol::{BREAK, DTR, FlowControl, Parity, RTS, SerialEvent, SerialSettings};
use rustix::fd::{AsFd, OwnedFd};
use rustix::io::Errno;
use rustix::net::{SendAncillaryBuffer, SendAncillaryMessage, SendFlags, SocketType, sendmsg};
use rustix::pty::OpenptFlags;
use rustix::termios::{OptionalActions, QueueSelector, Termios};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::{self, IoSlice};
use std::mem::MaybeUninit;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::time::Duration;
use tokio::io::Interest;
use tokio::io::unix::AsyncFd;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep_until};

/// How long a port can take to open.
const PATIENCE: Duration = Duration::from_secs(5);

/// How many bytes can be on their way to a port. Then programs wait.
const MOST_ON_THE_WAY: usize = 32 << 10;

/// How many bytes wait for a program that doesn't read. Then the rest is lost, as with any port.
const MOST_WAITING: usize = 1 << 20;

const PIECE: usize = 4096;

/// What ports of USB devices have when a program opens them.
const AT_FIRST: SerialSettings = SerialSettings {
    speed: 9600,
    bits: 8,
    stop_bits: 1,
    parity: Parity::None,
    flow: FlowControl::None,
};

/// Offers them until it is dropped.
pub struct SerialPorts {
    served: Served,
    folder: PathBuf,
}

impl SerialPorts {
    /// `folder` is one that only this person can open.
    pub fn start(folder: &Path, viewers: Viewers) -> io::Result<Self> {
        let names = folder.join("tty");
        let ports = Ports {
            viewers,
            all: RefCell::new(Offered::new(names.clone(), "ttyUSB")?),
        };
        let serve = |listener| async {
            let ports = Rc::new(ports);
            tokio::join!(ports.follow(), Rc::clone(&ports).accept(listener));
        };
        Ok(Self {
            served: Served::start_with(SocketType::SEQPACKET, folder, "serial", serve)?,
            folder: names,
        })
    }

    /// Tells the programs that `command` starts about them.
    pub fn prepare(&self, command: &mut Command) {
        let variable = fae_devices::offered(&self.folder, self.served.path());
        command.env(fae_devices::SERIAL, variable);
    }
}

/// What a program asks, and where it waits for the answer.
type Request = (UnixStream, PortRequest);

struct Ports {
    viewers: Viewers,
    /// With where requests go.
    all: RefCell<Offered<Connected, mpsc::UnboundedSender<Request>>>,
}

impl Ports {
    /// Programs see ports come and go.
    async fn follow(&self) {
        let mut changed = self.viewers.watch_devices();
        loop {
            let mut now = self.viewers.devices();
            now.retain(|device| device.kind == Kind::SerialPort);
            self.all.borrow_mut().update(now, |device, _| {
                let port = Port::new(self.viewers.clone(), device.clone())?;
                let about = port.about()?;
                let (requests, asked) = mpsc::unbounded_channel();
                tokio::task::spawn_local(port.serve(asked));
                Ok((requests, about))
            });
            if changed.changed().await.is_err() {
                return;
            }
        }
    }

    async fn accept(self: Rc<Self>, listener: UnixListener) {
        while let Ok((stream, _)) = listener.accept().await {
            let ports = Rc::clone(&self);
            tokio::task::spawn_local(async move {
                let mut bytes = [0; PORT_REQUEST];
                let Ok(PORT_REQUEST) = receive(&stream, &mut bytes).await else {
                    return;
                };
                let Some((number, request)) = PortRequest::read(bytes) else {
                    return;
                };
                if let Some((_, port)) = ports.all.borrow().get(number) {
                    // It may have just gone, and then the program hears that from the socket.
                    let _ = port.send((stream, request));
                }
            });
        }
    }
}

struct Port {
    viewers: Viewers,
    device: Connected,
    news: mpsc::UnboundedReceiver<News>,
    /// Fae's end of the terminal. Programs get the other one.
    terminal: Rc<OwnedFd>,
    /// Says when to read and write, while a program has it open. It is new each time, because it
    /// never forgets that all programs have closed it.
    open: Option<AsyncFd<Rc<OwnedFd>>>,
    settings: SerialSettings,
    /// How the terminal is at first.
    cooked: Termios,
    /// Those that programs have turned on.
    lines: u8,
    /// Those that the device has.
    its_lines: u8,
    /// Programs that wait until it is, and until when.
    opening: Vec<UnixStream>,
    until: Instant,
    on_the_way: usize,
    waiting: VecDeque<u8>,
}

impl Port {
    fn new(viewers: Viewers, device: Connected) -> io::Result<Self> {
        let flags = OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC;
        let terminal = rustix::pty::openpt(flags)?;
        rustix::pty::grantpt(&terminal)?;
        rustix::pty::unlockpt(&terminal)?;
        rustix::io::ioctl_fionbio(&terminal, true)?;
        let mut cooked = rustix::termios::tcgetattr(&terminal)?;
        cooked.set_speed(AT_FIRST.speed)?;
        Ok(Self {
            news: viewers.listen_to_device(&device),
            viewers,
            device,
            terminal: Rc::new(terminal),
            open: None,
            settings: AT_FIRST,
            cooked,
            lines: 0,
            its_lines: 0,
            opening: Vec::new(),
            until: Instant::now(),
            on_the_way: 0,
            waiting: VecDeque::new(),
        })
    }

    fn program_end(&self) -> io::Result<OwnedFd> {
        let flags = OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC;
        Ok(rustix::pty::ioctl_tiocgptpeer(&self.terminal, flags)?)
    }

    fn about(&self) -> io::Result<String> {
        let number = rustix::fs::fstat(self.program_end()?)?.st_rdev;
        let number = (rustix::fs::major(number), rustix::fs::minor(number));
        let Connected {
            name,
            vendor,
            product,
            ..
        } = &self.device;
        Ok(fae_devices::about_port(number, *vendor, *product, name))
    }

    /// Until the port is gone. Programs that still use it see that then.
    async fn serve(mut self, mut asked: mpsc::UnboundedReceiver<Request>) {
        loop {
            tokio::select! {
                request = asked.recv() => match request {
                    Some((stream, request)) => self.answer(stream, request),
                    None => return,
                },
                news = self.news.recv() => match news {
                    Some(News::Port(news)) => self.hear(news),
                    Some(News::Usb(..)) => {}
                    None => return,
                },
                () = sleep_until(self.until), if !self.opening.is_empty() => {
                    self.has_failed(Errno::TIMEDOUT);
                }
                () = when(&self.open, Interest::READABLE),
                    if self.on_the_way < MOST_ON_THE_WAY => self.read(),
                () = when(&self.open, Interest::WRITABLE), if !self.waiting.is_empty() => {
                    self.write();
                }
            }
        }
    }

    fn tell(&self, what: SerialEvent) {
        self.viewers.tell_port(&self.device, what);
    }

    fn answer(&mut self, stream: UnixStream, request: PortRequest) {
        // What the program has written before comes first.
        if self.open.is_some() {
            self.read();
        }
        let answer = match request {
            PortRequest::Open if self.open.is_some() => return self.let_in(&stream),
            PortRequest::Open => {
                if self.opening.is_empty() {
                    self.lines = DTR | RTS;
                    self.until = Instant::now() + PATIENCE;
                    self.tell(SerialEvent::Lines(self.lines));
                    self.tell(SerialEvent::Open(self.settings));
                }
                self.opening.push(stream);
                return;
            }
            PortRequest::Set { what, speed } => {
                self.settings = settings_from(what, speed);
                self.tell(SerialEvent::Open(self.settings));
                0
            }
            PortRequest::Get => settings_to(self.settings) as i32,
            PortRequest::SetLines { which, on } => {
                let which = which & (DTR | RTS | BREAK);
                self.lines = self.lines & !which | on & which;
                self.tell(SerialEvent::Lines(self.lines));
                0
            }
            PortRequest::GetLines => i32::from(self.lines) | i32::from(self.its_lines) << 8,
        };
        reply(&stream, answer, None);
    }

    fn hear(&mut self, news: PortNews) {
        match news {
            PortNews::Failed => self.has_failed(Errno::BUSY),
            PortNews::Taken(bytes) => {
                self.on_the_way = self.on_the_way.saturating_sub(bytes as usize);
            }
            PortNews::Lines(lines) => {
                self.its_lines = lines;
                if !self.opening.is_empty() {
                    self.on_the_way = 0;
                    if let Err(reason) = self.start() {
                        let reason = reason.raw_os_error().unwrap_or_default();
                        self.has_failed(Errno::from_raw_os_error(reason));
                    }
                }
            }
            PortNews::Data(data) => {
                let room = MOST_WAITING.saturating_sub(self.waiting.len());
                if self.open.is_some() {
                    self.waiting.extend(&data[..data.len().min(room)]);
                    self.write();
                }
            }
        }
    }

    /// Before it is open, or while it is. Then the device has gone or doesn't work any more, and what
    /// programs write goes nowhere.
    fn has_failed(&mut self, reason: Errno) {
        for stream in self.opening.drain(..) {
            reply(&stream, -reason.raw_os_error(), None);
        }
        if self.open.is_none() {
            self.tell(SerialEvent::Close);
        }
    }

    /// The first programs get it.
    fn start(&mut self) -> io::Result<()> {
        let end = self.program_end()?;
        // Nothing is left from the last program.
        rustix::termios::tcflush(&end, QueueSelector::IOFlush)?;
        rustix::termios::tcsetattr(&end, OptionalActions::Now, &self.cooked)?;
        // SAFETY: it keeps the terminal, which stays open until it is dropped.
        self.open = Some(unsafe { AsyncFd::register(Rc::clone(&self.terminal)) }?);
        for stream in std::mem::take(&mut self.opening) {
            reply(&stream, 0, Some(&end));
        }
        Ok(())
    }

    fn let_in(&self, stream: &UnixStream) {
        match self.program_end() {
            Ok(end) => reply(stream, 0, Some(&end)),
            Err(reason) => reply(stream, -reason.raw_os_error().unwrap_or(5), None),
        }
    }

    /// All that programs have written so far.
    fn read(&mut self) {
        let mut piece = [0; PIECE];
        loop {
            match rustix::io::read(&self.terminal, &mut piece) {
                Ok(length) if length > 0 => {
                    self.on_the_way += length;
                    self.tell(SerialEvent::Data(&piece[..length]));
                }
                Err(Errno::INTR) => {}
                Err(Errno::AGAIN) => return,
                // No program has it open any more.
                Ok(_) | Err(_) => {
                    self.open = None;
                    self.settings = AT_FIRST;
                    self.waiting.clear();
                    self.tell(SerialEvent::Close);
                    return;
                }
            }
        }
    }

    fn write(&mut self) {
        while !self.waiting.is_empty() {
            match rustix::io::write(&self.terminal, self.waiting.as_slices().0) {
                Ok(length) => drop(self.waiting.drain(..length)),
                Err(Errno::INTR) => {}
                // It goes on when there is room.
                Err(_) => return,
            }
        }
    }
}

/// Waits until `interest` is possible, for ever if no program has the terminal open.
async fn when(open: &Option<AsyncFd<Rc<OwnedFd>>>, interest: Interest) {
    if let Some(open) = open
        && let Ok(mut ready) = open.ready(interest).await
    {
        ready.clear_ready();
        return;
    }
    std::future::pending().await
}

fn settings_from(what: u32, speed: u32) -> SerialSettings {
    let has = |bit| what & bit != 0;
    SerialSettings {
        speed,
        bits: (what & 15) as u8,
        stop_bits: if has(TWO_STOPS) { 2 } else { 1 },
        parity: match (has(ODD), has(EVEN)) {
            (true, _) => Parity::Odd,
            (_, true) => Parity::Even,
            _ => Parity::None,
        },
        flow: match (has(HARDWARE), has(SOFTWARE)) {
            (true, _) => FlowControl::Hardware,
            (_, true) => FlowControl::Software,
            _ => FlowControl::None,
        },
    }
}

fn settings_to(settings: SerialSettings) -> u32 {
    let stops = if settings.stop_bits == 2 {
        TWO_STOPS
    } else {
        0
    };
    let parity = match settings.parity {
        Parity::None => 0,
        Parity::Odd => ODD,
        Parity::Even => EVEN,
    };
    let flow = match settings.flow {
        FlowControl::None => 0,
        FlowControl::Software => SOFTWARE,
        FlowControl::Hardware => HARDWARE,
    };
    u32::from(settings.bits) | stops | parity | flow
}

/// Sends one number to a program, and a file with it.
pub fn reply(stream: &UnixStream, answer: i32, file: Option<&OwnedFd>) {
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut more = SendAncillaryBuffer::new(&mut space);
    let files = file.map(AsFd::as_fd);
    if let Some(file) = &files {
        more.push(SendAncillaryMessage::ScmRights(std::slice::from_ref(file)));
    }
    let bytes = answer.to_ne_bytes();
    // The program may have gone.
    let _ = sendmsg(
        stream,
        &[IoSlice::new(&bytes)],
        &mut more,
        SendFlags::NOSIGNAL,
    );
}

#[cfg(test)]
mod tests {
    use super::super::viewers::tests::{join, nobody};
    use super::*;
    use fae_protocol::{CTS, Device, DeviceKind, Serial, ToClient};
    use rustix::net::{AddressFamily, SocketAddrUnix, SocketFlags, socket_with};
    use rustix::net::{RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, recvmsg};
    use std::sync::Arc;
    use tokio::sync::mpsc::Receiver;
    use tokio::task::spawn_blocking;
    use tokio::time::timeout;

    #[test]
    fn settings_come_back() {
        for what in [8, 7 | EVEN | TWO_STOPS, 5 | ODD | HARDWARE, 8 | SOFTWARE] {
            assert_eq!(settings_to(settings_from(what, 9600)), what);
        }
    }

    /// Sends it as programs do. The terminal comes with the answer to the first request.
    async fn ask(path: &Path, what: u32, first: u32, second: u32) -> (i32, Option<OwnedFd>) {
        let address = SocketAddrUnix::new(path).unwrap();
        let answer = spawn_blocking(move || {
            let kind = SocketType::SEQPACKET;
            let socket = socket_with(AddressFamily::UNIX, kind, SocketFlags::CLOEXEC, None);
            let socket = socket.unwrap();
            rustix::net::connect(&socket, &address).unwrap();
            let request = [500, what, first, second].map(u32::to_ne_bytes);
            rustix::io::write(&socket, request.as_flattened()).unwrap();
            let mut answer = [0; 4];
            let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
            let mut more = RecvAncillaryBuffer::new(&mut space);
            let into = &mut [io::IoSliceMut::new(&mut answer)];
            recvmsg(&socket, into, &mut more, RecvFlags::empty()).unwrap();
            let file = more.drain().find_map(|one| match one {
                RecvAncillaryMessage::ScmRights(mut files) => files.next(),
                _ => None,
            });
            (i32::from_ne_bytes(answer), file)
        });
        timeout(PATIENCE, answer).await.unwrap().unwrap()
    }

    async fn is_told(messages: &mut Receiver<Arc<[u8]>>, wanted: SerialEvent<'_>) {
        let bytes = timeout(PATIENCE, messages.recv()).await.unwrap().unwrap();
        let message = fae_protocol::receive(&mut &bytes[..])
            .await
            .unwrap()
            .unwrap();
        let Ok(Some(ToClient::Serial(serial))) = message.to_client() else {
            panic!("this isn't about a port");
        };
        assert_eq!((serial.device, serial.what), (3, wanted));
    }

    #[tokio::test]
    async fn programs_use_a_port_one_after_the_other() {
        let folder = std::env::temp_dir().join(format!("fae-serial-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let viewers = nobody();
        let (person, mut messages) = join(&viewers);
        let tell = |what| viewers.port_tells(person.id, &Serial { device: 3, what });
        let ports = SerialPorts::start(&folder, viewers.clone()).unwrap();
        viewers.set_devices(
            person.id,
            &[Device {
                number: 3,
                name: "A board",
                vendor: 1,
                product: 2,
                kind: DeviceKind::SerialPort,
            }],
        );
        let file = folder.join("tty/ttyUSB500");
        while !file.exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let path = ports.served.path();
        for _ in 0..2 {
            let (opened, ()) = tokio::join!(ask(path, 0, 0, 0), async {
                is_told(&mut messages, SerialEvent::Lines(DTR | RTS)).await;
                is_told(&mut messages, SerialEvent::Open(AT_FIRST)).await;
                tell(SerialEvent::Lines(CTS));
            });
            let end = opened.1.unwrap();
            let mut raw = rustix::termios::tcgetattr(&end).unwrap();
            raw.make_raw();
            rustix::termios::tcsetattr(&end, OptionalActions::Now, &raw).unwrap();
            let settings = settings_from(7 | EVEN, 115_200);
            assert_eq!(ask(path, 1, 7 | EVEN, 115_200).await.0, 0);
            is_told(&mut messages, SerialEvent::Open(settings)).await;
            assert_eq!(ask(path, 2, 0, 0).await.0, (7 | EVEN) as i32);
            let lines = i32::from(DTR | RTS) | i32::from(CTS) << 8;
            assert_eq!(ask(path, 4, 0, 0).await.0, lines);

            rustix::io::write(&end, b"hello").unwrap();
            is_told(&mut messages, SerialEvent::Data(b"hello")).await;
            tell(SerialEvent::Data(b"back\n"));
            let mut back = [0; 5];
            let read = spawn_blocking(move || {
                rustix::io::read(&end, &mut back).unwrap();
                back
            });
            assert_eq!(&timeout(PATIENCE, read).await.unwrap().unwrap(), b"back\n");
            is_told(&mut messages, SerialEvent::Close).await;
        }
        drop(ports);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
