//! `fae agent`.

use clap::{Subcommand, ValueEnum};
use fae_server::desktop::{self, Agents, Setup, agents_file, pass_on_tools};
use std::fmt::Write;

#[derive(Subcommand)]
pub enum Command {
    /// Add an agent, or change its command
    ///
    /// It works with your account and your files.
    Add {
        /// What people call it in the chat, such as Claude
        name: String,
        /// The agent's own name for how it works, such as a mode in which it always asks first
        #[arg(long)]
        mode: Option<String>,
        /// Let it see the desktop, or see and use it. It asks before it uses it for you
        #[arg(long, value_enum)]
        desktop: Option<Reach>,
        /// A program that speaks the Agent Client Protocol
        #[arg(last = true, required = true)]
        command: Vec<String>,
    },
    /// Remove an agent from all your desktops
    Remove { name: String },
    /// Show your agents and their commands
    List,
    /// How agents reach the desktop. They start this themselves
    #[command(hide = true)]
    Tools,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Reach {
    See,
    Use,
}

impl From<Reach> for desktop::Reach {
    fn from(reach: Reach) -> Self {
        match reach {
            Reach::See => Self::See,
            Reach::Use => Self::Use,
        }
    }
}

impl Command {
    /// Returns what to print.
    pub fn run(self) -> Result<String, String> {
        if matches!(self, Self::Tools) {
            return pass_on_tools().map(|()| String::new());
        }
        let file = agents_file().ok_or("Your account has no home folder")?;
        let mut agents = Agents::load(&file)?;
        match self {
            Self::Add {
                name,
                mode,
                desktop,
                command,
            } => {
                let desktop = desktop.map(Into::into);
                let setup = Setup {
                    command,
                    mode,
                    desktop,
                };
                agents.0.insert(name.clone(), setup);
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
            Self::Tools => Ok(String::new()),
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
