//! One of this computer's USB devices, for programs in the desktop that talk to it themselves.

use crate::session::Remote;
use fae_protocol::{Outbox, ToServer, Usb, UsbDevice, UsbEvent, UsbStatus, UsbTransfer};
use futures_util::StreamExt;
use nusb::descriptors::TransferType;
use nusb::hotplug::{HotplugEvent, HotplugWatch};
use nusb::transfer::{
    Buffer, Bulk, BulkOrInterrupt, Completion, ControlIn, ControlOut, ControlType,
};
use nusb::transfer::{Direction, EndpointDirection, In, Interrupt, Out, Recipient, TransferError};
use nusb::{Device, DeviceInfo, Endpoint, ErrorKind, Interface, MaybeFuture, Speed};
use std::collections::{HashMap, VecDeque};
use std::future::poll_fn;
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::JoinHandle;

/// The most that can be on its way for all programs together, in bytes. Programs may only wait for
/// less, but a device shouldn't take up this computer's memory.
const MOST: u64 = 64 << 20;

/// Devices answer sooner, and programs stop waiting for themselves.
const CONTROL_TIME: Duration = Duration::from_secs(60);

/// A USB device of this computer.
#[derive(Debug, Clone)]
pub struct Found {
    pub name: String,
    pub vendor: u16,
    pub product: u16,
    info: Box<DeviceInfo>,
}

impl PartialEq for Found {
    fn eq(&self, other: &Self) -> bool {
        self.info.id() == other.info.id()
    }
}

/// All that programs talk to themselves. The system has its own ways for the others, such as
/// keyboards and disks, and Fae has for some.
pub fn find() -> Vec<Found> {
    let Ok(all) = nusb::list_devices().wait() else {
        return Vec::new();
    };
    let ours = all.filter(|info| {
        let mut classes = info.interfaces().map(|interface| interface.class());
        info.class() != HUB && classes.any(|class| OWN_WAYS.contains(&class))
    });
    let mut found: Vec<_> = ours
        .map(|info| {
            let name = info.product_string().unwrap_or_default().trim();
            let (vendor, product) = (info.vendor_id(), info.product_id());
            Found {
                name: match name {
                    "" => format!("USB device {vendor:04x}:{product:04x}"),
                    name => name.to_owned(),
                },
                vendor,
                product,
                info: Box::new(info),
            }
        })
        .collect();
    found.sort_by(|one, other| one.name.cmp(&other.name));
    found
}

const HUB: u8 = 9;

/// The classes of interfaces that have no driver in most systems: cameras for photos, printers,
/// those for finding errors and for updates, and those that makers design themselves.
const OWN_WAYS: [u8; 5] = [0x06, 0x07, 0xdc, 0xfe, 0xff];

/// What the desktop wants, with the number of the request.
pub type Wish = (u32, UsbEvent<'static>);

/// A device that programs in the desktop can use.
pub struct Offer {
    found: Found,
    device: Device,
    descriptors: Vec<u8>,
}

impl Offer {
    /// Returns what to tell the person if this doesn't work.
    pub fn new(found: Found) -> Result<Self, String> {
        let device = found.info.open().wait().map_err(|reason| {
            let name = &found.name;
            match reason.kind() {
                ErrorKind::PermissionDenied => {
                    format!("You don\u{2019}t have permission to use {name} on this computer.")
                }
                ErrorKind::Busy => format!("Another program is using {name}."),
                _ => format!("{name} can\u{2019}t be used: {reason}."),
            }
        })?;
        let mut descriptors = device.device_descriptor().as_bytes().to_vec();
        for configuration in device.configurations() {
            descriptors.extend_from_slice(configuration.as_bytes());
        }
        Ok(Self {
            found,
            device,
            descriptors,
        })
    }

    pub fn about(&self) -> UsbDevice<'_> {
        let info = &self.found.info;
        let configuration = self.device.active_configuration();
        UsbDevice {
            descriptors: &self.descriptors,
            configuration: configuration.map_or(0, |now| now.configuration_value()),
            speed: match info.speed() {
                Some(Speed::Low) => 1_500,
                Some(Speed::Full) => 12_000,
                Some(Speed::Super) => 5_000_000,
                Some(Speed::SuperPlus) => 10_000_000,
                _ => 480_000,
            },
            manufacturer: info.manufacturer_string().unwrap_or_default(),
            serial_number: info.serial_number().unwrap_or_default(),
        }
    }

    /// Does what comes from this until its other side is dropped. `on_gone` is called when someone
    /// unplugs the device. `number` is what the desktop knows it by.
    pub fn start(
        &self,
        number: u8,
        remote: Remote,
        on_gone: impl FnOnce() + Send + 'static,
    ) -> UnboundedSender<Wish> {
        let (wishes, coming) = unbounded_channel();
        let (device, id) = (self.device.clone(), self.found.info.id());
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread().build();
            let Ok(runtime) = runtime else {
                return on_gone();
            };
            let (finished, results) = unbounded_channel();
            let worker = Worker {
                device,
                number,
                remote,
                outbox: Outbox::default(),
                received: 0,
                interfaces: HashMap::new(),
                queues: HashMap::new(),
                running: HashMap::new(),
                finished,
            };
            // Without this, only failing requests tell that the device is gone.
            let watch = nusb::watch_devices().ok();
            let unplugged = async move {
                let is_it = |event| matches!(event, HotplugEvent::Disconnected(one) if one == id);
                wait_for(watch, is_it).await;
            };
            let local = tokio::task::LocalSet::new();
            let is_gone = local.block_on(&runtime, async {
                tokio::select! {
                    () = worker.serve(coming, results) => false,
                    () = unplugged => true,
                }
            });
            if is_gone {
                on_gone();
            }
        });
        wishes
    }
}

async fn wait_for(watch: Option<HotplugWatch>, is_it: impl Fn(HotplugEvent) -> bool) {
    if let Some(mut watch) = watch {
        while let Some(event) = watch.next().await {
            if is_it(event) {
                return;
            }
        }
    }
    std::future::pending().await
}

/// What is done, with what has come from the device.
struct Finished {
    request: u32,
    status: UsbStatus,
    length: usize,
    data: Vec<u8>,
}

impl Finished {
    fn without_data(request: u32, status: UsbStatus) -> Self {
        Self {
            request,
            status,
            length: 0,
            data: Vec::new(),
        }
    }
}

/// What an endpoint has to do.
enum Order {
    Transfer(Job),
    Cancel(u32),
    Clear(u32),
}

struct Job {
    request: u32,
    what: UsbTransfer,
    data: Vec<u8>,
    /// Only for control.
    way: Option<Way>,
}

/// What passes on the requests to the device itself. Windows only does it for programs that have one
/// of the interfaces.
#[cfg(windows)]
type Way = Interface;
#[cfg(not(windows))]
type Way = Device;

/// An endpoint that is in use. It gives up its transfers when nobody can send orders.
struct Queue {
    orders: UnboundedSender<Order>,
    task: JoinHandle<()>,
    interface: Option<u8>,
}

struct Worker {
    device: Device,
    number: u8,
    remote: Remote,
    outbox: Outbox,
    /// How much has come from the desktop in all.
    received: u64,
    interfaces: HashMap<u8, Interface>,
    queues: HashMap<u8, Queue>,
    /// The transfers that aren't done, with their data as far as it is here.
    running: HashMap<u32, (UsbTransfer, Vec<u8>)>,
    finished: UnboundedSender<Finished>,
}

impl Worker {
    async fn serve(
        mut self,
        mut coming: UnboundedReceiver<Wish>,
        mut results: UnboundedReceiver<Finished>,
    ) {
        loop {
            tokio::select! {
                wish = coming.recv() => {
                    let Some((request, what)) = wish else { return };
                    self.hear(request, what).await;
                }
                Some(done) = results.recv() => self.finish(&done),
            }
            while let Some((request, what)) = self.outbox.take() {
                self.tell(request, what);
            }
        }
    }

    fn tell(&self, request: u32, what: UsbEvent) {
        self.remote.send(ToServer::Usb(Usb {
            device: self.number,
            request,
            what,
        }));
    }

    fn finish(&mut self, done: &Finished) {
        self.running.remove(&done.request);
        self.outbox.add_data(done.request, &done.data);
        let what = UsbEvent::Done {
            status: done.status,
            length: done.length as u32,
        };
        self.outbox.add(done.request, what);
    }

    async fn hear(&mut self, request: u32, what: UsbEvent<'static>) {
        if let UsbEvent::Received(bytes) = what {
            return self.outbox.arrived(bytes);
        }
        self.received += what.weight();
        self.tell(0, UsbEvent::Received(self.received));
        let result = match what {
            UsbEvent::Transfer(transfer) => return self.begin(request, transfer),
            UsbEvent::Data(data) => return self.add(request, &data),
            UsbEvent::Cancel => return self.cancel(request),
            UsbEvent::Clear(endpoint) => {
                let queue = self.queue(endpoint);
                match queue.map(|queue| queue.orders.send(Order::Clear(request))) {
                    // The task answers.
                    Ok(Ok(())) => return,
                    Ok(Err(_)) => Err(UsbStatus::Failed),
                    Err(status) => Err(status),
                }
            }
            UsbEvent::Claim(interface) => self.claim(interface),
            UsbEvent::Release(interface) => {
                self.stop(|one| one == Some(interface)).await;
                self.interfaces.remove(&interface);
                Ok(())
            }
            UsbEvent::Choose { interface, setting } => {
                self.stop(|one| one == Some(interface)).await;
                match self.interfaces.get(&interface) {
                    Some(interface) => status(interface.set_alt_setting(setting).wait()),
                    None => Err(UsbStatus::Failed),
                }
            }
            UsbEvent::Configure(configuration) => self.configure(configuration).await,
            UsbEvent::Reset => {
                self.stop(|_| true).await;
                status(self.device.reset().wait())
            }
            UsbEvent::Done { .. } | UsbEvent::Received(_) => return,
        };
        let status = result.err().unwrap_or(UsbStatus::Done);
        self.finish(&Finished::without_data(request, status));
    }

    fn claim(&mut self, number: u8) -> Result<(), UsbStatus> {
        if !self.interfaces.contains_key(&number) {
            let interface = self.device.detach_and_claim_interface(number).wait();
            let interface = interface.map_err(|reason| status_of(reason.kind()))?;
            self.interfaces.insert(number, interface);
        }
        Ok(())
    }

    async fn configure(&mut self, configuration: u8) -> Result<(), UsbStatus> {
        let now = self.device.active_configuration();
        // Programs often ask for the one that is there, and others may use the device.
        if now.is_ok_and(|now| now.configuration_value() == configuration) {
            return Ok(());
        }
        self.stop(|_| true).await;
        self.interfaces.clear();
        status(self.device.set_configuration(configuration).wait())
    }

    /// Ends the endpoints of these interfaces. Their transfers are cancelled.
    async fn stop(&mut self, is_meant: impl Fn(Option<u8>) -> bool) {
        for (_, queue) in self.queues.extract_if(|_, queue| is_meant(queue.interface)) {
            drop(queue.orders);
            // It only fails if it panics, and then it has ended too.
            let _ = queue.task.await;
        }
    }

    fn begin(&mut self, request: u32, transfer: UsbTransfer) {
        let lengths = self.running.values().map(|(one, _)| u64::from(one.length));
        if lengths.sum::<u64>() + u64::from(transfer.length) > MOST {
            return self.finish(&Finished::without_data(request, UsbStatus::Failed));
        }
        self.running.insert(request, (transfer, Vec::new()));
        self.add(request, &[]);
    }

    /// The transfer starts once all its data is here.
    fn add(&mut self, request: u32, more: &[u8]) {
        let Some((transfer, data)) = self.running.get_mut(&request) else {
            return;
        };
        data.extend_from_slice(more);
        if !transfer.is_in() && data.len() < transfer.length as usize {
            return;
        }
        let (what, data) = (*transfer, std::mem::take(data));
        let job = self.way(&what).map(|way| Job {
            request,
            what,
            data,
            way,
        });
        let endpoint = if what.is_control() { 0 } else { what.endpoint };
        let sent = job.and_then(|job| {
            let queue = self.queue(endpoint)?;
            let sent = queue.orders.send(Order::Transfer(job));
            sent.map_err(|_| UsbStatus::Failed)
        });
        if let Err(status) = sent {
            self.finish(&Finished::without_data(request, status));
        }
    }

    fn way(&self, transfer: &UsbTransfer) -> Result<Option<Way>, UsbStatus> {
        if !transfer.is_control() {
            return Ok(None);
        }
        #[cfg(not(windows))]
        return Ok(Some(self.device.clone()));
        #[cfg(windows)]
        if let Some(interface) = self.interfaces.values().next() {
            return Ok(Some(interface.clone()));
        }
        #[cfg(windows)]
        {
            let configuration = self.device.active_configuration();
            let configuration = configuration.map_err(|_| UsbStatus::Failed)?;
            let mut interfaces = configuration.interfaces();
            let found = interfaces.find_map(|interface| {
                let number = interface.interface_number();
                self.device.claim_interface(number).wait().ok()
            });
            found.map(Some).ok_or(UsbStatus::Busy)
        }
    }

    fn cancel(&mut self, request: u32) {
        let Some((transfer, _)) = self.running.get(&request) else {
            return;
        };
        let endpoint = if transfer.is_control() {
            0
        } else {
            transfer.endpoint
        };
        if let Some(queue) = self.queues.get(&endpoint) {
            let _ = queue.orders.send(Order::Cancel(request));
        }
    }

    /// What passes on orders to this endpoint. Zero is for control.
    fn queue(&mut self, endpoint: u8) -> Result<&Queue, UsbStatus> {
        if !self.queues.contains_key(&endpoint) {
            let queue = self.open(endpoint)?;
            self.queues.insert(endpoint, queue);
        }
        self.queues.get(&endpoint).ok_or(UsbStatus::Failed)
    }

    fn open(&self, endpoint: u8) -> Result<Queue, UsbStatus> {
        let (orders, coming) = unbounded_channel();
        let results = self.finished.clone();
        if endpoint == 0 {
            return Ok(Queue {
                orders,
                task: tokio::task::spawn_local(control(coming, results)),
                interface: None,
            });
        }
        let mut found = self.interfaces.values().filter_map(|interface| {
            let now = interface.descriptor()?;
            let mut all = now.endpoints();
            let one = all.find(|one| one.address() == endpoint)?;
            Some((interface, one.transfer_type(), one.direction()))
        });
        let (interface, kind, direction) = found.next().ok_or(UsbStatus::Failed)?;
        let task = match (kind, direction) {
            (TransferType::Bulk, Direction::In) => {
                start::<Bulk, In>(interface, endpoint, coming, results)
            }
            (TransferType::Bulk, Direction::Out) => {
                start::<Bulk, Out>(interface, endpoint, coming, results)
            }
            (TransferType::Interrupt, Direction::In) => {
                start::<Interrupt, In>(interface, endpoint, coming, results)
            }
            (TransferType::Interrupt, Direction::Out) => {
                start::<Interrupt, Out>(interface, endpoint, coming, results)
            }
            _ => Err(UsbStatus::Failed),
        };
        Ok(Queue {
            orders,
            task: task?,
            interface: Some(interface.interface_number()),
        })
    }
}

fn status_of(kind: ErrorKind) -> UsbStatus {
    match kind {
        ErrorKind::Disconnected => UsbStatus::Gone,
        ErrorKind::Busy => UsbStatus::Busy,
        _ => UsbStatus::Failed,
    }
}

fn status(result: Result<(), nusb::Error>) -> Result<(), UsbStatus> {
    result.map_err(|reason| status_of(reason.kind()))
}

fn status_after(result: Result<(), TransferError>) -> UsbStatus {
    match result {
        Ok(()) => UsbStatus::Done,
        Err(TransferError::Cancelled) => UsbStatus::Cancelled,
        Err(TransferError::Stall) => UsbStatus::Stalled,
        Err(TransferError::Disconnected) => UsbStatus::Gone,
        Err(_) => UsbStatus::Failed,
    }
}

/// Everything goes through endpoint zero in order, one after the other.
async fn control(mut orders: UnboundedReceiver<Order>, results: UnboundedSender<Finished>) {
    // It fails when the device isn't used any more.
    let finish = |done| _ = results.send(done);
    let cancelled = |request| Finished::without_data(request, UsbStatus::Cancelled);
    let mut waiting = VecDeque::new();
    loop {
        let job: Job = match waiting.pop_front() {
            Some(job) => job,
            None => match orders.recv().await {
                Some(Order::Transfer(job)) => job,
                Some(Order::Cancel(_)) => continue,
                Some(Order::Clear(request)) => {
                    finish(Finished::without_data(request, UsbStatus::Done));
                    continue;
                }
                None => return,
            },
        };
        let request = job.request;
        let mut work = std::pin::pin!(ask(job));
        loop {
            let order = tokio::select! {
                done = &mut work => {
                    finish(done);
                    break;
                }
                order = orders.recv() => order,
            };
            match order {
                Some(Order::Transfer(job)) => waiting.push_back(job),
                Some(Order::Cancel(one)) if one == request => {
                    finish(cancelled(request));
                    break;
                }
                Some(Order::Cancel(one)) => {
                    if let Some(at) = waiting.iter().position(|job| job.request == one) {
                        waiting.remove(at);
                        finish(cancelled(one));
                    }
                }
                Some(Order::Clear(request)) => {
                    finish(Finished::without_data(request, UsbStatus::Done));
                }
                None => {
                    finish(cancelled(request));
                    for job in waiting {
                        finish(cancelled(job.request));
                    }
                    return;
                }
            }
        }
    }
}

async fn ask(job: Job) -> Finished {
    let [kind, request, setup @ ..] = job.what.setup;
    let word = |at: usize| u16::from_le_bytes([setup[at], setup[at + 1]]);
    let (value, index) = (word(0), word(2));
    let control_type = match kind >> 5 & 3 {
        0 => ControlType::Standard,
        1 => ControlType::Class,
        _ => ControlType::Vendor,
    };
    let recipient = match kind & 0x1f {
        0 => Recipient::Device,
        1 => Recipient::Interface,
        2 => Recipient::Endpoint,
        _ => Recipient::Other,
    };
    let failed = Finished::without_data(job.request, UsbStatus::Failed);
    let Some(way) = job.way else { return failed };
    let result = if job.what.is_in() {
        let what = ControlIn {
            control_type,
            recipient,
            request,
            value,
            index,
            length: word(4),
        };
        way.control_in(what, CONTROL_TIME).await
    } else {
        let what = ControlOut {
            control_type,
            recipient,
            request,
            value,
            index,
            data: &job.data,
        };
        way.control_out(what, CONTROL_TIME)
            .await
            .map(|()| Vec::new())
    };
    match result {
        Ok(data) => Finished {
            length: data.len().max(job.data.len()),
            data,
            status: UsbStatus::Done,
            ..failed
        },
        Err(reason) => Finished {
            status: status_after(Err(reason)),
            ..failed
        },
    }
}

fn start<T: BulkOrInterrupt + 'static, D: EndpointDirection + 'static>(
    interface: &Interface,
    address: u8,
    orders: UnboundedReceiver<Order>,
    results: UnboundedSender<Finished>,
) -> Result<JoinHandle<()>, UsbStatus> {
    let endpoint = interface.endpoint::<T, D>(address);
    let endpoint = endpoint.map_err(|reason| status_of(reason.kind()))?;
    let transfers = Transfers {
        endpoint,
        is_in: address & 0x80 != 0,
        sent: VecDeque::new(),
        results,
    };
    Ok(tokio::task::spawn_local(transfers.serve(orders)))
}

/// Those of one endpoint. The device has them all at once, so that there is no pause in between.
struct Transfers<T: BulkOrInterrupt, D: EndpointDirection> {
    endpoint: Endpoint<T, D>,
    is_in: bool,
    /// The numbers of the requests and how much they want, in the order of the endpoint.
    sent: VecDeque<(u32, usize)>,
    results: UnboundedSender<Finished>,
}

impl<T: BulkOrInterrupt, D: EndpointDirection> Transfers<T, D> {
    async fn serve(mut self, mut orders: UnboundedReceiver<Order>) {
        loop {
            tokio::select! {
                order = orders.recv() => match order {
                    Some(Order::Transfer(job)) => {
                        let length = job.what.length as usize;
                        let buffer = if self.is_in {
                            // It has to be a multiple of what the device sends at once.
                            let packet = self.endpoint.max_packet_size().max(1);
                            Buffer::new(length.max(1).next_multiple_of(packet))
                        } else {
                            job.data.into()
                        };
                        self.submit(job.request, length, buffer);
                    }
                    Some(Order::Cancel(request)) => {
                        if self.sent.iter().any(|(one, _)| *one == request) {
                            let others = self.recall(|one| one == request).await;
                            self.send_again(others);
                        }
                    }
                    Some(Order::Clear(request)) => {
                        let others = self.recall(|_| false).await;
                        let result = status(self.endpoint.clear_halt().wait());
                        let status = result.err().unwrap_or(UsbStatus::Done);
                        // It fails when the device isn't used any more.
                        let _ = self.results.send(Finished::without_data(request, status));
                        self.send_again(others);
                    }
                    None => break,
                },
                done = poll_fn(|context| self.endpoint.poll_next_complete(context)),
                    if !self.sent.is_empty() =>
                {
                    if let Some((request, length)) = self.sent.pop_front() {
                        self.finish(request, length, done);
                    }
                }
            }
        }
        self.recall(|_| true).await;
    }

    fn submit(&mut self, request: u32, length: usize, buffer: Buffer) {
        self.endpoint.submit(buffer);
        self.sent.push_back((request, length));
    }

    fn finish(&self, request: u32, length: usize, done: Completion) {
        let took = done.actual_len.min(length);
        let mut data = Vec::new();
        if self.is_in {
            data = done.buffer.into_vec();
            data.truncate(took);
        }
        let _ = self.results.send(Finished {
            request,
            status: status_after(done.status),
            length: took,
            data,
        });
    }

    /// Takes everything back, because systems can't do it for a single one. Returns those that nobody
    /// has cancelled and the device hasn't started.
    async fn recall(&mut self, is_cancelled: impl Fn(u32) -> bool) -> Vec<(u32, usize, Buffer)> {
        self.endpoint.cancel_all();
        let mut others = Vec::new();
        while let Some((request, length)) = self.sent.pop_front() {
            let mut done = self.endpoint.next_complete().await;
            let was_cancelled = done.status == Err(TransferError::Cancelled);
            if was_cancelled && !is_cancelled(request) {
                if done.actual_len == 0 {
                    others.push((request, length, done.buffer));
                    continue;
                }
                // Then it is a short one, because the device won't send this again.
                done.status = Ok(());
            }
            self.finish(request, length, done);
        }
        others
    }

    fn send_again(&mut self, others: Vec<(u32, usize, Buffer)>) {
        for (request, length, buffer) in others {
            let buffer = if self.is_in {
                Buffer::new(buffer.requested_len())
            } else {
                buffer
            };
            self.submit(request, length, buffer);
        }
    }
}
