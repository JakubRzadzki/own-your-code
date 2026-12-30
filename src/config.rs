//! Our own folder, ~/.own-your-code: the program, and config.json with what is installed.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use clap::ValueEnum;
use serde_json::{Value, json};

/// How strict the reminder is.
#[derive(Clone, Copy, Debug, Default, PartialEq, ValueEnum)]
pub enum Mode {
    /// Pauses a risky commit once
    #[default]
    Remind,
    /// Keeps it paused until you explain it or say why not
    Strict,
    /// Skills only
    Quiet,
}

impl Mode {
    pub fn from_name(name: &str) -> Option<Mode> {
        match name {
            "remind" => Some(Mode::Remind),
            "strict" => Some(Mode::Strict),
            "quiet" => Some(Mode::Quiet),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::Remind => "remind",
            Mode::Strict => "strict",
            Mode::Quiet => "quiet",
        }
    }

    /// The explanation in the menu and in `status`.
    pub fn meaning(self) -> &'static str {
        match self {
            Mode::Remind => "pauses a risky commit once",
            Mode::Strict => "keeps it paused until you explain it or say why not",
            Mode::Quiet => "skills only",
        }
    }
}

/// What config.json holds. The hooks read the mode from here, so changing it does not change the
/// hooks themselves: Codex asks to approve a hook again after every change.
///
/// In the file, paths start with "~". So the list is still right when the home directory gets
/// another name, for example on a new computer.
#[derive(Clone, Default)]
pub struct Config {
    pub mode: Mode,
    /// The version that was installed last, and the day: "0.8.0 2026-12-30".
    pub installed: String,
    /// Ids from the table in agents.rs.
    pub agents: BTreeSet<String>,
    /// Every file that we wrote, with a hash of what we wrote. If the file has another hash now, the
    /// user has changed it.
    pub files: BTreeMap<PathBuf, String>,
    /// The files of agents that hold our hook, with the id of the agent.
    pub hooks: BTreeMap<PathBuf, String>,
    /// Folders that did not exist before. Uninstall removes them again if they are empty.
    pub created: BTreeSet<PathBuf>,
}

impl Config {
    /// None when it is missing or unreadable.
    pub fn load() -> Option<Config> {
        let text = fs::read_to_string(config_file()).ok()?;
        let json: Value = serde_json::from_str(&text).ok()?;
        let list = |key: &str| -> Vec<String> {
            let items = json[key].as_array().cloned().unwrap_or_default();
            items.iter().filter_map(|item| item.as_str().map(String::from)).collect()
        };
        let table = |key: &str| -> BTreeMap<PathBuf, String> {
            let items = json[key].as_object().cloned().unwrap_or_default();
            let text = |value: Value| value.as_str().unwrap_or_default().to_string();
            items.into_iter().map(|(path, value)| (long(&path), text(value))).collect()
        };
        Some(Config {
            mode: json["mode"].as_str().and_then(Mode::from_name).unwrap_or_default(),
            installed: json["installed"].as_str().unwrap_or_default().to_string(),
            agents: list("agents").into_iter().collect(),
            files: table("files"),
            hooks: table("hooks"),
            created: list("created").iter().map(|folder| long(folder)).collect(),
        })
    }

    pub fn to_text(&self) -> String {
        let table = |paths: &BTreeMap<PathBuf, String>| -> Value {
            paths.iter().map(|(path, text)| (short(path), text.as_str())).collect()
        };
        let created: Vec<String> = self.created.iter().map(|folder| short(folder)).collect();
        let json = json!({
            "mode": self.mode.name(),
            "installed": self.installed,
            "agents": self.agents,
            "files": table(&self.files),
            "hooks": table(&self.hooks),
            "created": created,
        });
        format!("{json:#}\n")
    }

    /// The day on which this version of the program was installed. None if that was another one.
    pub fn installed_on(&self) -> Option<&str> {
        self.installed.strip_prefix(concat!(env!("CARGO_PKG_VERSION"), " "))
    }

    /// What is true on the way from this config to a new one, when some files are still old and some
    /// are new already. Both are ours, so a file can have two hashes here.
    pub fn on_the_way_to(&self, new: &Config) -> Config {
        let mut both = self.clone();
        both.mode = new.mode;
        both.installed = new.installed.clone();
        both.agents.extend(new.agents.clone());
        both.hooks.extend(new.hooks.clone());
        both.created.extend(new.created.clone());
        for (file, hash) in &new.files {
            match both.files.get(file) {
                Some(old) if old.contains(hash) => {}
                Some(old) => {
                    let hashes = format!("{old} {hash}");
                    both.files.insert(file.clone(), hashes);
                }
                None => {
                    both.files.insert(file.clone(), hash.clone());
                }
            }
        }
        both
    }
}

/// The home directory. If HOME is not set, the one from the list of users. Empty if there is none
/// at all, and then install.rs refuses to go on.
pub fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_default()
}

pub fn our_folder() -> PathBuf {
    home().join(".own-your-code")
}

pub fn config_file() -> PathBuf {
    our_folder().join("config.json")
}

/// Files of other programs as they were before we first changed them. Not next to the originals,
/// because some agents read every file in their folder.
pub fn originals() -> PathBuf {
    our_folder().join("originals")
}

/// Where the program is copied, and where all hooks point.
pub fn program() -> PathBuf {
    our_folder().join("bin").join(format!("own-your-code{}", std::env::consts::EXE_SUFFIX))
}

/// A path for people and for config.json: ~/.kiro/hooks instead of /home/jakub/.kiro/hooks.
pub fn short(path: &Path) -> String {
    match path.strip_prefix(home()) {
        Ok(rest) => Path::new("~").join(rest).display().to_string(),
        Err(_) => path.display().to_string(),
    }
}

/// The path that `short` made shorter.
fn long(text: &str) -> PathBuf {
    match Path::new(text).strip_prefix("~") {
        Ok(rest) => home().join(rest),
        Err(_) => PathBuf::from(text),
    }
}
