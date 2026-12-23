//! `fae start`, `fae list` and `fae stop`.

use clap::Subcommand;
use fae_server::desktop::{self, Desktop, Drawing, Options, Size};
use std::ffi::OsString;
use std::fmt::Write;
use std::path::PathBuf;

/// The hidden command that runs a desktop in the background.
const SERVE: &str = "serve-desktop";

#[derive(Subcommand)]
pub enum Command {
    /// Start a virtual desktop. It keeps running until you stop it or log out of it
    Start {
        /// The display number, such as 32 or :32 [default: the next free one]
        #[arg(value_parser = display)]
        display: Option<u32>,
        /// Width and height in pixels
        #[arg(long, default_value = "1920x1080")]
        size: Size,
        /// The GPU to draw on, such as /dev/dri/renderD128 [default: the first one, or
        /// the CPU if there is none]
        #[arg(long, value_name = "DEVICE")]
        gpu: Option<PathBuf>,
        /// Save a picture of the desktop when it ends
        #[arg(long, value_name = "FILE", hide = true)]
        screenshot: Option<PathBuf>,
        /// What to run [default: a desktop that is installed here]
        #[arg(last = true)]
        command: Vec<OsString>,
    },
    /// List your desktops on this computer
    List,
    /// End one of your desktops, and the apps in it
    Stop {
        /// The display number, such as 32 or :32 [default: your only desktop]
        #[arg(value_parser = display)]
        display: Option<u32>,
    },
    #[command(name = SERVE, hide = true)]
    Serve,
}

fn display(text: &str) -> Result<u32, String> {
    let number = match text.rsplit_once(':') {
        Some((computer, _)) if !computer.is_empty() => {
            return Err("Fae can't reach other computers yet".into());
        }
        Some((_, number)) => number,
        None => text,
    };
    number
        .parse()
        .map_err(|_| "write a number, such as 32 or :32".into())
}

impl Command {
    /// Returns what to print.
    pub fn run(self) -> Result<String, String> {
        match self {
            Self::Start {
                display,
                size,
                gpu,
                screenshot,
                command,
            } => {
                let fae = std::env::current_exe()
                    .map_err(|reason| format!("Can't find the fae command: {reason}"))?;
                let mut fae = std::process::Command::new(fae);
                fae.arg(SERVE);
                let screenshot = screenshot
                    .map(std::path::absolute)
                    .transpose()
                    .map_err(|reason| format!("Can't save a picture there: {reason}"))?;
                let options = Options {
                    display,
                    size,
                    gpu,
                    command,
                    screenshot,
                };
                desktop::start(&options, fae).map(|desktop| started(&desktop))
            }
            Self::List => desktop::list().map(|desktops| table(&desktops)),
            Self::Stop { display } => desktop::stop(display)
                .map(|desktop| format!("Stopped desktop :{}\n", desktop.display)),
            Self::Serve => {
                desktop::serve();
                Ok(String::new())
            }
        }
    }
}

fn started(desktop: &Desktop) -> String {
    let Desktop {
        display,
        name,
        renderer,
        ..
    } = desktop;
    let drawing = match desktop.drawing {
        Drawing::OnGpu => format!("It draws on the GPU: {renderer}"),
        Drawing::OnCpu => {
            "It draws on the CPU, because Fae found no GPU it can use. `fae probe` shows why".into()
        }
        Drawing::AppsOnCpu => format!("Its apps draw on the CPU: they can't use {renderer}"),
        Drawing::NvidiaNeedsModeset => format!(
            "Its apps draw on the CPU: they can't use {renderer}. NVIDIA's driver usually \
             needs nvidia-drm.modeset=1 for this, and a restart"
        ),
    };
    format!(
        "Started desktop :{display}, running {name}\n{drawing}\n\
         Fae can't show it to you yet. End it with `fae stop {display}`\n"
    )
}

fn table(desktops: &[Desktop]) -> String {
    if desktops.is_empty() {
        return "You have no desktops on this computer\n".into();
    }
    let mut text = String::new();
    for desktop in desktops {
        let Size { width, height } = desktop.size;
        let display = format!(":{}", desktop.display);
        let size = format!("{width}x{height}");
        let drawing = if desktop.drawing == Drawing::OnGpu {
            "GPU"
        } else {
            "CPU"
        };
        writeln!(text, "{display:<5} {size:<11} {drawing}  {}", desktop.name)
            .expect("writing to a string can't fail");
    }
    text
}
