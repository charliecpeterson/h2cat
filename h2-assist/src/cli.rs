use clap::{Parser, Subcommand};

#[derive(Parser, Debug)]
#[command(name = "h2-assist", version, about = "HPC assistant CLI/TUI")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Ask a single question and print a response.
    Query {
        text: String,
    },
    /// Check backend health and report latency.
    Health,
    /// Open an interactive chat TUI.
    Chat,
    /// Generate a Slurm script.
    Generate {
        #[arg(long, default_value_t = 1)]
        gpus: u32,
        #[arg(long, default_value = "01:00:00")]
        time: String,
    },
    /// Validate and run a command via the backend executor.
    Run {
        #[arg(long)]
        cmd: String,
    },
    /// Resume a session by id.
    Session {
        id: String,
    },
}
