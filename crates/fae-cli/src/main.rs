//! The `fae` command.

use clap::{Parser, Subcommand};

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
    },
}

fn main() {
    match Cli::parse().command {
        Command::Probe { json } => {
            let report = fae_server::probe::run();
            if json {
                let text = serde_json::to_string_pretty(&report)
                    .expect("the report contains only plain data");
                println!("{text}");
            } else {
                print!("{report}");
            }
        }
    }
}
