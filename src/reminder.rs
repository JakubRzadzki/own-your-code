//! The reminder: called before every shell command of an agent, or by git before a commit.
//! Whatever goes wrong here, the commit goes through.

use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use std::{panic, thread};

use chrono::{Days, Local, NaiveDate};
use serde_json::{Value, json};

use crate::command::{Commit, path_from};
use crate::config::{Config, Mode, short};
use crate::files::{self, hash};
use crate::risk::{Rules, validate_settings};
use crate::say;

const MAX_SHOWN: usize = 6;
const MAX_FILE_BYTES: usize = 500_000;
const MAX_DIFF_BYTES: usize = 8 * 1024 * 1024;
const MAX_SEEN_LINES: usize = 2000;
const KEEP_SEEN_LINES: usize = 1000;
const DEBT: &str = ".understanding/debt.md";
/// How to call this program. Only this form works in sh, Git Bash and PowerShell, also when the
/// home folder is "C:\Users\Jan Kowalski".
const PROGRAM: &str = "~/.own-your-code/bin/own-your-code";
/// In cmd.exe on Windows (used by Kiro), `~` does not expand.
const CMD_PROGRAM: &str = r"%USERPROFILE%\.own-your-code\bin\own-your-code.exe";

/// A commit that has to wait.
struct Pause {
    /// Why, for the user.
    reason: String,
    /// The same, and then what to do now.
    message: String,
}

/// Who is asking. Agents differ in how they want to be answered.
enum Caller {
    Cursor,
    Copilot,
    /// Claude Code, Kiro, Codex and Gemini CLI.
    Other,
}

/// Returns the exit code: 2 stops an agent's command, 1 stops git, 0 lets it through.
pub fn hook(arguments: &[String]) -> i32 {
    if arguments.iter().any(|argument| argument == "--git") {
        let Some(pause) = check_in_time(None) else { return 0 };
        let _ = writeln!(io::stderr(), "{}", pause.message);
        return 1;
    }
    answer(read_input())
}

/// Reads what the agent sends, as JSON. Null if nothing useful comes.
pub fn read_input() -> Value {
    let (sender, receiver) = mpsc::channel();
    // Unlike thread::spawn, this does not panic if the system has no memory for a thread.
    let _ = thread::Builder::new().spawn(move || {
        let mut input = Vec::new();
        let mut part = [0; 65536];
        let mut payload = Value::Null;
        // Not every agent closes stdin, so this stops as soon as the JSON is complete.
        while payload.is_null() {
            let size = io::stdin().read(&mut part).unwrap_or(0);
            if size == 0 {
                break;
            }
            input.extend_from_slice(&part[..size]);
            if input.trim_ascii_end().ends_with(b"}") {
                // Not everything is UTF-8, and Cursor on Windows puts byte order marks in front.
                let text = String::from_utf8_lossy(&input);
                let start = text.find('{').unwrap_or(0);
                payload = serde_json::from_str(&text[start..]).unwrap_or_default();
            }
        }
        let _ = sender.send(payload);
    });
    receiver.recv_timeout(Duration::from_secs(3)).unwrap_or_default()
}

/// Answers an agent that wants to run a command. `payload` is its description of that.
/// Returns the exit code. It must be 0 unless a commit is really paused: Claude Code takes a 2
/// as "stop" for every command.
pub fn answer(payload: Value) -> i32 {
    let caller = caller_of(&payload);

    match (caller, check_in_time(Some(payload))) {
        (Caller::Cursor, pause) => {
            // It needs an answer every time, and "{}" means that we have no opinion. Never say
            // "allow": then it may not ask the user for permission anymore.
            let wait = if pause.is_some() { 100 } else { 20 };
            print_json(&match pause {
                Some(pause) => json!({
                    "permission": "deny",
                    "user_message": pause.reason,
                    "agent_message": pause.message,
                }),
                None => json!({}),
            });
            // It can lose what a program prints just before it ends.
            thread::sleep(Duration::from_millis(wait));
            0
        }
        (_, None) => 0,
        (Caller::Copilot, Some(pause)) => {
            print_json(&json!({
                "permissionDecision": "deny",
                "permissionDecisionReason": pause.message,
            }));
            2
        }
        (Caller::Other, Some(pause)) => {
            let _ = writeln!(io::stderr(), "{}", pause.message);
            2
        }
    }
}

fn caller_of(payload: &Value) -> Caller {
    let event = payload["hook_event_name"].as_str().unwrap_or_default();
    let has = |key: &str| payload.get(key).is_some();
    if has("cursor_version") || event == "beforeShellExecution" {
        Caller::Cursor
    } else if has("toolName") || (event == "PreToolUse" && has("timestamp")) {
        // Copilot can also use the format of Claude Code. Then only the timestamp gives it away.
        Caller::Copilot
    } else {
        Caller::Other
    }
}

/// Prints ż as \u017c, because PowerShell can garble everything that is not ASCII.
fn print_json(json: &Value) {
    let mut text = String::new();
    for letter in json.to_string().chars() {
        if letter.is_ascii() {
            text.push(letter);
        } else {
            for unit in letter.encode_utf16(&mut [0; 2]) {
                text += &format!("\\u{unit:04x}");
            }
        }
    }
    let _ = writeln!(io::stdout(), "{text}");
    let _ = io::stdout().flush();
}

/// Checks the commit in a thread of its own. None means that nothing has to wait, that the check
/// has a bug, or that it hangs: agents stop a hook after 15 seconds, and Copilot then blocks the
/// command. `payload` comes from an agent. Without it, git is asking.
fn check_in_time(payload: Option<Value>) -> Option<Pause> {
    // Without this, a bug would print a crash report into the agent's conversation.
    panic::set_hook(Box::new(|_| {}));
    let active: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));
    let worker_child = Arc::clone(&active);
    let (sender, receiver) = mpsc::channel();
    let _ = thread::Builder::new().spawn(move || {
        let git =
            Git { child: worker_child, deadline: Some(Instant::now() + Duration::from_secs(7)) };
        let pause = match payload {
            Some(payload) => before_agent_command(&payload, &git),
            None => before_git_commit(&git),
        };
        let _ = sender.send(pause);
    });
    match receiver.recv_timeout(Duration::from_secs(7)) {
        Ok(pause) => pause,
        Err(_) => {
            if let Ok(mut slot) = active.lock()
                && let Some(mut child) = slot.take()
            {
                let _ = child.kill();
                let _ = child.wait();
            }
            None
        }
    }
}

fn before_agent_command(payload: &Value, git: &Git) -> Option<Pause> {
    let command = command_from(payload);
    // Almost every command ends here, so nothing slow may come before this.
    if !command.contains("commit") {
        return None;
    }
    let folder = folder_from(payload);
    let commit = Commit::read(&command, &folder.join(own_folder_from(payload)))?;
    let repo = Repository::at(&commit.folder, git)?;
    let (mode, places) = check(&repo, &commit, git)?;

    let (reason, task) = if mode == Mode::Strict {
        // From another folder, pass -C so the command works in sh, PowerShell and cmd.exe alike.
        let is_there = Repository::at(&folder, git).is_some_and(|other| other.root == repo.root);
        let program = program_for(payload);
        let at = if is_there { String::new() } else { format!(" -C {}", quote_path(&repo.root)) };
        (
            "this commit stays paused, because it contains high-risk code that nobody has \
             explained yet",
            format!(
                "Running it again does not help. Stop and ask the user: go through it with the \
                 explain-back skill (\"quick\" if they are short on time), or commit without \
                 explaining it, and why? Do not decide for them.\n\
                 When they have explained these parts, now or earlier in this conversation, run:\n\
                 {program}{at} explained\n\
                 When they want to commit without explaining, run this with their reason:\n\
                 {program}{at} skip \"their reason\"\n\
                 Then commit again. Use these commands only after the user has answered, never on \
                 your own initiative. If nobody is there to answer, leave the commit undone and \
                 list these places in your summary."
            ),
        )
    } else {
        (
            "paused this commit once, because it contains high-risk code",
            "If the user already explained these parts in this conversation, run the same command \
             again. Otherwise stop and ask them: go through it with the explain-back skill \
             (\"quick\" if they are short on time), or commit as is? Do not decide for them. \
             If they choose to commit, run the same command again; it will go through. \
             If nobody is there to answer, run it again and list these places in your summary."
                .to_string(),
        )
    };
    let reason = format!("own-your-code: {reason}:\n{places}");
    Some(Pause { message: format!("{reason}\n{task}"), reason })
}

fn program_for(payload: &Value) -> &'static str {
    let tool = payload["tool_name"].as_str().unwrap_or_default();
    if cfg!(windows) && (tool.eq_ignore_ascii_case("shell") || tool.eq_ignore_ascii_case("cmd")) {
        CMD_PROGRAM
    } else {
        PROGRAM
    }
}

fn quote_path(path: &Path) -> String {
    let text = path.display().to_string();
    if cfg!(windows) {
        format!("\"{}\"", text.replace('"', r#"\""#))
    } else {
        let escaped =
            text.replace('\\', r"\\").replace('"', r#"\""#).replace('$', r"\$").replace('`', r"\`");
        format!("\"{escaped}\"")
    }
}

fn before_git_commit(git: &Git) -> Option<Pause> {
    let repo = Repository::at(Path::new("."), git)?;
    let folder = repo.root.clone();
    let commit = Commit { folder, added: Vec::new(), takes_tracked: false, is_answered: false };
    let (mode, places) = check(&repo, &commit, git)?;

    let task = if mode == Mode::Strict {
        format!(
            "Then run one of these, and commit again:\n\
             {PROGRAM} explained\n\
             {PROGRAM} skip \"why you commit it without explaining\""
        )
    } else {
        "To commit as is, run the same command again.".to_string()
    };
    let reason = format!("own-your-code: this commit contains high-risk code:\n{places}");
    let question = "Can you explain it? If not, run the explain-back skill in your agent.";
    Some(Pause { message: format!("{reason}\n{question}\n{task}"), reason })
}

/// The shell command that the agent wants to run. Empty if it wants to do something else.
fn command_from(payload: &Value) -> String {
    // Cursor puts the command at the top, the others one level deeper.
    if let Some(command) = payload["command"].as_str() {
        return command.to_string();
    }
    let arguments = payload.get("tool_input").or(payload.get("toolArgs"));
    let mut arguments = arguments.cloned().unwrap_or_default();
    // Older versions of Copilot send JSON inside of a string.
    if let Some(text) = arguments.as_str() {
        match serde_json::from_str(text) {
            Ok(inner) => arguments = inner,
            Err(_) => return text.to_string(),
        }
    }
    let command = ["command", "cmd", "script"].iter().find_map(|key| arguments[key].as_str());
    command.unwrap_or_default().to_string()
}

/// The folder in which the agent stands.
fn folder_from(payload: &Value) -> PathBuf {
    // In Cursor, "cwd" is often empty.
    let folders = [&payload["cwd"], &payload["workspace_roots"][0]];
    let mut folders = folders.iter().filter_map(|folder| folder.as_str());
    path_from(folders.find(|folder| !folder.is_empty()).unwrap_or("."))
}

/// Gemini CLI and Kiro can run a command in another folder without a `cd`. Empty if they do not.
fn own_folder_from(payload: &Value) -> PathBuf {
    let keys = ["dir_path", "cwd", "working_dir"];
    path_from(keys.iter().find_map(|key| payload["tool_input"][key].as_str()).unwrap_or_default())
}

/// Runs git with optional timeout and active-child tracking so a timed-out hook never leaves an
/// orphaned git process running in the background.
struct Git {
    child: Arc<Mutex<Option<Child>>>,
    deadline: Option<Instant>,
}

impl Git {
    fn plain() -> Git {
        Git { child: Arc::new(Mutex::new(None)), deadline: None }
    }

    fn is_timed_out(&self) -> bool {
        self.deadline.is_some_and(|deadline| Instant::now() >= deadline)
    }

    fn spawn(
        &self,
        folder: &Path,
        arguments: &str,
        paths: &[String],
    ) -> Option<std::process::ChildStdout> {
        if self.is_timed_out() {
            return None;
        }
        let mut child = Command::new("git")
            // Locks could get in the way of another git command. Without quotepath=off, names with
            // accents come out as numbers.
            .args(["--no-optional-locks", "-c", "core.quotepath=off"])
            .args(arguments.split(' '))
            .args(paths)
            .current_dir(folder)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let stdout = child.stdout.take()?;
        if let Ok(mut slot) = self.child.lock() {
            *slot = Some(child);
        }
        Some(stdout)
    }

    fn finish(&self, kill: bool) -> bool {
        let child = self.child.lock().ok().and_then(|mut slot| slot.take());
        let Some(mut child) = child else { return false };
        if kill {
            let _ = child.kill();
            let _ = child.wait();
            return false;
        }
        child.wait().is_ok_and(|status| status.success())
    }

    /// Runs git and returns what it prints. None if git is missing or reports an error.
    fn run(&self, folder: &Path, arguments: &str, paths: &[String]) -> Option<String> {
        let mut stdout = self.spawn(folder, arguments, paths)?;
        let mut output = Vec::new();
        let read_ok = stdout.read_to_end(&mut output).is_ok();
        let ok = self.finish(!read_ok);
        if ok { Some(String::from_utf8_lossy(&output).into_owned()) } else { None }
    }
}

/// The repository, and our two files in its .git folder. There they are never committed and never
/// show up in git status.
struct Repository {
    root: PathBuf,
    /// The risky lines that were reported (remind) or explained (strict).
    seen: PathBuf,
    /// What the last pause in strict mode was about.
    paused: PathBuf,
}

impl Repository {
    /// None if there is no repository in this folder, or no git.
    fn at(folder: &Path, git: &Git) -> Option<Repository> {
        let question = "rev-parse --show-toplevel --git-path own-your-code-seen \
                        --git-path own-your-code-paused";
        let answer = git.run(folder, question, &[])?;
        let mut paths = answer.lines().map(|path| folder.join(path));
        Some(Repository { root: paths.next()?, seen: paths.next()?, paused: paths.next()? })
    }
}

/// Decides if the commit has to wait, and remembers that. Returns the mode and the risky places.
fn check(repo: &Repository, commit: &Commit, git: &Git) -> Option<(Mode, String)> {
    let settings = read(&repo.root.join(".own-your-code.json")).ok()?;
    let settings: Value = if settings.is_empty() {
        Value::Null
    } else {
        serde_json::from_str(settings.trim_start_matches('\u{feff}')).ok()?
    };
    let own_mode = Config::load().unwrap_or_default().mode;
    let mode = settings["mode"].as_str().and_then(Mode::from_name).unwrap_or(own_mode);
    if mode == Mode::Quiet {
        return None;
    }

    let risks = Risks::find(repo, commit, &Rules::new(&settings), git)?;
    if risks.hashes.is_empty() {
        return None;
    }
    if mode == Mode::Strict {
        let paused = Risks::load(&repo.paused).ok()?;
        if commit.is_answered && risks.hashes.iter().all(|hash| paused.hashes.contains(hash)) {
            return None;
        }
        // If nothing can be written there, `explained` cannot work, and nobody could ever commit.
        append(&repo.seen, "").ok()?;
        risks.save(&repo.paused).ok()?;
    } else {
        // If this fails, the commit goes through. Otherwise it would be paused forever.
        record_seen(&repo.seen, &risks.hashes).ok()?;
    }

    let mut lines: Vec<String> =
        risks.places.iter().map(|(place, label)| format!("- {place} {label}")).collect();
    if lines.len() > MAX_SHOWN {
        let more = lines.len() - MAX_SHOWN;
        lines.truncate(MAX_SHOWN);
        lines.push(format!("- and {more} more"));
    }
    Some((mode, lines.join("\n")))
}

/// Risky lines that nobody has seen yet.
#[derive(Default)]
struct Risks {
    /// One for every line.
    hashes: Vec<String>,
    /// One for every file and label, as ("jobs/load.py:12", "writes or deletes data").
    places: Vec<(String, String)>,
}

impl Risks {
    fn find(repo: &Repository, commit: &Commit, rules: &Rules, git: &Git) -> Option<Risks> {
        let risky = find_risky_lines(repo, commit, rules, git)?;
        let seen = read(&repo.seen).ok()?;
        let mut seen: HashSet<String> = seen.split_whitespace().map(String::from).collect();
        let mut risks = Risks::default();
        let mut listed = HashSet::new();
        for (line, label) in risky {
            let kind = if line.is_added { '+' } else { '-' };
            let hash = hash(format!("{kind}\0{}\0{}", line.path, line.text.trim()).as_bytes());
            if !seen.insert(hash.clone()) {
                continue;
            }
            risks.hashes.push(hash);
            if listed.insert((line.path.clone(), label.clone())) {
                risks.places.push((format!("{}:{}", line.path, line.number), label));
            }
        }
        Some(risks)
    }

    /// The first line of the file holds the hashes, every other line one place and its label.
    fn save(&self, path: &Path) -> Result<(), String> {
        let mut text = self.hashes.join(" ") + "\n";
        for (place, label) in &self.places {
            text += &format!("{place}\t{label}\n");
        }
        fs::write(path, text).map_err(|e| format!("Cannot write {}: {e}", short(path)))
    }

    fn load(path: &Path) -> Result<Risks, String> {
        let text = read(path)?;
        let (hashes, places) = text.split_once('\n').unwrap_or_default();
        let places = places.lines().filter_map(|line| line.split_once('\t'));
        Ok(Risks {
            hashes: hashes.split_whitespace().map(String::from).collect(),
            places: places.map(|(place, label)| (place.into(), label.into())).collect(),
        })
    }
}

/// Risky lines that this commit actually adds or removes (excluding lines that only moved or came
/// from the other branch of a merge).
fn find_risky_lines(
    repo: &Repository,
    commit: &Commit,
    rules: &Rules,
    git: &Git,
) -> Option<Vec<(Line, String)>> {
    // In a merge, the lines of the other branch are in the repository already.
    let merged = diff(&repo.root, "HEAD...MERGE_HEAD", &[], git).unwrap_or_default();
    let merged: HashSet<_> = merged.iter().map(|line| (&line.path, &line.text)).collect();
    let mut risky = Vec::new();
    let mut known = HashSet::new();
    // How many more times a line is added than removed. If that is 0, it has only moved, for
    // example with its file, or it has other line ends now.
    let mut balance: HashMap<String, i32> = HashMap::new();
    for line in changed_lines(repo, commit, git)? {
        let Some(label) = rules.risk_of(&line.path, &line.text) else { continue };
        let text = line.text.trim_end().to_string();
        // Include line.number so two identical risky lines in the same file are both counted.
        let is_new = known.insert((line.path.clone(), line.number, text.clone(), line.is_added));
        if is_new && !merged.contains(&(&line.path, &line.text)) {
            *balance.entry(text).or_default() += if line.is_added { 1 } else { -1 };
            risky.push((line, label.into_owned()));
        }
    }
    risky.retain(|(line, _)| {
        let net = balance[line.text.trim_end()];
        (net > 0 && line.is_added) || (net < 0 && !line.is_added)
    });
    Some(risky)
}

/// One line that the commit adds or removes.
struct Line {
    path: String,
    number: usize,
    text: String,
    is_added: bool,
}

/// Every line that the commit changes.
fn changed_lines(repo: &Repository, commit: &Commit, git: &Git) -> Option<Vec<Line>> {
    let folder = &commit.folder;
    let mut lines = Vec::new();
    let mut covered = HashSet::new();
    if commit.takes_tracked || !commit.added.is_empty() {
        // Without a path, git compares every file that it knows.
        let paths = if commit.takes_tracked { &[][..] } else { &commit.added[..] };
        // First the files as they are now, because these lines have the right numbers. A new
        // repository has no HEAD yet. If git still reports an error, `git add` will do that too.
        if let Some(head_lines) = diff(folder, "HEAD", paths, git) {
            for line in &head_lines {
                covered.insert(line.path.clone());
            }
            lines.extend(head_lines);
        } else if let Some(index_lines) = diff(folder, "-p", paths, git) {
            lines.extend(index_lines);
        }
        lines.extend(new_files(repo, commit, git).unwrap_or_default());
    }
    for line in diff(folder, "--cached", &[], git)? {
        if !covered.contains(&line.path) {
            lines.push(line);
        }
    }
    Some(lines)
}

/// The lines of files that git does not know yet and that `git add` is about to stage.
fn new_files(repo: &Repository, commit: &Commit, git: &Git) -> Option<Vec<Line>> {
    let mut lines = Vec::new();
    if commit.added.is_empty() {
        return Some(lines);
    }
    let question = "ls-files --others --exclude-standard --full-name -z --";
    let names = git.run(&commit.folder, question, &commit.added)?;
    for name in names.split('\0') {
        let file = repo.root.join(name);
        // Big files and files with zero bytes are data, not code. A link is only a path.
        if !fs::symlink_metadata(&file)
            .is_ok_and(|file| file.is_file() && file.len() < MAX_FILE_BYTES as u64)
        {
            continue;
        }
        let content = fs::read(&file).unwrap_or_default();
        if content.contains(&0) {
            continue;
        }
        for (index, text) in String::from_utf8_lossy(&content).lines().enumerate() {
            let (path, text) = (name.to_string(), text.to_string());
            lines.push(Line { path, number: index + 1, text, is_added: true });
        }
    }
    Some(lines)
}

/// The added and removed lines since "HEAD", or only what is staged with "--cached".
/// Streams git's output and skips huge files so a vendored bundle cannot blow past the timeout.
fn diff(folder: &Path, since: &str, paths: &[String], git: &Git) -> Option<Vec<Line>> {
    // Every one of these can be different in the user's own git settings.
    let options = "--unified=0 --no-color --no-ext-diff --no-textconv \
                   --inter-hunk-context=0 --src-prefix=a/ --dst-prefix=b/ --find-renames \
                   --no-relative --submodule=short --";
    let stdout = git.spawn(folder, &format!("diff {since} {options}"), paths)?;
    let mut reader = BufReader::new(stdout);
    let mut lines = Vec::new();
    let mut path = String::new();
    let mut old_number = 0;
    let mut new_number = 0;
    // Outside of a hunk, "--- a/x.sql" is a file name. Inside, it is the removed line "-- a/x.sql".
    let mut in_hunk = false;
    let mut skip_file = false;
    let mut file_bytes = 0usize;
    let mut total_bytes = 0usize;
    let mut raw = Vec::new();
    let mut stopped_early = false;

    loop {
        raw.clear();
        let size = match reader.read_until(b'\n', &mut raw) {
            Ok(0) => break,
            Ok(size) => size,
            Err(_) => {
                git.finish(true);
                return None;
            }
        };
        total_bytes += size;
        if total_bytes > MAX_DIFF_BYTES || git.is_timed_out() {
            stopped_early = true;
            break;
        }
        let text = String::from_utf8_lossy(&raw);
        let line = text.trim_end_matches(['\r', '\n']);

        if line.starts_with("diff --git ") {
            in_hunk = false;
            skip_file = false;
            file_bytes = 0;
            continue;
        }
        if skip_file {
            continue;
        }
        file_bytes += size;
        if file_bytes > MAX_FILE_BYTES {
            skip_file = true;
            continue;
        }

        if line.starts_with("@@") {
            // "@@ -3,2 +5,2 @@": old lines start at 3, new lines start at 5.
            let Some((old_part, new_part)) = line.split_once('+') else {
                git.finish(true);
                return None;
            };
            let Some((_, old_part)) = old_part.split_once('-') else {
                git.finish(true);
                return None;
            };
            let (Some(old), Some(new)) = (
                old_part.split([',', ' ']).next().and_then(|n| n.parse().ok()),
                new_part.split([',', ' ']).next().and_then(|n| n.parse().ok()),
            ) else {
                git.finish(true);
                return None;
            };
            old_number = old;
            new_number = new;
            in_hunk = true;
        } else if in_hunk && line.starts_with(['+', '-']) {
            let is_added = line.starts_with('+');
            let number = if is_added { new_number } else { old_number };
            lines.push(Line { path: path.clone(), number, text: line[1..].to_string(), is_added });
            if is_added {
                new_number += 1;
            } else {
                old_number += 1;
            }
        } else if line.starts_with("--- ") || line.starts_with("+++ ") {
            // Names with strange characters are in quotes, and after a space comes a tab. A deleted
            // file has /dev/null as its new name and keeps the old one here.
            let name = line[4..].trim_end_matches('\t').trim_matches('"');
            if let Some(name) = name.strip_prefix("a/").or(name.strip_prefix("b/")) {
                path = name.to_string();
            }
        }
    }
    drop(reader);
    if stopped_early {
        git.finish(true);
        return if git.is_timed_out() { None } else { Some(lines) };
    }
    if git.finish(false) { Some(lines) } else { None }
}

/// Strict mode: everything the last pause listed has been explained.
pub fn explained(dir: Option<&Path>) -> Result<(), String> {
    let Some((repo, paused)) = paused_here(dir)? else { return Ok(()) };
    mark_as_seen(&repo, &paused)?;
    say(&format!("Marked as explained: {}. The commit can go through now.", count(&paused)));
    Ok(())
}

/// Strict mode: commit it anyway, and write the reason into .understanding/debt.md.
pub fn skip(reason: &str, dir: Option<&Path>) -> Result<(), String> {
    // Every item is one line, and "|" separates its columns.
    let reason = reason.split_whitespace().collect::<Vec<_>>().join(" ").replace('|', "/");
    if reason.is_empty() {
        return Err(
            "Say why you commit it without explaining: own-your-code skip \"reason\"".into()
        );
    }
    let Some((repo, paused)) = paused_here(dir)? else { return Ok(()) };

    let today = Local::now().format("%Y-%m-%d");
    let mut items = String::new();
    for (place, label) in &paused.places {
        items += &format!(
            "- [ ] {today} | high | `{place}` | {label}, committed without explaining: {reason}\n"
        );
    }
    let written = add_debt(&repo, &items);
    mark_as_seen(&repo, &paused)?;
    // A list that cannot be written must not keep the commit paused.
    let written = match written {
        Ok(()) => format!("Wrote to {DEBT}: {}", count(&paused)),
        Err(problem) => format!("The reason is not written down. {problem}"),
    };
    say(&format!("{written}. The commit can go through now."));
    Ok(())
}

/// Dry-run of the risk rules and `.own-your-code.json` validation. Never mutates git state.
pub fn check_cli(paths: &[PathBuf], staged: bool, dir: Option<&Path>) -> Result<(), String> {
    let git = Git::plain();
    let start = dir.unwrap_or_else(|| Path::new("."));
    let repo = Repository::at(start, &git);
    let settings_root = repo.as_ref().map_or(start, |repo| repo.root.as_path());
    let settings_text = read(&settings_root.join(".own-your-code.json"))?;
    let warnings = validate_settings(&settings_text);
    for warning in &warnings {
        eprintln!("Warning: {warning}");
    }
    let settings: Value = if settings_text.is_empty() {
        Value::Null
    } else {
        serde_json::from_str(settings_text.trim_start_matches('\u{feff}')).unwrap_or(Value::Null)
    };
    let rules = Rules::new(&settings);

    let mut findings = Vec::new();
    if !paths.is_empty() {
        for path in paths {
            let full = if path.is_absolute() { path.clone() } else { start.join(path) };
            let content =
                fs::read(&full).map_err(|e| format!("Cannot read {}: {e}", short(&full)))?;
            if content.contains(&0) {
                continue;
            }
            let display = full
                .strip_prefix(settings_root)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");
            for (index, text) in String::from_utf8_lossy(&content).lines().enumerate() {
                if let Some(label) = rules.risk_of(&display, text) {
                    findings.push((format!("{display}:{}", index + 1), label.into_owned()));
                }
            }
        }
    } else {
        let repo = repo.ok_or("Not inside a Git repository. Pass files to check them directly.")?;
        let commit = if staged {
            Commit {
                folder: repo.root.clone(),
                added: Vec::new(),
                takes_tracked: false,
                is_answered: false,
            }
        } else {
            Commit {
                folder: repo.root.clone(),
                added: vec![":/".to_string()],
                takes_tracked: true,
                is_answered: false,
            }
        };
        let risky = find_risky_lines(&repo, &commit, &rules, &git)
            .ok_or("Cannot inspect changes in this Git repository.")?;
        for (line, label) in risky {
            let prefix = if line.is_added { "+" } else { "-" };
            findings.push((format!("{prefix} {}:{}", line.path, line.number), label));
        }
    }

    if findings.is_empty() {
        say("No high-risk changes found.");
    } else {
        for (place, label) in &findings {
            say(&format!("{place}  {label}"));
        }
    }
    if !warnings.is_empty() {
        return Err("Fix the warnings in .own-your-code.json above.".into());
    }
    Ok(())
}

/// Lists open items in `.understanding/debt.md`, high risk first then oldest first, with a 30-day
/// summary.
pub fn debt(dir: Option<&Path>) -> Result<(), String> {
    let git = Git::plain();
    let start = dir.unwrap_or_else(|| Path::new("."));
    let root = Repository::at(start, &git).map_or_else(|| start.to_path_buf(), |repo| repo.root);
    let text = read(&root.join(DEBT))?;
    if text.trim().is_empty() {
        say("No open understanding debt.");
        return Ok(());
    }
    let parsed = parse_debt(&text);
    if parsed.open.is_empty() {
        say("No open understanding debt.");
    } else {
        for item in &parsed.open {
            say(&item.raw);
        }
    }
    let opened = parsed.opened_30d;
    let paid = parsed.paid_30d;
    say(&format!("\nLast 30 days: {opened} opened, {paid} paid."));
    if opened > paid {
        say("More debt was opened than paid in the last 30 days.");
    }
    Ok(())
}

/// Count of (open items, high-risk open items) in `.understanding/debt.md`, if any are open.
pub fn open_debt_summary(repo_root: &Path) -> Option<(usize, usize)> {
    let text = read(&repo_root.join(DEBT)).ok()?;
    if text.trim().is_empty() {
        return None;
    }
    let parsed = parse_debt(&text);
    if parsed.open.is_empty() {
        return None;
    }
    let high = parsed.open.iter().filter(|item| item.risk_rank == 0).count();
    Some((parsed.open.len(), high))
}

struct DebtItem {
    risk_rank: u8,
    date: String,
    raw: String,
}

struct ParsedDebt {
    open: Vec<DebtItem>,
    opened_30d: usize,
    paid_30d: usize,
}

fn parse_debt(text: &str) -> ParsedDebt {
    let today = Local::now().date_naive();
    let cutoff = today.checked_sub_days(Days::new(30)).unwrap_or(today);
    let mut open = Vec::new();
    let mut opened_30d = 0;
    let mut paid_30d = 0;

    for line in text.lines() {
        let trimmed = line.trim();
        let (is_open, rest) = if let Some(rest) = trimmed.strip_prefix("- [ ] ") {
            (true, rest)
        } else if let Some(rest) = trimmed.strip_prefix("- [x] ").or(trimmed.strip_prefix("- [X] "))
        {
            (false, rest)
        } else {
            continue;
        };
        let parts: Vec<&str> = rest.split('|').map(str::trim).collect();
        let date_str = parts.first().copied().unwrap_or_default();
        if NaiveDate::parse_from_str(date_str, "%Y-%m-%d").is_ok_and(|date| date >= cutoff) {
            opened_30d += 1;
        }
        if is_open {
            let risk = parts.get(1).copied().unwrap_or_default().to_ascii_lowercase();
            let risk_rank = match risk.as_str() {
                "high" => 0,
                "medium" => 1,
                _ => 2,
            };
            open.push(DebtItem { risk_rank, date: date_str.to_string(), raw: trimmed.to_string() });
        } else if let Some(paid_date) = extract_paid_date(trimmed)
            && paid_date >= cutoff
        {
            paid_30d += 1;
        }
    }
    open.sort_by(|a, b| a.risk_rank.cmp(&b.risk_rank).then_with(|| a.date.cmp(&b.date)));
    ParsedDebt { open, opened_30d, paid_30d }
}

fn extract_paid_date(line: &str) -> Option<NaiveDate> {
    let (_, after) = line.rsplit_once("(paid ")?;
    let date = after.split(')').next()?.trim();
    NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()
}

/// What is paused in the target folder. If nothing is, this says so and returns None.
fn paused_here(dir: Option<&Path>) -> Result<Option<(Repository, Risks)>, String> {
    let git = Git::plain();
    let folder = dir.unwrap_or_else(|| Path::new("."));
    if let Some(repo) = Repository::at(folder, &git) {
        let paused = Risks::load(&repo.paused)?;
        if !paused.places.is_empty() {
            return Ok(Some((repo, paused)));
        }
    }
    say("Nothing is paused in this repository.");
    Ok(None)
}

fn mark_as_seen(repo: &Repository, paused: &Risks) -> Result<(), String> {
    record_seen(&repo.seen, &paused.hashes)?;
    // If this fails, the next `explained` does the same again, and that does no harm.
    let _ = fs::remove_file(&repo.paused);
    Ok(())
}

/// Records seen hashes and prunes the file when it grows large so `.git/own-your-code-seen` stays
/// bounded.
fn record_seen(path: &Path, hashes: &[String]) -> Result<(), String> {
    if hashes.is_empty() {
        return Ok(());
    }
    let old = read(path)?;
    let existing: Vec<&str> = old.split_whitespace().collect();
    if existing.len() + hashes.len() > MAX_SEEN_LINES {
        let keep_from = existing.len().saturating_sub(KEEP_SEEN_LINES);
        let mut lines: Vec<&str> = existing[keep_from..].to_vec();
        lines.extend(hashes.iter().map(String::as_str));
        let text = lines.join("\n") + "\n";
        return files::write(path, text.as_bytes());
    }
    append(path, &(hashes.join("\n") + "\n"))
}

/// Adds items to the list of the understanding-debt skill. It is private, so git must not see it.
fn add_debt(repo: &Repository, items: &str) -> Result<(), String> {
    let git = Git::plain();
    let exclude = git
        .run(&repo.root, "rev-parse --git-path info/exclude", &[])
        .ok_or("Cannot ask git where info/exclude is")?;
    let exclude = repo.root.join(exclude.trim());
    if !read(&exclude)?.lines().any(|line| line.trim() == ".understanding/") {
        append(&exclude, ".understanding/\n")?;
    }
    let file = repo.root.join(DEBT);
    let heading = if read(&file)?.is_empty() { "# Understanding debt\n\n" } else { "" };
    append(&file, &format!("{heading}{items}"))
}

fn count(paused: &Risks) -> String {
    match paused.places.len() {
        1 => "1 place".to_string(),
        number => format!("{number} places"),
    }
}

/// The content of a file that may not exist yet.
fn read(path: &Path) -> Result<String, String> {
    match fs::read(path) {
        Ok(content) => Ok(String::from_utf8_lossy(&content).into_owned()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("Cannot read {}: {e}", short(path))),
    }
}

/// Adds lines to the end of a file. Creates it, and the folder it is in, if needed.
fn append(path: &Path, lines: &str) -> Result<(), String> {
    let old = read(path)?;
    let gap = if old.is_empty() || old.ends_with('\n') { "" } else { "\n" };
    let problem = |e: io::Error| format!("Cannot write {}: {e}", short(path));
    fs::create_dir_all(path.parent().unwrap_or(path)).map_err(problem)?;
    let mut file = OpenOptions::new().append(true).create(true).open(path).map_err(problem)?;
    file.write_all(format!("{gap}{lines}").as_bytes()).map_err(problem)
}
