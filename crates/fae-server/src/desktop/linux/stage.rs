//! Fae's own compositor and what drives it, for desktops that show themselves in a window there.

use super::compositor::{ClientState, Compositor};
use super::gpu::Gpu;
use super::hosting::Hosting;
use super::input::Input;
use super::streams::Streams;
use super::viewers::Viewers;
use super::{Drawing, Events, Options};
use calloop::channel::Event;
use calloop::generic::Generic;
use calloop::{EventLoop, Interest, Mode, PostAction};
use smithay::reexports::wayland_server::{Display, DisplayHandle};
use std::error::Error;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

pub struct Stage {
    pub events: EventLoop<'static, Compositor>,
    clients: DisplayHandle,
    pub compositor: Compositor,
}

impl Stage {
    pub fn new(
        options: &Options,
        viewers: &Viewers,
        Events { woken, inputs }: Events,
    ) -> Result<Self> {
        let events: EventLoop<Compositor> = EventLoop::try_new()?;
        // Being woken is enough: the desktop then looks at what it can do.
        events.handle().insert_source(woken, |(), &mut (), _| {})?;
        let size = (options.size.width.into(), options.size.height.into()).into();
        let gpu = Gpu::open(options.gpu.as_deref(), size)?;
        let apps: Display<Compositor> = Display::new()?;
        let clients = apps.handle();
        let streams = Streams::start(gpu, viewers.clone())?;
        let compositor = Compositor::new(&clients, streams, size)?;
        events.handle().insert_source(
            Generic::new(apps, Interest::READ, Mode::Level),
            |_, apps, compositor| {
                // SAFETY: it is never dropped or replaced while in the event loop.
                unsafe { apps.get_mut() }.dispatch_clients(compositor)?;
                Ok(PostAction::Continue)
            },
        )?;
        events
            .handle()
            .insert_source(inputs, |event: Event<Input>, _, compositor| {
                if let Event::Msg(input) = event {
                    compositor.handle(input);
                }
            })
            .map_err(|reason| reason.to_string())?;
        Ok(Self {
            events,
            clients,
            compositor,
        })
    }

    /// Lets another compositor connect that finds this socket. It is in a folder that only this person can open.
    pub fn listen(&mut self, path: &Path) -> Result<()> {
        let listener = UnixListener::bind(path)?;
        listener.set_nonblocking(true)?;
        let mut clients = self.clients.clone();
        self.compositor.hosting = Some(Hosting::new(&clients));
        self.events.handle().insert_source(
            Generic::new(listener, Interest::READ, Mode::Level),
            move |_, listener, _| {
                while let Ok((client, _)) = listener.accept() {
                    clients.insert_client(client, Arc::new(ClientState::default()))?;
                }
                Ok(PostAction::Continue)
            },
        )?;
        Ok(())
    }

    pub fn add_client(&mut self, socket: UnixStream) -> Result<()> {
        self.clients
            .insert_client(socket, Arc::new(ClientState::default()))?;
        Ok(())
    }

    /// Waits until something happens or is due, and does it.
    pub fn step(&mut self) -> Result<()> {
        let wait = self.compositor.update().unwrap_or_else(|reason| {
            log!("Could not draw a frame: {reason}");
            Duration::from_millis(100)
        });
        // Apps have to see what was just done before this waits.
        self.clients.flush_clients()?;
        self.events.dispatch(wait, &mut self.compositor)?;
        Ok(())
    }

    pub fn drawing(&self) -> Drawing {
        let (gpu, buffers) = (&self.compositor.streams.gpu, self.compositor.gpu_buffers);
        match (&gpu.render_node, buffers) {
            (None, _) => Drawing::OnCpu,
            // Xwayland shares its first picture right away if it can use the GPU.
            (Some(_), 0) if gpu.is_nvidia => Drawing::NvidiaNeedsModeset,
            (Some(_), 0) => Drawing::AppsOnCpu,
            _ => Drawing::OnGpu,
        }
    }
}
