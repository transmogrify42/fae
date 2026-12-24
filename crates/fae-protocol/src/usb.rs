//! What programs in the desktop and people's USB devices tell each other.

use crate::messages_capnp::UsbStatus as WireStatus;
use crate::messages_capnp::usb;
use crate::{PART, Pace};
use capnp::Error;
use std::borrow::Cow;
use std::collections::VecDeque;
use std::time::Instant;

#[derive(Debug, Clone, PartialEq)]
pub struct Usb<'a> {
    pub device: u8,
    /// The desktop chooses it, and `Done` has the same. Zero for `Received`.
    pub request: u32,
    pub what: UsbEvent<'a>,
}

/// The desktop sends requests, and the client answers all but `Cancel` with `Done`.
#[derive(Debug, Clone, PartialEq)]
pub enum UsbEvent<'a> {
    Transfer(UsbTransfer),
    Cancel,
    /// The number of an interface.
    Claim(u8),
    Release(u8),
    Choose {
        interface: u8,
        setting: u8,
    },
    Configure(u8),
    /// This endpoint has stopped, and should go on.
    Clear(u8),
    Reset,
    /// `length` is how much of the transfer the device has taken or given.
    Done {
        status: UsbStatus,
        length: u32,
    },
    /// At most [`PART`] of a transfer: after `Transfer` if it goes to the device, else before `Done`.
    Data(Cow<'a, [u8]>),
    /// In both directions: how much has arrived for this device in all. [`UsbEvent::weight`] is how
    /// much each of the others counts.
    Received(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsbTransfer {
    /// As in the descriptors, or zero for control.
    pub endpoint: u8,
    pub length: u32,
    /// Only for control.
    pub setup: [u8; 8],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsbStatus {
    Done,
    Cancelled,
    /// The device doesn't want this.
    Stalled,
    Gone,
    Failed,
    /// Another program has it.
    Busy,
}

impl UsbTransfer {
    pub fn is_control(&self) -> bool {
        self.endpoint & 0x7f == 0
    }

    /// Whether the data comes from the device.
    pub fn is_in(&self) -> bool {
        let direction = if self.is_control() {
            self.setup[0]
        } else {
            self.endpoint
        };
        direction & 0x80 != 0
    }
}

impl UsbEvent<'_> {
    pub fn into_owned(self) -> UsbEvent<'static> {
        match self {
            Self::Data(data) => UsbEvent::Data(data.into_owned().into()),
            Self::Transfer(transfer) => UsbEvent::Transfer(transfer),
            Self::Cancel => UsbEvent::Cancel,
            Self::Claim(interface) => UsbEvent::Claim(interface),
            Self::Release(interface) => UsbEvent::Release(interface),
            Self::Choose { interface, setting } => UsbEvent::Choose { interface, setting },
            Self::Configure(configuration) => UsbEvent::Configure(configuration),
            Self::Clear(endpoint) => UsbEvent::Clear(endpoint),
            Self::Reset => UsbEvent::Reset,
            Self::Done { status, length } => UsbEvent::Done { status, length },
            Self::Received(bytes) => UsbEvent::Received(bytes),
        }
    }

    pub fn weight(&self) -> u64 {
        match self {
            Self::Data(data) => data.len() as u64 + 1,
            Self::Received(_) => 0,
            _ => 1,
        }
    }
}

impl<'a> Usb<'a> {
    /// None if this version doesn't know what happens.
    pub(crate) fn read(from: usb::Reader<'a>) -> Result<Option<Self>, Error> {
        use usb::Which;
        let Ok(which) = from.which() else {
            return Ok(None);
        };
        let what = match which {
            Which::Transfer(transfer) => {
                let transfer = transfer?;
                UsbEvent::Transfer(UsbTransfer {
                    endpoint: transfer.get_endpoint(),
                    length: transfer.get_length(),
                    setup: transfer.get_setup()?.try_into().unwrap_or_default(),
                })
            }
            Which::Cancel(()) => UsbEvent::Cancel,
            Which::Claim(interface) => UsbEvent::Claim(interface),
            Which::Release(interface) => UsbEvent::Release(interface),
            Which::Choose(chosen) => {
                let chosen = chosen?;
                UsbEvent::Choose {
                    interface: chosen.get_interface(),
                    setting: chosen.get_setting(),
                }
            }
            Which::Configure(configuration) => UsbEvent::Configure(configuration),
            Which::Clear(endpoint) => UsbEvent::Clear(endpoint),
            Which::Reset(()) => UsbEvent::Reset,
            Which::Done(result) => {
                let result = result?;
                UsbEvent::Done {
                    status: UsbStatus::read(result.get_status().unwrap_or(WireStatus::Failed)),
                    length: result.get_length(),
                }
            }
            Which::Data(data) => UsbEvent::Data(data?.into()),
            Which::Received(bytes) => UsbEvent::Received(bytes),
        };
        Ok(Some(Self {
            device: from.get_device(),
            request: from.get_request(),
            what,
        }))
    }

    pub(crate) fn write(&self, mut to: usb::Builder) {
        to.set_device(self.device);
        to.set_request(self.request);
        match &self.what {
            UsbEvent::Transfer(transfer) => {
                let mut to = to.init_transfer();
                to.set_endpoint(transfer.endpoint);
                to.set_length(transfer.length);
                if transfer.is_control() {
                    to.set_setup(&transfer.setup);
                }
            }
            UsbEvent::Cancel => to.set_cancel(()),
            UsbEvent::Claim(interface) => to.set_claim(*interface),
            UsbEvent::Release(interface) => to.set_release(*interface),
            UsbEvent::Choose { interface, setting } => {
                let mut to = to.init_choose();
                to.set_interface(*interface);
                to.set_setting(*setting);
            }
            UsbEvent::Configure(configuration) => to.set_configure(*configuration),
            UsbEvent::Clear(endpoint) => to.set_clear(*endpoint),
            UsbEvent::Reset => to.set_reset(()),
            UsbEvent::Done { status, length } => {
                let mut to = to.init_done();
                to.set_status(status.write());
                to.set_length(*length);
            }
            UsbEvent::Data(data) => to.set_data(data),
            UsbEvent::Received(bytes) => to.set_received(*bytes),
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        match &self.what {
            UsbEvent::Data(data) => data.len(),
            _ => 0,
        }
    }
}

impl UsbStatus {
    fn read(status: WireStatus) -> Self {
        match status {
            WireStatus::Done => Self::Done,
            WireStatus::Cancelled => Self::Cancelled,
            WireStatus::Stalled => Self::Stalled,
            WireStatus::Gone => Self::Gone,
            WireStatus::Failed => Self::Failed,
            WireStatus::Busy => Self::Busy,
        }
    }

    fn write(self) -> WireStatus {
        match self {
            Self::Done => WireStatus::Done,
            Self::Cancelled => WireStatus::Cancelled,
            Self::Stalled => WireStatus::Stalled,
            Self::Gone => WireStatus::Gone,
            Self::Failed => WireStatus::Failed,
            Self::Busy => WireStatus::Busy,
        }
    }
}

/// How many messages can be on their way.
const MOST: usize = 64;

/// What waits to go to the other side, in this order. Both sides have one for each device. It
/// doesn't send more than the connection can carry without delay.
#[derive(Debug, Default)]
pub struct Outbox {
    waiting: VecDeque<(u32, UsbEvent<'static>)>,
    pace: Pace,
}

impl Outbox {
    pub fn add(&mut self, request: u32, what: UsbEvent<'static>) {
        self.waiting.push_back((request, what));
    }

    /// Adds all the data of a transfer.
    pub fn add_data(&mut self, request: u32, data: &[u8]) {
        for part in data.chunks(PART) {
            self.add(request, UsbEvent::Data(part.to_vec().into()));
        }
    }

    /// The next to send now, if there is any and there is room.
    pub fn take(&mut self) -> Option<(u32, UsbEvent<'static>)> {
        if !self.pace.has_room() || self.pace.count() >= MOST {
            return None;
        }
        let next = self.waiting.pop_front()?;
        self.pace.sent(next.1.weight() as usize, Instant::now());
        Some(next)
    }

    /// `bytes` is what [`UsbEvent::Received`] says.
    pub fn arrived(&mut self, bytes: u64) {
        self.pace.arrived(bytes, Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ToClient, ToServer, receive};

    #[tokio::test]
    async fn everything_about_usb_arrives() {
        let bulk = UsbTransfer {
            endpoint: 0x81,
            length: 512,
            setup: [0; 8],
        };
        let control = UsbTransfer {
            endpoint: 0,
            length: 18,
            setup: [0x80, 6, 0, 1, 0, 0, 18, 0],
        };
        let choice = UsbEvent::Choose {
            interface: 1,
            setting: 2,
        };
        let done = UsbEvent::Done {
            status: UsbStatus::Stalled,
            length: 7,
        };
        for what in [
            UsbEvent::Transfer(bulk),
            UsbEvent::Transfer(control),
            UsbEvent::Cancel,
            UsbEvent::Claim(1),
            UsbEvent::Release(2),
            choice,
            UsbEvent::Configure(3),
            UsbEvent::Clear(0x81),
            UsbEvent::Reset,
            done,
            UsbEvent::Data(b"hello".into()),
            UsbEvent::Received(1 << 40),
        ] {
            let usb = Usb {
                device: 3,
                request: 9,
                what,
            };
            let sent = ToClient::Usb(usb.clone()).to_bytes();
            let received = receive(&mut &sent[..]).await.unwrap().unwrap();
            let expected = Some(ToClient::Usb(usb.clone()));
            assert_eq!(received.to_client().unwrap(), expected);
            let sent = ToServer::Usb(usb.clone()).to_bytes();
            let received = receive(&mut &sent[..]).await.unwrap().unwrap();
            assert_eq!(received.to_server().unwrap(), Some(ToServer::Usb(usb)));
        }
    }

    #[test]
    fn an_outbox_keeps_the_order_and_waits_for_the_other_side() {
        let mut outbox = Outbox::default();
        let data: Vec<u8> = (0..1_000_000_u32).map(|number| number as u8).collect();
        outbox.add(1, UsbEvent::Clear(1));
        outbox.add_data(2, &data);
        assert_eq!(outbox.take(), Some((1, UsbEvent::Clear(1))));
        let (mut weight, mut all, mut longest) = (1, Vec::new(), 0);
        while all.len() < data.len() {
            let mut count = 0;
            while let Some((2, what)) = outbox.take() {
                weight += what.weight();
                count += 1;
                if let UsbEvent::Data(part) = what {
                    all.extend_from_slice(&part);
                }
            }
            assert_ne!(count, 0);
            longest = longest.max(count);
            outbox.arrived(weight);
        }
        assert!(all == data && longest < 31, "{longest} at once");
    }
}
