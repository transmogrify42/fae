//! USB devices for the programs in the desktop that talk to them themselves. Fae's library in those
//! programs sends here what they would ask the kernel, and the device is at the computer where
//! someone sits.

use super::offered::Offered;
use super::serial_ports::reply;
use super::sockets::Served;
use super::viewers::{Connected, Kind, News, Viewers};
use fae_devices::{
    LARGEST_TRANSFER, USB_HELLO, USB_REQUEST, UsbAbout, UsbHello, UsbRequest, UsbResult, UsbWish,
};
use fae_protocol::{Outbox, UsbEvent, UsbStatus, UsbTransfer};
use rustix::event::EventfdFlags;
use rustix::fd::OwnedFd;
use rustix::io::Errno;
use rustix::net::SocketType;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};

/// Offers them until it is dropped.
pub struct UsbDevices {
    served: Served,
    folder: PathBuf,
}

impl UsbDevices {
    /// `folder` is one that only this person can open.
    pub fn start(folder: &Path, viewers: Viewers) -> io::Result<Self> {
        let names = folder.join("usb");
        let all = RefCell::new(Offered::new(names.clone(), "usb")?);
        // Programs wait for devices only if there is a folder for them.
        for each in ["devices", "bus"] {
            std::fs::create_dir(names.join(each))?;
        }
        let devices = Devices {
            viewers,
            folder: names.clone(),
            all,
        };
        let serve = |listener| async {
            let devices = Rc::new(devices);
            tokio::join!(devices.follow(), Rc::clone(&devices).accept(listener));
        };
        Ok(Self {
            served: Served::start_with(SocketType::STREAM, folder, "usb-socket", serve)?,
            folder: names,
        })
    }

    /// Tells the programs that `command` starts about them.
    pub fn prepare(&self, command: &mut Command) {
        let variable = fae_devices::offered(&self.folder, self.served.path());
        command.env(fae_devices::USB, variable);
    }
}

/// What the kernel would say about it. They are there until this is dropped.
struct Files {
    folder: PathBuf,
    number: u16,
}

impl Drop for Files {
    fn drop(&mut self) {
        UsbAbout::remove(&self.folder, self.number);
    }
}

struct Devices {
    viewers: Viewers,
    folder: PathBuf,
    /// With where the programs' connections go.
    all: RefCell<Offered<Connected, (mpsc::UnboundedSender<Event>, Files)>>,
}

impl Devices {
    /// Programs see devices come and go.
    async fn follow(&self) {
        let mut changed = self.viewers.watch_devices();
        loop {
            let mut now = self.viewers.devices();
            now.retain(|device| matches!(device.kind, Kind::Usb(_)));
            self.all.borrow_mut().update(now, |device, number| {
                let (folder, Kind::Usb(about)) = (self.folder.clone(), &device.kind) else {
                    unreachable!("the others are gone");
                };
                let files = Files { folder, number };
                about.write(&self.folder, number)?;
                let (events, happens) = mpsc::unbounded_channel();
                let device = UsbDevice {
                    news: self.viewers.listen_to_device(device),
                    viewers: self.viewers.clone(),
                    device: device.clone(),
                    outbox: Outbox::default(),
                    received: 0,
                    last: 0,
                    programs: HashMap::new(),
                    running: HashMap::new(),
                };
                tokio::task::spawn_local(device.serve(happens));
                Ok(((events, files), String::new()))
            });
            if changed.changed().await.is_err() {
                return;
            }
        }
    }

    async fn accept(self: Rc<Self>, listener: UnixListener) {
        let (mut last, room) = (0, Arc::new(Semaphore::new(LARGEST_TRANSFER as usize)));
        while let Ok((stream, _)) = listener.accept().await {
            last += 1;
            let (devices, room, number) = (Rc::clone(&self), Arc::clone(&room), last);
            tokio::task::spawn_local(async move {
                // It fails when the program goes away.
                let _ = devices.listen(stream, number, room).await;
            });
        }
    }

    /// Passes on what a program wants.
    async fn listen(
        &self,
        mut stream: UnixStream,
        connection: u32,
        room: Arc<Semaphore>,
    ) -> io::Result<()> {
        let mut bytes = [0; USB_HELLO];
        stream.read_exact(&mut bytes).await?;
        let hello = UsbHello::read(bytes);
        let events = match self.all.borrow().get(hello.device) {
            Some((_, (events, _))) => events.clone(),
            None => return Ok(()),
        };
        let tell = |event| events.send(event).map_err(io::Error::other);
        let counter = if hello.file == 0 {
            let flags = EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK;
            let counter = rustix::event::eventfd(0, flags)?;
            reply(&stream, connection.cast_signed(), Some(&counter));
            Some(counter)
        } else {
            reply(&stream, hello.file.cast_signed(), None);
            None
        };
        let file = if counter.is_some() {
            connection
        } else {
            hello.file
        };
        let (reads, writes) = stream.into_split();
        let (results, to_write) = mpsc::unbounded_channel();
        tokio::task::spawn_local(write(writes, counter, to_write));
        tell(Event::Starts(
            connection,
            Program {
                file,
                results,
                interfaces: HashSet::new(),
            },
        ))?;
        let result = read(reads, &room, |request, data| {
            tell(Event::Wants(connection, request, data))
        });
        let result = result.await;
        tell(Event::Ends(connection))?;
        result
    }
}

/// The data of a request that goes to the device, and the room for it.
type Data = Option<(Vec<u8>, OwnedSemaphorePermit)>;

enum Event {
    /// A program has made this connection.
    Starts(u32, Program),
    Wants(u32, UsbRequest, Data),
    Ends(u32),
}

/// One connection of a program.
struct Program {
    /// The first connection of the same file.
    file: u32,
    results: mpsc::UnboundedSender<(UsbResult, Vec<u8>)>,
    /// Those that the file has, if this is its first connection.
    interfaces: HashSet<u8>,
}

async fn read(
    mut from: OwnedReadHalf,
    room: &Arc<Semaphore>,
    wants: impl Fn(UsbRequest, Data) -> io::Result<()>,
) -> io::Result<()> {
    loop {
        let mut bytes = [0; USB_REQUEST];
        from.read_exact(&mut bytes).await?;
        let request = UsbRequest::read(bytes)
            .filter(|request| request.length <= LARGEST_TRANSFER)
            .ok_or(io::ErrorKind::InvalidData)?;
        let is_out = request.what == UsbWish::Transfer && !transfer_of(&request).is_in();
        let data = if is_out && request.length > 0 {
            let place = Arc::clone(room).acquire_many_owned(request.length);
            let place = place.await.map_err(io::Error::other)?;
            let mut data = vec![0; request.length as usize];
            from.read_exact(&mut data).await?;
            Some((data, place))
        } else {
            None
        };
        wants(request, data)?;
    }
}

async fn write(
    mut to: OwnedWriteHalf,
    counter: Option<OwnedFd>,
    mut results: mpsc::UnboundedReceiver<(UsbResult, Vec<u8>)>,
) -> io::Result<()> {
    let wake = || {
        if let Some(counter) = &counter {
            // There is nothing to read if the program knows already.
            let _ = rustix::io::read(counter, &mut [0; 8]);
        }
    };
    while let Some((result, data)) = results.recv().await {
        // The program waits for the rest once it has seen the start.
        to.write_all(&result.write()).await?;
        wake();
        to.write_all(&data).await?;
    }
    drop(to);
    wake();
    Ok(())
}

fn transfer_of(request: &UsbRequest) -> UsbTransfer {
    UsbTransfer {
        endpoint: request.endpoint,
        length: request.length,
        setup: request.setup,
    }
}

/// A request that the person's device has.
struct Running {
    connection: u32,
    /// The program's own.
    number: u64,
    what: UsbWish,
    interface: u8,
    is_in: bool,
    data: Vec<u8>,
    /// Until the device has taken all.
    _room: Option<OwnedSemaphorePermit>,
}

struct UsbDevice {
    viewers: Viewers,
    device: Connected,
    news: mpsc::UnboundedReceiver<News>,
    outbox: Outbox,
    /// How much has come from the client in all.
    received: u64,
    /// The number of the last request.
    last: u32,
    programs: HashMap<u32, Program>,
    running: HashMap<u32, Running>,
}

impl UsbDevice {
    /// Until the device is gone.
    async fn serve(mut self, mut happens: mpsc::UnboundedReceiver<Event>) {
        loop {
            tokio::select! {
                event = happens.recv() => match event {
                    Some(Event::Starts(connection, program)) => {
                        self.programs.insert(connection, program);
                    }
                    Some(Event::Wants(connection, request, data)) => {
                        self.start(connection, &request, data);
                    }
                    Some(Event::Ends(connection)) => self.end(connection),
                    None => break,
                },
                news = self.news.recv() => match news {
                    Some(News::Usb(request, what)) => self.hear(request, what),
                    Some(News::Port(_)) => {}
                    None => break,
                },
            }
            while let Some((request, what)) = self.outbox.take() {
                self.viewers.tell_usb(&self.device, request, what);
            }
        }
        for (_, running) in std::mem::take(&mut self.running) {
            self.answer(running, UsbStatus::Gone, 0);
        }
    }

    fn start(&mut self, connection: u32, request: &UsbRequest, data: Data) {
        let interface = match request.what {
            UsbWish::Choose => request.endpoint,
            _ => request.value,
        };
        let what = match request.what {
            UsbWish::Transfer => UsbEvent::Transfer(transfer_of(request)),
            UsbWish::Cancel => return self.cancel(connection, request.number),
            UsbWish::Claim => UsbEvent::Claim(interface),
            UsbWish::Release => UsbEvent::Release(interface),
            UsbWish::Choose => UsbEvent::Choose {
                interface,
                setting: request.value,
            },
            UsbWish::Configure => UsbEvent::Configure(request.value),
            UsbWish::Clear => UsbEvent::Clear(request.endpoint),
            UsbWish::Reset => UsbEvent::Reset,
        };
        let is_in = request.what == UsbWish::Transfer && transfer_of(request).is_in();
        let (data, room) = data.unzip();
        let running = Running {
            connection,
            number: request.number,
            what: request.what,
            interface,
            is_in,
            data: Vec::new(),
            _room: room,
        };
        let file = self.file_of(connection);
        let has = |(number, program): (&u32, &Program)| {
            (
                Some(*number) == file,
                program.interfaces.contains(&interface),
            )
        };
        let owned = self.programs.iter().map(has).find(|(_, has)| *has);
        // Fae knows some answers itself.
        let known = match (request.what, owned) {
            (UsbWish::Claim | UsbWish::Release | UsbWish::Choose, Some((false, _))) => {
                Some(UsbStatus::Busy)
            }
            (UsbWish::Claim, Some((true, _))) => Some(UsbStatus::Done),
            (UsbWish::Release | UsbWish::Choose, None) => Some(UsbStatus::Failed),
            _ => None,
        };
        if let Some(status) = known {
            return self.answer(running, status, 0);
        }
        self.last = self.last.wrapping_add(1).max(1);
        self.running.insert(self.last, running);
        self.outbox.add(self.last, what);
        self.outbox.add_data(self.last, &data.unwrap_or_default());
    }

    fn file_of(&self, connection: u32) -> Option<u32> {
        Some(self.programs.get(&connection)?.file)
    }

    /// Those of a program with this number, or all of a connection.
    fn cancel_all(&mut self, is_meant: impl Fn(&Running) -> bool) {
        for (request, running) in &self.running {
            if running.what == UsbWish::Transfer && is_meant(running) {
                self.outbox.add(*request, UsbEvent::Cancel);
            }
        }
    }

    fn cancel(&mut self, connection: u32, number: u64) {
        self.cancel_all(|running| running.connection == connection && running.number == number);
    }

    /// The program has closed this connection.
    fn end(&mut self, connection: u32) {
        self.cancel_all(|running| running.connection == connection);
        let Some(program) = self.programs.remove(&connection) else {
            return;
        };
        for interface in program.interfaces {
            // Nobody waits for the answer.
            self.outbox.add(0, UsbEvent::Release(interface));
        }
    }

    fn hear(&mut self, request: u32, what: UsbEvent) {
        if let UsbEvent::Received(bytes) = what {
            return self.outbox.arrived(bytes);
        }
        self.received += what.weight();
        let received = UsbEvent::Received(self.received);
        self.viewers.tell_usb(&self.device, 0, received);
        match what {
            UsbEvent::Data(data) => {
                if let Some(running) = self.running.get_mut(&request)
                    && running.data.len() + data.len() <= LARGEST_TRANSFER as usize
                {
                    running.data.extend_from_slice(&data);
                }
            }
            UsbEvent::Done { status, length } => {
                if let Some(running) = self.running.remove(&request) {
                    self.answer(running, status, length);
                }
            }
            // The others are for the client.
            _ => {}
        }
    }

    fn answer(&mut self, running: Running, status: UsbStatus, length: u32) {
        let is_transfer = running.what == UsbWish::Transfer;
        if status == UsbStatus::Done && !is_transfer {
            let file = self.file_of(running.connection);
            let program = file.and_then(|file| self.programs.get_mut(&file));
            match (running.what, program) {
                (UsbWish::Claim, Some(program)) => {
                    program.interfaces.insert(running.interface);
                }
                // The program has gone while the client did it.
                (UsbWish::Claim, None) => {
                    self.outbox.add(0, UsbEvent::Release(running.interface));
                }
                (UsbWish::Release, Some(program)) => {
                    program.interfaces.remove(&running.interface);
                }
                _ => {}
            }
        }
        let length = if running.is_in {
            running.data.len() as u32
        } else {
            length
        };
        let result = UsbResult {
            number: running.number,
            status: error_for(status, is_transfer),
            length,
        };
        if let Some(program) = self.programs.get(&running.connection) {
            // It may have just gone.
            let _ = program.results.send((result, running.data));
        }
    }
}

/// What the kernel would say.
fn error_for(status: UsbStatus, is_transfer: bool) -> i32 {
    let error = match status {
        UsbStatus::Done => return 0,
        UsbStatus::Cancelled => Errno::NOENT,
        UsbStatus::Stalled => Errno::PIPE,
        UsbStatus::Gone if is_transfer => Errno::SHUTDOWN,
        UsbStatus::Gone => Errno::NODEV,
        UsbStatus::Failed if is_transfer => Errno::PROTO,
        UsbStatus::Failed => Errno::IO,
        UsbStatus::Busy => Errno::BUSY,
    };
    -error.raw_os_error()
}

#[cfg(test)]
mod tests {
    use super::super::viewers::tests::{join, nobody};
    use super::*;
    use fae_protocol::{Device, DeviceKind, ToClient, Usb};
    use std::time::Duration;
    use tokio::sync::mpsc::Receiver;
    use tokio::time::timeout;

    const PATIENCE: Duration = Duration::from_secs(5);

    /// The descriptor of a device that has no configurations.
    const DEVICE: [u8; 18] = [
        18, 1, 0, 2, 0, 0, 0, 64, 0x50, 0x1d, 0x18, 0x60, 0, 1, 1, 2, 3, 0,
    ];

    async fn connect(path: &Path, file: i32) -> (UnixStream, i32) {
        let mut stream = UnixStream::connect(path).await.unwrap();
        let hello = [500, file].map(i32::to_ne_bytes);
        stream.write_all(hello.as_flattened()).await.unwrap();
        let answer = timeout(PATIENCE, stream.read_i32_le()).await.unwrap();
        (stream, answer.unwrap())
    }

    async fn ask(stream: &mut UnixStream, first: [u32; 4], number: u64, data: &[u8]) {
        let mut request = first.map(u32::to_ne_bytes).as_flattened().to_vec();
        request.extend(number.to_ne_bytes());
        request.extend([0; 8]);
        request.extend(data);
        stream.write_all(&request).await.unwrap();
    }

    /// The number, the status and the data.
    async fn answer(stream: &mut UnixStream, is_in: bool) -> (u64, i32, Vec<u8>) {
        let read = async {
            let number = stream.read_u64_le().await.unwrap();
            let status = stream.read_i32_le().await.unwrap();
            let length = stream.read_u32_le().await.unwrap();
            let mut data = vec![0; if is_in { length as usize } else { 0 }];
            stream.read_exact(&mut data).await.unwrap();
            (number, status, data)
        };
        timeout(PATIENCE, read).await.unwrap()
    }

    /// What the client hears next, and the number of the request.
    async fn told(messages: &mut Receiver<Arc<[u8]>>) -> (u32, UsbEvent<'static>) {
        loop {
            let bytes = timeout(PATIENCE, messages.recv()).await.unwrap().unwrap();
            let message = fae_protocol::receive(&mut &bytes[..]).await;
            let message = message.unwrap().unwrap();
            let Ok(Some(ToClient::Usb(usb))) = message.to_client() else {
                panic!("this isn't about a USB device");
            };
            if !matches!(usb.what, UsbEvent::Received(_)) {
                return (usb.request, usb.what.into_owned());
            }
        }
    }

    #[tokio::test]
    async fn programs_share_a_device() {
        let folder = std::env::temp_dir().join(format!("fae-usb-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let viewers = nobody();
        let (person, mut messages) = join(&viewers);
        let tell = |request, what| {
            let device = 3;
            let usb = Usb {
                device,
                request,
                what,
            };
            viewers.usb_tells(person.id, usb);
        };
        let done = |length| UsbEvent::Done {
            status: UsbStatus::Done,
            length,
        };
        let devices = UsbDevices::start(&folder, viewers.clone()).unwrap();
        let about = fae_protocol::UsbDevice {
            descriptors: &DEVICE,
            configuration: 0,
            speed: 12_000,
            manufacturer: "Fae",
            serial_number: "",
        };
        let device = Device {
            number: 3,
            name: "A board",
            vendor: 1,
            product: 2,
            kind: DeviceKind::Usb(about),
        };
        viewers.set_devices(person.id, &[device]);
        let marker = folder.join("usb/usb500");
        while !marker.exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let read = |name| std::fs::read(folder.join("usb").join(name)).unwrap();
        assert_eq!(read("devices/250-1/idVendor"), b"1d50\n");
        assert_eq!(read("bus/250/001"), DEVICE);

        let path = devices.served.path();
        let (mut one, file) = connect(path, 0).await;
        let (mut other, _) = connect(path, 0).await;
        // The first claims an interface through another connection, and then nobody else can.
        let (mut waits, _) = connect(path, file).await;
        ask(&mut waits, [2, 0, 1, 0], 0, b"").await;
        let (claim, what) = told(&mut messages).await;
        assert_eq!(what, UsbEvent::Claim(1));
        tell(claim, done(0));
        assert_eq!(answer(&mut waits, false).await, (0, 0, vec![]));
        ask(&mut other, [2, 0, 1, 0], 4, b"").await;
        let busy = -Errno::BUSY.raw_os_error();
        assert_eq!(answer(&mut other, false).await, (4, busy, vec![]));

        ask(&mut one, [0, 1, 0, 5], 7, b"hello").await;
        let (out, what) = told(&mut messages).await;
        let transfer = |endpoint| {
            UsbEvent::Transfer(UsbTransfer {
                endpoint,
                length: 5,
                setup: [0; 8],
            })
        };
        assert_eq!(what, transfer(1));
        let data = UsbEvent::Data(b"hello".into());
        assert_eq!(told(&mut messages).await, (out, data));
        ask(&mut one, [0, 0x81, 0, 5], 8, b"").await;
        let (back, what) = told(&mut messages).await;
        assert_eq!(what, transfer(0x81));
        tell(back, UsbEvent::Data(b"back".into()));
        tell(back, done(4));
        tell(out, done(5));
        assert_eq!(answer(&mut one, true).await, (8, 0, b"back".to_vec()));
        assert_eq!(answer(&mut one, false).await, (7, 0, vec![]));

        // What a program had is free when it ends.
        ask(&mut one, [0, 0x81, 0, 5], 9, b"").await;
        let (last, _) = told(&mut messages).await;
        drop(one);
        assert_eq!(told(&mut messages).await, (last, UsbEvent::Cancel));
        assert_eq!(told(&mut messages).await, (0, UsbEvent::Release(1)));

        // Unplugging it ends what the others wait for.
        ask(&mut other, [0, 0x81, 0, 5], 10, b"").await;
        told(&mut messages).await;
        viewers.set_devices(person.id, &[]);
        let gone = -Errno::SHUTDOWN.raw_os_error();
        assert_eq!(answer(&mut other, true).await, (10, gone, vec![]));
        assert_eq!(other.read(&mut [0]).await.unwrap(), 0);
        while folder.join("usb/devices/250-1").exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        drop(devices);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
