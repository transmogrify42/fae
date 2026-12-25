//! `fae daemon`.

use crate::{ask_password, desktops};
use clap::Subcommand;
use fae_server::daemon::{self, Daemon, Settings};
use fae_server::desktop::account;
use std::io::{IsTerminal, stdin};
use std::num::NonZeroU16;
use std::path::PathBuf;

/// Runs the daemon itself. `fae daemon start` starts it in the background.
const SERVE: &str = "serve";

#[derive(Subcommand)]
pub enum Command {
    /// Start it in the background
    ///
    /// The first time, it asks you to choose a password.
    Start {
        /// The port for other computers. If several people run one on the same computer, each needs
        /// another port
        #[arg(long, default_value = "8443")]
        port: NonZeroU16,
        /// A certificate for browsers, as a PEM file with everyone who vouches for it. Without
        /// one they warn, because the daemon makes its own
        #[arg(long, value_name = "FILE", env = "FAE_CERTIFICATE")]
        certificate: Option<PathBuf>,
        /// The certificate's key, as a PEM file [default: it is in the same file]
        #[arg(long, value_name = "FILE", env = "FAE_KEY", requires = "certificate")]
        key: Option<PathBuf>,
    },
    /// Show whether it is running, and its address
    Status,
    /// Stop it
    ///
    /// Your desktops keep running.
    Stop,
    /// Change its password
    ///
    /// Everyone has to sign in again with the new one. Whoever has a desktop open keeps it until
    /// they disconnect.
    Password,
    #[command(name = SERVE, hide = true)]
    Serve,
}

impl Command {
    /// Returns what to print.
    pub fn run(self) -> Result<String, String> {
        match self {
            Self::Start {
                port,
                certificate,
                key,
            } => {
                let settings = Settings {
                    port: port.get(),
                    certificate: desktops::certificate_files(certificate, key)?,
                };
                if daemon::find()?.is_some() {
                    return Err(
                        "Your daemon is running already. `fae daemon status` shows its \
                                address"
                            .into(),
                    );
                }
                if !daemon::has_password()? {
                    choose_password()?;
                }
                let fae = std::env::current_exe()
                    .map_err(|reason| format!("Can't find the fae command: {reason}"))?;
                let mut fae = std::process::Command::new(fae);
                fae.args(["daemon", SERVE]);
                let daemon = daemon::start(&settings, fae)?;
                Ok(format!("Started your daemon\n\n{}", addresses(&daemon)))
            }
            Self::Status => Ok(match daemon::find()? {
                Some(daemon) => format!("Your daemon is running\n\n{}", addresses(&daemon)),
                None => "Your daemon isn't running. Start it with `fae daemon start`\n".into(),
            }),
            Self::Stop => {
                daemon::stop()?;
                Ok("Stopped your daemon. Your desktops keep running\n".into())
            }
            Self::Password => {
                choose_password()?;
                Ok("Changed the password of your daemon\n".into())
            }
            Self::Serve => {
                daemon::serve(desktops::SERVE);
                Ok(String::new())
            }
        }
    }
}

fn choose_password() -> Result<(), String> {
    let account = &account().name;
    let password = ask_password(&format!(
        "New password for {account}, for the daemon only: "
    ))?;
    // Scripts don't mistype.
    if stdin().is_terminal() && ask_password("The same again: ")? != password {
        return Err("The passwords are different. Nothing has changed".into());
    }
    daemon::set_password(&password)
}

fn addresses(daemon: &Daemon) -> String {
    let Daemon {
        account,
        computer,
        port,
        fingerprint,
        ..
    } = daemon;
    let fingerprint = fae_protocol::link::shown(fingerprint);
    format!(
        "Sign in as {account} from another computer:\n\n  \
         fae connect fae://{account}@{computer}:{port}\n  \
         https://{computer}:{port}\n\n\
         The first time, the app shows this fingerprint. Check that it is the same:\n\n  \
         {fingerprint}\n"
    )
}
