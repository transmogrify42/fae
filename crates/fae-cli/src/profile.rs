//! `fae profile`.

use clap::Subcommand;
use fae_server::service::profiles;

#[derive(Subcommand)]
pub enum Command {
    /// List how your files were before
    Versions,
    /// Make your files as they were in an older version
    Back {
        /// Its number in `fae profile versions`
        version: u64,
    },
    #[command(name = profiles::SYNC, hide = true)]
    Sync,
}

impl Command {
    /// Returns what to print.
    pub fn run(self) -> Result<String, String> {
        match self {
            Self::Versions => {
                let versions = profiles::versions()?;
                Ok(versions
                    .iter()
                    .map(|version| format!("{version}\n"))
                    .collect())
            }
            Self::Back { version } => {
                profiles::restore(version)?;
                Ok(format!(
                    "Your next desktop has the files of version {version}. To undo that, go back to \
                     the version before this one\n"
                ))
            }
            Self::Sync => profiles::sync().map(|()| String::new()),
        }
    }
}
