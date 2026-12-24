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
    /// Make a token with which a program can use the service's API. A policy decides what it may do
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
