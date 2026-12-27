//! The reminder: called before every shell command of an agent, or by git before a commit.
//! Whatever goes wrong here, the commit goes through.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;
use std::{panic, thread};

use chrono::Local;
use regex::{Match, Regex};
use serde_json::{Value, json};

use crate::config::{Config, Mode, home, short};
use crate::risk::{Rules, pattern};

const MAX_SHOWN: usize = 6;
const DEBT: &str = ".understanding/debt.md";
/// How to call this program. Only this form works in sh, Git Bash and PowerShell, also when the
/// home folder is "C:\Users\Jan Kowalski".
const PROGRAM: &str = "~/.own-your-code/bin/own-your-code";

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
    answer(&read_input())
}

/// Reads what the agent sends. Empty if nothing comes: some agents never close stdin, and then
/// reading it never ends.
pub fn read_input() -> Vec<u8> {
    let (sender, receiver) = mpsc::channel();
    // Unlike thread::spawn, this does not panic if the system has no memory for a thread.
    let _ = thread::Builder::new().spawn(move || {
        let mut input = Vec::new();
        let _ = io::stdin().read_to_end(&mut input);
        let _ = sender.send(input);
    });
    receiver.recv_timeout(Duration::from_secs(3)).unwrap_or_default()
}

/// Answers an agent that wants to run a command. `input` is its description of that, as JSON.
/// Returns the exit code. It must be 0 unless a commit is really paused: Claude Code takes a 2
/// as "stop" for every command.
pub fn answer(input: &[u8]) -> i32 {
    let input = String::from_utf8_lossy(input);
    // Cursor on Windows puts byte order marks in front.
    let payload: Result<Value, _> = serde_json::from_str(input.trim_start_matches('\u{feff}'));
    let Ok(payload) = payload else { return 0 };
    let caller = caller_of(&payload);

    match (caller, check_in_time(Some(payload))) {
        (Caller::Cursor, pause) => {
            // It needs an answer every time, and "{}" means that we have no opinion. Never say
            // "allow": then it may not ask the user for permission anymore.
            print_json(&match pause {
                Some(pause) => json!({
                    "permission": "deny",
                    "user_message": pause.reason,
                    "agent_message": pause.message,
                }),
                None => json!({}),
            });
            // It can lose what a program prints just before it ends.
            thread::sleep(Duration::from_millis(100));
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
    let (sender, receiver) = mpsc::channel();
    let _ = thread::Builder::new().spawn(move || {
        let pause = match payload {
            Some(payload) => before_agent_command(&payload),
            None => before_git_commit(),
        };
        let _ = sender.send(pause);
    });
    receiver.recv_timeout(Duration::from_secs(7)).ok()?
}

fn before_agent_command(payload: &Value) -> Option<Pause> {
    let command = command_from(payload);
    // Almost every command ends here, so nothing slow may come before this.
    if !command.contains("commit") {
        return None;
    }
    let folder = folder_from(payload);
    let commit = Commit::read(&command, &folder)?;
    let repo = Repository::at(&commit.folder)?;
    let (mode, places) = check(&repo, &commit)?;

    let (reason, task) = if mode == Mode::Strict {
        // From another folder, the program would not find what is paused here.
        let is_there = Repository::at(&folder).is_some_and(|other| other.root == repo.root);
        let go = if is_there { String::new() } else { format!("cd \"{}\"; ", repo.root.display()) };
        (
            "this commit stays paused, because it contains high-risk code that nobody has \
             explained yet",
            format!(
                "Running it again does not help. Stop and ask the user: go through it with the \
                 explain-back skill (\"quick\" if they are short on time), or commit without \
                 explaining it, and why? Do not decide for them.\n\
                 When they have explained these parts, now or earlier in this conversation, run:\n\
                 {go}{PROGRAM} explained\n\
                 When they want to commit without explaining, run this with their reason:\n\
                 {go}{PROGRAM} skip \"their reason\"\n\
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

fn before_git_commit() -> Option<Pause> {
    let repo = Repository::at(Path::new("."))?;
    let commit = Commit { folder: repo.root.clone(), scope: Scope::Staged, is_answered: false };
    let (mode, places) = check(&repo, &commit)?;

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

/// On Windows, Git Bash writes C:/work as /c/work, and Cursor writes it as /C:/work.
fn path_from(text: &str) -> PathBuf {
    if cfg!(windows) {
        pattern("^/([A-Za-z]):?(/|$)").replace(text, "$1:/").into_owned().into()
    } else {
        text.into()
    }
}

/// What the command says about the commit it is going to make.
struct Commit {
    /// Where it runs. Paths in the command start here.
    folder: PathBuf,
    scope: Scope,
    /// `own-your-code explained && git commit ...` in one go. We see it before any of it runs.
    is_answered: bool,
}

/// Which changes the commit is going to contain.
enum Scope {
    /// What is staged already.
    Staged,
    /// That, and what `git add` with these paths is about to stage.
    Paths(Vec<String>),
    /// Every change there is: the command stages something, and it is not certain what.
    Everything,
}

impl Commit {
    /// None if this command does not commit anything. `start` is where the agent stands.
    fn read(command: &str, start: &Path) -> Option<Commit> {
        let calls = git_call("commit");
        let commit = calls.find_iter(command).find(|call| !is_only_text(command, call))?;
        let before = &command[..commit.start()];
        let folder = folder_of(before, commit.as_str(), start)?;
        Some(Commit {
            scope: scope_of(command, start, &folder).unwrap_or(Scope::Everything),
            is_answered: pattern(r"own-your-code\S*\s+(explained|skip)\b").is_match(before),
            folder,
        })
    }
}

/// grep "git commit" only looks for these words, but bash -c "git commit" runs them.
fn is_only_text(command: &str, call: &Match) -> bool {
    let before = &command[..call.start()];
    let is_program = pattern(r#"^git(\.exe)?["']"#).is_match(call.as_str()); // "git" commit
    let runs_it = pattern(r#"(?i)\s[-/]\w*c(ommand)?\s+["']$"#).is_match(before);
    before.ends_with(['"', '\'']) && !is_program && !runs_it
}

/// Finds `git`, its own options, for example -C "my project", and then one of these subcommands.
fn git_call(subcommands: &str) -> Regex {
    let word = r#"(?:"[^"]*"|'[^']*'|\S)+"#;
    let options = format!(r"(?:\s+-{word}(?:\s+{word})?)*");
    // The end is there because `git commit-tree` is another command.
    pattern(&format!(r#"\bgit(?:\.exe)?["']?{options}\s+({subcommands})(?:[^\w-]|$)"#))
}

/// The folder in which a git call runs: every `cd` before it counts, and then its own -C.
/// None if the commit has nothing to do with a repository that exists now.
fn folder_of(before: &str, call: &str, start: &Path) -> Option<PathBuf> {
    let mut folder = start.to_path_buf();
    // After << comes the text of a file. A `cd` in there is not for us.
    let commands = before.split("<<").next()?;
    for (text, move_to) in [(commands, r"(?:^|&&|;|\n)[\s(]*cd\s"), (call, r"\s-C\s")] {
        for found in pattern(move_to).find_iter(text) {
            let target =
                words(&text[found.end()..]).and_then(|(words, _)| words.into_iter().next());
            // cd my\ project
            let target = target.unwrap_or_default().replace("\\ ", " ");
            match target.strip_prefix('~') {
                Some(rest) => folder = home().join(rest.trim_start_matches(['/', '\\'])),
                None => folder.push(path_from(&target)),
            }
        }
    }
    if folder.is_dir() {
        Some(folder)
    } else if git_call("init|clone").is_match(before) {
        // mkdir app && cd app && git init && ...
        None
    } else {
        // We cannot know what "$DIR" is. Most likely the agent is in that repository already.
        Some(start.to_path_buf())
    }
}

/// None if it is not certain what the command stages. `folder` is where the commit runs.
fn scope_of(command: &str, start: &Path, folder: &Path) -> Option<Scope> {
    let calls = git_call("add|rm|mv|commit");
    let mut paths = Vec::new();
    let mut position = 0;
    while let Some(call) = calls.captures_at(command, position) {
        let name = call.get(1)?;
        let (mut words, length) = words(&command[name.end()..])?;
        position = name.end() + length;
        if name.as_str() == "add" {
            let whole = call.get(0)?;
            if folder_of(&command[..whole.start()], whole.as_str(), start)? != folder {
                return None;
            }
        } else if name.as_str() == "commit" {
            // -a stages everything, also as part of -am. What follows m, F, C... is a value.
            let all = pattern("^-(-all$|[^-mFCctSu]*a)");
            if words.iter().any(|word| all.is_match(word)) {
                return None;
            }
            // `git commit a.py -m x` takes a.py as it is now, staged or not.
            words.retain(|word| !word.starts_with('-') && folder.join(word).exists());
            if words.is_empty() {
                continue;
            }
        } else {
            return None;
        }
        paths.extend(plain_paths(words, folder)?);
    }
    Some(if paths.is_empty() { Scope::Staged } else { Scope::Paths(paths) })
}

/// These words, if all of them are plain names of files or folders that exist.
fn plain_paths(words: Vec<String>, folder: &Path) -> Option<Vec<String>> {
    // The shell or git can turn these into something else.
    let special = ['$', '`', '*', '?', '[', '{', '(', '~', '\\', '\n'];
    let mut paths = Vec::new();
    for word in words {
        if word == "--" {
            continue;
        }
        let is_plain = word != "." && !word.starts_with('-') && !word.contains(special);
        if !is_plain || !folder.join(&word).exists() {
            return None;
        }
        paths.push(word);
    }
    if paths.is_empty() { None } else { Some(paths) }
}

/// Splits a command into words, up to the next `&&`, `;`, `|`, `)` or line break. Also returns how
/// far it got. None if a quote is never closed.
fn words(text: &str) -> Option<(Vec<String>, usize)> {
    let mut words = vec![String::new()];
    let mut quote = None;
    let mut is_escaped = false;
    let mut end = text.len();
    for (position, letter) in text.char_indices() {
        let word = words.last_mut()?;
        if is_escaped {
            is_escaped = false;
            word.push(letter);
        } else if quote == Some(letter) {
            quote = None;
        } else if quote != Some('\'') && (letter == '\\' || letter == '`') {
            // \" in sh and `" in PowerShell do not end the text.
            is_escaped = true;
            word.push(letter);
        } else if quote.is_some() {
            word.push(letter);
        } else if letter == '"' || letter == '\'' {
            quote = Some(letter);
        } else if "&|;)\n".contains(letter) {
            end = position;
            break;
        } else if letter.is_whitespace() {
            words.push(String::new());
        } else {
            word.push(letter);
        }
    }
    words.retain(|word| !word.is_empty());
    if quote.is_none() { Some((words, end)) } else { None }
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
    fn at(folder: &Path) -> Option<Repository> {
        let question = "rev-parse --show-toplevel --git-path own-your-code-seen \
                        --git-path own-your-code-paused";
        let answer = git(folder, question, &[])?;
        let mut paths = answer.lines().map(|path| folder.join(path));
        Some(Repository { root: paths.next()?, seen: paths.next()?, paused: paths.next()? })
    }
}

/// Runs git and returns what it prints. None if git is missing or reports an error.
fn git(folder: &Path, arguments: &str, paths: &[String]) -> Option<String> {
    let output = Command::new("git")
        // Locks could get in the way of another git command. Without quotepath=off, names with
        // accents come out as numbers.
        .args(["--no-optional-locks", "-c", "core.quotepath=off"])
        .args(arguments.split(' '))
        .args(paths)
        .current_dir(folder)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    if output.status.success() { Some(text) } else { None }
}

/// Decides if the commit has to wait, and remembers that. Returns the mode and the risky places.
fn check(repo: &Repository, commit: &Commit) -> Option<(Mode, String)> {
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

    let risks = Risks::find(repo, commit, &Rules::new(&settings))?;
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
        append(&repo.seen, &(risks.hashes.join("\n") + "\n")).ok()?;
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
    fn find(repo: &Repository, commit: &Commit, rules: &Rules) -> Option<Risks> {
        // If git cannot make sense of the paths in the command, look at everything.
        let lines = changed_lines(repo, &commit.folder, &commit.scope)
            .or_else(|| changed_lines(repo, &commit.folder, &Scope::Everything))?;
        let seen = read(&repo.seen).ok()?;
        let mut seen: HashSet<String> = seen.split_whitespace().map(String::from).collect();

        let mut risks = Risks::default();
        let mut listed = HashSet::new();
        for line in lines {
            let Some(label) = rules.risk_of(&line.path, &line.text) else { continue };
            let hash = hash(&format!("{}\0{}", line.path, line.text.trim()));
            // False if it was in there already.
            if !seen.insert(hash.clone()) {
                continue;
            }
            risks.hashes.push(hash);
            if listed.insert((line.path.clone(), label)) {
                risks.places.push((format!("{}:{}", line.path, line.number), label.to_string()));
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

/// FNV-1a. The hasher that comes with Rust may give other results in the next version of Rust.
/// Then everything that was explained would be reported again.
fn hash(text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// One line that the commit adds or removes.
struct Line {
    path: String,
    number: usize,
    text: String,
}

fn changed_lines(repo: &Repository, folder: &Path, scope: &Scope) -> Option<Vec<Line>> {
    match scope {
        Scope::Staged => diff(&repo.root, "--cached", &[]),
        Scope::Paths(paths) => {
            // First the files as they are now, because these lines have the right numbers.
            let mut lines = working_tree(repo, folder, paths)?;
            lines.extend(diff(&repo.root, "--cached", &[])?);
            Some(lines)
        }
        Scope::Everything => working_tree(repo, &repo.root, &[]),
    }
}

/// Every change since the last commit, staged or not. Without paths it is the whole repository.
fn working_tree(repo: &Repository, folder: &Path, paths: &[String]) -> Option<Vec<Line>> {
    // A new repository has no HEAD yet.
    let mut lines = diff(folder, "HEAD", paths).or_else(|| diff(folder, "--cached", paths))?;

    let untracked = "ls-files --others --exclude-standard --full-name -z --";
    for name in git(folder, untracked, paths)?.split('\0') {
        let file = repo.root.join(name);
        // Big files and files with zero bytes are data, not code.
        if !fs::metadata(&file).is_ok_and(|file| file.is_file() && file.len() < 500_000) {
            continue;
        }
        let content = fs::read(&file).unwrap_or_default();
        if content.contains(&0) {
            continue;
        }
        for (index, text) in String::from_utf8_lossy(&content).lines().enumerate() {
            lines.push(Line { path: name.to_string(), number: index + 1, text: text.to_string() });
        }
    }
    Some(lines)
}

/// The added and removed lines since "HEAD", or only what is staged with "--cached".
fn diff(folder: &Path, since: &str, paths: &[String]) -> Option<Vec<Line>> {
    // Every one of these can be different in the user's own git settings.
    let options = "--unified=0 --no-color --no-ext-diff --no-textconv \
                   --inter-hunk-context=0 --src-prefix=a/ --dst-prefix=b/ --";
    let mut lines = Vec::new();
    let mut path = String::new();
    let mut number = 0;
    // Outside of a hunk, "--- a/x.sql" is a file name. Inside, it is the removed line "-- a/x.sql".
    let mut in_hunk = false;
    for line in git(folder, &format!("diff {since} {options}"), paths)?.lines() {
        if line.starts_with("diff --git ") {
            in_hunk = false;
        } else if line.starts_with("@@") {
            // "@@ -3 +5,2 @@": the new lines start at 5.
            let (_, new) = line.split_once('+')?;
            number = new.split([',', ' ']).next()?.parse().ok()?;
            in_hunk = true;
        } else if in_hunk && line.starts_with(['+', '-']) {
            lines.push(Line { path: path.clone(), number, text: line[1..].to_string() });
            if line.starts_with('+') {
                number += 1;
            }
        } else if line.starts_with("--- ") || line.starts_with("+++ ") {
            // Names with strange characters are in quotes. A deleted file has /dev/null as its new
            // name and keeps the old one here.
            let name = line[4..].trim().trim_matches('"');
            if let Some(name) = name.strip_prefix("a/").or(name.strip_prefix("b/")) {
                path = name.to_string();
            }
        }
    }
    Some(lines)
}

/// Strict mode: everything the last pause listed has been explained.
pub fn explained() -> Result<(), String> {
    let Some((repo, paused)) = paused_here()? else { return Ok(()) };
    mark_as_seen(&repo, &paused)?;
    println!("Marked as explained: {}. The commit can go through now.", count(&paused));
    Ok(())
}

/// Strict mode: commit it anyway, and write the reason into .understanding/debt.md.
pub fn skip(reason: &str) -> Result<(), String> {
    // Every item is one line, and "|" separates its columns.
    let reason = reason.split_whitespace().collect::<Vec<_>>().join(" ").replace('|', "/");
    if reason.is_empty() {
        return Err(
            "Say why you commit it without explaining: own-your-code skip \"reason\"".into()
        );
    }
    let Some((repo, paused)) = paused_here()? else { return Ok(()) };

    let today = Local::now().format("%Y-%m-%d");
    let mut items = String::new();
    for (place, label) in &paused.places {
        items += &format!(
            "- [ ] {today} | high | `{place}` | {label}, committed without explaining: {reason}\n"
        );
    }
    add_debt(&repo, &items)?;
    mark_as_seen(&repo, &paused)?;
    println!("Wrote to {DEBT}: {}. The commit can go through now.", count(&paused));
    Ok(())
}

/// What is paused in the current folder. If nothing is, this says so and returns None.
fn paused_here() -> Result<Option<(Repository, Risks)>, String> {
    if let Some(repo) = Repository::at(Path::new(".")) {
        let paused = Risks::load(&repo.paused)?;
        if !paused.places.is_empty() {
            return Ok(Some((repo, paused)));
        }
    }
    println!("Nothing is paused in this repository.");
    Ok(None)
}

fn mark_as_seen(repo: &Repository, paused: &Risks) -> Result<(), String> {
    append(&repo.seen, &(paused.hashes.join("\n") + "\n"))?;
    // If this fails, the next `explained` does the same again, and that does no harm.
    let _ = fs::remove_file(&repo.paused);
    Ok(())
}

/// Adds items to the list of the understanding-debt skill. It is private, so git must not see it.
fn add_debt(repo: &Repository, items: &str) -> Result<(), String> {
    let exclude = git(&repo.root, "rev-parse --git-path info/exclude", &[])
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
