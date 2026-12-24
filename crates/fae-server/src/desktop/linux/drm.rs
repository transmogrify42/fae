//! `wl_drm`, the protocol that tells Xwayland which GPU to use.
//!
//! Xwayland 23 and older draw in software without it. Mesa's drivers can provide it, but
//! NVIDIA's can't, so Fae does it for every vendor.

use super::compositor::Compositor;
use smithay::backend::allocator::dmabuf::{Dmabuf, DmabufFlags};
use smithay::backend::allocator::{Fourcc, Modifier};
use smithay::backend::renderer::ImportDma;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use std::path::PathBuf;
use wire::wl_drm::{Capability, Error, Request, WlDrm};

mod wire {
    #![allow(non_camel_case_types, non_upper_case_globals, clippy::all)]
    use smithay::reexports::wayland_server;
    use wayland_server::protocol::*;

    pub mod __interfaces {
        use smithay::reexports::wayland_server;
        use wayland_server::backend as wayland_backend;
        use wayland_server::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/drm.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_server_code!("protocols/drm.xml");
}

/// Offers the GPU behind `render_node` to apps.
pub fn offer(display: &DisplayHandle, render_node: PathBuf) {
    display.create_global::<Compositor, WlDrm, _>(2, render_node);
}

impl GlobalDispatch<WlDrm, PathBuf> for Compositor {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        drm: New<WlDrm>,
        render_node: &PathBuf,
        init: &mut DataInit<'_, Self>,
    ) {
        let drm = init.init(drm, ());
        drm.device(render_node.display().to_string());
        for format in [Fourcc::Argb8888, Fourcc::Xrgb8888] {
            drm.format(format as u32);
        }
        if drm.version() >= 2 {
            drm.capabilities(Capability::Prime.into());
        }
    }
}

impl Dispatch<WlDrm, ()> for Compositor {
    fn request(
        compositor: &mut Self,
        _: &Client,
        drm: &WlDrm,
        request: Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        match request {
            // Render nodes need no permission from the display server.
            Request::Authenticate { .. } => drm.authenticated(),
            Request::CreatePrimeBuffer {
                id,
                name,
                width,
                height,
                format,
                offset0,
                stride0,
                ..
            } => {
                let buffer = Fourcc::try_from(format).ok().and_then(|format| {
                    let (offset, stride) = (offset0.try_into().ok()?, stride0.try_into().ok()?);
                    let size = (width, height);
                    let mut buffer =
                        Dmabuf::builder(size, format, Modifier::Invalid, DmabufFlags::empty());
                    buffer.add_plane(name, 0, offset, stride);
                    buffer.build()
                });
                match buffer {
                    Some(buffer)
                        if compositor
                            .streams
                            .gpu
                            .renderer
                            .import_dmabuf(&buffer, None)
                            .is_ok() =>
                    {
                        compositor.gpu_buffers += 1;
                        init.init(id, buffer);
                    }
                    _ => drm.post_error(Error::InvalidFormat, "the GPU refused this buffer"),
                }
            }
            // These name buffers in a way that any app can guess, so they are not offered.
            _ => drm.post_error(Error::InvalidName, "only prime buffers are supported"),
        }
    }
}
