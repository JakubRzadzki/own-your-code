//! One program with two jobs. It installs the skills and the commit reminder for the AI agents on
//! this computer, and it is the reminder that those agents call before every shell command.

mod config;
mod reminder;
mod risk;

use std::io::{self, IsTerminal};
use std::process::exit;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(version, about = "Understand AI-written code before you ship it.")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Strict mode: the paused code has been explained
    Explained,
    /// Strict mode: commit without explaining, and write down why
    Skip {
        /// Why you commit code you did not explain
        reason: String,
    },
}

fn main() {
    // Before clap, because clap ends with code 2 when it does not know an argument,
    // and to every agent code 2 means "stop this command".
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.first().is_some_and(|first| first == "hook") {
        exit(reminder::hook(&arguments[1..]));
    }
    // Cursor can also run the hooks of Claude Code, but then it leaves out the word "hook".
    if arguments.is_empty() && !io::stdin().is_terminal() {
        let input = reminder::read_input();
        if input.contains(&b'{') {
            exit(reminder::answer(&input));
        }
    }

    let result = match Cli::parse().command {
        Command::Explained => reminder::explained(),
        Command::Skip { reason } => reminder::skip(&reason),
    };
    if let Err(problem) = result {
        eprintln!("{problem}");
        exit(1);
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;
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
        super::Cli::command().debug_assert();
    }
}
