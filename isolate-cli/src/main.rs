use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::path::PathBuf;

use isolate_core::commands;

/// Isolate — A secure, disposable, read-only file viewer for untrusted files.
///
/// Opens files in an isolated sandbox with no network access, no write permissions,
/// and full process isolation. Designed for safely viewing email attachments and
/// files from untrusted sources.
#[derive(Parser, Debug)]
#[command(name = "isolate", version, about, long_about = None)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,

    /// Enable verbose output for debugging
    #[arg(short, long, global = true)]
    pub verbose: bool,
}

#[derive(Subcommand, Debug, Clone)]
pub enum Command {
    /// Open a file in the secure, sandboxed viewer
    #[command(name = "-view", visible_alias = "view")]
    View {
        /// Path to the file to open
        file: PathBuf,

        /// DANGEROUS: open the file even if no working sandbox is available
        #[arg(long)]
        insecure: bool,
    },

    /// Forcefully destroy a viewing session
    #[command(name = "-crash", visible_alias = "crash")]
    Crash {
        /// Session ID, window ID, or filename to destroy
        target: String,
    },

    /// Open the GUI launcher with drag-and-drop interface
    #[command(name = "-new", visible_alias = "new")]
    New,

    /// List all active viewing sessions
    #[command(name = "-list", visible_alias = "list")]
    List,

    /// Scan a file for malware using the configured AV engine
    #[command(name = "-scan", visible_alias = "scan")]
    Scan {
        /// Path to the file to scan
        file: PathBuf,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    if cli.verbose {
        eprintln!("[isolate] verbose mode enabled");
    }

    match cli.command {
        Command::View { file, insecure } => {
            let file = file
                .canonicalize()
                .with_context(|| format!("File not found: {}", file.display()))?;
            commands::view(&file, cli.verbose, insecure)
        }
        Command::Crash { target } => commands::crash(&target, cli.verbose),
        Command::New => commands::new_gui(cli.verbose),
        Command::List => commands::list(cli.verbose),
        Command::Scan { file } => {
            let file = file
                .canonicalize()
                .with_context(|| format!("File not found: {}", file.display()))?;
            commands::scan_file(&file, cli.verbose)
        }
    }
}
