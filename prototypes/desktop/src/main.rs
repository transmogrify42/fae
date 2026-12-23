//! Throwaway test of Fae's Linux design.
//!
//! Runs an X11 desktop inside a full-screen Xwayland, on a compositor that draws on the
//! GPU with no monitor. See "Phase 2" in docs/PLAN.md.

mod compositor;
mod drm;
mod gpu;

use clap::Parser;
use compositor::{ClientState, Compositor, FRAMES_PER_SECOND};
use gpu::Gpu;
use rustix::process::{Pid, Signal, kill_process_group};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{EventLoop, Interest, Mode, PostAction};
use smithay::reexports::wayland_server::Display;
use smithay::wayland::socket::ListeningSocketSource;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Parser)]
#[command(about = "Runs an X11 desktop on the GPU with no monitor")]
struct Options {
    /// Size of the desktop
    #[arg(long, default_value = "1920x1080", value_parser = size)]
    size: (i32, i32),
    /// The GPU to use, such as /dev/dri/renderD128 [default: the first one]
    #[arg(long)]
    device: Option<PathBuf>,
    /// Draw without a GPU if there is none
    #[arg(long)]
    allow_software: bool,
    /// Save a picture of the desktop here before stopping
    #[arg(long)]
    screenshot: Option<PathBuf>,
    /// Stop after this many seconds [default: when the command ends]
    #[arg(long)]
    seconds: Option<u64>,
    /// The desktop to start, such as startxfce4
    #[arg(required = true, trailing_var_arg = true)]
    command: Vec<OsString>,
}

fn size(text: &str) -> Result<(i32, i32), String> {
    let (width, height) = text.split_once('x').ok_or("write it as 1920x1080")?;
    match (width.parse(), height.parse()) {
        (Ok(w @ 1..=16384), Ok(h @ 1..=16384)) => Ok((w, h)),
        _ => Err("each side must be from 1 to 16384".into()),
    }
}

/// A program that stops when Fae does, along with everything it started.
struct Program(Child);

impl Program {
    fn start(command: &mut Command) -> Result<Self, String> {
        let name = command.get_program().display().to_string();
        let child = command.process_group(0).spawn();
        child
            .map(Self)
            .map_err(|reason| format!("Can't start {name}: {reason}"))
    }

    fn has_ended(&mut self) -> bool {
        !matches!(self.0.try_wait(), Ok(None))
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        // These fail if everything has already ended, which is fine.
        let _ = kill_process_group(Pid::from_child(&self.0), Signal::KILL);
        let _ = self.0.wait();
    }
}

fn start_xwayland(wayland_display: &OsStr) -> Result<Program, String> {
    Program::start(
        Command::new("Xwayland")
            // Pick a free display number and write it to standard output.
            .args(["-displayfd", "1"])
            .env("WAYLAND_DISPLAY", wayland_display)
            .stdout(Stdio::piped()),
    )
}

fn main() -> Result<(), Box<dyn Error>> {
    let options = Options::parse();
    let gpu = Gpu::open(
        options.device.as_deref(),
        options.allow_software,
        options.size.into(),
    )?;
    println!("Drawing on {}", gpu.name);

    let mut events: EventLoop<Compositor> = EventLoop::try_new()?;
    let display: Display<Compositor> = Display::new()?;
    let mut clients = display.handle();
    let mut compositor = Compositor::new(&clients, gpu, options.size.into())?;

    let socket = ListeningSocketSource::new_auto()
        .map_err(|reason| format!("Can't create a socket in $XDG_RUNTIME_DIR: {reason}"))?;
    let mut xwayland = start_xwayland(socket.socket_name())?;
    let mut desktop: Option<Program> = None;

    let mut new_clients = clients.clone();
    events.handle().insert_source(socket, move |stream, _, _| {
        if let Err(reason) = new_clients.insert_client(stream, Arc::new(ClientState::default())) {
            eprintln!("Could not accept an app: {reason}");
        }
    })?;
    events.handle().insert_source(
        Generic::new(display, Interest::READ, Mode::Level),
        |_, display, compositor| {
            // SAFETY: the display is never dropped or replaced while in the event loop.
            unsafe { display.get_mut() }.dispatch_clients(compositor)?;
            Ok(PostAction::Continue)
        },
    )?;
    let frame = Duration::from_secs(1) / FRAMES_PER_SECOND;
    events
        .handle()
        .insert_source(Timer::immediate(), move |due, _, compositor| {
            if let Err(reason) = compositor.tick() {
                eprintln!("Could not draw a frame: {reason}");
            }
            TimeoutAction::ToInstant((due + frame).max(Instant::now()))
        })?;
    // Xwayland writes its display number once it is ready for apps.
    let ready = xwayland.0.stdout.take().expect("the output is piped");
    let (send_number, numbers) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        if BufReader::new(ready).read_line(&mut line).is_ok() {
            let _ = send_number.send(line.trim().to_owned());
        }
    });

    let started = Instant::now();
    loop {
        events.dispatch(frame, &mut compositor)?;
        clients.flush_clients()?;
        if xwayland.has_ended() {
            return Err("Xwayland stopped".into());
        }
        if desktop.is_none()
            && let Ok(number) = numbers.try_recv()
        {
            println!("Desktop is display :{number}");
            desktop = Some(Program::start(
                Command::new(&options.command[0])
                    .args(&options.command[1..])
                    .env("DISPLAY", format!(":{number}"))
                    .env("XDG_SESSION_TYPE", "x11")
                    .env_remove("WAYLAND_DISPLAY"),
            )?);
        }
        let out_of_time = options
            .seconds
            .is_some_and(|limit| started.elapsed().as_secs() >= limit);
        if out_of_time || desktop.as_mut().is_some_and(Program::has_ended) {
            break;
        }
    }

    println!(
        "Drew {} frames in {:.0} seconds. Apps shared {} GPU buffers",
        compositor.frames,
        started.elapsed().as_secs_f32(),
        compositor.gpu_buffers
    );
    if let Some(path) = &options.screenshot {
        compositor.gpu.screenshot(path)?;
        println!("Saved {}", path.display());
    }
    Ok(())
}
