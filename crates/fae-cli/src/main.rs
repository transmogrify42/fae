//! The `fae` command.

use clap::{Parser, Subcommand};
use std::io::{self, Write};
use std::process::ExitCode;

/// Fae virtual desktops. Early development: only `fae probe` works so far.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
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
    match Cli::parse().command {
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
    }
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
