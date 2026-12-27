//! A list of changes, and the code that carries them out. `--dry-run`, the "Plan" screen and the
//! installation use the same list, so what you see is what happens.
//!
//! Which changes are needed is decided in install.rs.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::agents::{Agent, find_program};
use crate::config::{originals, our_folder, program, short};
use crate::{files, json_file};

/// Files with their paths inside a folder.
pub type Files = Vec<(PathBuf, String)>;

pub enum Step {
    /// Copy this program to where the hooks point.
    CopyProgram,
    /// Write a file that is entirely ours.
    WriteFile { path: PathBuf, text: String },
    /// Write a folder that is entirely ours. Whatever else is in it goes away.
    WriteFolder { path: PathBuf, files: Files },
    /// Delete a file or a folder that is entirely ours.
    Delete { path: PathBuf },
    /// Add our hook to a file that belongs to the agent.
    AddHook { agent: &'static Agent },
    /// Take our hook out of that file.
    RemoveHook { agent: &'static Agent },
    /// Run another program, for example `claude plugin uninstall ...`.
    Run { command: Vec<String> },
}

#[derive(Default)]
pub struct Plan {
    /// Only what is still needed: after a complete installation there are no steps.
    pub steps: Vec<Step>,
    /// Folders to delete at the end, if they are empty then.
    pub empty_folders: Vec<PathBuf>,
    /// What the user has to know or do themselves.
    pub notes: Vec<String>,
}

impl Plan {
    /// One line per change, for example "+ ~/.kiro/skills/explain-back (+2)".
    /// "+" is new, "~" is changed, "-" is removed, "$" is a command.
    pub fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        let mut paths = Vec::new();
        for step in &self.steps {
            match step {
                Step::Run { command } => lines.push(format!("$ {}", command.join(" "))),
                _ => paths.push((step.sign(), step.path())),
            }
        }
        lines.splice(0..0, fold(&paths));
        lines
    }

    /// Carries out the steps in order and stops at the first problem.
    pub fn run(&self) -> Result<(), String> {
        for step in &self.steps {
            step.run().map_err(|problem| {
                format!("{problem}\nWhat is done so far stays. Run this again when it is fixed.")
            })?;
        }
        let mut folders = self.empty_folders.clone();
        folders.sort_by_key(|folder| folder.components().count());
        for folder in folders.iter().rev() {
            fs::remove_dir(folder).ok(); // refuses when there is something in it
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
    /// The file or folder that this step changes.
    pub fn path(&self) -> PathBuf {
        match self {
            Step::CopyProgram => program(),
            Step::WriteFile { path, .. } | Step::WriteFolder { path, .. } => path.clone(),
            Step::Delete { path } => path.clone(),
            Step::AddHook { agent } | Step::RemoveHook { agent } => {
                agent.hook_file().unwrap_or_default()
            }
            Step::Run { .. } => PathBuf::new(),
        }
    }

    fn sign(&self) -> &'static str {
        match self {
            Step::Delete { .. } => "-",
            Step::RemoveHook { agent } => match without_hook(agent) {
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
            Step::WriteFile { path, text } => files::write(path, text.as_bytes()),
            Step::WriteFolder { path, files } => {
                files::delete_folder(path)?;
                for (name, text) in files {
                    files::write(&path.join(name), text.as_bytes())?;
                }
                Ok(())
            }
            Step::Delete { path } if path.is_dir() || path.is_symlink() => {
                if *path == our_folder() {
                    files::delete(&program())?; // it may be running, and Windows is picky then
                }
                files::delete_folder(path)
            }
            Step::Delete { path } => files::delete(path),
            Step::AddHook { agent } => add_hook(agent),
            Step::RemoveHook { agent } => remove_hook(agent),
            Step::Run { command } => run(command),
        }
    }
}

/// The agent's file as it was before we added our hook. It is empty if there was no file.
fn original(agent: &Agent) -> PathBuf {
    originals().join(format!("{}.json", agent.id))
}

fn add_hook(agent: &Agent) -> Result<(), String> {
    let (path, hook) = (agent.hook_file().unwrap_or_default(), agent.hook_json());
    // Read it again: it may have changed while the user was looking at the plan.
    let old = files::read(&path)?;
    let text = old.clone().unwrap_or("{}\n".to_string());
    let new = json_file::add(&text, &hook).ok_or_else(|| not_json(&path))?;
    if !json_file::contains(&text, &hook) {
        files::write(&original(agent), old.unwrap_or_default().as_bytes())?;
    }
    files::write_through_link(&path, new.as_bytes())
}

fn remove_hook(agent: &Agent) -> Result<(), String> {
    let path = agent.hook_file().unwrap_or_default();
    match without_hook(agent)? {
        Some(text) => files::write_through_link(&path, text.as_bytes())?,
        None => files::delete(&path)?,
    }
    files::delete(&original(agent))
}

/// The agent's file without our hook. None if the file was only there for us.
fn without_hook(agent: &Agent) -> Result<Option<String>, String> {
    let (path, hook) = (agent.hook_file().unwrap_or_default(), agent.hook_json());
    let Some(text) = files::read(&path)? else { return Ok(None) };
    match files::read(&original(agent))? {
        Some(original) if original.is_empty() => {
            if json_file::same_without_hook("{}", &text, &hook) {
                return Ok(None);
            }
        }
        // Nobody else has changed it since, so it gets back every space it had.
        Some(original) if json_file::same_without_hook(&original, &text, &hook) => {
            return Ok(Some(original));
        }
        _ => {}
    }
    json_file::remove(&text, &hook).map(Some).ok_or_else(|| not_json(&path))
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
