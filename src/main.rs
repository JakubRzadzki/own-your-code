//! One program with two jobs. It installs the skills and the commit reminder for the AI agents on
//! this computer, and it is the reminder that those agents call before every shell command.

use std::path::PathBuf;
use std::process::exit;

use clap::{Args, Parser, Subcommand, ValueEnum};

#[derive(Parser)]
#[command(
    version,
    about = "Understand AI-written code before you ship it.",
    after_help = "Run it without a command to get the menu."
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Install the skills and the commit reminder
    Install {
        #[command(flatten)]
        target: Target,
        /// How strict the reminder is
        #[arg(long, value_enum, conflicts_with = "project")]
        mode: Option<Mode>,
    },
    /// Remove them again
    Uninstall {
        #[command(flatten)]
        target: Target,
    },
    /// Show what is installed, where, and how strict it is
    Status,
    /// Strict mode: the paused code has been explained
    Explained,
    /// Strict mode: commit without explaining, and write down why
    Skip {
        /// Why you commit code you did not explain
        reason: String,
    },
}

/// What install and uninstall have in common.
#[derive(Args, Debug)]
struct Target {
    /// Agents, separated by commas: claude, copilot, kiro, codex, cursor, gemini, opencode
    #[arg(long, value_name = "AGENTS", value_delimiter = ',')]
    agent: Vec<String>,
    /// Only the skills, in this repository, for everyone who clones it
    #[arg(long, value_name = "FOLDER")]
    project: Option<PathBuf>,
    /// Show what would change, and stop
    #[arg(long)]
    dry_run: bool,
    /// Do not ask before changing anything
    #[arg(long, short)]
    yes: bool,
}

/// How strict the reminder is.
#[derive(Clone, Copy, Debug, ValueEnum)]
enum Mode {
    /// Pauses a risky commit once
    Remind,
    /// Keeps it paused until you explain it or say why not
    Strict,
    /// Skills only
    Quiet,
}

fn main() {
    let missing = match Cli::parse().command {
        None => "The menu".to_string(),
        Some(command) => format!("{command:?}"),
    };
    eprintln!("{missing} is not written yet.");
    exit(1);
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    /// The program and the plugin are released together.
    #[test]
    fn the_plugin_has_the_same_version() {
        let plugin: Value =
            serde_json::from_str(include_str!("../plugin/.claude-plugin/plugin.json")).unwrap();
        assert_eq!(plugin["version"], env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn the_commands_are_well_formed() {
        use clap::CommandFactory;
        super::Cli::command().debug_assert();
    }
}
