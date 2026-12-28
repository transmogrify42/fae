//! `fae start`, `fae share`, `fae url`, `fae people`, `fae list`, `fae stop` and hidden ones.

use crate::ask_password;
use crate::auth;
use clap::Subcommand;
use fae_protocol::link::Link;
use fae_server::desktop::{
    self, Access, Container, Desktop, Drawing, Files, Grant, Name, Options, Person, Size, Which,
};
use fae_server::identity::managing;
use std::ffi::OsString;
use std::fmt::Write;
use std::fs::File;
use std::io::{self, Read};
use std::net::IpAddr;
use std::net::Shutdown;
use std::num::NonZeroU16;
use std::path::PathBuf;

/// The hidden command that runs a desktop in the background.
pub const SERVE: &str = "serve-desktop";
/// Passes a connection to a desktop on.
pub const RELAY: &str = "relay";

/// These systems have no desktops beside the open one, so nobody needs the options for them.
const ONLY_SHARES: bool = cfg!(any(target_os = "macos", windows));

#[derive(Subcommand)]
pub enum Command {
    /// Start a desktop, or share one that is open already
    ///
    /// It keeps running until you stop it or log out of it. If the display is open already, such as
    /// :0 on the computer's own monitor, that desktop is shared.
    Start {
        /// What to call it, such as work or :work, or the display number to use, such as 32 or :32
        /// [default: no name, and the next free number]
        #[arg(value_parser = new_desktop)]
        desktop: Option<Which>,
        /// What to call it, if you choose the number too
        #[arg(long)]
        name: Option<Name>,
        /// Width and height in pixels
        #[arg(long, default_value = "1920x1080", hide = ONLY_SHARES)]
        size: Size,
        /// The GPU to draw on, such as /dev/dri/renderD128 [default: the first one, or
        /// the CPU if there is none]
        #[arg(long, value_name = "DEVICE", hide = ONLY_SHARES)]
        gpu: Option<PathBuf>,
        /// The port for connections with a link, for UDP and TCP [default: 8000 plus the display number]
        #[arg(long, conflicts_with = "local")]
        port: Option<NonZeroU16>,
        /// A certificate for browsers, as a PEM file with everyone who vouches for it. Without
        /// one they warn, because the desktop makes its own
        #[arg(long, value_name = "FILE", env = "FAE_CERTIFICATE")]
        certificate: Option<PathBuf>,
        /// The certificate's key, as a PEM file [default: it is in the same file]
        #[arg(long, value_name = "FILE", env = "FAE_KEY", requires = "certificate")]
        key: Option<PathBuf>,
        /// Open no port. Then only this computer and SSH can reach it
        #[arg(long)]
        local: bool,
        /// Leave the computer's own monitor, keyboard and mouse on while you use an open desktop from
        /// elsewhere. Otherwise the monitor is dark, and the screen is locked when you leave. With
        /// Wayland it always stays on
        #[arg(long, hide = ONLY_SHARES)]
        keep_monitor: bool,
        /// Save a picture of the desktop when it ends
        #[arg(long, value_name = "FILE", hide = true)]
        screenshot: Option<PathBuf>,
        /// The command is one app, which fills the window without a desktop around it. This ends when
        /// the app does
        #[arg(long, requires = "command", hide = ONLY_SHARES)]
        app: bool,
        /// Run it in a container from this image, with Podman. The image has the programs, and your
        /// files are there too
        #[arg(long, value_name = "IMAGE", conflicts_with = "app", hide = ONLY_SHARES)]
        image: Option<String>,
        /// What to run [default: a desktop that is installed here]
        #[arg(last = true, hide = ONLY_SHARES)]
        command: Vec<OsString>,
    },
    /// Print a link that lets someone else into a desktop
    ///
    /// It has to be opened within a day. The first computer that opens it can come back, and no
    /// other can use it.
    Share {
        /// Their name, which everyone connected sees
        person: String,
        /// Its name, or its display number, such as 32 or :32 [default: your only desktop]
        desktop: Option<Which>,
        /// Let them use the mouse and keyboard, not just watch. They can then do everything
        /// that you can, with your files and wherever you are signed in
        #[arg(long)]
        control: bool,
        /// Print a link that opens in a browser, where nothing has to be installed
        #[arg(long)]
        browser: bool,
    },
    /// Print a link that lets you into a desktop from a computer where you can't sign in
    ///
    /// Open it within a day. It works once, and says that whoever opens it is you. That computer can then
    /// always come back to this desktop, but it can't open any other.
    Url {
        /// Its name, or its display number, such as 32 or :32 [default: your only desktop]
        desktop: Option<Which>,
        /// Make it for someone else, who is then recognized as this person. They can do what they may do
        /// after signing in
        #[arg(long = "for", value_name = "PERSON")]
        person: Option<String>,
        /// Print one that opens in a browser, where nothing has to be installed
        #[arg(long)]
        browser: bool,
    },
    /// Show who is connected to a desktop, change what they may do, or end their connection
    People {
        /// Its name, or its display number, such as 32 or :32 [default: your only desktop]
        desktop: Option<Which>,
        #[command(flatten)]
        change: Change,
    },
    /// Protect a desktop with a password of its own
    ///
    /// Everyone has to enter it when they connect, you too, after they have signed in.
    Password {
        /// Its name, or its display number, such as 32 or :32 [default: your only desktop]
        desktop: Option<Which>,
        /// Remove the password
        #[arg(long)]
        remove: bool,
    },
    /// List your desktops on this computer
    List {
        /// Print the list as JSON
        #[arg(long)]
        json: bool,
    },
    /// End a desktop and the apps in it
    ///
    /// A desktop that was open before Fae shared it stays open, and is only not shared any more.
    Stop {
        /// Its name, or its display number, such as 32 or :32 [default: your only desktop]
        desktop: Option<Which>,
    },
    /// Connect a program in the desktop to one on the computer of someone who is connected
    ///
    /// They connect with `fae connect --channel NAME=COMMAND`. The input of `fae channel` goes to
    /// that command, and `fae channel` prints what the command writes.
    Channel {
        /// The channel's name, such as notes
        name: String,
        /// The desktop's name, or its display number, such as 32 or :32 [default: the one that this
        /// runs in]
        desktop: Option<Which>,
    },
    /// Pass a desktop's connection through standard input and output. `fae connect` runs
    /// this on the other computer
    #[command(name = RELAY, hide = true)]
    Relay {
        desktop: Option<Which>,
        /// Where the connection comes from, if this is part of a shared server
        #[arg(long)]
        from: Option<IpAddr>,
        /// Who it is, as a shared server knows them
        #[arg(long, hide = true)]
        who: Option<String>,
        /// The computer there is managed
        #[arg(long, requires = "from")]
        managed: bool,
        /// Start this app first, for `fae run`
        #[arg(last = true, conflicts_with_all = ["desktop", "from"])]
        app: Vec<OsString>,
    },
    #[command(name = SERVE, hide = true)]
    Serve,
    /// Show everyone in a desktop a message from the administrator. A shared server runs this
    #[cfg(target_os = "linux")]
    #[command(name = fae_server::service::ANNOUNCE, hide = true)]
    Announce {
        desktop: Which,
        #[arg(allow_hyphen_values = true)]
        text: String,
    },
    #[cfg(target_os = "linux")]
    #[command(name = desktop::GUARD, hide = true)]
    GuardMonitor { display: u32 },
    /// Fails if windows can be see-through. Fae's scripts for browsers ask this
    #[cfg(target_os = "linux")]
    #[command(name = desktop::CHECK, hide = true)]
    CheckWindows,
}

fn new_desktop(text: &str) -> Result<Which, String> {
    let desktop = match text.rsplit_once(':') {
        Some((computer, _)) if !computer.is_empty() => {
            return Err("run `fae start` on that computer, for example with ssh".into());
        }
        Some((_, desktop)) => desktop,
        None => text,
    };
    desktop.parse()
}

/// The name and the number of a new desktop.
fn choice(
    desktop: Option<Which>,
    name: Option<Name>,
) -> Result<(Option<Name>, Option<u32>), String> {
    let (name, display) = match (desktop, name) {
        (Some(Which::Name(_)), Some(_)) => return Err("A desktop has only one name".into()),
        (Some(Which::Name(name)), None) => (Some(name), None),
        (Some(Which::Display(display)), name) => (name, Some(display)),
        (None, name) => (name, None),
    };
    // Otherwise nothing could tell the two apart.
    let running = desktop::list()?;
    let same = |desktop: &&Desktop| name.is_some() && desktop.name == name;
    if let Some(desktop) = running.iter().find(same) {
        let connect = desktop.address().map_or_else(
            || format!("fae connect {}", desktop.display),
            |address| format!("fae {address}"),
        );
        let (name, display) = (name.unwrap(), desktop.display);
        return Err(format!(
            "Your desktop {name} is running already, on :{display}. Connect to it with `{connect}`"
        ));
    }
    Ok((name, display))
}

#[derive(clap::Args)]
#[group(multiple = false)]
pub struct Change {
    /// Let someone use the mouse and keyboard, given by name or number. They can then do
    /// everything that you can, with your files and wherever you are signed in
    #[arg(long, value_name = "PERSON")]
    control: Option<String>,
    /// Let someone only watch
    #[arg(long, value_name = "PERSON")]
    watch: Option<String>,
    /// End someone's connection. Their link doesn't let them come back
    #[arg(long, value_name = "PERSON")]
    remove: Option<String>,
}

impl Command {
    /// Returns what to print.
    pub fn run(self) -> Result<String, String> {
        match self {
            Self::Start {
                desktop,
                name,
                size,
                gpu,
                port,
                certificate,
                key,
                local,
                keep_monitor,
                screenshot,
                app,
                image,
                command,
            } => {
                let (name, display) = choice(desktop, name)?;
                let screenshot = screenshot
                    .map(std::path::absolute)
                    .transpose()
                    .map_err(|reason| format!("Can't save a picture there: {reason}"))?;
                let options = Options {
                    certificate: certificate_files(certificate, key)?,
                    display,
                    name,
                    size,
                    gpu,
                    port: (!local).then_some(port.map_or(0, NonZeroU16::get)),
                    command,
                    container: image.map(|image| Container {
                        image,
                        options: Vec::new(),
                    }),
                    is_app: app,
                    keeps_monitor: keep_monitor,
                    screenshot,
                    is_managed: false,
                    owner: None,
                };
                if !local {
                    set_up()?;
                }
                #[cfg(target_os = "linux")]
                if options.command.is_empty() && options.container.is_none() {
                    choose_kind()?;
                }
                #[cfg(target_os = "linux")]
                if !local {
                    start_service();
                }
                start(&options).map(|desktop| started(&desktop))
            }
            Self::Share {
                person,
                desktop,
                control,
                browser,
            } => {
                // Easy to forget. Everyone would see this person as ":32" then.
                if person.starts_with(':') {
                    return Err(format!("Who is it for? Try `fae share NAME {person}`"));
                }
                let guest = Grant::guest(&person, guest_access(control))?;
                link(desktop.as_ref(), &guest, browser)
            }
            Self::Url {
                desktop,
                person: Some(person),
                browser,
            } => {
                #[cfg(target_os = "linux")]
                if fae_server::service::is_running() && !fae_server::identity::is_for_everyone() {
                    return Err(
                        "Only an administrator of this computer can make links for others".into(),
                    );
                }
                let link = desktop::link_for(desktop.as_ref(), &person)?;
                Ok(shown(&link, browser))
            }
            Self::Url {
                desktop, browser, ..
            } => link(desktop.as_ref(), &Grant::owner(), browser),
            Self::People { desktop, change } => people(desktop.as_ref(), &change),
            Self::Password { desktop, remove } => password(desktop.as_ref(), remove),
            Self::List { json } => {
                let desktops = desktop::list()?;
                if json {
                    let text = serde_json::to_string_pretty(&desktops);
                    Ok(text.map_err(|reason| reason.to_string())? + "\n")
                } else {
                    Ok(table(&desktops))
                }
            }
            #[cfg(target_os = "linux")]
            Self::Announce { desktop, text } => {
                desktop::announce(Some(&desktop), &text).map(|()| String::new())
            }
            Self::Stop { desktop } => desktop::stop(desktop.as_ref()).map(|desktop| {
                let title = desktop.title();
                if desktop.is_open {
                    format!("Stopped sharing desktop {title}. It stays open\n")
                } else {
                    format!("Stopped desktop {title}\n")
                }
            }),
            Self::Relay {
                desktop,
                from,
                managed,
                who,
                app,
            } => {
                let started = (!app.is_empty()).then(|| run(app)).transpose()?;
                let desktop = started.or(desktop);
                relay(
                    desktop.as_ref(),
                    from.or_else(ssh_comes_from),
                    managed,
                    who.as_deref(),
                )
                .map(|()| String::new())
            }
            Self::Channel { name, desktop } => match desktop::channel(desktop.as_ref(), &name)? {
                true => Ok(String::new()),
                false => Err("The program on the other side is gone".into()),
            },
            Self::Serve => {
                desktop::serve();
                Ok(String::new())
            }
            #[cfg(target_os = "linux")]
            Self::GuardMonitor { display } => desktop::guard(display).map(|()| String::new()),
            #[cfg(target_os = "linux")]
            Self::CheckWindows => desktop::check_windows().map(|()| String::new()),
        }
    }
}

/// Starts a desktop that a copy of this program runs.
/// The files that someone gave, from wherever a program in the background runs.
pub fn certificate_files(
    certificate: Option<PathBuf>,
    key: Option<PathBuf>,
) -> Result<Option<Files>, String> {
    let files = certificate.map(|certificate| {
        Ok(Files {
            key: std::path::absolute(key.as_ref().unwrap_or(&certificate))?,
            certificate: std::path::absolute(certificate)?,
        })
    });
    files
        .transpose()
        .map_err(|reason: io::Error| format!("Can't find the certificate: {reason}"))
}

fn start(options: &Options) -> Result<Desktop, String> {
    let fae = std::env::current_exe()
        .map_err(|reason| format!("Can't find the fae command: {reason}"))?;
    let mut fae = std::process::Command::new(fae);
    fae.arg(SERVE);
    desktop::start(options, fae)
}

/// Starts an app without a desktop around it. Returns where it is.
fn run(app: Vec<OsString>) -> Result<Which, String> {
    let desktop = start(&Options {
        display: None,
        name: None,
        // It gets the size that the app wants.
        size: Size {
            width: 1280,
            height: 800,
        },
        gpu: None,
        port: Some(0),
        certificate: None,
        command: app,
        container: None,
        is_app: true,
        keeps_monitor: false,
        screenshot: None,
        is_managed: false,
        owner: None,
    })?;
    Ok(Which::Display(desktop.display))
}

/// Asks how the person wants to sign in, if Fae doesn't know yet.
fn set_up() -> Result<(), String> {
    if !auth::can_ask() || managing::is_set_up()? {
        return Ok(());
    }
    auth::add(auth::choose()?)?;
    println!();
    Ok(())
}

/// Asks which kind of desktop they want, if they run none and several are installed.
#[cfg(target_os = "linux")]
fn choose_kind() -> Result<(), String> {
    let kinds = desktop::kinds();
    if kinds.is_empty() || !auth::can_ask() {
        return Ok(());
    }
    println!("Choose a desktop:\n");
    let names: Vec<_> = kinds.iter().map(|(_, name)| name.as_str()).collect();
    let index = auth::pick("Start: ", &names)?;
    println!();
    desktop::choose_kind(&kinds[index].0)?;
    Ok(())
}

/// Starts the person's service, unless there is one. Desktops can be reached without it, so this
/// isn't important enough to stop for.
#[cfg(target_os = "linux")]
fn start_service() {
    use fae_server::{daemon, service};
    if service::is_running() || !matches!(daemon::find(), Ok(None)) {
        return;
    }
    let started = daemon::Settings::load().and_then(|settings| crate::service::start(&settings));
    if let Err(reason) = started {
        eprintln!("{reason}. Your desktops can still be reached by number\n");
    }
}

fn link(desktop: Option<&Which>, grant: &Grant, browser: bool) -> Result<String, String> {
    Ok(shown(&desktop::link(desktop, grant)?, browser))
}

fn shown(link: &Link, browser: bool) -> String {
    if browser {
        format!("{}\n", link.for_browser())
    } else {
        format!("{link}\n")
    }
}

fn guest_access(control: bool) -> Access {
    if control {
        Access::Control
    } else {
        Access::Watching
    }
}

fn people(desktop: Option<&Which>, change: &Change) -> Result<String, String> {
    let people = desktop::people(desktop)?;
    let set = |who, access| desktop::set_access(desktop, find_guest(&people, who)?.number, access);
    let people = match change {
        Change {
            control: Some(who), ..
        } => set(who, Access::Control)?,
        Change {
            watch: Some(who), ..
        } => set(who, Access::Watching)?,
        Change {
            remove: Some(who), ..
        } => desktop::remove(desktop, find_person(&people, who)?.number)?,
        _ => people,
    };
    Ok(table_of_people(&people))
}

fn find_guest<'a>(people: &'a [Person], who: &str) -> Result<&'a Person<'a>, String> {
    let person = find_person(people, who)?;
    if person.access == Access::Owner {
        return Err(format!("{who} is the owner, who always has control"));
    }
    Ok(person)
}

/// Finds someone by number, or by name if only one has it.
fn find_person<'a>(people: &'a [Person], who: &str) -> Result<&'a Person<'a>, String> {
    let number = who.parse().ok();
    if let Some(person) = people.iter().find(|person| Some(person.number) == number) {
        return Ok(person);
    }
    let mut named = people.iter().filter(|person| person.name == who);
    match (named.next(), named.next()) {
        (Some(person), None) => Ok(person),
        (Some(_), Some(_)) => Err(format!(
            "Several people are called {who}. Use the number that `fae people` shows"
        )),
        (None, _) => Err(format!("Nobody called {who} is connected")),
    }
}

fn table_of_people(people: &[Person]) -> String {
    if people.is_empty() {
        return "Nobody is connected\n".into();
    }
    let mut text = String::new();
    for person in people {
        let access = match person.access {
            Access::Owner => "owner",
            Access::Control => "control",
            Access::Watching => "watching",
        };
        let asks = if person.asks_for_control {
            " (requesting control)"
        } else {
            ""
        };
        writeln!(
            text,
            "{:<4} {access:<9} {}{asks}",
            person.number, person.name
        )
        .expect("writing to a string can't fail");
    }
    text
}

fn password(desktop: Option<&Which>, remove: bool) -> Result<String, String> {
    if remove {
        let title = desktop::set_password(desktop, None)?;
        return Ok(format!("Removed the password of desktop {title}\n"));
    }
    let password = ask_password("New password: ")?;
    if auth::can_ask() && ask_password("The same again: ")? != password {
        return Err("The two passwords are different".into());
    }
    let title = desktop::set_password(desktop, Some(&password))?;
    Ok(format!(
        "Everyone who connects to desktop {title} has to enter this password now, you too\n"
    ))
}

fn relay(
    desktop: Option<&Which>,
    from: Option<IpAddr>,
    is_managed: bool,
    who: Option<&str>,
) -> Result<(), String> {
    let who = who.map(serde_json::from_str).transpose();
    let who = who.map_err(|reason| reason.to_string())?;
    let mut from_desktop = desktop::connect(desktop)?;
    let failed = |reason| format!("Can't pass the connection on: {reason}");
    if let Some(from) = from {
        desktop::introduce(&mut from_desktop, from, is_managed, who.as_ref()).map_err(failed)?;
    }
    let mut to_desktop = from_desktop.try_clone().map_err(failed)?;
    let [mut input, mut output] = pipes();
    std::thread::spawn(move || {
        if let Ok(input) = &mut input {
            let _ = pass_on(input, &mut to_desktop);
        }
        // The client has gone, so the desktop's side ends too, which ends this program.
        let _ = to_desktop.shutdown(Shutdown::Both);
    });
    let output = output
        .as_mut()
        .map_err(|reason| failed(reason.kind().into()))?;
    // An error here means that the client has gone.
    let _ = pass_on(&mut from_desktop, output);
    Ok(())
}

/// What this gets and what it says, as files, because Rust's own standard output waits for the end
/// of a line.
fn pipes() -> [io::Result<File>; 2] {
    #[cfg(unix)]
    let pipes = {
        use std::os::fd::AsFd;
        [
            io::stdin().as_fd().try_clone_to_owned(),
            io::stdout().as_fd().try_clone_to_owned(),
        ]
    };
    #[cfg(windows)]
    let pipes = {
        use std::os::windows::io::AsHandle;
        [
            io::stdin().as_handle().try_clone_to_owned(),
            io::stdout().as_handle().try_clone_to_owned(),
        ]
    };
    pipes.map(|pipe| pipe.map(File::from))
}

/// Where the person is, if this runs over SSH.
fn ssh_comes_from() -> Option<IpAddr> {
    let connection = std::env::var("SSH_CONNECTION").ok()?;
    let address = connection.split(' ').next()?;
    // Some name the network card after it.
    address.split('%').next()?.parse().ok()
}

/// Copies until the end. `io::copy` would let the kernel move the data, but that locks a
/// pipe while it waits for more. The other end then can't read what is already in it.
fn pass_on(from: &mut impl Read, to: &mut impl io::Write) -> io::Result<()> {
    let mut buffer = vec![0; 64 << 10];
    loop {
        match from.read(&mut buffer)? {
            0 => return Ok(()),
            length => to.write_all(&buffer[..length])?,
        }
    }
}

fn started(desktop: &Desktop) -> String {
    let (program, renderer) = (&desktop.program, &desktop.renderer);
    let name = desktop.name.as_ref();
    let called = name.map_or(String::new(), |name| format!(", called {name}"));
    let mut text = if desktop.is_open {
        format!(
            "Sharing desktop :{}{called}, which is open already\n",
            desktop.display
        )
    } else {
        format!("Started {program} on :{}{called}\n", desktop.display)
    };
    // The GPU is what everyone expects, so only the rest needs words.
    let slower = match desktop.drawing {
        Drawing::OnGpu => None,
        Drawing::OnCpu => Some(
            "It draws on the CPU, because Fae found no GPU it can use. `fae probe` shows why"
                .into(),
        ),
        Drawing::AppsOnCpu => Some(format!(
            "Its apps draw on the CPU: they can't use {renderer}"
        )),
        Drawing::NvidiaNeedsModeset => Some(format!(
            "Its apps draw on the CPU: they can't use {renderer}. NVIDIA's driver usually \
             needs nvidia-drm.modeset=1 for this, and a restart"
        )),
    };
    let monitor = (desktop.is_open && desktop.hides_monitor)
        .then(|| "While you use it from another computer, its own monitor is dark".to_owned());
    for line in [slower, encoding(desktop), monitor].into_iter().flatten() {
        text += &format!("{line}\n");
    }
    let Some(address) = desktop.address() else {
        text += &format!("\nSee it with `fae connect {}`\n", desktop.display);
        return text;
    };
    text += &format!("\nConnect from another computer:\n\n  fae {address}\n");
    if !managing::is_set_up().unwrap_or(true) {
        text += "\nNobody can sign in yet. Set it up with `fae auth add`\n";
    }
    text
}

/// Says so if only the CPU can encode the video. When it draws too, that is no surprise.
fn encoding(desktop: &Desktop) -> Option<String> {
    let reason = desktop.on_cpu_because.as_ref()?;
    Some(format!("The CPU encodes its video: {reason}"))
}

fn table(desktops: &[Desktop]) -> String {
    if desktops.is_empty() {
        return "You have no desktops on this computer\n".into();
    }
    let name = |desktop: &Desktop| desktop.name.as_ref().map_or(String::new(), Name::to_string);
    let longest = desktops.iter().map(|desktop| name(desktop).chars().count());
    // Two spaces after the longest name, and no empty column if there are none.
    let width_of_names = longest
        .max()
        .filter(|&longest| longest > 0)
        .map_or(0, |longest| longest + 2);
    let mut text = String::new();
    for desktop in desktops {
        let Size { width, height } = desktop.size;
        let display = format!(":{}", desktop.display);
        let size = format!("{width}x{height}");
        let drawing = if desktop.is_open {
            "open"
        } else if desktop.drawing == Drawing::OnGpu {
            "GPU"
        } else {
            "CPU"
        };
        let name = name(desktop);
        let suspended = if desktop.is_suspended {
            " (suspended)"
        } else {
            ""
        };
        writeln!(
            text,
            "{display:<5} {name:<width_of_names$}{size:<11} {drawing}  {}{suspended}",
            desktop.program
        )
        .expect("writing to a string can't fail");
        if let Some(encoding) = encoding(desktop) {
            writeln!(text, "      {encoding}").expect("writing to a string can't fail");
        }
    }
    text
}
