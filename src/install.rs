//! Works out what has to change on this computer. It compares what should be there with what is
//! there. So a second installation has nothing to do, and one that was interrupted goes on where
//! it stopped.
//!
//! The steps go from the program to the hooks, and back when something is removed. Wherever we are
//! stopped, no hook calls a program that is not there.

use std::path::{Path, PathBuf};
use std::{env, fs};

use include_dir::{Dir, include_dir};
use serde_json::Value;

use crate::agents::{AGENTS, Agent, Hook, Skills, find_program};
use crate::config::{Config, Mode, config_file, home, our_folder, short};
use crate::steps::{Files, Plan, Step, fold};
use crate::{files, json_file};

static SKILLS: Dir = include_dir!("$CARGO_MANIFEST_DIR/plugin/skills");
const PLUGIN: &str = include_str!("../plugin/.claude-plugin/plugin.json");

/// The steps that lead to exactly these agents being installed for this user, in this mode.
/// Without agents everything is removed.
pub fn for_home(agents: &[&'static Agent], mode: Mode) -> Result<Plan, String> {
    if home().as_os_str().is_empty() {
        return Err("Cannot find your home directory. Is HOME set?".into());
    }
    let mut plan = Plan::default();
    for agent in agents {
        add_agent(&mut plan, agent, mode);
    }
    // A hook calls the program, and the program reads the mode from the config.
    if !agents.is_empty() {
        plan.steps.splice(0..0, program_and_config(&plan, agents, mode));
    }
    remove_the_rest(&mut plan, agents, mode);
    Ok(plan)
}

fn add_agent(plan: &mut Plan, agent: &'static Agent, mode: Mode) {
    let steps = plan.steps.len();
    for (folder, files) in folders_for(agent, mode) {
        write_folder(plan, &folder, files);
    }
    if plan.steps.len() > steps {
        plan.notes.extend(agent.note.map(String::from));
    }
    if mode != Mode::Quiet {
        write_hook(plan, agent);
    }
    if is_plugin(agent) {
        replace_marketplace_copy(plan, agent);
    }
}

/// The steps for our own folder. `plan` holds the steps for the agents.
fn program_and_config(plan: &Plan, agents: &[&'static Agent], mode: Mode) -> Vec<Step> {
    // Remember which folders we are going to create, so that we can remove them again.
    let mut created = Config::load().unwrap_or_default().created;
    for step in &plan.steps {
        for folder in step.path().ancestors().skip(1).take_while(|folder| !folder.exists()) {
            if !created.contains(&folder.to_path_buf()) {
                created.push(folder.to_path_buf());
            }
        }
    }
    let agents = agents.iter().map(|agent| agent.id.to_string()).collect();
    let text = Config { mode, agents, created }.to_text();

    let mut steps = Vec::new();
    if !files::program_is_current() {
        steps.push(Step::CopyProgram);
    }
    if files::read(&config_file()) != Ok(Some(text.clone())) {
        steps.push(Step::WriteFile { path: config_file(), text });
    }
    steps
}

/// Removes what these agents do not need, or what is there for others.
fn remove_the_rest(plan: &mut Plan, agents: &[&'static Agent], mode: Mode) {
    plan.empty_folders = Config::load().unwrap_or_default().created;
    let installed = installed();
    for agent in &AGENTS {
        let stays = agents.contains(&agent);
        if (stays && mode == Mode::Quiet) || (!stays && installed.contains(&agent)) {
            remove_hook(plan, agent);
        }
    }
    // Agents can share a folder, so look at what all others need first.
    let mut done: Vec<PathBuf> = agents.iter().map(|agent| agent.skills_folder()).collect();
    for agent in installed {
        let place = agent.skills_folder();
        if done.contains(&place) {
            continue;
        }
        for (folder, _) in folders_for(agent, mode) {
            if owner(&folder) == Owner::Us {
                plan.steps.push(Step::Delete { path: folder });
            }
        }
        done.push(place);
    }
    if agents.is_empty() && our_folder().exists() {
        plan.steps.push(Step::Delete { path: our_folder() });
        let bin = our_folder().join("bin");
        let path = env::var_os("PATH").unwrap_or_default();
        if env::split_paths(&path).any(|folder| folder == bin) {
            plan.notes.push("Take ~/.own-your-code/bin out of your PATH.".into());
        }
    }
}

/// The same for the skills in one repository. No hooks there: they would call a program that other
/// people do not have.
pub fn for_project(repository: &Path, agents: &[&'static Agent]) -> Result<Plan, String> {
    let repository = std::path::absolute(repository).unwrap_or(repository.to_path_buf());
    if !repository.is_dir() {
        return Err(format!("There is no folder {}.", short(&repository)));
    }
    let mut plan = Plan::default();
    let folder_of =
        |agent: &Agent| -> PathBuf { repository.join(agent.project_skills).components().collect() };
    for agent in agents {
        for (folder, files) in skills_in(&folder_of(agent)) {
            write_folder(&mut plan, &folder, files);
        }
    }
    let mut done: Vec<PathBuf> = agents.iter().map(|agent| folder_of(agent)).collect();
    for agent in &AGENTS {
        let place = folder_of(agent);
        if done.contains(&place) {
            continue;
        }
        for (folder, _) in skills_in(&place) {
            if owner(&folder) == Owner::Us {
                plan.steps.push(Step::Delete { path: folder });
            }
        }
        plan.empty_folders.extend(place.parent().map(PathBuf::from));
        plan.empty_folders.push(place.clone());
        done.push(place);
    }
    Ok(plan)
}

/// The agents that are installed for this user now. The files decide, not config.json: somebody may
/// have deleted them by hand.
pub fn installed() -> Vec<&'static Agent> {
    let listed = Config::load().unwrap_or_default().agents;
    AGENTS
        .iter()
        .filter(|agent| {
            // Only we make a hook. Skills may also come from `npx skills`, and agents share them.
            let has_skills = folders_for(agent, Mode::Quiet)
                .iter()
                .any(|(folder, _)| owner(folder) == Owner::Us);
            has_hook(agent) || (has_skills && listed.iter().any(|id| id == agent.id))
        })
        .collect()
}

/// The agents that have our skills in this repository.
pub fn installed_in(repository: &Path) -> Vec<&'static Agent> {
    let has_skills = |agent: &&Agent| {
        skills_in(&repository.join(agent.project_skills))
            .iter()
            .any(|(folder, _)| owner(folder) == Owner::Us)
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
    let mode = Config::load().unwrap_or_default().mode;
    println!("own-your-code {}", env!("CARGO_PKG_VERSION"));
    if !installed.is_empty() {
        println!("Mode: {}, {}", mode.name(), mode.meaning());
    }
    if let Some(mode) = mode_of_repository() {
        println!("Mode in this repository: {}, {}", mode.name(), mode.meaning());
    }
    println!();
    for agent in &AGENTS {
        let state = match installed.contains(&agent) {
            true if has_hook(agent) => "installed",
            true => "installed, skills only",
            false if agent.is_found() => "found, not installed",
            false => "not found",
        };
        println!("{:<20}{state}", agent.name);
        if installed.contains(&agent) {
            for line in fold(&places(agent)) {
                println!(" {line}");
            }
        }
    }

    let plan = for_home(&installed, mode)?;
    if !installed.is_empty() && !plan.steps.is_empty() {
        println!("\nNot up to date. `own-your-code install` would change:");
        for line in plan.lines() {
            println!("  {line}");
        }
    }
    Ok(())
}

/// The top folder of the git repository we are in.
pub fn repository() -> Option<PathBuf> {
    let current = env::current_dir().ok()?;
    // .git is a folder, but in a worktree it is a file.
    current.ancestors().find(|folder| folder.join(".git").exists()).map(PathBuf::from)
}

/// The mode that this repository asks for in its own settings.
fn mode_of_repository() -> Option<Mode> {
    let text = fs::read_to_string(repository()?.join(".own-your-code.json")).ok()?;
    let settings: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    Mode::from_name(settings["mode"].as_str()?)
}

/// Where the things of an installed agent are.
fn places(agent: &Agent) -> Vec<(&'static str, PathBuf)> {
    let folders = folders_for(agent, Mode::Quiet).into_iter().map(|(folder, _)| folder);
    let mut places: Vec<(&str, PathBuf)> =
        folders.filter(|folder| owner(folder) == Owner::Us).map(|folder| ("", folder)).collect();
    if let Some(file) = agent.hook_file().filter(|_| has_hook(agent) && !is_plugin(agent)) {
        places.push(("", file));
    }
    places
}

/// The folders that an agent needs in the home directory, with all their files.
fn folders_for(agent: &Agent, mode: Mode) -> Vec<(PathBuf, Files)> {
    let place = agent.skills_folder();
    let Skills::Plugin(_) = agent.skills else { return skills_in(&place) };

    // The manifest first: if we are stopped after it, it still tells whose folder this is.
    let mut files = vec![(".claude-plugin/plugin.json".into(), PLUGIN.to_string())];
    for (folder, skill) in skills_in(Path::new("skills")) {
        files.extend(skill.into_iter().map(|(name, text)| (folder.join(name), text)));
    }
    if mode != Mode::Quiet {
        files.push(("hooks/hooks.json".into(), format!("{:#}\n", agent.hook_json())));
    }
    vec![(place, files)]
}

/// One folder for each of our skills, inside `place`.
fn skills_in(place: &Path) -> Vec<(PathBuf, Files)> {
    let mut skills = Vec::new();
    for skill in SKILLS.dirs() {
        let name = |file: &Path| file.strip_prefix(skill.path()).unwrap_or(file).to_path_buf();
        let files = skill
            .files()
            .filter_map(|file| Some((name(file.path()), file.contents_utf8()?.to_string())))
            .collect();
        skills.push((place.join(skill.path()), files));
    }
    skills
}

fn write_folder(plan: &mut Plan, folder: &Path, files: Files) {
    let is_planned = plan.steps.iter().any(|step| step.path() == folder);
    let is_there = files::files_in(folder).len() == files.len()
        && files.iter().all(|(name, text)| {
            files::read(&folder.join(name)).is_ok_and(|now| now.as_ref() == Some(text))
        });
    if is_planned || (is_there && !folder.is_symlink()) {
        return;
    }
    if owner(folder) == Owner::SomebodyElse {
        let note = format!("{} is not from own-your-code, so it stays as it is.", short(folder));
        if !plan.notes.contains(&note) {
            plan.notes.push(note);
        }
        return;
    }
    plan.steps.push(Step::WriteFolder { path: folder.to_path_buf(), files });
}

fn write_hook(plan: &mut Plan, agent: &'static Agent) {
    let Some(file) = agent.hook_file() else { return };
    let hook = agent.hook_json();
    let is_new = match agent.hook {
        Hook::OwnFile { .. } if is_plugin(agent) => return, // it is in the plugin
        Hook::OwnFile { .. } => {
            let text = format!("{hook:#}\n");
            let is_new = files::read(&file) != Ok(Some(text.clone()));
            if is_new {
                plan.steps.push(Step::WriteFile { path: file, text });
            }
            is_new
        }
        _ => {
            let old = files::read(&file).map(|text| text.unwrap_or("{}".into()));
            let new = old.as_ref().ok().and_then(|text| json_file::add(text, &hook));
            if new.is_none() {
                let text = fs::read_to_string(&file).unwrap_or_default();
                if !text.contains("own-your-code") {
                    plan.notes.push(paste_by_hand(&file, &hook));
                }
                return;
            }
            let is_new = new != old.ok();
            if is_new {
                plan.steps.push(Step::AddHook { agent });
            }
            is_new
        }
    };
    if is_new {
        plan.notes.extend(agent.hook_note.map(String::from));
    }
}

fn paste_by_hand(file: &Path, hook: &Value) -> String {
    format!(
        "{} is not plain JSON, maybe because of comments, so it stays as it is.\n\
         For the reminder, add this to it by hand:\n\n{hook:#}",
        short(file)
    )
}

fn remove_hook(plan: &mut Plan, agent: &'static Agent) {
    let Some(file) = agent.hook_file().filter(|_| !is_plugin(agent)) else { return };
    match agent.hook {
        Hook::OwnFile { .. } if file.exists() => plan.steps.push(Step::Delete { path: file }),
        Hook::Entry { .. } => {
            let text = fs::read_to_string(&file).unwrap_or_default();
            if json_file::contains(&text, &agent.hook_json()) {
                plan.steps.push(Step::RemoveHook { agent });
            } else if serde_json::from_str::<Value>(&text).is_err()
                && text.contains("own-your-code")
            {
                plan.notes.push(format!(
                    "{} is not plain JSON, so it stays as it is. Take own-your-code out by hand.",
                    short(&file)
                ));
            }
        }
        _ => {}
    }
}

/// Is our hook there, in whatever version?
fn has_hook(agent: &Agent) -> bool {
    let Some(file) = agent.hook_file() else { return false };
    let text = fs::read_to_string(file).unwrap_or_default();
    match agent.hook {
        Hook::Entry { .. } => json_file::contains(&text, &agent.hook_json()),
        _ => text.contains("own-your-code"),
    }
}

fn is_plugin(agent: &Agent) -> bool {
    matches!(agent.skills, Skills::Plugin(_))
}

/// Claude Code loads the copy of a plugin that comes from a marketplace, and then ignores ours,
/// which is the one with the reminder.
fn replace_marketplace_copy(plan: &mut Plan, claude: &Agent) {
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
                plan.notes.push(format!(
                    "In {project}, Claude Code uses {name} from the marketplace, without the reminder."
                ));
            } else if find_program("claude").is_some() {
                plan.steps.push(Step::Run { command: command.clone() });
            } else {
                plan.notes.push(format!("To get the reminder, run: {}", command.join(" ")));
            }
        }
    }
}

#[derive(PartialEq)]
enum Owner {
    Nobody,
    Us,
    SomebodyElse,
}

/// Whose folder is it? We change only our own, and leave alone what somebody else put there under
/// the same name.
fn owner(folder: &Path) -> Owner {
    let text = |name: &str| fs::read_to_string(folder.join(name)).unwrap_or_default();
    if folder.join(".git").exists() {
        return Owner::SomebodyElse; // a repository, perhaps with work that exists only there
    }
    if text("SKILL.md").contains("plugin: own-your-code")
        || text(".claude-plugin/plugin.json").contains("\"name\": \"own-your-code\"")
    {
        return Owner::Us;
    }
    match files::files_in(folder).iter().all(|file| files::is_unfinished(file)) {
        true => Owner::Nobody,
        false => Owner::SomebodyElse,
    }
}
