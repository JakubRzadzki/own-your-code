//! The agents we know, as one table. A new agent is a new row, not new code.

use std::path::{Path, PathBuf};
use std::{env, fs};

use serde_json::Value;

use crate::config::{home, program};

#[derive(PartialEq)]
pub struct Agent {
    /// The name for --agent and config.json.
    pub id: &'static str,
    /// The name for people.
    pub name: &'static str,
    /// The agent is on this computer if one of these programs is in PATH,
    pub programs: &'static [&'static str],
    /// or if this folder exists. Relative to the home directory.
    pub folder: &'static str,
    /// The environment variable that moves that folder somewhere else.
    pub folder_variable: Option<&'static str>,
    /// Or if something in the home directory starts with this.
    pub also_found_by: Option<&'static str>,
    pub skills: Skills,
    /// Where its skills go instead while `folder_variable` is set.
    pub moved_skills: Option<&'static str>,
    /// Where its skills go inside a repository.
    pub project_skills: &'static str,
    pub hook: Hook,
    /// COMMAND in the hook on macOS and Linux, where all agents use sh.
    pub command: &'static str,
    /// COMMAND in the hook on Windows, where some agents use cmd and others PowerShell.
    pub windows_command: &'static str,
    /// What the user still has to do or know after installing.
    pub note: Option<&'static str>,
    /// The same, but only if the agent got a hook.
    pub hook_note: Option<&'static str>,
}

/// Paths here and in Hook start in the agent's own folder, or in the home directory with "~/".
#[derive(PartialEq)]
pub enum Skills {
    /// The whole plugin as one folder, with the hook inside. Only Claude Code loads that.
    Plugin(&'static str),
    /// One folder per skill.
    Folder(&'static str),
}

/// The json texts are the hooks as the agent wants them. PROGRAM stands for the path of our program
/// and COMMAND for the command line above.
#[derive(PartialEq)]
pub enum Hook {
    /// The agent has no hooks we can use.
    None,
    /// A file of our own.
    OwnFile { path: &'static str, json: &'static str },
    /// One entry in a file that belongs to the agent and may hold other hooks.
    Entry { path: &'static str, json: &'static str },
}

// The path is in quotes because it may contain spaces. sh and PowerShell take everything in single
// quotes as it is, also a $, but cmd knows only double quotes. PowerShell turns every code except 0
// into 1, unless you tell it which one to pass on.
const SH: &str = "'PROGRAM' hook";
const POWERSHELL: &str = "& 'PROGRAM' hook; exit $LASTEXITCODE";
const CMD: &str = "\"PROGRAM\" hook";

pub static AGENTS: [Agent; 7] = [
    Agent {
        id: "claude",
        name: "Claude Code",
        programs: &["claude"],
        folder: ".claude",
        folder_variable: Some("CLAUDE_CONFIG_DIR"),
        also_found_by: None,
        skills: Skills::Plugin("skills/own-your-code"),
        moved_skills: None,
        project_skills: ".claude/skills",
        // With "args" it starts the program directly, without a shell and without quotes.
        hook: Hook::OwnFile {
            path: "skills/own-your-code/hooks/hooks.json",
            json: r#"{"hooks": {
                "PreToolUse": [{"matcher": "Bash|PowerShell", "hooks": [
                    {"type": "command", "command": "PROGRAM", "args": ["hook"], "timeout": 15}
                ]}],
                "SessionStart": [{"matcher": "startup|resume|clear|compact|fork", "hooks": [
                    {"type": "command", "command": "PROGRAM", "args": ["hook"], "timeout": 15}
                ]}]
            }}"#,
        },
        command: "",
        windows_command: "",
        note: None,
        hook_note: None,
    },
    Agent {
        id: "copilot",
        name: "GitHub Copilot",
        programs: &["copilot"],
        folder: ".copilot",
        folder_variable: Some("COPILOT_HOME"),
        also_found_by: Some(".vscode/extensions/github.copilot"),
        skills: Skills::Folder("~/.agents/skills"),
        moved_skills: Some("skills"),
        project_skills: ".agents/skills",
        // Copilot takes our answer from what we print. Every code except 0 blocks the command, also
        // when our program is gone. It wants both texts on every system.
        hook: Hook::OwnFile {
            path: "hooks/own-your-code.json",
            json: r#"{"version": 1, "hooks": {"preToolUse": [{
                "type": "command",
                "matcher": "bash|powershell",
                "bash": "'PROGRAM' hook; exit 0",
                "powershell": "& 'PROGRAM' hook; exit 0",
                "timeoutSec": 15
            }]}}"#,
        },
        command: "",
        windows_command: "",
        note: None,
        hook_note: None,
    },
    Agent {
        id: "kiro",
        name: "Kiro",
        programs: &["kiro", "kiro-cli"],
        folder: ".kiro",
        folder_variable: None,
        also_found_by: None,
        skills: Skills::Folder("skills"),
        moved_skills: None,
        project_skills: ".kiro/skills",
        hook: Hook::OwnFile {
            path: "hooks/own-your-code.json",
            json: r#"{"version": "v1", "hooks": [{
                "name": "own-your-code", "trigger": "PreToolUse", "matcher": "shell",
                "action": {"type": "command", "command": "COMMAND"}, "timeout": 15
            }]}"#,
        },
        command: SH,
        windows_command: CMD,
        note: Some(
            "Custom agents in Kiro do not load skills by themselves. \
             Add \"skill://~/.kiro/skills/*/SKILL.md\" to their \"resources\".",
        ),
        hook_note: None,
    },
    Agent {
        id: "codex",
        name: "Codex",
        programs: &["codex"],
        folder: ".codex",
        folder_variable: Some("CODEX_HOME"),
        also_found_by: None,
        skills: Skills::Folder("~/.agents/skills"),
        moved_skills: None,
        project_skills: ".agents/skills",
        hook: Hook::Entry {
            path: "hooks.json",
            json: r#"{"hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [
                {"type": "command", "command": "COMMAND", "timeout": 15}
            ]}]}}"#,
        },
        command: SH,
        windows_command: POWERSHELL,
        note: None,
        hook_note: Some(
            "Codex asks before it runs a new hook. Open /hooks in Codex and trust own-your-code.",
        ),
    },
    Agent {
        id: "cursor",
        name: "Cursor (Grok Build)",
        programs: &["cursor"],
        folder: ".cursor",
        folder_variable: None,
        also_found_by: None,
        skills: Skills::Folder("~/.agents/skills"),
        moved_skills: None,
        project_skills: ".agents/skills",
        // The matcher is searched in the whole command, so the hook stays out of everything else.
        hook: Hook::Entry {
            path: "hooks.json",
            json: r#"{"version": 1, "hooks": {"beforeShellExecution": [
                {"command": "COMMAND", "matcher": "commit|push", "timeout": 15}
            ]}}"#,
        },
        command: SH,
        windows_command: POWERSHELL,
        note: None,
        hook_note: None,
    },
    Agent {
        id: "gemini",
        name: "Gemini CLI",
        programs: &["gemini"],
        folder: ".gemini",
        folder_variable: None,
        also_found_by: None,
        skills: Skills::Folder("~/.agents/skills"),
        moved_skills: None,
        project_skills: ".agents/skills",
        // Milliseconds here, seconds everywhere else.
        hook: Hook::Entry {
            path: "settings.json",
            json: r#"{"hooks": {"BeforeTool": [{"matcher": "run_shell_command", "hooks": [
                {"name": "own-your-code", "type": "command", "command": "COMMAND", "timeout": 15000}
            ]}]}}"#,
        },
        // Every code except 0 and 1 blocks the command, also when our program is gone. So
        // everything but 2 becomes 0.
        command: "'PROGRAM' hook; [ $? -eq 2 ] && exit 2; exit 0",
        windows_command: "& 'PROGRAM' hook; if ($LASTEXITCODE -eq 2) { exit 2 }; exit 0",
        note: None,
        hook_note: None,
    },
    Agent {
        id: "opencode",
        name: "OpenCode",
        programs: &["opencode"],
        folder: ".config/opencode",
        folder_variable: None,
        also_found_by: None,
        skills: Skills::Folder("~/.agents/skills"),
        moved_skills: None,
        project_skills: ".agents/skills",
        hook: Hook::None,
        command: "",
        windows_command: "",
        note: None,
        hook_note: None,
    },
];

impl Agent {
    /// The agent's own folder, for example ~/.codex.
    pub fn folder(&self) -> PathBuf {
        self.moved_folder().unwrap_or_else(|| home().join(self.folder))
    }

    /// The folder from the environment variable, if that is set.
    fn moved_folder(&self) -> Option<PathBuf> {
        let folder = env::var_os(self.folder_variable?)?;
        if folder.is_empty() { None } else { Some(PathBuf::from(folder)) }
    }

    /// A path from the table: "~/x" is in the home directory, "x" in the agent's own folder.
    pub fn path(&self, text: &str) -> PathBuf {
        let path = match text.strip_prefix("~/") {
            Some(rest) => home().join(rest),
            None => self.folder().join(text),
        };
        // Taking it apart and putting it together again turns / into \ on Windows.
        path.components().collect()
    }

    /// Where its skills go, or the plugin.
    pub fn skills_folder(&self) -> PathBuf {
        let (Skills::Plugin(usual) | Skills::Folder(usual)) = self.skills;
        match self.moved_skills {
            Some(moved) if self.moved_folder().is_some() => self.path(moved),
            _ => self.path(usual),
        }
    }

    /// The file with its hook. None if it has no hooks we can use.
    pub fn hook_file(&self) -> Option<PathBuf> {
        match self.hook {
            Hook::None => None,
            Hook::OwnFile { path, .. } | Hook::Entry { path, .. } => Some(self.path(path)),
        }
    }

    /// The hook from the table, with the path of our program filled in.
    pub fn hook_json(&self) -> Value {
        let (Hook::OwnFile { json, .. } | Hook::Entry { json, .. }) = self.hook else {
            return Value::Null;
        };
        let mut json = serde_json::from_str(json).expect("the table holds valid JSON");
        let command = if cfg!(windows) { self.windows_command } else { self.command };
        fill_in(&mut json, command, &program().display().to_string());
        json
    }

    /// Is this agent on this computer?
    pub fn is_found(&self) -> bool {
        self.programs.iter().any(|name| find_program(name).is_some_and(|file| runs_here(&file)))
            || self.folder().is_dir()
            || self.moved_folder().is_some() // you say where it has to go only if you use it
            || self.also_found_by.is_some_and(something_starts_with)
    }
}

/// Replaces COMMAND and PROGRAM in the parsed json. In the raw text the backslashes of a Windows
/// path would mean something else.
fn fill_in(json: &mut Value, command: &str, program: &str) {
    match json {
        Value::String(text) if text == "COMMAND" => *text = with_program(command, program),
        Value::String(text) => *text = with_program(text, program),
        Value::Array(items) => {
            for item in items {
                fill_in(item, command, program);
            }
        }
        Value::Object(members) => {
            for (_, value) in members {
                fill_in(value, command, program);
            }
        }
        _ => {}
    }
}

/// Puts the path of our program into a command line. Shells differ in how they write a quote that
/// is part of the path.
fn with_program(text: &str, program: &str) -> String {
    let mut program = program.to_string();
    if text.starts_with("& ") {
        // PowerShell: twice. It also takes typographic quotes for quotes.
        for quote in ["'", "‘", "’", "‚", "‛"] {
            program = program.replace(quote, &quote.repeat(2));
        }
    } else if text.contains("'PROGRAM'") {
        program = program.replace('\'', r"'\''");
    }
    text.replace("PROGRAM", &program)
}

/// Looks for a program in PATH, as a shell does.
pub fn find_program(name: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    let endings = if cfg!(windows) {
        env::var("PATHEXT").unwrap_or(".COM;.EXE;.BAT;.CMD".to_string())
    } else {
        String::new()
    };
    for folder in env::split_paths(&path) {
        // An empty or relative entry means the folder we happen to be in.
        if folder.is_relative() {
            continue;
        }
        for ending in endings.split(';') {
            let file = folder.join(format!("{name}{ending}"));
            if is_executable(&file) {
                return Some(file);
            }
        }
    }
    None
}

/// WSL adds the PATH of Windows to its own. An agent found there runs in Windows, where it does
/// not read the files we would write in the home directory of Linux.
fn runs_here(program: &Path) -> bool {
    env::var_os("WSL_DISTRO_NAME").is_none() || !on_windows_drive(program)
}

/// Is this inside /mnt/c or another drive of Windows?
fn on_windows_drive(path: &Path) -> bool {
    let Ok(rest) = path.strip_prefix("/mnt") else { return false };
    let drive = rest.components().next().and_then(|part| part.as_os_str().to_str());
    drive.is_some_and(|name| name.len() == 1 && name.as_bytes()[0].is_ascii_lowercase())
}

#[cfg(unix)]
pub fn is_executable(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(file).is_ok_and(|data| data.is_file() && data.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
pub fn is_executable(file: &Path) -> bool {
    file.is_file()
}

/// Is there anything in the home directory whose path starts with this?
fn something_starts_with(start: &str) -> bool {
    let start = home().join(start);
    let (Some(folder), Some(name)) = (start.parent(), start.file_name()) else { return false };
    let Ok(entries) = fs::read_dir(folder) else { return false };
    let name = name.to_string_lossy();
    entries.flatten().any(|entry| entry.file_name().to_string_lossy().starts_with(&*name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_in_the_path_do_not_end_the_quoted_path() {
        let program = "/home/o'neil/x";
        assert_eq!(with_program(SH, program), r"'/home/o'\''neil/x' hook");
        assert!(with_program(POWERSHELL, program).starts_with("& '/home/o''neil/x' hook;"));
        assert_eq!(with_program(CMD, program), "\"/home/o'neil/x\" hook");
        assert_eq!(with_program("PROGRAM", program), program);
    }

    #[test]
    fn only_the_drives_of_windows_count_as_windows() {
        assert!(on_windows_drive(Path::new("/mnt/c/Users/x/AppData/Roaming/npm/copilot")));
        assert!(on_windows_drive(Path::new("/mnt/d/tools/gemini")));
        for linux in ["/usr/bin/gemini", "/mnt/data/bin/codex", "/mnt", "/home/x/mnt/c/claude"] {
            assert!(!on_windows_drive(Path::new(linux)), "{linux}");
        }
    }

    #[test]
    fn every_hook_in_the_table_calls_our_program() {
        for agent in &AGENTS {
            for command in [agent.command, agent.windows_command] {
                let (Hook::OwnFile { json, .. } | Hook::Entry { json, .. }) = agent.hook else {
                    continue;
                };
                let mut json = serde_json::from_str(json).unwrap();
                fill_in(&mut json, command, r"C:\Jan Żak\own-your-code.exe");
                let text = json.to_string();
                assert!(text.contains(r"C:\\Jan Żak\\own-your-code.exe"), "{text}");
                assert!(!text.contains("PROGRAM") && !text.contains("COMMAND"), "{text}");
            }
        }
    }
}
