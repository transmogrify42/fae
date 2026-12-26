//! `fae service`.

use crate::desktops::{self, certificate_files};
use clap::Subcommand;
use fae_server::daemon::{self, Daemon};
use fae_server::desktop::CertificateFiles;
use fae_server::service::{self, Settings};
use std::num::NonZeroU16;
use std::path::PathBuf;

/// Signs in one person.
const LOGIN_ONE: &str = "login-one";

/// Runs one person's service. `fae service start` starts it in the background.
const SERVE: &str = "serve";

/// Where the service keeps its own certificate.
const FOLDER: &str = "/var/lib/fae";

#[derive(Subcommand)]
pub enum Command {
    /// Start your own service, which needs no administrator
    ///
    /// `fae start` does this too. It gives all your desktops one address, and lets browsers start new
    /// ones. Each desktop can also be reached without it.
    Start {
        /// The port for other computers. It is remembered. If several people run Fae on the same
        /// computer, each needs another one [default: 8443]
        #[arg(long)]
        port: Option<NonZeroU16>,
        /// A certificate for browsers, as a PEM file with everyone who vouches for it. Without one they
        /// warn, because Fae makes its own. This is remembered
        #[arg(long, value_name = "FILE", env = "FAE_CERTIFICATE")]
        certificate: Option<PathBuf>,
        /// The certificate's key, as a PEM file [default: it is in the same file]
        #[arg(long, value_name = "FILE", env = "FAE_KEY", requires = "certificate")]
        key: Option<PathBuf>,
    },
    /// Show whether your service is running, its address and its fingerprint
    Status,
    /// Stop your service
    ///
    /// Your desktops keep running.
    Stop,
    #[command(name = SERVE, hide = true)]
    Serve,
    /// Install the service for everyone on this computer, as an administrator
    ///
    /// It gives many people desktops, each with their own account.
    Setup,
    /// Remove the service for everyone
    ///
    /// Desktops keep running.
    Remove,
    /// Make someone sign in again everywhere
    ///
    /// Use it for example after you remove someone at your sign-in provider. Their desktops keep
    /// running.
    SignOut {
        /// Their name at the provider, or their account's
        name: String,
    },
    /// Make a token for a program that uses the service's API
    ///
    /// A policy decides what the program may do.
    Token {
        /// What it is for. Policies know the program by this name
        name: String,
        /// Make the tokens with this name worthless instead
        #[arg(long)]
        remove: bool,
    },
    /// Show what servers need to know about this computer, if it is a gateway for them
    Key,
    /// Let a gateway sign people in here
    Trust {
        /// What `fae service key` shows on the gateway
        // Some keys start with a hyphen.
        #[arg(allow_hyphen_values = true)]
        key: String,
        /// The port of the service on this computer
        #[arg(long, default_value = "443")]
        port: NonZeroU16,
        /// Where the service keeps its own certificate
        #[arg(long, value_name = "FOLDER", default_value = FOLDER)]
        folder: PathBuf,
    },
    /// Run the part of the service that the network can reach
    ///
    /// `fae service setup` starts this through systemd, with an account of its own.
    Run {
        #[arg(long, default_value = "443")]
        port: NonZeroU16,
        /// A certificate that browsers trust, with those that vouch for it, as a PEM file
        #[arg(long, value_name = "FILE", requires = "key", env = "FAE_CERTIFICATE")]
        certificate: Option<PathBuf>,
        /// The certificate's key, as a PEM file
        #[arg(long, value_name = "FILE", requires = "certificate", env = "FAE_KEY")]
        key: Option<PathBuf>,
        /// Where the service keeps its own certificate, which clients remember
        #[arg(long, value_name = "FOLDER", default_value = FOLDER)]
        folder: PathBuf,
    },
    /// Run the part of the service that signs people in and starts their desktops
    ///
    /// `fae service setup` starts this through systemd, as root.
    Login {
        /// Where the service keeps its own certificate
        #[arg(long, value_name = "FOLDER", default_value = FOLDER)]
        folder: PathBuf,
    },
    #[command(name = LOGIN_ONE, hide = true)]
    LoginOne { folder: PathBuf },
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
                if daemon::find()?.is_some() {
                    return Err(
                        "Your service is running already. `fae service status` shows its address"
                            .into(),
                    );
                }
                let mut settings = daemon::Settings::load()?;
                settings.port = port.map_or(settings.port, NonZeroU16::get);
                let files = certificate_files(certificate, key)?;
                settings.certificate = files.or(settings.certificate);
                let daemon = start(&settings)?;
                settings.save()?;
                return Ok(format!("Started your service\n\n{}", about(&daemon)));
            }
            Self::Status => {
                return Ok(match daemon::find()? {
                    Some(daemon) => format!("Your service is running\n\n{}", about(&daemon)),
                    None => "Your service isn't running\n".into(),
                });
            }
            Self::Stop => {
                daemon::stop()?;
                return Ok("Stopped your service. Your desktops keep running\n".into());
            }
            Self::Serve => daemon::serve(desktops::SERVE),
            Self::Setup => return service::setup(),
            Self::Remove => return service::remove(),
            Self::SignOut { name } => {
                return service::sign_out(&name).map(|count| match count {
                    0 => format!("{name} isn't signed in\n"),
                    1 => format!("Signed {name} out in 1 place\n"),
                    _ => format!("Signed {name} out in {count} places\n"),
                });
            }
            Self::Token { name, remove: true } => {
                return service::remove_token(&name).map(|count| match count {
                    0 => format!("There is no token for {name}\n"),
                    _ => format!("Removed the tokens for {name}\n"),
                });
            }
            Self::Token { name, .. } => {
                return service::make_token(&name).map(|token| {
                    format!(
                        "{token}\n\nKeep it secret. It isn't shown again. It can do nothing until a \
                         policy in /etc/fae/policy.cedar permits it, such as:\n\n  \
                         permit (principal == Fae::Person::\"{name}\", action == \
                         Fae::Action::\"observe\", resource);\n"
                    )
                });
            }
            Self::Key => return service::key(),
            Self::Trust { key, port, folder } => {
                return service::trust(&key, port.get(), &folder);
            }
            Self::Run {
                port,
                certificate,
                key,
                folder,
            } => service::run(Settings {
                port: port.get(),
                certificate: certificate
                    .zip(key)
                    .map(|(certificate, key)| CertificateFiles { certificate, key }),
                folder,
            })?,
            Self::Login { folder } => {
                service::login(&["service".as_ref(), LOGIN_ONE.as_ref(), folder.as_ref()])?;
            }
            Self::LoginOne { folder } => {
                service::login_one(desktops::SERVE, desktops::RELAY, &folder)?;
            }
        }
        Ok(String::new())
    }
}

/// Starts this person's own service in the background.
pub fn start(settings: &daemon::Settings) -> Result<Daemon, String> {
    let fae = std::env::current_exe()
        .map_err(|reason| format!("Can't find the fae command: {reason}"))?;
    let mut fae = std::process::Command::new(fae);
    fae.args(["service", SERVE]);
    daemon::start(settings, fae)
}

fn about(daemon: &Daemon) -> String {
    let Daemon {
        computer,
        port,
        fingerprint,
        ..
    } = daemon;
    format!(
        "Your desktops are at:\n\n  https://{computer}:{port}\n\n\
         The first time, other computers may ask whether this fingerprint is right:\n\n  {}\n",
        fae_protocol::link::shown(fingerprint)
    )
}
