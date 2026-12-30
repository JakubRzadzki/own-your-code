//! Works out what has to change on this computer. It compares what should be there with what is
//! there. So a second installation has nothing to do, and one that was interrupted goes on where
//! it stopped.
//!
//! config.json lists every file that we wrote. We change and delete only those, and only as long as
//! nobody else has changed them. Everything else stays: it may be somebody's work.
//!
//! The steps go from the program to the hooks, and back when something is removed. Wherever we are
//! stopped, no hook calls a program that is not there.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use include_dir::{Dir, include_dir};
use serde_json::Value;

use crate::agents::{AGENTS, Agent, Hook, Skills, find_program};
use crate::config::{Config, Mode, config_file, home, originals, our_folder, program, short};
use crate::files::{self, files_in, hash_of};
use crate::steps::{Files, Plan, Step, fold};
use crate::{debt, json_file, look, reminder, risk, say, silent};

static SKILLS: Dir = include_dir!("$CARGO_MANIFEST_DIR/plugin/skills");
const PLUGIN: &str = include_str!("../plugin/.claude-plugin/plugin.json");

/// How to get a newer version. We cannot say whether there is one, because the program never
/// connects to the internet.
const UPDATE: &str = if cfg!(windows) {
    "irm https://raw.githubusercontent.com/JakubRzadzki/own-your-code/main/install.ps1 | iex"
} else {
    "curl -fsSL https://raw.githubusercontent.com/JakubRzadzki/own-your-code/main/install.sh | sh"
};

// Why something stays that we would have changed or deleted.
const WAS_THERE: &str =
    "What was there before stays as it is. To get our version, delete it and install again:";
const CHANGED: &str =
    "What you have changed stays as it is. To get our version, delete it and install again:";
const LEFT_OVER: &str = "What you have changed stays. Delete it if you do not need it any more:";

/// The steps that lead to exactly these agents being installed for this user, in this mode.
/// Without agents everything is removed.
pub fn for_home(agents: &[&'static Agent], mode: Mode) -> Result<Plan, String> {
    if home().as_os_str().is_empty() {
        return Err("Cannot find your home directory. Is HOME set?".into());
    }
    let mut draft = Draft { old: known(), ..Draft::default() };
    // We could not take our hook out of such a file, and it would call a program that is gone.
    for file in draft.old.hooks.keys().filter(|file| file.exists()) {
        files::read(file)?;
    }
    draft.new.mode = mode;
    draft.new.agents = agents.iter().map(|agent| agent.id.to_string()).collect();
    draft.plan.empty_folders = draft.old.created.iter().cloned().collect();

    for agent in agents {
        draft.add_agent(agent, mode);
    }
    if !agents.is_empty() {
        draft.keep_other_folders(agents, mode);
    }
    draft.remove_hooks();
    draft.remove_files();

    if agents.is_empty() {
        draft.remove_program();
    } else {
        draft.add_program_and_config();
    }
    // At the end, because nothing else has to wait when this fails.
    for claude in agents.iter().filter(|agent| is_plugin(agent)) {
        draft.replace_marketplace_copy(claude);
    }
    Ok(draft.finish())
}

/// The same for the skills in one repository. No hooks there: they would call a program that other
/// people do not have.
pub fn for_project(repository: &Path, agents: &[&'static Agent]) -> Result<Plan, String> {
    let repository = std::path::absolute(repository).unwrap_or(repository.to_path_buf());
    if !repository.is_dir() {
        return Err(format!("There is no folder {}.", short(&repository)));
    }
    if is_home(&repository) {
        return Err(
            "This is your home folder. Without --project it works for you everywhere.".into()
        );
    }
    let mut draft = Draft { old: known_in(&repository), ..Draft::default() };
    for agent in agents {
        for (folder, files) in skills_in(&project_folder(&repository, agent)) {
            draft.write_folder(&folder, files);
        }
    }
    draft.remove_files();
    for agent in &AGENTS {
        let place = project_folder(&repository, agent);
        draft.plan.empty_folders.extend(place.parent().map(PathBuf::from));
        draft.plan.empty_folders.push(place);
    }
    Ok(draft.finish())
}

/// A plan in the making.
#[derive(Default)]
struct Draft {
    plan: Plan,
    /// What config.json says now, and what it will say afterwards.
    old: Config,
    new: Config,
    /// The files that the agents need. Links are resolved, because two agents can share a folder.
    needed: Vec<PathBuf>,
    /// What stays although we would have changed or deleted it, and why.
    kept: Vec<(&'static str, PathBuf)>,
}

impl Draft {
    fn add_agent(&mut self, agent: &'static Agent, mode: Mode) {
        let steps = self.plan.steps.len();
        for (folder, files) in folders_for(agent, mode) {
            self.write_folder(&folder, files);
        }
        if self.plan.steps.len() > steps {
            self.plan.notes.extend(agent.note.map(String::from));
        }
        if mode != Mode::Quiet {
            self.write_hook(agent);
        }
    }

    /// Plans to write what is missing or outdated in a folder of ours.
    fn write_folder(&mut self, folder: &Path, files: Files) {
        self.needed.extend(files.iter().filter_map(|(file, _)| fs::canonicalize(file).ok()));

        // Is there something from somebody else? It may also be a link to a disk that is not there now.
        let there = files_in(folder);
        let is_no_folder = folder.symlink_metadata().is_ok() && !folder.is_dir();
        let knows_none = !there.iter().any(|file| self.old.files.contains_key(file));
        if is_no_folder || (!there.is_empty() && knows_none) {
            // If it is the same as ours, that is fine too.
            let is_ours = |(file, text): &(PathBuf, String)| hash_of(file) == Some(hash(text));
            if !files.iter().all(is_ours) {
                self.keep(WAS_THERE, folder);
            }
            return;
        }
        let mut outdated = files;
        outdated.retain(|(file, text)| self.needs_writing(file, text));
        if !outdated.is_empty() {
            self.plan.steps.push(Step::Write { path: folder.to_path_buf(), files: outdated });
        }
    }

    /// Does this file of ours have to be written? Also puts it on the new list.
    fn needs_writing(&mut self, file: &Path, text: &str) -> bool {
        if self.new.files.contains_key(file) {
            return false; // another agent has the same folder
        }
        let new = hash(text);
        let old = self.old.files.get(file).cloned();
        let is_ours = |hash: &String| *hash == new || old.iter().any(|old| old.contains(hash));
        match hash_of(file) {
            Some(now) if !is_ours(&now) => {
                self.keep(CHANGED, file);
                self.new.files.extend(old.map(|old| (file.to_path_buf(), old)));
                false
            }
            now => {
                self.new.files.insert(file.to_path_buf(), new.clone());
                now != Some(new)
            }
        }
    }

    fn write_hook(&mut self, agent: &'static Agent) {
        let Some(file) = agent.hook_file().filter(|_| !is_plugin(agent)) else { return };
        let hook = agent.hook_json();
        if let Hook::OwnFile { .. } = agent.hook {
            let text = format!("{hook:#}\n");
            if self.needs_writing(&file, &text) {
                self.plan.steps.push(Step::Write { path: file.clone(), files: vec![(file, text)] });
            }
            return;
        }

        let old = files::read(&file).map(|text| text.unwrap_or("{}".into()));
        if old.as_ref().is_ok_and(|text| json_file::is_pasted(text)) {
            self.new.hooks.insert(file, agent.id.to_string());
            return;
        }
        let new = old.as_ref().ok().and_then(|text| json_file::add(text, &hook));
        if new.is_none() {
            let reason = "is not plain JSON, maybe because of comments, so it stays as it is.";
            let reason = old.err().unwrap_or(format!("{} {reason}", short(&file)));
            let advice = "For the reminder, add this to it by hand:";
            self.plan.notes.push(format!("{reason}\n{advice}\n\n{hook:#}"));
            return;
        }
        self.new.hooks.insert(file.clone(), agent.id.to_string());
        if new != old.ok() {
            self.plan.steps.push(Step::AddHook { agent, file });
            self.plan.notes.extend(agent.hook_note.map(String::from));
        }
    }

    /// With CLAUDE_CONFIG_DIR and the like, an agent can have two folders, for example one for work.
    /// We only see the one that is set now. What is in the other one stays until all is removed.
    fn keep_other_folders(&mut self, agents: &[&'static Agent], mode: Mode) {
        for (file, id) in &self.old.hooks {
            if mode != Mode::Quiet && agents.iter().any(|agent| agent.id == id) {
                self.new.hooks.insert(file.clone(), id.clone());
            }
        }
        let mut places = Vec::new();
        for agent in &AGENTS {
            if agents.contains(&agent) || self.old.agents.contains(agent.id) {
                places.push(agent.skills_folder());
                places.extend(agent.hook_file());
            }
        }
        for (file, hash) in &self.old.files {
            if !places.iter().any(|place| file.starts_with(place)) {
                self.new.files.insert(file.clone(), hash.clone());
            }
        }
    }

    /// Plans to take our hook out of every file that is not on the new list.
    fn remove_hooks(&mut self) {
        let mut files = self.old.hooks.clone();
        for agent in &AGENTS {
            if let (Hook::Entry { .. }, Some(file)) = (&agent.hook, agent.hook_file()) {
                files.insert(file, agent.id.to_string());
            }
        }
        files.retain(|file, _| !self.new.hooks.contains_key(file));
        for (file, id) in files {
            // Left over if we were stopped while we wrote it.
            let unfinished = files::temporary(&file);
            if unfinished.exists() {
                self.delete(&unfinished.clone(), vec![unfinished]);
            }
            let Some(agent) = AGENTS.iter().find(|agent| agent.id == id) else { continue };
            let text = fs::read_to_string(&file).unwrap_or_default();
            if json_file::contains(&text, &agent.hook_json()) {
                self.plan.steps.push(Step::RemoveHook { agent, file });
            } else if json_file::is_pasted(&text) {
                self.plan.notes.push(format!(
                    "{} is not plain JSON, so it stays as it is. Take own-your-code out by hand.",
                    short(&file)
                ));
            }
        }
    }

    /// Plans to delete every file of ours that is not on the new list.
    fn remove_files(&mut self) {
        let mut files = Vec::new();
        for (file, written) in self.old.files.clone() {
            let Some(now) = hash_of(&file) else { continue };
            if self.new.files.contains_key(&file) {
                continue;
            }
            if fs::canonicalize(&file).is_ok_and(|file| self.needed.contains(&file)) {
                self.new.files.insert(file, written); // another agent gets here through a link
            } else if written.contains(&now) || has_only_our_hooks(&file) {
                files.push(file);
            } else {
                self.keep(LEFT_OVER, &file);
            }
        }
        // The plan shows the plugin and every skill as one line, not all files in them. In the list,
        // plugin.json is in front of the other files of the plugin.
        for file in files.clone() {
            let folder = match file.file_name().and_then(|name| name.to_str()) {
                Some("plugin.json") => file.ancestors().nth(2),
                Some("SKILL.md") => file.parent(),
                _ => None,
            };
            let Some(folder) = folder else { continue };
            let (inside, others) = files.into_iter().partition(|file| file.starts_with(folder));
            files = others;
            self.delete(folder, inside);
        }
        for file in files {
            self.delete(&file.clone(), vec![file]);
        }
    }

    /// Plans to delete these files. It is one line if nothing else is in the folder.
    fn delete(&mut self, folder: &Path, files: Vec<PathBuf>) {
        if files.is_empty() {
            return;
        }
        if files_in(folder).iter().all(|file| files.contains(file)) {
            self.plan.steps.push(Step::Delete { path: folder.to_path_buf(), files });
            return;
        }
        for file in files {
            self.plan.steps.push(Step::Delete { path: file.clone(), files: vec![file] });
        }
    }

    /// The program comes first, because the hooks call it. Then config.json with the old files and
    /// the new ones, so that we still know all of them if we are stopped. It gets its final text
    /// after everything else.
    fn add_program_and_config(&mut self) {
        self.new.created = self.old.created.clone();
        self.new.installed = match self.old.installed_on() {
            Some(_) => self.old.installed.clone(),
            None => format!("{} {}", env!("CARGO_PKG_VERSION"), debt::today()),
        };
        for step in &self.plan.steps {
            let files: Vec<&PathBuf> = match step {
                Step::Write { files, .. } => files.iter().map(|(file, _)| file).collect(),
                Step::AddHook { file, .. } => vec![file],
                _ => Vec::new(),
            };
            for file in files {
                let folders = file.ancestors().skip(1).take_while(|folder| !folder.exists());
                self.new.created.extend(folders.map(PathBuf::from));
            }
        }

        let write = |text: &str| {
            let files = vec![(config_file(), text.to_string())];
            Step::Write { path: config_file(), files }
        };
        let first = self.old.on_the_way_to(&self.new).to_text();
        let last = self.new.to_text();
        if first != last {
            self.plan.steps.push(write(&last));
        }
        if files::read(&config_file()) != Ok(Some(first.clone())) {
            self.plan.steps.insert(0, write(&first));
        }
        if !files::program_is_current() {
            self.plan.steps.insert(0, Step::CopyProgram);
        }
    }

    /// Plans to remove our own folder. Only what we put there, because it may also be a clone of
    /// our repository.
    fn remove_program(&mut self) {
        let bin = our_folder().join("bin");
        let mut files = files_in(&originals());
        for file in [config_file(), program()] {
            files.push(files::temporary(&file));
            files.push(file);
        }
        files.retain(|file| file.exists());
        // On Windows an update may leave own-your-code.old.x1y2.exe, because a hook was using it.
        for file in files_in(&bin) {
            let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if name.starts_with("own-your-code.old.") {
                files.push(file);
            }
        }
        if files.is_empty() {
            return;
        }
        self.delete(&our_folder(), files);
        self.plan.empty_folders.extend([originals(), bin.clone(), our_folder()]);
        let path = env::var_os("PATH").unwrap_or_default();
        if env::split_paths(&path).any(|folder| folder == bin) {
            self.plan.notes.push("Take ~/.own-your-code/bin out of your PATH.".into());
        }
    }

    /// Claude Code loads the copy of a plugin that comes from a marketplace, and then ignores ours,
    /// which is the one with the reminder.
    fn replace_marketplace_copy(&mut self, claude: &Agent) {
        let file = claude.path("plugins/installed_plugins.json");
        let text = fs::read_to_string(file).unwrap_or_default();
        let json: Value = serde_json::from_str(&text).unwrap_or_default();
        for (name, copies) in json["plugins"].as_object().into_iter().flatten() {
            if !name.starts_with("own-your-code@") {
                continue;
            }
            let command = ["claude", "plugin", "uninstall", name].map(String::from).to_vec();
            for copy in copies.as_array().into_iter().flatten() {
                if copy["scope"] != "user" {
                    let project = copy["projectPath"].as_str().unwrap_or("a project");
                    self.plan.notes.push(format!(
                        "In {project}, Claude Code uses {name} from the marketplace, without the \
                         reminder."
                    ));
                } else if find_program("claude").is_some() {
                    self.plan.steps.push(Step::Run { command: command.clone() });
                } else {
                    let command = command.join(" ");
                    self.plan.notes.push(format!("To get the reminder, run: {command}"));
                }
            }
        }
    }

    fn keep(&mut self, reason: &'static str, path: &Path) {
        let kept = (reason, path.to_path_buf());
        if !self.kept.contains(&kept) {
            self.kept.push(kept);
        }
    }

    fn finish(mut self) -> Plan {
        for reason in [WAS_THERE, CHANGED, LEFT_OVER] {
            let paths: Vec<String> = self
                .kept
                .iter()
                .filter(|(why, _)| *why == reason)
                .map(|(_, path)| format!("\n  {}", short(path)))
                .collect();
            if !paths.is_empty() {
                self.plan.notes.push(reason.to_string() + &paths.concat());
            }
        }
        self.plan
    }
}

/// What is installed for this user, from config.json.
///
/// Only we make hooks like ours. So if an agent has one but is not on the list, then somebody has
/// deleted config.json, or an older version did not write it. In that case we count as ours what is
/// the same as in this version.
fn known() -> Config {
    let mut known = Config::load().unwrap_or_default();
    for agent in AGENTS.iter().filter(|agent| has_hook(agent)) {
        let own_file = agent.hook_file().filter(|_| matches!(agent.hook, Hook::OwnFile { .. }));
        if let Some(file) = own_file.filter(|_| !is_plugin(agent)) {
            let now = hash_of(&file).unwrap_or_default();
            known.files.entry(file).or_insert(now);
        }
        if known.agents.insert(agent.id.to_string()) {
            for (file, text) in folders_for(agent, Mode::Remind).into_iter().flat_map(|f| f.1) {
                if hash_of(&file) == Some(hash(&text)) {
                    known.files.insert(file, hash(&text));
                }
            }
        }
    }
    known
}

/// The same for a repository. There is no list of files there, but the skills themselves say where
/// they are from. An older version and a change look the same, so we only touch what Git can bring
/// back, and what is the same as in this version.
fn known_in(repository: &Path) -> Config {
    let mut known = Config::default();
    for agent in &AGENTS {
        for (folder, files) in skills_in(&project_folder(repository, agent)) {
            if !is_from_us(&folder) {
                continue;
            }
            let is_committed = is_committed(&folder);
            for file in files_in(&folder) {
                let ours = files.iter().find(|(path, _)| *path == file).map(|(_, text)| hash(text));
                let hash = if is_committed { hash_of(&file) } else { ours };
                known.files.insert(file, hash.unwrap_or("not ours".into()));
            }
        }
    }
    known
}

fn is_committed(folder: &Path) -> bool {
    let arguments = ["status", "--porcelain", "--ignored", "."];
    let output = Command::new("git").args(arguments).current_dir(folder).output();
    output.is_ok_and(|output| output.status.success() && output.stdout.is_empty())
}

/// The agents that are installed for this user. One that is not on this computer any more does not
/// count, unless it still has something of ours.
pub fn installed() -> Vec<&'static Agent> {
    let known = known();
    AGENTS
        .iter()
        .filter(|agent| known.agents.contains(agent.id))
        .filter(|agent| agent.is_found() || !places(agent).is_empty())
        .collect()
}

/// The agents that have our skills in this repository.
pub fn installed_in(repository: &Path) -> Vec<&'static Agent> {
    let has_skills = |agent: &&Agent| {
        let skills = skills_in(&project_folder(repository, agent));
        skills.iter().any(|(folder, _)| is_from_us(folder))
    };
    AGENTS.iter().filter(has_skills).collect()
}

/// The agents that are on this computer.
pub fn found() -> Vec<&'static Agent> {
    AGENTS.iter().filter(|agent| agent.is_found()).collect()
}

/// The `status` command.
pub fn status() -> Result<(), String> {
    let installed = installed();
    let config = Config::load().unwrap_or_default();
    let mode = config.mode;
    let since = config.installed_on().map(|day| format!(", installed on {day}"));
    let version = env!("CARGO_PKG_VERSION");
    let mut top = vec![format!("own-your-code {version}{}", since.unwrap_or_default())];
    if !installed.is_empty() {
        top.push(format!("Mode: {}, {}", mode.name(), mode.meaning()));
    }
    if let Some(mode) = mode_of_repository() {
        top.push(format!("Mode in this repository: {}, {}", mode.name(), mode.meaning()));
    }
    for line in look::status_header(&top) {
        say(&line);
    }

    say("");
    for agent in &AGENTS {
        let places = if installed.contains(&agent) { places(agent) } else { Vec::new() };
        let state = match (places.is_empty(), has_hook(agent), agent.is_found()) {
            (false, true, _) => "installed",
            (false, false, _) => "installed, skills only",
            (true, _, true) => "found, not installed",
            (true, _, false) => "not found",
        };
        say(&format!("{:<20}{}", agent.name, look::state(state)));
        for line in fold(&places) {
            say(&format!(" {line}"));
        }
    }

    if let Some(project) = project() {
        let mut places = Vec::new();
        for agent in &AGENTS {
            for (folder, _) in skills_in(&project_folder(&project, agent)) {
                if is_from_us(&folder) && !places.contains(&("", folder.clone())) {
                    places.push(("", folder));
                }
            }
        }
        if !places.is_empty() {
            say("\nIn this repository, for everyone who clones it:");
        }
        for line in fold(&places) {
            say(&format!(" {line}"));
        }
    }

    if let Some(repo) = repository() {
        if let Ok(text) = fs::read_to_string(repo.join(".own-your-code.json")) {
            let warnings = risk::validate_settings(&text);
            if !warnings.is_empty() {
                say("");
                for warning in warnings {
                    say(&format!("Warning: {warning}"));
                }
            }
        }
        if let Some((open, high)) = debt::open_debt_summary(&repo) {
            let detail = if high > 0 { format!(" ({high} high risk)") } else { String::new() };
            say(&format!(
                "\nUnderstanding debt: {open} open{detail}. Run `own-your-code debt` to list."
            ));
        }
        let open = silent::count_open(&repo);
        if open > 0 {
            say(&format!(
                "\nSilent failures: {open} open. Run `own-your-code silent-failures` to list."
            ));
        }
    }

    if installed.is_empty() {
        return Ok(());
    }
    let plan = for_home(&installed, mode)?;
    if plan.steps.is_empty() {
        for note in plan.notes {
            say(&format!("\n{note}"));
        }
    } else {
        say("\nNot up to date. `own-your-code install` would change:");
        for line in plan.lines() {
            say(&format!("  {line}"));
        }
    }
    say(&format!("\nTo update the program, run:\n  {UPDATE}"));
    Ok(())
}

/// The top folder of the git repository we are in.
fn repository() -> Option<PathBuf> {
    let current = env::current_dir().ok()?;
    // .git is a folder, but in a worktree it is a file.
    current.ancestors().find(|folder| folder.join(".git").exists()).map(PathBuf::from)
}

/// The same, but not the home folder. Some people have a repository there with their settings, and
/// the skills in it are the ones for themselves.
pub fn project() -> Option<PathBuf> {
    repository().filter(|folder| !is_home(folder))
}

fn is_home(folder: &Path) -> bool {
    // Without links, because one of them may be a link to the other.
    fs::canonicalize(folder).ok() == fs::canonicalize(home()).ok()
}

/// The mode that this repository asks for in its own settings.
fn mode_of_repository() -> Option<Mode> {
    let settings = reminder::committed_settings(&repository()?, "HEAD", &reminder::Git::plain())?;
    Mode::from_name(settings["mode"].as_str()?)
}

/// Where the things of an installed agent are.
fn places(agent: &Agent) -> Vec<(&'static str, PathBuf)> {
    let folders = folders_for(agent, Mode::Quiet).into_iter().map(|(folder, _)| folder);
    let mut places: Vec<(&str, PathBuf)> =
        folders.filter(|folder| is_from_us(folder)).map(|folder| ("", folder)).collect();
    if let Some(file) = agent.hook_file().filter(|_| has_hook(agent) && !is_plugin(agent)) {
        places.push(("", file));
    }
    places
}

/// The folders that an agent needs in the home directory, with all their files.
fn folders_for(agent: &Agent, mode: Mode) -> Vec<(PathBuf, Files)> {
    let place = agent.skills_folder();
    if !is_plugin(agent) {
        return skills_in(&place);
    }
    let mut files = vec![(place.join(".claude-plugin").join("plugin.json"), PLUGIN.to_string())];
    files.extend(skills_in(&place.join("skills")).into_iter().flat_map(|(_, files)| files));
    if mode != Mode::Quiet {
        let hooks = agent.hook_file().unwrap_or_default();
        files.push((hooks, format!("{:#}\n", agent.hook_json())));
    }
    vec![(place, files)]
}

/// One folder for each of our skills, inside `place`.
fn skills_in(place: &Path) -> Vec<(PathBuf, Files)> {
    let mut skills = Vec::new();
    for skill in SKILLS.dirs() {
        let mut files = Files::new();
        for file in skill.files() {
            let text = file.contents_utf8().unwrap_or_default();
            files.push((place.join(file.path()), text.to_string()));
        }
        skills.push((place.join(skill.path()), files));
    }
    skills
}

/// Where an agent looks for skills inside a repository.
fn project_folder(repository: &Path, agent: &Agent) -> PathBuf {
    // Taking the path apart turns / into \ on Windows.
    repository.join(agent.project_skills).components().collect()
}

/// Is our hook there, in whatever version?
fn has_hook(agent: &Agent) -> bool {
    let Some(file) = agent.hook_file() else { return false };
    let text = fs::read_to_string(file).unwrap_or_default();
    match agent.hook {
        Hook::Entry { .. } => {
            json_file::contains(&text, &agent.hook_json()) || json_file::is_pasted(&text)
        }
        _ => text.contains("own-your-code"),
    }
}

/// Is this a file with hooks, and are all of them ours? Then it goes away even if somebody has
/// changed it, because without our program it is of no use. Kiro writes to it when you switch the
/// hook off.
fn has_only_our_hooks(file: &Path) -> bool {
    let text = fs::read_to_string(file).unwrap_or_default();
    json_file::calls_us(&text) && serde_json::from_str(&text).is_ok_and(|json| all_ours(&json))
}

/// Does every hook in here start our program? Every hook has a "type".
fn all_ours(json: &Value) -> bool {
    match json {
        Value::Object(fields) => {
            let is_ours = || json_file::calls_us(&json.to_string());
            (!fields.contains_key("type") || is_ours()) && fields.values().all(all_ours)
        }
        Value::Array(items) => items.iter().all(all_ours),
        _ => true,
    }
}

/// Is this one of our skills, or our plugin, in whatever version?
fn is_from_us(folder: &Path) -> bool {
    let text = |name: &str| fs::read_to_string(folder.join(name)).unwrap_or_default();
    text("SKILL.md").contains("plugin: own-your-code")
        || text(".claude-plugin/plugin.json").contains("\"name\": \"own-your-code\"")
}

fn is_plugin(agent: &Agent) -> bool {
    matches!(agent.skills, Skills::Plugin(_))
}

fn hash(text: &str) -> String {
    files::hash(text.as_bytes())
}
