//! Our own folder, ~/.own-your-code: the program, and config.json with the mode and the agents.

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
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Config {
    pub mode: Mode,
    /// Ids from the table in agents.rs.
    pub agents: Vec<String>,
    /// Folders that did not exist before. Uninstall removes them again if they are empty.
    pub created: Vec<PathBuf>,
}

impl Config {
    /// None when it is missing or unreadable.
    pub fn load() -> Option<Config> {
        let text = fs::read_to_string(config_file()).ok()?;
        let json: Value = serde_json::from_str(&text).ok()?;
        let texts = |key: &str| -> Vec<String> {
            let items = json[key].as_array().cloned().unwrap_or_default();
            items.iter().filter_map(|item| item.as_str().map(String::from)).collect()
        };
        Some(Config {
            mode: json["mode"].as_str().and_then(Mode::from_name).unwrap_or_default(),
            agents: texts("agents"),
            created: texts("created").into_iter().map(PathBuf::from).collect(),
        })
    }

    pub fn to_text(&self) -> String {
        let created: Vec<&str> = self.created.iter().filter_map(|folder| folder.to_str()).collect();
        let json = json!({
            "mode": self.mode.name(),
            "agents": self.agents,
            "created": created,
        });
        format!("{json:#}\n")
    }
}

/// The home directory. Empty if there is none. steps.rs refuses to go on then.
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

/// A path for people: ~/.kiro/hooks instead of /home/jakub/.kiro/hooks.
pub fn short(path: &Path) -> String {
    match path.strip_prefix(home()) {
        Ok(rest) => Path::new("~").join(rest).display().to_string(),
        Err(_) => path.display().to_string(),
    }
}
