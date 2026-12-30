//! The reminder: called before every shell command of an agent, or by git before a commit.
//! Whatever goes wrong here, the commit or push goes through.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::rc::Rc;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use std::{env, iter, panic, thread};

use chrono::{Days, Local, NaiveDate};
use serde_json::{Value, json};

use crate::command::{Commit, path_from};
use crate::config::{Config, Mode, program, short};
use crate::docstring::{docstring_lines, is_python};
use crate::files::{self, hash};
use crate::github;
use crate::packages::{is_list, new_packages, packages};
use crate::risk::{
    ADDS_PACKAGE, Rules, SETTINGS, TestLine, WEAKENS_TEST, question_about, rank, validate_settings,
};
use crate::say;

const MAX_SHOWN: usize = 6;
const MAX_FILE_BYTES: usize = 500_000;
const MAX_DIFF_BYTES: usize = 8 * 1024 * 1024;
const MAX_SEEN_LINES: usize = 2000;
const KEEP_SEEN_LINES: usize = 1000;
/// How long to look for docstrings, and how much of the time of the hook to leave after that.
const DOCSTRING_TIME: Duration = Duration::from_secs(2);
const TIME_TO_FINISH: Duration = Duration::from_secs(1);
const DEBT: &str = ".understanding/debt.md";
/// How to call this program. Only this form works in sh, Git Bash and PowerShell, also when the
/// home folder is "C:\Users\Jan Kowalski".
const PROGRAM: &str = "~/.own-your-code/bin/own-your-code";
/// In cmd.exe on Windows (used by Kiro), `~` does not expand.
const CMD_PROGRAM: &str = r"%USERPROFILE%\.own-your-code\bin\own-your-code.exe";

/// A commit or a push that has to wait.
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
    if !command.contains("commit") && !command.contains("push") {
        return None;
    }
    let folder = folder_from(payload);
    let commit = Commit::read(&command, &folder.join(own_folder_from(payload)))?;
    let repo = Repository::at(&commit.folder, git)?;
    let (mode, risks) = check(&repo, &commit, git)?;

    let step = if commit.pushed.is_empty() { "commit" } else { "push" };
    let (reason, task) = if mode == Mode::Strict {
        // From another folder, pass -C so the command works in sh, PowerShell and cmd.exe alike.
        let is_there = Repository::at(&folder, git).is_some_and(|other| other.root == repo.root);
        let program = program_for(payload);
        let at = if is_there { String::new() } else { format!(" -C {}", quote_path(&repo.root)) };
        (
            format!(
                "this {step} stays paused, because it contains high-risk code that nobody has \
                 explained yet"
            ),
            format!(
                "Running it again does not help. Stop and ask the user: go through it with the \
                 explain-back skill (\"quick\" if they are short on time), or {step} without \
                 explaining it, and why? Do not decide for them.\n\
                 When they have explained these parts, now or earlier in this conversation, run:\n\
                 {program}{at} explained\n\
                 When they want to {step} without explaining, run this with their reason:\n\
                 {program}{at} skip \"their reason\"\n\
                 Then {step} again. Use these commands only after the user has answered, never on \
                 your own initiative. If nobody is there to answer, leave the {step} undone and \
                 list these places in your summary."
            ),
        )
    } else {
        (
            format!("paused this {step} once, because it contains high-risk code"),
            format!(
                "If the user already explained these parts in this conversation, run the same \
                 command again. Otherwise stop and ask them: go through it with the explain-back \
                 skill (\"quick\" if they are short on time), or {step} as is? Do not decide for \
                 them. If they choose to {step}, run the same command again; it will go through. \
                 If nobody is there to answer, run it again and list these places in your summary."
            ),
        )
    };
    let reason = format!("own-your-code: {reason}:\n{}", list(&risks.places));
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
    let commit = Commit { folder: repo.root.clone(), ..Commit::default() };
    let (mode, risks) = check(&repo, &commit, git)?;

    let task = if mode == Mode::Strict {
        let program = match env::current_exe() {
            // The pre-commit framework has its own copy of this program, maybe the only one.
            Ok(running) if !program().exists() => short(&running).replace('\\', "/"),
            _ => PROGRAM.to_string(),
        };
        format!(
            "Then run one of these, and commit again:\n\
             {program} explained\n\
             {program} skip \"why you commit it without explaining\""
        )
    } else {
        "To commit as is, run the same command again.".to_string()
    };
    let places = list(&risks.places);
    let reason = format!("own-your-code: this commit contains high-risk code:\n{places}");
    let questions = questions(risks.places.iter().map(|(_, label)| label.as_str()));
    let message = format!(
        "{reason}\nAsk yourself:\n{questions}\n\
         If you have no answer, run the explain-back skill in your agent.\n{task}"
    );
    Some(Pause { message, reason })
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
pub struct Git {
    child: Arc<Mutex<Option<Child>>>,
    deadline: Option<Instant>,
}

impl Git {
    pub fn plain() -> Git {
        Git { child: Arc::new(Mutex::new(None)), deadline: None }
    }

    fn is_timed_out(&self) -> bool {
        self.deadline.is_some_and(|deadline| Instant::now() >= deadline)
    }

    fn spawn(&self, folder: &Path, arguments: &str, paths: &[String]) -> Option<ChildStdout> {
        Some(self.start(folder, arguments, paths, Stdio::null())?.1)
    }

    /// The first item is None unless `stdin` is a pipe.
    fn start(
        &self,
        folder: &Path,
        arguments: &str,
        paths: &[String],
        stdin: Stdio,
    ) -> Option<(Option<ChildStdin>, ChildStdout)> {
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
            .stdin(stdin)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take()?;
        if let Ok(mut slot) = self.child.lock() {
            *slot = Some(child);
        }
        Some((stdin, stdout))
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
    /// The risky lines that were reported (remind) or explained (strict). All worktrees share it,
    /// because what is committed in one of them can be pushed from another.
    seen: PathBuf,
    /// What the last pause in strict mode was about.
    paused: PathBuf,
}

impl Repository {
    /// None if there is no repository in this folder, or no git.
    fn at(folder: &Path, git: &Git) -> Option<Repository> {
        let question = "rev-parse --show-toplevel --git-common-dir --git-path own-your-code-paused";
        let answer = git.run(folder, question, &[])?;
        let mut paths = answer.lines().map(|path| folder.join(path));
        let (root, shared) = (paths.next()?, paths.next()?);
        Some(Repository { root, seen: shared.join("own-your-code-seen"), paused: paths.next()? })
    }
}

/// The settings of a project, as they are in a commit like "HEAD". Null if there are none, and None
/// if they are broken. What is only on the disk does not count: an agent could write "quiet" there
/// and then commit anything.
pub fn committed_settings(root: &Path, commit: &str, git: &Git) -> Option<Value> {
    let text = git.run(root, &format!("show {commit}:{SETTINGS}"), &[]).unwrap_or_default();
    if text.trim().is_empty() {
        return Some(Value::Null);
    }
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

/// Decides if the commit or push has to wait, and remembers that. Returns the mode and the risky
/// places.
fn check(repo: &Repository, commit: &Commit, git: &Git) -> Option<(Mode, Risks)> {
    let mut seen: HashSet<_> =
        read(&repo.seen).ok()?.split_whitespace().map(String::from).collect();
    let pushes = Push::read(repo, commit, git);
    // A merged branch can bring its own settings. Until somebody has seen them, those of the server
    // count.
    let new_settings = pushes.iter().find(|push| push.has_new_settings(&seen));
    let version = new_settings.map_or("HEAD", |push| &push.base);
    let settings = committed_settings(&repo.root, version, git)?;
    let own_mode = Config::load().unwrap_or_default().mode;
    let mode = settings["mode"].as_str().and_then(Mode::from_name).unwrap_or(own_mode);
    if mode == Mode::Quiet {
        return None;
    }

    let rules = Rules::new(&settings);
    let mut risky = Vec::new();
    if !commit.is_push_only {
        risky = risky_lines_of(repo, commit, &rules, git)?;
    }
    for push in pushes {
        let mut lines = find_risky_lines(push.lines, &push.merged, repo, &rules, git);
        // After more commits, the line of a weaker test has another number. So here its text counts.
        lines.retain(|(line, label)| label != WEAKENS_TEST || !seen.contains(&line.hash()));
        risky.extend(lines);
    }
    let risks = Risks::new(risky, &mut seen);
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
    Some((mode, risks))
}

/// The places and their labels, for a message.
fn list(places: &[(String, String)]) -> String {
    let mut lines: Vec<String> =
        places.iter().map(|(place, label)| format!("- {place} {label}")).collect();
    if lines.len() > MAX_SHOWN {
        let more = lines.len() - MAX_SHOWN;
        lines.truncate(MAX_SHOWN);
        lines.push(format!("- and {more} more"));
    }
    lines.join("\n")
}

/// One question for each label, no matter how many places have it.
pub fn questions<'a>(labels: impl Iterator<Item = &'a str>) -> String {
    let mut asked = HashSet::new();
    let lines = labels
        .filter(|label| asked.insert(*label))
        .map(|label| format!("- {label}: {}", question_about(label)));
    lines.collect::<Vec<_>>().join("\n")
}

/// Risky lines that nobody has seen yet.
#[derive(Default)]
struct Risks {
    /// What makes the lines seen.
    hashes: Vec<String>,
    /// One for every file and label, as ("jobs/load.py:12", "writes or deletes data").
    places: Vec<(String, String)>,
}

impl Risks {
    fn new(risky: Vec<(Line, String)>, seen: &mut HashSet<String>) -> Risks {
        let mut risks = Risks::default();
        let mut listed = HashSet::new();
        for (line, label) in risky {
            let mut hashes = vec![line.hash()];
            let mut file = line.path.as_str();
            if label == WEAKENS_TEST {
                // The next "@pytest.mark.skip" in this file turns off another test. Only the number
                // shows that.
                hashes.insert(0, hash(format!("{} {}", line.number, hashes[0]).as_bytes()));
                file = ""; // one place for all of them
            }
            if !seen.insert(hashes[0].clone()) {
                continue;
            }
            risks.hashes.extend(hashes);
            if listed.insert((file.to_string(), label.clone())) {
                risks.places.push((format!("{}:{}", line.path, line.number), label));
            }
        }
        risks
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

/// The risky lines of a commit, and why they are risky.
fn risky_lines_of(
    repo: &Repository,
    commit: &Commit,
    rules: &Rules,
    git: &Git,
) -> Option<Vec<(Line, String)>> {
    // In a merge, the lines of the other branch are in the repository already.
    let merged = diff(&repo.root, "HEAD...MERGE_HEAD", &[], git).unwrap_or_default();
    Some(find_risky_lines(changed_lines(repo, commit, git)?, &merged, repo, rules, git))
}

/// The same for everything that HEAD has and `base` has not, like in a pull request.
fn risky_lines_since(base: &str, repo: &Repository, git: &Git) -> Option<Vec<(Line, String)>> {
    // What came after that in `base` is not ours.
    let fork = fork_of(base, "HEAD", repo, git)?;
    // Not with the settings of HEAD. Otherwise a pull request could switch off its own check.
    let rules = Rules::new(&committed_settings(&repo.root, base, git).unwrap_or_default());
    let lines = diff(&repo.root, &format!("{fork} HEAD"), &[], git)?;
    Some(find_risky_lines(lines, &[], repo, &rules, git))
}

/// What a push is about to send.
struct Push {
    /// The branch on the server, for example "origin/main".
    base: String,
    /// Everything that changes in it.
    lines: Vec<Line>,
    /// What the main branch has got since then. After a merge, that is in `lines` too.
    merged: Vec<Line>,
}

impl Push {
    /// One for each branch that this command pushes, or merges into it first.
    fn read(repo: &Repository, commit: &Commit, git: &Git) -> Vec<Push> {
        let mut pushes = Vec::new();
        for branch in &commit.pushed {
            // `git checkout -b new && git push origin new`: it will start where we are now.
            let is_known = commit_named(branch, repo, git).is_some();
            let branch = if is_known { branch } else { "HEAD" };
            // The server does not have a new branch yet, so that one is compared with the main branch.
            let (push, upstream) = (format!("{branch}@{{push}}"), format!("{branch}@{{upstream}}"));
            let bases = [&push, &upstream, "origin/HEAD", "origin/main", "origin/master"];
            let base = bases.iter().find(|base| fork_of(base, branch, repo, git).is_some());
            let Some(base) = base else { continue };
            for tip in iter::once(branch).chain(commit.merged.iter().map(String::as_str)) {
                pushes.extend(Push::between(base, tip, repo, git));
            }
        }
        pushes
    }

    fn between(base: &str, tip: &str, repo: &Repository, git: &Git) -> Option<Push> {
        let start = fork_of(base, tip, repo, git)?;
        let tip = commit_named(tip, repo, git)?;
        let lines = diff(&repo.root, &format!("{start} {tip}"), &[], git)?;
        // "develop" and others can be the main branch too, and a fork has two servers.
        let names = "refs/remotes/*/HEAD refs/remotes/*/main refs/remotes/*/master \
                     refs/remotes/*/develop";
        let question = format!("for-each-ref --format=%(objectname) {names}");
        let mains = git.run(&repo.root, &question, &[])?;
        let mut merged = Vec::new();
        for main in mains.lines().collect::<HashSet<_>>() {
            let fork = fork_of(&start, main, repo, git);
            if let Some(fork) = fork.filter(|fork| fork != main) {
                merged.extend(diff(&repo.root, &format!("{fork} {main}"), &[], git)?);
            }
        }
        Some(Push { base: base.to_string(), lines, merged })
    }

    /// Does it change the settings of the project, and nobody has seen that yet?
    fn has_new_settings(&self, seen: &HashSet<String>) -> bool {
        let is_merged = |line: &Line| {
            self.merged.iter().any(|old| (&old.path, &old.text) == (&line.path, &line.text))
        };
        let mut settings = self.lines.iter().filter(|line| line.path == SETTINGS);
        settings.any(|line| {
            !line.text.trim().is_empty() && !seen.contains(&line.hash()) && !is_merged(line)
        })
    }
}

/// The hash of the commit with this name, like "main". None if there is none.
fn commit_named(name: &str, repo: &Repository, git: &Git) -> Option<String> {
    let answer = git.run(&repo.root, "rev-parse --verify --quiet", &[name.to_string()])?;
    Some(answer.trim().to_string())
}

/// The commit where two branches parted.
fn fork_of(one: &str, other: &str, repo: &Repository, git: &Git) -> Option<String> {
    let answer = git.run(&repo.root, "merge-base", &[one.to_string(), other.to_string()])?;
    Some(answer.trim().to_string())
}

/// Which of these changed lines are risky, and why. Leaves out what has only moved, and what is in
/// `merged`, because that is not new.
fn find_risky_lines(
    lines: Vec<Line>,
    merged: &[Line],
    repo: &Repository,
    rules: &Rules,
    git: &Git,
) -> Vec<(Line, String)> {
    let merged: HashSet<_> =
        merged.iter().map(|line| (line.path.as_str(), line.text.trim_end())).collect();
    let mut found = Vec::new();
    let mut known = HashSet::new();
    let weaker = weaker_tests(&lines, rules, &merged);
    let (added, packages) = compare_packages(&lines, rules, &merged, repo, git);
    let mut lines = lines.into_iter().peekable();
    while let Some(mut line) = lines.next() {
        // The name of a package says nothing: a new version of passport-oauth2 handles no access.
        let is_package = line.source().is_some_and(|file| packages.contains(&(file, line.number)));
        if is_package && !rules.is_wanted(&line.path, &line.text) {
            continue;
        }
        let mut label = rules.risk_of(&line.path, &line.text);
        if let (None, Some(next)) = (&label, lines.peek())
            && line.is_followed_by(next)
        {
            // From here on both lines count. Otherwise the next "UPDATE users" would look the same.
            line.text = format!("{}\n{}", line.text.trim_end(), next.text);
            label = rules.risk_of_two(&line.path, &line.text);
        }
        let Some(label) = label else { continue };
        let text = line.text.trim_end().to_string();
        // Include line.number so two identical risky lines in the same file are both counted.
        let is_new = known.insert((line.path.clone(), line.number, text, line.is_added));
        let is_merged = |text: &str| merged.contains(&(&line.path, text.trim_end()));
        if is_new && !line.text.split('\n').all(is_merged) {
            found.push((line, label.into_owned()));
        }
    }
    let mut risky = without_docstrings(found, repo, rules, git);
    // How many more times a line is added than removed. If that is 0, it has only moved, for
    // example with its file, or it has other line ends now. In the settings, a line that moves
    // changes something: "pay/*" can go from "high" to "ignore".
    let mut balance: HashMap<String, i32> = HashMap::new();
    for (line, _) in &risky {
        let text = line.text.trim_end().to_string();
        *balance.entry(text).or_default() += if line.is_added { 1 } else { -1 };
    }
    risky.retain(|(line, _)| {
        let net = balance[line.text.trim_end()];
        line.path == SETTINGS || (net > 0 && line.is_added) || (net < 0 && !line.is_added)
    });
    if !rules.is_off(WEAKENS_TEST) {
        risky.extend(weaker.into_iter().map(|line| (line, WEAKENS_TEST.to_string())));
    }
    if !rules.is_off(ADDS_PACKAGE) {
        risky.extend(added.into_iter().map(|line| (line, ADDS_PACKAGE.to_string())));
    }
    risky
}

/// Finds out if these changes turn more tests off than on, or remove more checks than they add. One
/// line alone cannot tell, because a test may also move to another file. Returns the lines that do it.
fn weaker_tests(lines: &[Line], rules: &Rules, merged: &HashSet<(&str, &str)>) -> Vec<Line> {
    let mut turned_off = Vec::new();
    let mut checks = Vec::new();
    for block in lines.chunk_by(|line, next| line.is_followed_by(next)) {
        if !rules.is_test(&block[0].path) {
            continue;
        }
        let mut turned_off_here = Vec::new();
        let checks_before = checks.len();
        for line in block {
            if merged.contains(&(line.path.as_str(), line.text.trim_end())) {
                continue;
            }
            match rules.test_line(&line.text) {
                Some(TestLine::TurnsOff) => turned_off_here.push(line),
                Some(TestLine::Checks) => checks.push(line),
                None => {}
            }
        }
        // With its checks in the same block, a skipped test is new, deleted or has moved.
        if checks.len() == checks_before {
            turned_off.extend(turned_off_here);
        }
    }
    // How many more of these lines are added than removed.
    let balance = |lines: &[&Line]| -> i32 {
        lines.iter().map(|line| if line.is_added { 1 } else { -1 }).sum()
    };
    if balance(&turned_off) > 0 {
        turned_off.into_iter().filter(|line| line.is_added).cloned().collect()
    } else if balance(&checks) < 0 {
        checks.into_iter().filter(|line| !line.is_added).cloned().collect()
    } else {
        Vec::new()
    }
}

/// Finds the packages that this commit adds to its lists, and every line that has a package on it,
/// also the old ones. The changed lines alone do not show in which part of a list they are, so this
/// needs the whole files.
fn compare_packages(
    lines: &[Line],
    rules: &Rules,
    merged: &HashSet<(&str, &str)>,
    repo: &Repository,
    git: &Git,
) -> (Vec<Line>, HashSet<(Rc<Source>, usize)>) {
    let files = lines.chunk_by(|line, next| line.path == next.path).map(|lines| &lines[0]);
    let lists: Vec<&Line> =
        files.filter(|line| is_list(&line.path) && !rules.ignores(&line.path)).collect();
    let sources = lists.iter().flat_map(|line| [&line.file.old, &line.file.new]);
    let contents = read_sources(&sources.flatten().cloned().collect(), repo, git);

    let read = |source: &Option<Rc<Source>>| match source {
        Some(source) => contents.get(source).map(|content| String::from_utf8_lossy(content)),
        None => Some("".into()),
    };
    // A list can also move to another file, so a package is new only if no list had it before.
    let mut known = Vec::new();
    let mut listed = Vec::new();
    let mut on_lines = HashSet::new();
    for list in lists {
        // If one of them cannot be read in time, nobody can tell what is new.
        let (Some(old), Some(new)) = (read(&list.file.old), read(&list.file.new)) else { continue };
        let (before, after) = (packages(&list.path, &old), packages(&list.path, &new));
        for (source, packages) in [(&list.file.old, &before), (&list.file.new, &after)] {
            let Some(source) = source else { continue };
            on_lines.extend(packages.iter().map(|package| (source.clone(), package.line)));
        }
        known.extend(before);
        listed.push((list, new, after));
    }
    let mut added = Vec::new();
    for (list, content, packages) in &listed {
        for package in new_packages(&known, packages) {
            let text = content.lines().nth(package.line - 1).unwrap_or_default();
            if !merged.contains(&(list.path.as_str(), text.trim_end())) {
                added.push(Line {
                    path: list.path.clone(),
                    number: package.line,
                    new_number: package.line,
                    // Without the version, because that can still change after it was explained.
                    text: package.name.clone(),
                    is_added: true,
                    file: list.file.clone(),
                });
            }
        }
    }
    (added, on_lines)
}

/// Leaves out the lines inside of Python docstrings. The diff shows only the changed lines, so this
/// needs the whole files. A line stays if its file cannot be read in time.
fn without_docstrings(
    mut risky: Vec<(Line, String)>,
    repo: &Repository,
    rules: &Rules,
    git: &Git,
) -> Vec<(Line, String)> {
    let can_skip = |line: &Line| {
        line.source().is_some_and(|source| is_python(&source.path)) && !rules.is_high(&line.path)
    };
    let sources: HashSet<Rc<Source>> = risky
        .iter()
        .filter(|(line, _)| can_skip(line))
        .filter_map(|(line, _)| line.source())
        .collect();
    if sources.is_empty() {
        return risky;
    }
    let contents = read_sources(&sources, repo, git);
    let docstrings: HashMap<_, _> =
        contents.iter().map(|(source, content)| (source, docstring_lines(content))).collect();
    risky.retain(|(line, _)| {
        let source = line.source().filter(|_| can_skip(line));
        let lines = source.and_then(|source| docstrings.get(&source));
        // The text can differ if the file has changed since, or if git converts it.
        let text = line.text.lines().next().unwrap_or_default();
        lines.and_then(|lines| lines.get(&line.number)) != Some(&text.trim_end())
    });
    risky
}

/// The content of these files. Those that are missing, big or too late are left out.
fn read_sources(
    sources: &HashSet<Rc<Source>>,
    repo: &Repository,
    git: &Git,
) -> HashMap<Rc<Source>, Vec<u8>> {
    // After the deadline of the hook, the commit would go through without any warning.
    let limit = git.deadline.map(|deadline| {
        let latest = deadline.checked_sub(TIME_TO_FINISH).unwrap_or(deadline);
        latest.min(Instant::now() + DOCSTRING_TIME)
    });
    let is_late = || limit.is_some_and(|limit| Instant::now() >= limit);
    let mut contents = HashMap::new();
    let (on_disk, in_git): (Vec<_>, Vec<_>) =
        sources.iter().partition(|source| source.version.is_none());

    for source in on_disk {
        if is_late() {
            return contents;
        }
        if let Some(content) = read_code(&repo.root.join(&source.path)) {
            contents.insert(source.clone(), content);
        }
    }
    if in_git.is_empty() || is_late() {
        return contents;
    }

    // One git for all files, because starting it is slow on Windows.
    let Some((Some(mut stdin), stdout)) =
        git.start(&repo.root, "cat-file --batch", &[], Stdio::piped())
    else {
        return contents;
    };
    let mut reader = BufReader::new(stdout);
    for source in in_git {
        if is_late() {
            break;
        }
        let version = source.version.as_deref().unwrap_or_default();
        // After an error, nobody knows where the next answer starts.
        match ask_for_file(&mut stdin, &mut reader, &format!("{version}:{}", source.path)) {
            Ok(Some(content)) => _ = contents.insert(source.clone(), content),
            Ok(None) => {}
            Err(_) => break,
        }
    }
    drop((stdin, reader));
    git.finish(true);
    contents
}

/// Asks `git cat-file --batch` for one file. None if git does not have it, or if it is big.
fn ask_for_file(
    stdin: &mut ChildStdin,
    reader: &mut BufReader<ChildStdout>,
    name: &str,
) -> io::Result<Option<Vec<u8>>> {
    stdin.write_all(format!("{name}\n").as_bytes())?;
    // "<hash> blob <size>", the content and an empty line. Or "<name> missing".
    let mut header = Vec::new();
    reader.read_until(b'\n', &mut header)?;
    let header = String::from_utf8_lossy(&header);
    let header = header.trim_end();
    if header.ends_with(" missing") {
        return Ok(None);
    }
    let size = header.split_once(" blob ").and_then(|(_, size)| size.parse::<u64>().ok());
    let size = size.ok_or(ErrorKind::InvalidData)?;
    let mut answer = reader.take(size + 1);
    if size >= MAX_FILE_BYTES as u64 {
        io::copy(&mut answer, &mut io::sink())?;
        return Ok(None);
    }
    let mut content = Vec::new();
    answer.read_to_end(&mut content)?;
    if content.pop() != Some(b'\n') || content.len() as u64 != size {
        return Err(ErrorKind::UnexpectedEof.into());
    }
    Ok(Some(content))
}

/// The content of a file on the disk. None for big files and files with zero bytes, because they
/// are data, not code, and for links, because they are only a path.
fn read_code(file: &Path) -> Option<Vec<u8>> {
    let about = fs::symlink_metadata(file).ok()?;
    if !about.is_file() || about.len() >= MAX_FILE_BYTES as u64 {
        return None;
    }
    fs::read(file).ok().filter(|content| !content.contains(&0))
}

/// Where the whole file of a line is.
#[derive(PartialEq, Eq, Hash)]
struct Source {
    /// How git calls this version: "HEAD", another commit, or ":0" for what is staged. None is the
    /// file on the disk.
    version: Option<String>,
    /// For a removed line of a renamed file, this is the old name.
    path: String,
}

/// One line that the commit adds or removes.
#[derive(Clone)]
struct Line {
    path: String,
    number: usize,
    /// In the new version of the file. For a removed line, that is the line before it.
    new_number: usize,
    /// If the line is risky only together with the next one, both of them.
    text: String,
    is_added: bool,
    file: Rc<Versions>,
}

/// Both versions of a changed file. A new file has no old one, and a deleted file has no new one.
struct Versions {
    old: Option<Rc<Source>>,
    new: Option<Rc<Source>>,
}

impl Line {
    /// What the list of seen lines has for this one.
    fn hash(&self) -> String {
        let kind = if self.is_added { '+' } else { '-' };
        hash(format!("{kind}\0{}\0{}", self.path, self.text.trim()).as_bytes())
    }

    /// The version of the file that has this line.
    fn source(&self) -> Option<Rc<Source>> {
        if self.is_added { self.file.new.clone() } else { self.file.old.clone() }
    }

    fn is_followed_by(&self, next: &Line) -> bool {
        (&self.path, self.is_added, self.number + 1) == (&next.path, next.is_added, next.number)
    }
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
        let Some(content) = read_code(&repo.root.join(name)) else { continue };
        let source = Source { version: None, path: name.to_string() };
        let file = Rc::new(Versions { old: None, new: Some(Rc::new(source)) });
        for (index, text) in String::from_utf8_lossy(&content).lines().enumerate() {
            let (path, text) = (name.to_string(), text.to_string());
            let (number, file) = (index + 1, file.clone());
            lines.push(Line { path, number, new_number: number, text, is_added: true, file });
        }
    }
    Some(lines)
}

/// How git has to write changes, so that we can read them. Every one of these can be different in the
/// user's own settings.
const DIFF_OPTIONS: &str = "--unified=0 --no-color --no-ext-diff --no-textconv \
                            --inter-hunk-context=0 --src-prefix=a/ --dst-prefix=b/ --find-renames \
                            --no-relative --submodule=short --";

/// The added and removed lines since "HEAD", only what is staged with "--cached", or what happened
/// between two commits with "old new".
fn diff(folder: &Path, since: &str, paths: &[String], git: &Git) -> Option<Vec<Line>> {
    let versions = match since.split_once(' ') {
        Some((old, new)) => (Some(old), Some(new)),
        None if since == "--cached" => (Some("HEAD"), Some(":0")),
        None if since == "-p" => (Some(":0"), None), // the disk compared with the index
        None => (Some("HEAD"), None),
    };
    let stdout = git.spawn(folder, &format!("diff {since} {DIFF_OPTIONS}"), paths)?;
    let Some((lines, is_complete)) = read_diff(BufReader::new(stdout), versions, git) else {
        git.finish(true);
        return None;
    };
    let is_fine = git.finish(!is_complete);
    // When there is too much, the first part has to do.
    if is_fine || (!is_complete && !git.is_timed_out()) { Some(lines) } else { None }
}

/// Reads the changes that git writes. The versions are the old and the new one, as in `Source`.
/// Skips huge files so a vendored bundle cannot blow past the timeout, and stops when there is too
/// much. Then the second answer is false.
fn read_diff(
    mut reader: impl BufRead,
    (old_version, new_version): (Option<&str>, Option<&str>),
    git: &Git,
) -> Option<(Vec<Line>, bool)> {
    let mut lines = Vec::new();
    let mut path = String::new();
    let mut old_source = None;
    let mut file = Rc::new(Versions { old: None, new: None });
    let mut old_number = 0;
    let mut new_number = 0;
    // Outside of a hunk, "--- a/x.sql" is a file name. Inside, it is the removed line "-- a/x.sql".
    let mut in_hunk = false;
    let mut skip_file = false;
    let mut file_bytes = 0usize;
    let mut total_bytes = 0usize;
    let mut raw = Vec::new();

    loop {
        raw.clear();
        let size = reader.read_until(b'\n', &mut raw).ok()?;
        if size == 0 {
            return Some((lines, true));
        }
        total_bytes += size;
        if total_bytes > MAX_DIFF_BYTES || git.is_timed_out() {
            return Some((lines, false));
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
            let (old_part, new_part) = line.split_once('+')?;
            let (_, old_part) = old_part.split_once('-')?;
            old_number = old_part.split([',', ' ']).next()?.parse().ok()?;
            new_number = new_part.split([',', ' ']).next()?.parse().ok()?;
            in_hunk = true;
        } else if in_hunk && line.starts_with(['+', '-']) {
            let is_added = line.starts_with('+');
            let number = if is_added { new_number } else { old_number };
            let (path, text, file) = (path.clone(), line[1..].to_string(), file.clone());
            // Git calls it 0 when the first lines are gone.
            let place = new_number.max(1);
            lines.push(Line { path, number, new_number: place, text, is_added, file });
            if is_added {
                new_number += 1;
            } else {
                old_number += 1;
            }
        } else if line.starts_with("--- ") || line.starts_with("+++ ") {
            // Names with strange characters are in quotes, and after a space comes a tab. A deleted
            // file has /dev/null as its new name and keeps the old one here.
            let name = line[4..].trim_end_matches('\t').trim_matches('"');
            let name = name.strip_prefix("a/").or(name.strip_prefix("b/"));
            if let Some(name) = name {
                path = name.to_string();
            }
            let source = |version: Option<&str>| {
                let version = version.map(String::from);
                Some(Rc::new(Source { version, path: name?.to_string() }))
            };
            if line.starts_with('-') {
                old_source = source(old_version);
            } else {
                file = Rc::new(Versions { old: old_source.take(), new: source(new_version) });
            }
        }
    }
}

/// Strict mode: everything the last pause listed has been explained.
pub fn explained(dir: Option<&Path>) -> Result<(), String> {
    let Some((repo, paused)) = paused_here(dir)? else { return Ok(()) };
    mark_as_seen(&repo, &paused)?;
    let places = count(paused.places.len());
    say(&format!("Marked as explained: {places}. It can go through now."));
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
        Ok(()) => format!("Wrote to {DEBT}: {}", count(paused.places.len())),
        Err(problem) => format!("The reason is not written down. {problem}"),
    };
    say(&format!("{written}. It can go through now."));
    Ok(())
}

/// Dry-run of the risk rules and `.own-your-code.json` validation. Never mutates git state.
pub fn check_cli(
    paths: &[PathBuf],
    staged: bool,
    base: Option<&str>,
    github: bool,
    dir: Option<&Path>,
) -> Result<(), String> {
    let mut mistakes = Vec::new();
    let found = find(paths, staged, base, dir, &mut mistakes);
    if github {
        github::show(found, &mistakes);
        return Ok(());
    }
    let is_fine = show_mistakes(&mistakes);
    let findings = found?;
    if findings.is_empty() {
        say("No high-risk changes found.");
    } else {
        for finding in &findings {
            say(&format!("{}  {}", finding.place, finding.label));
        }
        let labels = findings.iter().map(|finding| finding.label.as_str());
        say(&format!("\nAsk yourself:\n{}", questions(labels)));
    }
    is_fine
}

fn show_mistakes(mistakes: &[String]) -> Result<(), String> {
    for mistake in mistakes {
        eprintln!("Warning: {mistake}");
    }
    if mistakes.is_empty() {
        Ok(())
    } else {
        Err("Fix the warnings in .own-your-code.json above.".into())
    }
}

/// A risky line that `own-your-code check` has found.
pub struct Finding {
    /// Like "+ jobs/load.py:12".
    pub place: String,
    pub path: String,
    /// In the new version of the file, because GitHub shows only that one.
    pub line: usize,
    pub label: String,
}

/// The settings that people try out before they commit them. What is wrong in them goes into
/// `mistakes`.
fn rules_on_disk(root: &Path, mistakes: &mut Vec<String>) -> Result<Rules, String> {
    let text = read(&root.join(SETTINGS))?;
    mistakes.extend(validate_settings(&text));
    let settings = serde_json::from_str(text.trim_start_matches('\u{feff}'));
    Ok(Rules::new(&settings.unwrap_or_default()))
}

/// Finds the risky lines, and puts what is wrong in the settings on the disk into `mistakes`.
fn find(
    paths: &[PathBuf],
    staged: bool,
    base: Option<&str>,
    dir: Option<&Path>,
    mistakes: &mut Vec<String>,
) -> Result<Vec<Finding>, String> {
    let git = Git::plain();
    let start = dir.unwrap_or_else(|| Path::new("."));
    let repo = Repository::at(start, &git);
    let settings_root = repo.as_ref().map_or(start, |repo| repo.root.as_path());
    let rules = rules_on_disk(settings_root, mistakes)?;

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
            let docstrings = if is_python(&display) && !rules.is_high(&display) {
                docstring_lines(&content)
            } else {
                HashMap::new()
            };
            let content = String::from_utf8_lossy(&content);
            let packages =
                if rules.ignores(&display) { Vec::new() } else { packages(&display, &content) };
            // The whole file counts as new here, and so does every package in it.
            let added = new_packages(&[], &packages);
            let mut add = |line, label: String| {
                let (place, path) = (format!("{display}:{line}"), display.clone());
                findings.push(Finding { place, path, line, label });
            };
            let mut lines = content.lines().enumerate().peekable();
            while let Some((index, text)) = lines.next() {
                let number = index + 1;
                if docstrings.contains_key(&number) {
                    continue;
                }
                let is_new = added.iter().any(|package| package.line == number);
                if is_new && !rules.is_off(ADDS_PACKAGE) {
                    add(number, ADDS_PACKAGE.to_string());
                }
                let is_package = packages.iter().any(|package| package.line == number);
                if is_package && !rules.is_wanted(&display, text) {
                    continue;
                }
                let label = rules.risk_of(&display, text).or_else(|| {
                    let (_, next) = lines.peek()?;
                    rules.risk_of_two(&display, &format!("{text}\n{next}"))
                });
                if let Some(label) = label {
                    add(number, label.into_owned());
                }
            }
        }
    } else {
        let repo = repo.ok_or("Not inside a Git repository. Pass files to check them directly.")?;
        let risky = if let Some(base) = base {
            risky_lines_since(base, &repo, &git).ok_or_else(|| {
                format!(
                    "Cannot compare with \"{base}\". Does it exist in this repository? \
                     In GitHub Actions, actions/checkout needs \"fetch-depth: 2\"."
                )
            })?
        } else {
            let commit = Commit {
                folder: repo.root.clone(),
                added: if staged { Vec::new() } else { vec![":/".to_string()] },
                takes_tracked: !staged,
                ..Commit::default()
            };
            risky_lines_of(&repo, &commit, &rules, &git)
                .ok_or("Cannot inspect changes in this Git repository.")?
        };
        for (line, label) in risky {
            // As in a pause, one place is enough for all tests that get weaker.
            if label == WEAKENS_TEST && findings.iter().any(|old| old.label == label) {
                continue;
            }
            let sign = if line.is_added { "+" } else { "-" };
            let place = format!("{sign} {}:{}", line.path, line.number);
            findings.push(Finding { place, path: line.path, line: line.new_number, label });
        }
    }
    Ok(findings)
}

/// Counts how many of the last commits would have been paused. This changes nothing.
pub fn history(dir: Option<&Path>) -> Result<(), String> {
    let git = Git::plain();
    let start = dir.unwrap_or_else(|| Path::new("."));
    let repo = Repository::at(start, &git).ok_or("Not inside a Git repository.")?;
    let mut mistakes = Vec::new();
    let rules = rules_on_disk(&repo.root, &mut mistakes)?;
    let is_fine = show_mistakes(&mistakes);

    // The oldest commit comes first, because a line is reported only the first time.
    let question = format!(
        "log -p --reverse --no-merges -200 --root --no-show-signature --format=%x00%h {DIFF_OPTIONS}"
    );
    let log = Git::plain(); // it runs on while the other one reads whole files
    let stdout = log.spawn(&repo.root, &question, &[]).ok_or("Cannot start git.")?;
    let mut reader = BufReader::new(stdout);
    let (mut commits, mut paused) = (0, 0);
    let mut seen = HashSet::new();
    let mut kinds = BTreeMap::new(); // for each label: in how many commits, and the newest place
    while let Some((commit, changes)) = next_commit(&mut reader) {
        commits += 1;
        let before = format!("{commit}^");
        let versions = (Some(before.as_str()), Some(commit.as_str()));
        let Some((lines, _)) = read_diff(&changes[..], versions, &git) else { continue };
        let risky = find_risky_lines(lines, &[], &repo, &rules, &git);
        let places = Risks::new(risky, &mut seen).places;
        paused += usize::from(!places.is_empty());
        let mut labels = HashSet::new();
        for (place, label) in places {
            if labels.insert(label.clone()) {
                let (number, newest) = kinds.entry(label).or_insert((0, String::new()));
                *number += 1;
                *newest = format!("{place} in {commit}");
            }
        }
    }
    drop(reader);
    let is_complete = log.finish(false);

    if commits == 0 {
        say("There are no commits here yet.");
    } else if !is_complete {
        return Err("Git could not read the last commits.".into());
    } else if paused == 0 {
        say(&format!("None of the last {commits} commits would have been paused."));
    } else {
        say(&format!(
            "own-your-code would have paused {paused} of the last {commits} commits. The newest \
             place of each kind:\n"
        ));
        let width = kinds.keys().map(|label| label.chars().count()).max().unwrap_or_default();
        let mut kinds: Vec<_> = kinds.into_iter().collect();
        kinds.sort_by_key(|(label, (number, _))| (Reverse(*number), rank(label)));
        for (label, (number, newest)) in kinds {
            say(&format!("{number:>5}  {label:<width$}  {newest}"));
        }
    }
    is_fine
}

/// Reads one commit from `git log`: its name and its changes. None at the end.
fn next_commit(log: &mut impl BufRead) -> Option<(String, Vec<u8>)> {
    let mut name = String::new();
    if log.read_line(&mut name).ok()? == 0 {
        return None;
    }
    let mut changes = Vec::new();
    // A commit begins with a zero byte, and no line of a change does.
    while log.fill_buf().ok()?.first().is_some_and(|first| *first != 0) {
        let mut line = Vec::new();
        log.read_until(b'\n', &mut line).ok()?;
        // The reminder does not read more than this either.
        if changes.len() < MAX_DIFF_BYTES {
            changes.extend(line);
        }
    }
    Some((name.trim_matches(['\0', '\n']).to_string(), changes))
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

pub fn count(places: usize) -> String {
    match places {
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
