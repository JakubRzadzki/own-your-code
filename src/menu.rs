//! The menu: `own-your-code` without a command. It asks, shows the plan and asks once more.
//! Nothing changes before the last answer. What has to change is decided in install.rs.

use std::env;
use std::io::{self, IsTerminal};
use std::path::PathBuf;

use console::{Term, measure_text_width, style, truncate_str};

use crate::agents::{AGENTS, Agent, Hook};
use crate::config::{Config, Mode};
use crate::install::{self, found, project};

const WITHOUT_MENU: &str = "Use a command instead, for example:

  own-your-code install --agent claude,kiro --mode remind --yes";

pub fn run() -> Result<(), String> {
    if !has_terminal() {
        return Err(format!("The menu needs a terminal. {WITHOUT_MENU}"));
    }

    // console and cliclack respect NO_COLOR, but let CLICOLOR_FORCE win over it.
    if env::var_os("NO_COLOR").is_some() {
        console::set_colors_enabled(false);
    }

    cliclack::intro(format!("own-your-code {}", env!("CARGO_PKG_VERSION"))).map_err(stopped)?;

    let repository = ask_place()?;
    let installed = match &repository {
        Some(folder) => install::installed_in(folder),
        None => install::installed(),
    };
    let agents = ask_agents(&installed)?;
    let plan = match &repository {
        Some(folder) => install::for_project(folder, &agents)?,
        // Without agents everything is removed, so there is nothing to be strict about.
        None if agents.is_empty() => install::for_home(&agents, Mode::default())?,
        None => install::for_home(&agents, ask_mode()?)?,
    };

    if plan.steps.is_empty() {
        let text = if agents.is_empty() {
            "No agent is selected, so there is nothing to do."
        } else {
            "Everything is already set up."
        };
        return finish(text, &plan.notes);
    }

    let lines: Vec<String> = plan.lines().iter().map(|line| coloured(line)).collect();
    cliclack::note("Plan", lines.join("\n")).map_err(stopped)?;

    let question = if !agents.is_empty() {
        "Go ahead?"
    } else if repository.is_none() {
        "Remove own-your-code completely?"
    } else {
        "Remove own-your-code from this repository?"
    };
    if !cliclack::confirm(question).initial_value(true).interact().map_err(stopped)? {
        return finish("Nothing was changed.", &[]);
    }

    plan.run()?;
    let text = if repository.is_some() {
        "Done. Commit this to share it. Run own-your-code here again to change it."
    } else if agents.is_empty() {
        "Done. own-your-code is removed."
    } else {
        "Done. Run own-your-code again to change it, own-your-code status to see it."
    };
    finish(text, &plan.notes)
}

/// Asks one question, for the commands that change something.
pub fn ask(question: &str) -> Result<bool, String> {
    if !has_terminal() {
        return Err(
            "There is no terminal to ask in. Add --yes to go ahead, or --dry-run to only look."
                .into(),
        );
    }
    cliclack::confirm(question).initial_value(true).interact().map_err(stopped)
}

/// cliclack reads the keys from stdin and draws on stderr, so both have to be a terminal. One that
/// calls itself "dumb", like the one inside Emacs, cannot draw.
fn has_terminal() -> bool {
    let is_dumb = env::var_os("TERM").is_some_and(|name| name == "dumb");
    io::stdin().is_terminal() && io::stderr().is_terminal() && !is_dumb
}

/// The folder of the repository, or None for "in every project".
fn ask_place() -> Result<Option<PathBuf>, String> {
    let Some(folder) = project() else { return Ok(None) };
    // Only its name, because the plan shows the whole path before anything changes.
    let name = folder.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let (for_me, no_hint) = fit("For me, in every project", "");
    let (for_all, hint) = fit("In this repository, for everyone who clones it", &name);
    cliclack::select("Where should it work?")
        .item(None, for_me, no_hint)
        .item(Some(folder), for_all, hint)
        .interact()
        .map_err(stopped)
}

fn ask_agents(installed: &[&'static Agent]) -> Result<Vec<&'static Agent>, String> {
    let found = found();
    let missing: Vec<&'static Agent> = AGENTS.iter().filter(|agent| !agent.is_found()).collect();
    let selected = if installed.is_empty() { &found } else { installed };

    // A list that is higher than the terminal cannot be drawn again, so it scrolls instead.
    let rows = usize::from(Term::stderr().size().0);
    let mut question = cliclack::multiselect("Which agents?")
        .required(false)
        .initial_values(selected.iter().map(|agent| agent.id).collect())
        .max_rows(rows.saturating_sub(3).max(1));
    // cliclack shows a hint only next to the highlighted agent. Without colours it is also the
    // only sign of which one that is.
    let keys = "space to select or unselect";
    for (agents, state) in [(&found, "found"), (&missing, "not found")] {
        for agent in agents {
            let (label, hint) = fit(&describe(agent, state), keys);
            question = question.item(agent.id, label, hint);
        }
    }

    let chosen = question.interact().map_err(stopped)?;
    Ok(AGENTS.iter().filter(|agent| chosen.contains(&agent.id)).collect())
}

/// For example "Kiro                found".
fn describe(agent: &Agent, state: &str) -> String {
    let limit = match agent.hook {
        Hook::None => ", skills only",
        _ => "",
    };
    format!("{:<20}{state}{limit}", agent.name)
}

fn ask_mode() -> Result<Mode, String> {
    let modes = [("Remind", Mode::Remind), ("Strict", Mode::Strict), ("Quiet", Mode::Quiet)];
    let current = Config::load().unwrap_or_default().mode;
    let mut question = cliclack::select("How strict?").initial_value(current.name());
    for (name, mode) in modes {
        let (label, hint) = fit(&format!("{name:<9}{}", mode.meaning()), "");
        question = question.item(mode.name(), label, hint);
    }
    let chosen = question.interact().map_err(stopped)?;
    Ok(Mode::from_name(chosen).unwrap_or_default())
}

/// Makes an option fit on one line. cliclack draws a list again after every key, and it leaves
/// old lines on the screen when the terminal had to wrap one.
fn fit(label: &str, hint: &str) -> (String, String) {
    let columns = usize::from(Term::stderr().size().1);
    // In front of the label comes at most "|  [+] ", and behind it a space.
    let room = columns.saturating_sub(8);
    let label = truncate_str(label, room, "...").to_string();
    // cliclack puts the hint in brackets.
    let width = measure_text_width(&label) + measure_text_width(hint) + 2;
    let hint = if width <= room { hint } else { "" };
    (label, hint.to_string())
}

/// One line of the plan. The sign in front is green for new, red for removed, else yellow.
fn coloured(line: &str) -> String {
    let (sign, change) = line.split_once(' ').unwrap_or(("", line));
    let sign = match sign {
        "+" => style(sign).green(),
        "-" => style(sign).red(),
        _ => style(sign).yellow(),
    };
    format!("{sign} {change}")
}

/// The end of the menu, and below it what the user still has to do. That part has no frame, so
/// that commands and settings can be copied out of it.
fn finish(text: &str, notes: &[String]) -> Result<(), String> {
    cliclack::outro(text).map_err(stopped)?;
    if !notes.is_empty() {
        eprintln!("\nStill to do by hand:\n\n{}", notes.join("\n\n"));
    }
    Ok(())
}

/// The message after an error of cliclack.
fn stopped(error: io::Error) -> String {
    match error.kind() {
        // Esc or Ctrl+C. cliclack has already shown "Operation cancelled." and the cursor.
        io::ErrorKind::Interrupted => "Nothing was changed.".to_string(),
        // Some terminals look like one but do not give us the keys, like Git Bash on Windows.
        _ => format!("The menu does not work in this terminal: {error}\n{WITHOUT_MENU}"),
    }
}
