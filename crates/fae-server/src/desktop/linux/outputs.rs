//! The monitors that Xwayland gets to see. Up to version 22 it makes a real one of each. Newer
//! ones have a single one for the whole picture, whatever they are told. But they add another by
//! name if there is a headset to lease, and then a part of the picture can be given that name.

use super::compositor::Compositor;
use super::viewers::SLOWEST_SCREEN;
use fae_protocol::Monitor;
use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
use smithay::reexports::wayland_protocols::wp::drm_lease::v1::server::wp_drm_lease_connector_v1::WpDrmLeaseConnectorV1;
use smithay::reexports::wayland_protocols::wp::drm_lease::v1::server::wp_drm_lease_device_v1::{
    Request as DeviceRequest, WpDrmLeaseDeviceV1,
};
use smithay::reexports::wayland_protocols::wp::drm_lease::v1::server::wp_drm_lease_request_v1::{
    Request as LeaseRequest, WpDrmLeaseRequestV1,
};
use smithay::reexports::wayland_protocols::wp::drm_lease::v1::server::wp_drm_lease_v1::WpDrmLeaseV1;
use smithay::reexports::wayland_server::backend::GlobalId;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::utils::{Physical, Size, Transform};
use std::fs::File;
use std::io;
use std::os::fd::AsFd;

pub struct Outputs {
    display: DisplayHandle,
    /// How many pictures per second they show, as far as programs know.
    rate: u16,
    /// One for each monitor.
    shown: Vec<(Output, GlobalId)>,
    /// What stands in for the graphics card that headsets are plugged into.
    nothing: File,
    device: Option<WpDrmLeaseDeviceV1>,
    /// How many headsets there are. They stay, because nothing shows them.
    headsets: u32,
}

impl Outputs {
    pub fn new(display: &DisplayHandle, size: Size<i32, Physical>) -> io::Result<Self> {
        display.create_global::<Compositor, WpDrmLeaseDeviceV1, ()>(1, ());
        let mut outputs = Self {
            display: display.clone(),
            rate: SLOWEST_SCREEN,
            shown: Vec::new(),
            nothing: File::open("/dev/null")?,
            device: None,
            headsets: 0,
        };
        outputs.show(size, &[]);
        Ok(outputs)
    }

    pub fn first(&self) -> &Output {
        &self.shown[0].0
    }

    /// Changes them to these monitors, or to one with this size.
    pub fn show(&mut self, size: Size<i32, Physical>, monitors: &[Monitor]) {
        let one = [(size, (0, 0))];
        let several = monitors.iter().map(|monitor| {
            let size = (monitor.width.into(), monitor.height.into()).into();
            (size, (monitor.x.into(), monitor.y.into()))
        });
        let several: Vec<_> = several.collect();
        let wanted = if several.is_empty() {
            &one[..]
        } else {
            &several
        };
        for (_, global) in self.shown.drain(wanted.len().min(self.shown.len())..) {
            self.display.remove_global::<Compositor>(global);
        }
        for (index, (size, at)) in wanted.iter().enumerate() {
            if index == self.shown.len() {
                let output = output(index);
                let global = output.create_global::<Compositor>(&self.display);
                self.shown.push((output, global));
            }
            let mode = Mode {
                size: *size,
                refresh: i32::from(self.rate) * 1000,
            };
            let normal = Some(Transform::Normal);
            let (output, _) = &self.shown[index];
            output.change_current_state(Some(mode), normal, None, Some((*at).into()));
            output.set_preferred(mode);
        }
    }

    /// Lets programs draw this many pictures per second.
    pub fn set_rate(&mut self, rate: u16) {
        if self.rate == rate {
            return;
        }
        self.rate = rate;
        for (output, _) in &self.shown {
            let Some(old) = output.current_mode() else {
                continue;
            };
            let mode = Mode {
                refresh: i32::from(rate) * 1000,
                ..old
            };
            output.change_current_state(Some(mode), None, None, None);
            output.set_preferred(mode);
            output.delete_mode(old);
        }
    }

    /// Adds headsets until there are names for this many monitors. The first one always has one.
    pub fn name(&mut self, monitors: u32) {
        while self.headsets + 1 < monitors {
            self.headsets += 1;
            self.add_headset(self.headsets);
        }
    }

    /// Returns None if Xwayland isn't there, or doesn't know about headsets.
    fn add_headset(&self, id: u32) -> Option<WpDrmLeaseConnectorV1> {
        let device = self.device.as_ref()?;
        let headset = device
            .client()?
            .create_resource::<WpDrmLeaseConnectorV1, (), Compositor>(
                &self.display,
                device.version(),
                (),
            )
            .ok()?;
        device.connector(&headset);
        headset.name(format!("FAE-{}", id + 1));
        headset.description("Virtual display".into());
        headset.connector_id(id);
        headset.done();
        device.done();
        Some(headset)
    }
}

fn output(index: usize) -> Output {
    let physical = PhysicalProperties {
        size: (0, 0).into(),
        subpixel: Subpixel::None,
        make: "Fae".into(),
        model: "Virtual display".into(),
    };
    Output::new(format!("FAE-{}", index + 1), physical)
}

impl GlobalDispatch<WpDrmLeaseDeviceV1, ()> for Compositor {
    fn bind(
        state: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        device: New<WpDrmLeaseDeviceV1>,
        (): &(),
        data: &mut DataInit<'_, Self>,
    ) {
        let device = data.init(device, ());
        device.drm_fd(state.outputs.nothing.as_fd());
        state.outputs.device = Some(device);
        // Xwayland counts them from 0, but its own monitor already has that name. So the first
        // one only takes the number.
        if let Some(first) = state.outputs.add_headset(0) {
            first.withdrawn();
        }
    }
}

impl Dispatch<WpDrmLeaseDeviceV1, ()> for Compositor {
    fn request(
        state: &mut Self,
        _: &Client,
        device: &WpDrmLeaseDeviceV1,
        request: DeviceRequest,
        (): &(),
        _: &DisplayHandle,
        data: &mut DataInit<'_, Self>,
    ) {
        match request {
            DeviceRequest::CreateLeaseRequest { id } => {
                data.init(id, ());
            }
            DeviceRequest::Release => {
                state.outputs.device = None;
                device.released();
            }
            _ => {}
        }
    }
}

impl Dispatch<WpDrmLeaseConnectorV1, ()> for Compositor {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &WpDrmLeaseConnectorV1,
        _: <WpDrmLeaseConnectorV1 as Resource>::Request,
        (): &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}

impl Dispatch<WpDrmLeaseRequestV1, ()> for Compositor {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &WpDrmLeaseRequestV1,
        request: LeaseRequest,
        (): &(),
        _: &DisplayHandle,
        data: &mut DataInit<'_, Self>,
    ) {
        if let LeaseRequest::Submit { id } = request {
            // There is nothing to lease.
            data.init(id, ()).finished();
        }
    }
}

impl Dispatch<WpDrmLeaseV1, ()> for Compositor {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &WpDrmLeaseV1,
        _: <WpDrmLeaseV1 as Resource>::Request,
        (): &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}
