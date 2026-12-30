//! One program with two jobs. It installs the skills and the commit reminder for the AI agents on
//! this computer, and it is the reminder that those agents call before every shell command.

mod agents;
mod command;
mod config;
mod debt;
mod docstring;
mod files;
mod github;
mod install;
mod json_file;
mod learn;
mod lessons;
mod look;
mod menu;
mod packages;
mod reminder;
mod risk;
mod silent;
mod stats;
mod steps;

use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::process::exit;

use clap::builder::PossibleValuesParser;
use clap::{Args, Parser, Subcommand};

use agents::{AGENTS, Agent};
use config::{Config, Mode};
use debt::Answer;
use steps::Plan;

#[derive(Parser)]
#[command(
    version,
    about = "Understand AI-written code before you ship it.",
    after_help = "Run it without a command to get the menu.",
    styles = look::help_styles()
)]
struct Cli {
    /// Run as if started in this folder
    #[arg(short = 'C', long = "dir", value_name = "FOLDER", global = true, hide = true)]
    dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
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
    /// Show how many of the last 200 commits would have been paused, and why
    History,
    /// Preview which changes count as high risk and check .own-your-code.json
    Check {
        /// Check only what is staged for commit
        #[arg(long, conflicts_with = "paths")]
        staged: bool,
        /// Check everything that HEAD has and this branch does not, like in a pull request
        #[arg(long, value_name = "BRANCH", conflicts_with_all = ["staged", "paths"])]
        base: Option<String>,
        /// Show the result in the pull request, when this runs in GitHub Actions
        #[arg(long)]
        github: bool,
        /// Specific files to check instead of uncommitted git changes
        paths: Vec<PathBuf>,
    },
    /// List open items in .understanding/debt.md
    Debt,
    /// Show which kinds of risk failed, and which ones you missed, explained and skipped, in the
    /// last 90 days
    Stats,
    /// Show how risky code fails and what prevents it, with something that really happened
    Learn {
        /// The kind of risk, or a part of its name, like "money". Without it, all kinds are listed
        kind: Vec<String>,
    },
    /// List what comes back for a review today, or write down how one of them went
    Review {
        /// The answer to this item was right: ask again in 14 days, then in 60, then close it
        #[arg(long, value_name = "NUMBER", conflicts_with_all = ["wrong", "gone"])]
        right: Option<usize>,
        /// The answer to this item was wrong: ask again in 3 days
        #[arg(long, value_name = "NUMBER", conflicts_with = "gone")]
        wrong: Option<usize>,
        /// The code of this item does not exist any more: close it
        #[arg(long, value_name = "NUMBER")]
        gone: Option<usize>,
    },
    /// Write down what somebody got wrong about the code, so that it comes back in 3 days
    Missed {
        /// The file and the function, like "refunds.py refund()"
        #[arg(long, value_name = "PLACE")]
        at: String,
        /// What really happens, like "a retry pays the user twice"
        #[arg(allow_hyphen_values = true)]
        what: String,
    },
    /// Write down what went wrong in a session and how to avoid it, or list these notes
    Lesson {
        /// What really happened, like "a retry paid the user twice". Without it, all are listed
        #[arg(allow_hyphen_values = true, requires_all = ["at", "solution", "avoid"])]
        what: Option<String>,
        /// The file and the function, like "refunds.py refund()"
        #[arg(long, value_name = "PLACE", requires = "what")]
        at: Option<String>,
        /// What solved it, like "every refund has an idempotency key"
        #[arg(long, value_name = "TEXT", requires = "what", allow_hyphen_values = true)]
        solution: Option<String>,
        /// What to do or to check next time, like "run every test that moves money twice"
        #[arg(long, value_name = "TEXT", requires = "what", allow_hyphen_values = true)]
        avoid: Option<String>,
    },
    /// Write down what fails without anybody noticing, close one of these, or list the open ones
    SilentFailures {
        /// What goes wrong, like "an error of the source is thrown away"
        #[arg(allow_hyphen_values = true, requires_all = ["at", "seen", "really", "fix"])]
        what: Option<String>,
        /// The file and the function, like "jobs/load.py load()"
        #[arg(long, value_name = "PLACE", requires = "what")]
        at: Option<String>,
        /// What you see then, like "the job ends without an error"
        #[arg(long, value_name = "TEXT", requires = "what", allow_hyphen_values = true)]
        seen: Option<String>,
        /// What really happens, like "the day is missing in the report"
        #[arg(long, value_name = "TEXT", requires = "what", allow_hyphen_values = true)]
        really: Option<String>,
        /// What prevents it or makes somebody notice, like "let the error through"
        #[arg(long, value_name = "TEXT", requires = "what", allow_hyphen_values = true)]
        fix: Option<String>,
        /// Somebody would notice this one now
        #[arg(long, value_name = "NUMBER", conflicts_with_all = ["what", "at", "seen", "really", "fix"])]
        fixed: Option<usize>,
        /// This one may stay silent
        #[arg(
            long,
            value_name = "NUMBER",
            requires = "why",
            conflicts_with_all = ["what", "at", "seen", "really", "fix", "fixed"]
        )]
        accepted: Option<usize>,
        /// Why nobody has to notice it, like "it is only a cache"
        #[arg(
            long,
            value_name = "TEXT",
            requires = "accepted",
            conflicts_with = "fixed",
            allow_hyphen_values = true
        )]
        why: Option<String>,
    },
    /// Strict mode: the paused code has been explained
    Explained,
    /// Strict mode: commit without explaining, and write down why
    Skip {
        /// Why you commit code you did not explain
        #[arg(required = true, allow_hyphen_values = true)]
        reason: Vec<String>,
    },
}

/// What install and uninstall have in common.
#[derive(Args)]
struct Target {
    /// Which agents, separated by commas
    #[arg(long, value_name = "AGENTS", value_delimiter = ',', value_parser = agent_names())]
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

fn main() {
    // Before clap, because clap ends with code 2 when it does not know an argument,
    // and to every agent code 2 means "stop this command".
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.first().is_some_and(|first| first == "hook") {
        exit(reminder::hook(&arguments[1..]));
    }
    // Cursor can also run the hooks of Claude Code, but then it leaves out the word "hook".
    if arguments.is_empty() && !io::stdin().is_terminal() {
        let payload = reminder::read_input();
        if payload.is_object() {
            exit(reminder::answer(payload));
        }
    }

    look::respect_no_color();
    let cli = Cli::parse();
    let dir = cli.dir.as_deref();
    let result = match cli.command {
        None => menu::run(),
        Some(Command::Install { target, mode }) => install(target, mode),
        Some(Command::Uninstall { target }) => uninstall(target),
        Some(Command::Status) => install::status(),
        Some(Command::Check { staged, base, github, paths }) => {
            reminder::check_cli(&paths, staged, base.as_deref(), github, dir)
        }
        Some(Command::History) => reminder::history(dir),
        Some(Command::Debt) => debt::debt(dir),
        Some(Command::Stats) => stats::stats(dir),
        Some(Command::Learn { kind }) => learn::learn(&kind.join(" "), dir),
        Some(Command::Review { right, wrong, gone }) => {
            let answers = [(right, Answer::Right), (wrong, Answer::Wrong), (gone, Answer::Gone)];
            match answers.into_iter().find_map(|(number, answer)| Some((number?, answer))) {
                Some((number, answer)) => debt::answer(number, answer, dir),
                None => debt::review(dir),
            }
        }
        Some(Command::Missed { at, what }) => debt::missed(&at, &what, dir),
        Some(Command::Lesson { what, at, solution, avoid }) => match (what, at, solution, avoid) {
            (Some(what), Some(at), Some(solution), Some(avoid)) => {
                lessons::lesson(&what, &at, &solution, &avoid, dir)
            }
            _ => lessons::list(dir),
        },
        Some(Command::SilentFailures { what, at, seen, really, fix, fixed, accepted, why }) => {
            if let (Some(what), Some(at), Some(seen), Some(really), Some(fix)) =
                (what, at, seen, really, fix)
            {
                silent::add([&at, &what, &seen, &really, &fix], dir)
            } else if let Some(number) = fixed {
                silent::fixed(number, dir)
            } else if let (Some(number), Some(why)) = (accepted, why) {
                silent::accepted(number, &why, dir)
            } else {
                silent::list(dir)
            }
        }
        Some(Command::Explained) => reminder::explained(dir),
        Some(Command::Skip { reason }) => reminder::skip(&reason.join(" "), dir),
    };
    if let Err(problem) = result {
        eprintln!("{problem}");
        exit(1);
    }
}

/// Prints a line. println! would crash when nobody reads any more: `own-your-code status | head -1`.
pub fn say(line: &str) {
    let _ = writeln!(io::stdout(), "{line}");
}

fn agent_names() -> PossibleValuesParser {
    PossibleValuesParser::new(AGENTS.iter().map(|agent| agent.id))
}

impl Target {
    fn names(&self, agent: &Agent) -> bool {
        self.agent.iter().any(|name| name == agent.id)
    }
}

/// Adds the agents from --agent to those that are installed. Without --agent it keeps what is
/// installed, or the first time takes every agent on this computer.
fn install(target: Target, mode: Option<Mode>) -> Result<(), String> {
    let installed = match &target.project {
        Some(folder) => install::installed_in(folder),
        None => install::installed(),
    };
    let mut agents: Vec<&'static Agent> =
        AGENTS.iter().filter(|agent| installed.contains(agent) || target.names(agent)).collect();
    if agents.is_empty() {
        agents = install::found();
    }
    if agents.is_empty() {
        return Err("No agent was found on this computer. Name yours with --agent.".into());
    }
    let mode = mode.or(Config::load().map(|config| config.mode)).unwrap_or_default();
    let plan = match &target.project {
        Some(folder) => install::for_project(folder, &agents)?,
        None => install::for_home(&agents, mode)?,
    };
    carry_out(plan, &target)
}

/// Removes the agents from --agent, or everything.
fn uninstall(target: Target) -> Result<(), String> {
    let everything = target.agent.is_empty();
    let plan = match &target.project {
        Some(folder) => {
            // Several agents share a folder there, and nobody knows which of them use it.
            let folders: Vec<&str> = AGENTS
                .iter()
                .filter(|agent| everything || target.names(agent))
                .map(|agent| agent.project_skills)
                .collect();
            let mut agents = install::installed_in(folder);
            agents.retain(|agent| !folders.contains(&agent.project_skills));
            install::for_project(folder, &agents)?
        }
        None => {
            let mut agents = install::installed();
            agents.retain(|agent| !everything && !target.names(agent));
            install::for_home(&agents, Config::load().unwrap_or_default().mode)?
        }
    };
    carry_out(plan, &target)
}

/// Shows the plan, asks, and does it.
fn carry_out(plan: Plan, target: &Target) -> Result<(), String> {
    for line in plan.lines() {
        say(&line);
    }
    if plan.steps.is_empty() {
        say("Nothing to change.");
    } else if !target.dry_run {
        if !target.yes && !menu::ask("Go ahead?")? {
            say("Nothing was changed.");
            return Ok(());
        }
        plan.run()?;
        say("Done.");
    }
    for note in &plan.notes {
        say(&format!("\n{note}"));
    }
    Ok(())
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

    /// release.yml publishes the newest part of the changelog.
    #[test]
    fn the_changelog_begins_with_this_version() {
        let mut parts = include_str!("../CHANGELOG.md").lines().filter(|l| l.starts_with("## "));
        assert_eq!(parts.next(), Some(concat!("## ", env!("CARGO_PKG_VERSION"))));
    }

    #[test]
    fn the_commands_are_well_formed() {
        super::Cli::command().debug_assert();
    }
}
