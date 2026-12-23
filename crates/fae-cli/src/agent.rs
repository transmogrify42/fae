//! `fae agent`.

use clap::Subcommand;
use fae_server::desktop::{Agents, Setup, agents_file};
use std::fmt::Write;

#[derive(Subcommand)]
pub enum Command {
    /// Add an agent, or change its command. It works with your account and your files
    Add {
        /// What people call it in the chat, such as Claude
        name: String,
        /// The agent's own name for how it works, such as a mode in which it always asks first
        #[arg(long)]
        mode: Option<String>,
        /// A program that speaks the Agent Client Protocol
        #[arg(last = true, required = true)]
        command: Vec<String>,
    },
    /// Remove an agent from all your desktops
    Remove { name: String },
    /// Show your agents and their commands
    List,
}

impl Command {
    /// Returns what to print.
    pub fn run(self) -> Result<String, String> {
        let file = agents_file().ok_or("Your account has no home folder")?;
        let mut agents = Agents::load(&file)?;
        match self {
            Self::Add {
                name,
                mode,
                command,
            } => {
                agents.0.insert(name.clone(), Setup { command, mode });
                agents.save(&file)?;
                Ok(format!(
                    "{name} is in the chat of your desktops now. Write @{name} there to ask something\n"
                ))
            }
            Self::Remove { name } => {
                let removed = agents.0.remove(&name);
                removed.ok_or_else(|| format!("There is no agent called {name}"))?;
                agents.save(&file)?;
                Ok(format!("Removed {name}\n"))
            }
            Self::List => Ok(agents
                .0
                .iter()
                .fold(String::new(), |mut all, (name, setup)| {
                    let _ = writeln!(all, "{name}: {}", setup.command.join(" "));
                    all
                })),
        }
    }
}
