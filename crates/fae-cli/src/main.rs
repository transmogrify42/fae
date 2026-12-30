//! The `fae` command.

mod agent;
mod auth;
mod desktops;
#[cfg(all(test, target_os = "linux"))]
mod documented;
mod people;
mod policy;
#[cfg(target_os = "linux")]
mod service;
mod watermark;

use clap::{CommandFactory, Parser, Subcommand};
#[cfg(any(target_os = "macos", windows))]
use fae_client::identity::Whose;
use fae_client::identity::{Identity, Proof};
use fae_client::{ForChannel, Local, Options};
use fae_protocol::names::{Address, Which};
use std::ffi::OsString;
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
#[cfg(windows)]
use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList};

/// What macOS shows in the menu bar is otherwise the name of the command.
// SAFETY: This is where the system looks for it in a program without a bundle, and nothing else
// is in there.
#[cfg(target_os = "macos")]
#[used]
#[unsafe(link_section = "__TEXT,__info_plist")]
static ABOUT: [u8; include_bytes!("Info.plist").len()] = *include_bytes!("Info.plist");

/// Fae virtual desktops
///
/// `fae` alone opens a window where you can choose a desktop. `fae server:32` is short for
/// `fae connect server:32`.
#[derive(Parser)]
#[command(name = "fae", version, args_conflicts_with_subcommands = true)]
struct Cli {
    /// For links that people click in other programs. It asks before it connects.
    #[arg(long, hide = true, num_args = 0..=1, value_name = "LINK")]
    open: Option<Option<String>>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    #[command(flatten)]
    Desktops(desktops::Command),
    /// Show a desktop in a window
    Connect {
        /// Its name or number, such as work or 32. For one on another computer, put that computer in
        /// front, such as server:32 or me@server:work. A link from `fae url` works too.
        /// ssh://me@server:work goes through SSH, and fae://me@server:9443/work to another port
        /// [default: your only desktop]
        desktop: Option<Address>,
        /// Send less data over a slow connection: thin colored lines and small colored text
        /// look less sharp, and still pictures are close to the original but not exact
        #[arg(long)]
        less_data: bool,
        /// Never use more than this many megabits per second for the picture
        #[arg(long, value_name = "MBIT/S", value_parser = clap::value_parser!(u32).range(1..=1000))]
        limit: Option<u32>,
        /// Connect programs in the desktop with a program on this computer, such as notes=my-program. In
        /// the desktop, `fae channel notes` gets what my-program prints, and my-program what is
        /// written there. It runs with your rights, so choose one that is careful with what it gets.
        /// Can be given several times
        #[arg(long = "channel", value_name = "NAME=COMMAND")]
        channels: Vec<ForChannel>,
        #[command(flatten)]
        instead: Instead,
    },
    /// Run one app on another computer through SSH, and show it in a window here
    ///
    /// There is no desktop around it. Closing the window closes the app.
    Run {
        /// The computer, which this reaches through SSH, such as ssh://me@server
        computer: Address,
        /// The app, and what to tell it, such as gimp picture.png
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        app: Vec<String>,
    },
    /// Show a desktop on another computer in your browser, through SSH
    Tunnel {
        /// The desktop, such as ssh://me@server:work or ssh://server:32
        desktop: Address,
    },
    /// Set up AI agents that people can talk to in the chat of your desktops
    #[command(subcommand)]
    Agent(agent::Command),
    /// Check and test the policies that say who may do what
    #[command(subcommand)]
    Policy(policy::Command),
    /// Find out whose hidden watermark is in a picture that someone has passed on
    Watermark(watermark::Command),
    #[command(flatten)]
    People(people::Command),
    /// Choose how people sign in: OAuth, PKI, passwords or SSH keys
    #[command(subcommand)]
    Auth(auth::Command),
    /// Run Fae's service, for yourself or for everyone on this computer
    #[cfg(target_os = "linux")]
    #[command(subcommand)]
    Service(service::Command),
    /// Report what this machine's GPUs can render and encode
    Probe {
        /// Print the report as JSON
        #[arg(long)]
        json: bool,
        /// Also count how many videos each GPU can encode at once. This opens as many
        /// as the driver allows for a moment, so other programs may fail to start
        /// encoding meanwhile
        #[arg(long)]
        sessions: bool,
    },
}

fn main() -> ExitCode {
    #[cfg(windows)]
    leave_console();
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    give_memory_back();
    if let Some(answer) = fae_client::answer_ssh(std::env::args_os()) {
        return finish(answer.ok_or_else(|| "Nobody has answered".into()));
    }
    let given = Cli::parse_from(arguments(std::env::args_os()));
    let Some(command) = given.command else {
        return start(given.open.flatten());
    };
    match command {
        Command::Probe { json, sessions } => {
            let report = fae_server::probe::run(sessions);
            if json {
                let text = serde_json::to_string_pretty(&report)
                    .expect("the report contains only plain data");
                print(&format!("{text}\n"))
            } else {
                print(&report.to_string())
            }
        }
        Command::Connect {
            desktop,
            less_data,
            limit,
            channels,
            instead,
        } => {
            let shown = connect(
                desktop,
                instead,
                Options {
                    less_data,
                    limit: limit.map(|limit| limit * 1000),
                    channels: channels.into(),
                    ..Options::default()
                },
            );
            finish(shown.map(|()| String::new()))
        }
        Command::Run { computer, app } => finish(run(&computer, &app).map(|()| String::new())),
        Command::Tunnel { desktop } => finish(tunnel(&desktop).map(|()| String::new())),
        Command::Policy(command) => finish(command.run()),
        Command::Watermark(command) => finish(command.run()),
        Command::Agent(command) => finish(command.run()),
        Command::People(command) => finish(command.run()),
        Command::Auth(command) => finish(command.run()),
        #[cfg(target_os = "linux")]
        Command::Service(command) => finish(command.run()),
        Command::Desktops(command) => finish(command.run()),
    }
}

/// Someone who clicks an icon or a link gets a console that has only this program in it. Windows
/// 11 doesn't open one, because the program's manifest says so.
#[cfg(windows)]
fn leave_console() {
    let mut programs = [0; 2];
    // SAFETY: There is room for as many as it is told. The other call has no conditions.
    unsafe {
        if GetConsoleProcessList(programs.as_mut_ptr(), programs.len() as u32) == 1 {
            FreeConsole();
        }
    }
}

/// Has the system take back every large piece of memory as soon as nothing needs it. Otherwise the C
/// library keeps them for others. x264 asks for far more than it uses, and what it got from there
/// counted as used. In the app, pictures come and go like that.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn give_memory_back() {
    // SAFETY: this only changes a setting. If it fails, everything still works.
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 1 << 20);
    }
}

/// Opens the start window. Without a screen, such as over SSH, the help is more useful.
fn start(link: Option<String>) -> ExitCode {
    let has = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    let has_screen = cfg!(not(target_os = "linux")) || has("DISPLAY") || has("WAYLAND_DISPLAY");
    if !has_screen {
        return finish(Ok(Cli::command().render_help().to_string()));
    }
    let shown = fae_client::start(find_local, link);
    finish(shown.map(|()| String::new()))
}

/// Finds a desktop on this computer.
fn find_local(desktop: Option<&Which>) -> Result<Local, String> {
    fae_server::desktop::connect(desktop)
}

/// Puts `connect` in front of an address that is given instead of a command. No command
/// has one of these in it.
fn arguments(given: impl Iterator<Item = OsString>) -> Vec<OsString> {
    let mut arguments: Vec<OsString> = given.collect();
    let first = arguments.get(1).and_then(|first| first.to_str());
    if first.is_some_and(|first| first.contains([':', '.', '@']) && !first.starts_with('-')) {
        arguments.insert(1, "connect".into());
    }
    arguments
}

/// What people can sign in with instead of a password.
#[derive(clap::Args)]
struct Instead {
    /// Sign in with the certificate in this PEM file
    #[arg(long, value_name = "FILE")]
    certificate: Option<PathBuf>,
    /// The certificate's key, if another file has it
    #[arg(long, value_name = "FILE", requires = "certificate")]
    key: Option<PathBuf>,
    /// Sign in with your smart card. If yours isn't found, say which
    /// PKCS #11 library knows it
    #[arg(
        long,
        value_name = "LIBRARY",
        num_args = 0..=1,
        require_equals = true,
        conflicts_with = "certificate"
    )]
    smart_card: Option<Option<PathBuf>>,
    /// Sign in with your Kerberos ticket
    #[arg(long, conflicts_with_all = ["certificate", "smart_card"])]
    kerberos: bool,
    /// Show that this computer is managed, with the certificate and key in
    /// this PEM file from your device manager
    #[arg(
        long,
        value_name = "FILE",
        conflicts_with_all = ["certificate", "smart_card"]
    )]
    device_certificate: Option<PathBuf>,
    /// Sign in with a certificate of yours that this computer keeps
    #[cfg(any(target_os = "macos", windows))]
    #[arg(long, conflicts_with_all = ["certificate", "smart_card", "kerberos", "device_certificate"])]
    my_certificate: bool,
    /// Show that this computer is managed, with the certificate that your
    /// device manager has put on it
    #[cfg(any(target_os = "macos", windows))]
    #[arg(long, conflicts_with_all = ["certificate", "smart_card", "device_certificate", "my_certificate"])]
    managed_computer: bool,
}

impl Instead {
    fn is_used(&self) -> bool {
        #[cfg(any(target_os = "macos", windows))]
        if self.my_certificate || self.managed_computer {
            return true;
        }
        self.certificate.is_some()
            || self.smart_card.is_some()
            || self.kerberos
            || self.device_certificate.is_some()
    }

    /// What shows that the computer is managed.
    fn device(&self) -> Result<Option<Identity>, String> {
        #[cfg(any(target_os = "macos", windows))]
        if self.managed_computer {
            return Identity::from_system(Whose::Computer).map(Some);
        }
        let file = self.device_certificate.as_deref();
        file.map(|file| Identity::from_files(file, None))
            .transpose()
    }

    fn proof(self) -> Result<Option<Proof>, String> {
        #[cfg(any(target_os = "macos", windows))]
        if self.my_certificate {
            let identity = Identity::from_system(Whose::Person)?;
            return Ok(Some(Proof::Certificate(Arc::new(identity))));
        }
        let identity = if let Some(certificate) = self.certificate {
            Identity::from_files(&certificate, self.key.as_deref())?
        } else if let Some(library) = self.smart_card {
            Identity::from_card(library, &mut Terminal)?
        } else {
            return Ok(self.kerberos.then_some(Proof::Kerberos));
        };
        Ok(Some(Proof::Certificate(Arc::new(identity))))
    }
}

fn connect(address: Option<Address>, instead: Instead, mut options: Options) -> Result<(), String> {
    let address = address.unwrap_or(Address::Here(None));
    options.address = address.to_string();
    let address = fae_client::find(address)?;
    if instead.is_used() && !matches!(address, Address::Service { .. }) {
        return Err("Certificates and Kerberos are for signing in, such as at server:32".into());
    }
    match address {
        Address::Link(link) => fae_client::show_link(link, options),
        Address::Service {
            account,
            place,
            desktop,
        } => {
            let desktop = desktop.as_ref();
            let device = instead.device()?;
            fae_client::show_from_service(
                place,
                account.as_deref(),
                desktop,
                instead.proof()?,
                device,
                &mut Terminal,
                options,
            )
        }
        Address::OverSsh { computer, desktop } => {
            fae_client::show_over_ssh(&computer, desktop.as_ref(), options)
        }
        Address::Here(desktop) => fae_client::show(find_local(desktop.as_ref())?, options),
        Address::There { .. } => unreachable!("it was found"),
    }
}

fn run(computer: &Address, app: &[String]) -> Result<(), String> {
    match computer {
        Address::OverSsh {
            computer,
            desktop: None,
        } => fae_client::run_over_ssh(computer, app, Options::default()),
        _ => Err("Say on which computer, and that this may use SSH, such as ssh://server".into()),
    }
}

fn tunnel(address: &Address) -> Result<(), String> {
    let Address::OverSsh { computer, desktop } = address else {
        return Err("Say which desktop, and that this may use SSH, such as ssh://server:32".into());
    };
    fae_client::tunnel::run(computer, desktop.as_ref(), |address| {
        let _ = print(&format!(
            "Open this in your browser:\n\n  {address}\n\nIt works until you end this with Ctrl+C\n"
        ));
    })
}

struct Terminal;

impl fae_client::service::Terminal for Terminal {
    fn tell(&mut self, text: &str) {
        let _ = print(&format!("{}\n", printable(text)));
    }

    fn ask(&mut self, question: &str, is_secret: bool) -> Result<String, String> {
        let question = printable(question);
        if is_secret || !io::stdin().is_terminal() {
            return ask_password(&question);
        }
        ask(&question)
    }
}

/// Asks in the terminal. Scripts can answer through standard input.
fn ask(question: &str) -> Result<String, String> {
    if io::stdin().is_terminal() {
        let _ = print(question);
    }
    let mut line = String::new();
    match io::stdin().read_line(&mut line) {
        Ok(0) => Err("Nobody has answered".into()),
        Ok(_) => Ok(line.trim_end_matches(['\r', '\n']).to_owned()),
        Err(reason) => Err(format!("Can't read the answer: {reason}")),
    }
}

/// Asks in the terminal without showing what is typed. Scripts can pass it through standard
/// input.
fn ask_password(question: &str) -> Result<String, String> {
    let answer = if io::stdin().is_terminal() {
        rpassword::prompt_password(question)
    } else {
        let mut line = String::new();
        io::stdin()
            .read_line(&mut line)
            .map(|_| line.trim_end_matches(['\r', '\n']).to_owned())
    };
    answer.map_err(|reason| format!("Can't read the password: {reason}"))
}

fn finish(result: Result<String, String>) -> ExitCode {
    match result {
        Ok(text) => print(&text),
        Err(reason) => {
            eprintln!("fae: {}", printable(&reason));
            ExitCode::FAILURE
        }
    }
}

/// Leaves out control characters, which could make the terminal show something false. Some texts
/// come from a server that nobody has checked yet.
fn printable(text: &str) -> String {
    let is_safe = |c: &char| !c.is_control() || *c == '\n';
    text.chars().filter(is_safe).collect()
}

/// Writes to standard output. A reader that stops early, such as `head`, is not an
/// error.
fn print(text: &str) -> ExitCode {
    let mut out = io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Err(error) if error.kind() != io::ErrorKind::BrokenPipe => {
            eprintln!("fae: could not write the report: {error}");
            ExitCode::FAILURE
        }
        _ => ExitCode::SUCCESS,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_alone_means_connect() {
        let read = |text: &str| arguments(text.split(' ').map(OsString::from)).join(" ".as_ref());
        assert_eq!(read("fae server:32"), "fae connect server:32");
        assert_eq!(read("fae me@10.0.0.7"), "fae connect me@10.0.0.7");
        assert_eq!(read("fae :32"), "fae connect :32");
        assert_eq!(read("fae fae://a:1/#x"), "fae connect fae://a:1/#x");
        assert_eq!(read("fae start :32"), "fae start :32");
        assert_eq!(read("fae --x=a:b"), "fae --x=a:b");
    }

    /// Anyone can write one, and Windows leaves its quotes as they are.
    #[test]
    fn a_link_brings_no_options() {
        let read = |all: &[&str]| Cli::try_parse_from(all).map(|given| given.open.flatten());
        assert_eq!(
            read(&["fae", "--open", "fae://a:1/#x"]).unwrap().as_deref(),
            Some("fae://a:1/#x")
        );
        assert_eq!(read(&["fae", "--open"]).unwrap(), None);
        assert!(read(&["fae", "--open", "fae://a", "connect", "--channel", "a=b"]).is_err());
        assert!(read(&["fae", "--open", "fae://a", "b"]).is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_key_can_start_with_a_hyphen() {
        let read = |text: &str| Cli::try_parse_from(text.split(' ')).map(drop);
        assert!(read("fae service trust -7x_y").is_ok());
        assert!(read("fae service trust -7x_y --port 8443").is_ok());
    }
}
