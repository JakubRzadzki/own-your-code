//! A list of changes, and the code that carries them out. `--dry-run`, the "Plan" screen and the
//! installation use the same list, so what you see is what happens.
//!
//! Which changes are needed is decided in install.rs.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::agents::{Agent, find_program};
use crate::config::{originals, program, short};
use crate::{files, json_file};

/// Files with their whole paths, and what is in them.
pub type Files = Vec<(PathBuf, String)>;

pub enum Step {
    /// Copy this program to where the hooks point.
    CopyProgram,
    /// Write files of ours. The plan shows only `path`: the file, or the folder that they are in.
    Write { path: PathBuf, files: Files },
    /// Delete files of ours. If `path` is a folder, it goes away with them.
    Delete { path: PathBuf, files: Vec<PathBuf> },
    /// Add our hook to a file that belongs to the agent.
    AddHook { agent: &'static Agent, file: PathBuf },
    /// Take our hook out of that file.
    RemoveHook { agent: &'static Agent, file: PathBuf },
    /// Run another program, for example `claude plugin uninstall ...`.
    Run { command: Vec<String> },
}

#[derive(Default)]
pub struct Plan {
    /// Only what is still needed: after a complete installation there are no steps.
    pub steps: Vec<Step>,
    /// Folders to delete as soon as they are empty.
    pub empty_folders: Vec<PathBuf>,
    /// What the user has to know or do themselves.
    pub notes: Vec<String>,
}

impl Plan {
    /// One line per change, for example "+ ~/.kiro/skills/explain-back (+2)".
    /// "+" is new, "~" is changed, "-" is removed, "$" is a command.
    pub fn lines(&self) -> Vec<String> {
        let mut commands = Vec::new();
        let mut paths = Vec::new();
        for step in &self.steps {
            let change = (step.sign(), step.path());
            match step {
                Step::Run { command } => commands.push(format!("$ {}", command.join(" "))),
                _ if paths.contains(&change) => {} // config.json can be written twice
                _ => paths.push(change),
            }
        }
        let mut lines = fold(&paths);
        lines.extend(commands);
        lines
    }

    /// Carries out the steps in order and stops at the first problem.
    pub fn run(&self) -> Result<(), String> {
        // The innermost first, because the one around it is empty only after that.
        let mut folders = self.empty_folders.clone();
        folders.sort_by_key(|folder| folder.components().count());
        folders.reverse();
        for step in &self.steps {
            step.run().map_err(|problem| {
                let advice = "What is done so far stays. Run this again when it is fixed.";
                // The notes as well, because the next time their steps may be done already.
                let notes: String = self.notes.iter().map(|note| format!("\n\n{note}")).collect();
                format!("{problem}\n{advice}{notes}")
            })?;
            // Not at the end: by then config.json, where we know them from, may be gone.
            for folder in &folders {
                files::delete_empty_folder(folder);
            }
        }
        Ok(())
    }
}

/// Paths for people. Several in the same folder become one line: "+ ~/.kiro/skills/explain-back (+2)".
pub fn fold(paths: &[(&str, PathBuf)]) -> Vec<String> {
    let mut groups: Vec<(&str, &Path, usize)> = Vec::new();
    for (sign, path) in paths {
        match groups.last_mut() {
            Some((last_sign, last, more))
                if last_sign == sign && last.parent() == path.parent() =>
            {
                *more += 1
            }
            _ => groups.push((sign, path, 0)),
        }
    }
    let line = |(sign, path, more): &(&str, &Path, usize)| match more {
        0 => format!("{sign} {}", short(path)),
        _ => format!("{sign} {} (+{more})", short(path)),
    };
    groups.iter().map(line).collect()
}

impl Step {
    /// What the plan shows.
    fn path(&self) -> PathBuf {
        match self {
            Step::CopyProgram => program(),
            Step::Write { path, .. } | Step::Delete { path, .. } => path.clone(),
            Step::AddHook { file, .. } | Step::RemoveHook { file, .. } => file.clone(),
            Step::Run { .. } => PathBuf::new(),
        }
    }

    fn sign(&self) -> &'static str {
        match self {
            Step::Delete { .. } => "-",
            Step::RemoveHook { agent, file } => match without_hook(agent, file) {
                Ok(None) => "-",
                _ => "~",
            },
            _ if self.path().exists() => "~",
            _ => "+",
        }
    }

    fn run(&self) -> Result<(), String> {
        match self {
            Step::CopyProgram => files::copy_program(),
            Step::Write { files, .. } => {
                for (file, text) in files {
                    files::write(file, text.as_bytes())?;
                }
                Ok(())
            }
            Step::Delete { path, files } => {
                for file in files {
                    files::delete(file)?;
                    let folders = file.ancestors().skip(1);
                    for folder in folders.take_while(|folder| folder.starts_with(path)) {
                        files::delete_empty_folder(folder);
                    }
                }
                Ok(())
            }
            Step::AddHook { agent, file } => add_hook(agent, file),
            Step::RemoveHook { agent, file } => remove_hook(agent, file),
            Step::Run { command } => run(command),
        }
    }
}

/// The agent's file as it was before we added our hook. It is empty if there was no file.
fn original(agent: &Agent, file: &Path) -> PathBuf {
    // An agent can have two such files, for example with CODEX_HOME. So the name also depends on
    // the path.
    let hash = files::hash(short(file).as_bytes());
    originals().join(format!("{}-{hash}.json", agent.id))
}

fn add_hook(agent: &Agent, file: &Path) -> Result<(), String> {
    let hook = agent.hook_json();
    // Read it again: it may have changed while the user was looking at the plan.
    let old = files::read(file)?;
    let text = old.clone().unwrap_or("{}\n".to_string());
    let new = json_file::add(&text, &hook).ok_or_else(|| not_json(file))?;
    if !json_file::contains(&text, &hook) {
        // Settings can hold passwords, so a copy of a private file is private as well.
        files::write_like(&original(agent, file), old.unwrap_or_default().as_bytes(), file)?;
    }
    files::write_through_link(file, new.as_bytes())
}

fn remove_hook(agent: &Agent, file: &Path) -> Result<(), String> {
    match without_hook(agent, file)? {
        Some(text) => files::write_through_link(file, text.as_bytes())?,
        None => files::delete(file)?,
    }
    files::delete(&original(agent, file))
}

/// The agent's file without our hook. None if the file was only there for us.
fn without_hook(agent: &Agent, file: &Path) -> Result<Option<String>, String> {
    let hook = agent.hook_json();
    let Some(text) = files::read(file)? else { return Ok(None) };
    match files::read(&original(agent, file))? {
        // If it is a link now, only the link would go, and our hook would stay in the file behind it.
        Some(original)
            if original.is_empty()
                && !file.is_symlink()
                && json_file::same_without_hook("{}", &text, &hook) =>
        {
            return Ok(None);
        }
        // Nobody else has changed it since, so it gets back every space it had.
        Some(original) if json_file::same_without_hook(&original, &text, &hook) => {
            return Ok(Some(original));
        }
        _ => {}
    }
    json_file::remove(&text, &hook).map(Some).ok_or_else(|| not_json(file))
}

fn not_json(path: &Path) -> String {
    format!("{} is not plain JSON any more.", short(path))
}

/// Runs another program. What it prints is only interesting if it fails.
fn run(command: &[String]) -> Result<(), String> {
    let line = command.join(" ");
    // The whole path, because on Windows it may be a script like claude.cmd.
    let program = find_program(&command[0]).unwrap_or(PathBuf::from(&command[0]));
    let output = Command::new(program)
        .args(&command[1..])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Cannot run {line}: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    let mut said = String::from_utf8_lossy(&output.stderr).to_string();
    said.push_str(&String::from_utf8_lossy(&output.stdout));
    Err(format!("This command failed: {line}\n{}", said.trim()))
}
