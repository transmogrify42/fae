//! `fae service`.

use clap::Subcommand;
use fae_server::desktop::CertificateFiles;
use fae_server::service::{self, Settings};
use std::num::NonZeroU16;
use std::path::PathBuf;

/// Signs in one person.
const LOGIN_ONE: &str = "login-one";

/// Where the service keeps its own certificate.
const FOLDER: &str = "/var/lib/fae";

#[derive(Subcommand)]
pub enum Command {
    /// Install the service on this computer and start it. Run it again after an update
    Setup,
    /// Stop the service and remove it. Desktops keep running
    Remove,
    /// Make someone sign in again everywhere, for example after removing them at your provider.
    /// Desktops keep running
    SignOut {
        /// Their name at the provider, or their account's
        name: String,
    },
    /// Show what servers need to know about this computer, if it is a gateway for them
    Key,
    /// Let a gateway sign people in here
    Trust {
        /// What `fae service key` shows on the gateway
        key: String,
        /// The port of the service on this computer
        #[arg(long, default_value = "443")]
        port: NonZeroU16,
        /// Where the service keeps its own certificate
        #[arg(long, value_name = "FOLDER", default_value = FOLDER)]
        folder: PathBuf,
    },
    /// Let people sign in over the network. This runs as an account of its own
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
    /// Check who people are, and start desktops as them. This runs as root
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
            Self::Setup => return service::setup(),
            Self::Remove => return service::remove(),
            Self::SignOut { name } => {
                return service::sign_out(&name).map(|count| match count {
                    0 => format!("{name} isn't signed in\n"),
                    1 => format!("Signed {name} out in 1 place\n"),
                    _ => format!("Signed {name} out in {count} places\n"),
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
            }),
            Self::Login { folder } => {
                service::login(&["service".as_ref(), LOGIN_ONE.as_ref(), folder.as_ref()])
            }
            Self::LoginOne { folder } => {
                service::login_one(crate::desktops::SERVE, crate::desktops::RELAY, &folder)
            }
        }
        .map(|()| String::new())
    }
}
