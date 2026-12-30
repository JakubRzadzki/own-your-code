//! Reads a shell command before it runs: does it commit or push something, in which folder, and what?
//!
//! It takes the command apart like a shell, because "git commit" in a search, in a message or in a
//! file that is being written is not a commit. It knows as much of sh and PowerShell as agents use.

use std::iter::Peekable;
use std::path::{Path, PathBuf};
use std::str::Chars;

use crate::config::home;
use crate::risk::pattern;

/// Everything in the repository, in the language of git.
const EVERYTHING: &str = ":/";

/// What a command is about to commit, besides what is staged already, and to push.
#[derive(Default)]
pub struct Commit {
    /// Where git runs. The paths in `added` start here.
    pub folder: PathBuf,
    /// What `git add` is about to stage.
    pub added: Vec<String>,
    /// `git commit -a` and `git add -u` take the changes in every file that git knows.
    pub takes_tracked: bool,
    /// `own-your-code explained && git commit ...` in one go. We see it before any of it runs.
    pub is_answered: bool,
    /// The branches that it pushes. Without a commit, that is all it does.
    pub pushed: Vec<String>,
    pub is_push_only: bool,
    /// The branches that it merges first, as in `git merge feature && git push`.
    pub merged: Vec<String>,
}

impl Commit {
    /// None if the command commits and pushes nothing. `start` is the folder in which it begins.
    /// Several commits in one command count as one, because the agent asks only once.
    pub fn read(command: &str, start: &Path) -> Option<Commit> {
        let mut folder = start.to_path_buf();
        let mut left = Vec::new(); // the folders to come back to
        let mut added = Vec::new(); // every path, and the folder it starts from
        let mut takes_tracked = false;
        let mut is_answered = false;
        let mut is_new = false;
        let mut is_push_only = true;
        let mut branch = "HEAD".to_string(); // the one that we are on
        let mut merged = Vec::new();
        let mut pushed = Vec::new();
        let mut commit = None;

        for mut words in commands_in(command) {
            match words[0].as_str() {
                "(" => left.push(folder.clone()),
                ")" | "popd" | "pop-location" => folder = left.pop().unwrap_or(folder),
                "pushd" | "push-location" => {
                    left.push(folder.clone());
                    folder = go_to(&folder, &words);
                }
                "cd" | "chdir" | "sl" | "set-location" => folder = go_to(&folder, &words),
                "own-your-code" => {
                    is_answered |= answers_strict(&words[1..]);
                }
                "git" => {
                    let place = take_own_options(&mut words, &folder);
                    let (paths, is_all) = match words.get(1).map_or("", |word| word.as_str()) {
                        "add" | "stage" => read_add(&words[2..]),
                        "commit" if words.iter().any(|word| is_harmless(word)) => continue,
                        "commit" => {
                            commit.get_or_insert((place.clone(), is_answered));
                            is_push_only = false;
                            read_commit(&words[2..])
                        }
                        "push" => {
                            let branches = read_push(&words[2..], &branch);
                            if !branches.is_empty() {
                                commit.get_or_insert((place.clone(), is_answered));
                                pushed.extend(branches);
                            }
                            continue;
                        }
                        "checkout" | "switch" => {
                            if let [name] = &without_options(&words[2..])[..] {
                                branch = name.clone();
                            }
                            continue;
                        }
                        "merge" | "cherry-pick" => {
                            merged.extend(without_options(&words[2..]));
                            continue;
                        }
                        "init" | "clone" | "worktree" => {
                            is_new = true;
                            continue;
                        }
                        _ => continue,
                    };
                    takes_tracked |= is_all;
                    added.extend(paths.into_iter().map(|path| (place.clone(), path)));
                }
                _ => {}
            }
        }

        let (mut folder, is_answered) = commit?;
        let is_known = folder.is_dir();
        if !is_known {
            // mkdir app && cd app && git init && ...: this repository does not exist yet.
            if is_new {
                return None;
            }
            // We cannot know what "$DIR" is. Most likely the agent is in that repository already.
            folder = start.to_path_buf();
        }
        let added = added.into_iter().map(|(place, path)| {
            // Only the shell knows what "$FILE" or {a,b}.py is.
            if !is_known || path.contains(['$', '`', '{', '~']) {
                EVERYTHING.to_string()
            } else if path.starts_with(':') {
                path
            } else if place == folder {
                path_from(&path).display().to_string()
            } else {
                place.join(path_from(&path)).display().to_string()
            }
        });
        let added = added.collect();
        Some(Commit { folder, added, takes_tracked, is_answered, pushed, is_push_only, merged })
    }
}

/// Reads the words after `git add`: which paths, and does it take every file that git knows?
fn read_add(words: &[String]) -> (Vec<String>, bool) {
    if words.iter().any(|word| word == "-u" || word == "--update") {
        return (Vec::new(), true);
    }
    let mut paths = without_options(words);
    if paths.is_empty() {
        paths.push(EVERYTHING.to_string()); // -A, or something rare like --pathspec-from-file
    }
    (paths, false)
}

/// Reads the words after `git commit`. `git commit a.py` takes a.py as it is now, staged or not.
fn read_commit(words: &[String]) -> (Vec<String>, bool) {
    // -a, also as part of -am. What follows m, F, C... in the same word is a value.
    let takes_all = pattern("^-(-all$|[^-mFCctSu]*a)");
    // After these the next word is a value, for example a message.
    let has_value = "^-([^-mFCctSu]*[mFCct]|-(message|file|author|date|template|trailer|cleanup\
                     |fixup|squash|reuse-message|reedit-message))$";
    let others = without_values(words, has_value);
    let is_all = others.iter().any(|word| takes_all.is_match(word));
    (without_options(&others), is_all)
}

/// Reads the words after `git push`: which branches does it push? `current` is the one we are on.
fn read_push(words: &[String], current: &str) -> Vec<String> {
    let words = without_values(words, "^(-o|--(push-option|repo|receive-pack|exec))$");
    let has = |options: &[&str]| words.iter().any(|word| options.contains(&word.as_str()));
    if words.iter().any(|word| is_harmless(word)) || has(&["-n", "-d", "--delete"]) {
        return Vec::new();
    }
    let names = without_options(&words);
    // The first name is the server.
    let Some(names) = names.get(1..).filter(|names| !names.is_empty()) else {
        // Tags alone are only new names for old commits.
        return if has(&["--tags"]) { Vec::new() } else { vec![current.to_string()] };
    };
    // "main", "main:release" or "+main". And ":old" deletes a branch.
    let sources = names.iter().filter_map(|name| name.trim_start_matches('+').split(':').next());
    let sources = sources.filter(|source| !source.is_empty());
    sources.map(|source| if source == "HEAD" { current } else { source }.to_string()).collect()
}

/// With one of these options, `git commit` commits nothing, and `git push` pushes nothing.
fn is_harmless(option: &str) -> bool {
    ["-h", "--help", "--dry-run"].contains(&option)
}

/// Leaves out the words that follow certain options, because they are their values.
fn without_values(words: &[String], has_value: &str) -> Vec<String> {
    let has_value = pattern(has_value);
    let mut others = Vec::new();
    let mut is_value = false;
    for word in words {
        if !is_value {
            others.push(word.clone());
        }
        is_value = !is_value && has_value.is_match(word);
    }
    others
}

fn without_options(words: &[String]) -> Vec<String> {
    words.iter().filter(|word| !word.starts_with('-')).cloned().collect()
}

/// Takes the options of git itself away, so that words[1] is "add" or "commit". Returns the folder
/// in which git runs, because one of them is -C.
fn take_own_options(words: &mut Vec<String>, folder: &Path) -> PathBuf {
    let mut folder = folder.to_path_buf();
    while words.len() > 1 && words[1].starts_with('-') {
        let option = words.remove(1);
        let has_value = ["-C", "-c", "--git-dir", "--work-tree", "--namespace"];
        if has_value.contains(&option.as_str()) && words.len() > 1 {
            let value = words.remove(1);
            if option == "-C" {
                folder = go_to(&folder, &[option, value]);
            }
        }
    }
    folder
}

/// Where `cd target` ends up. `words` can have options as well, like `cd /d D:\work` or
/// `Set-Location -Path work -ErrorAction Stop`.
fn go_to(folder: &Path, words: &[String]) -> PathBuf {
    let is_option = |word: &str| (word.starts_with('-') && word != "-") || word == "/d";
    let target = words[1..].iter().find(|word| !is_option(word)).map_or("~", |word| word.as_str());
    let home_variable = pattern(r"(?i)^(\$HOME\b|\$\{HOME\}|\$env:USERPROFILE\b|%USERPROFILE%)");
    let target = home_variable.replace(target, "~");
    match target.strip_prefix('~') {
        Some(rest) => home().join(rest.trim_start_matches(['/', '\\'])),
        None => folder.join(path_from(&target)),
    }
}

/// On Windows, Git Bash writes C:/work as /c/work, and Cursor writes it as /C:/work.
pub fn path_from(text: &str) -> PathBuf {
    if cfg!(windows) {
        pattern("^/([A-Za-z]):?(/|$)").replace(text, "$1:/").into_owned().into()
    } else {
        text.into()
    }
}

/// Does `own-your-code ...` actually answer a strict-mode pause?
/// Rejects `own-your-code skip ""` because `skip` requires a non-empty reason.
fn answers_strict(words: &[String]) -> bool {
    let mut index = 0;
    while index < words.len() {
        match words[index].as_str() {
            "-C" | "--dir" => index += 2,
            "explained" => return true,
            "skip" => return words[index + 1..].iter().any(|word| !word.trim().is_empty()),
            _ if words[index].starts_with('-') => index += 1,
            _ => return false,
        }
    }
    false
}

/// Splits a text into commands, and every command into words: `cd "my app" && git add .` becomes
/// [["cd", "my app"], ["git", "add", "."]]. A ( or a ) is a command of its own.
fn commands_in(text: &str) -> Vec<Vec<String>> {
    commands_in_depth(text, 0)
}

const MAX_DEPTH: usize = 8;

fn commands_in_depth(text: &str, depth: usize) -> Vec<Vec<String>> {
    if depth > MAX_DEPTH {
        return Vec::new();
    }
    let mut splitter = Splitter { depth, ..Splitter::default() };
    splitter.read(&without_documents(text));
    splitter.commands
}

/// Leaves out what is between <<EOF and EOF, and in PowerShell between @' and '@. That is the text
/// of a file or a message, and it can contain every kind of quote.
fn without_documents(text: &str) -> String {
    let start = pattern(r#"(?:^|[^<])<<-?\s*["'\\]?([A-Za-z_]\w*)|@["']\s*$"#);
    let shell = pattern(r"(^|[\s;&|(/])(ba|z|da)?sh(\s[^;&|]*)?<<");
    let mut code = String::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        code += &format!("{line}\n");
        for found in start.captures_iter(line) {
            let is_end = |line: &str| match found.get(1) {
                Some(word) => line.trim() == word.as_str(),
                None => line.starts_with("'@") || line.starts_with("\"@"),
            };
            // `bash <<EOF` runs that text. And without an end it is something else, like 1 << n.
            if shell.is_match(line) || !lines.clone().any(is_end) {
                continue;
            }
            if let Some(end) = lines.find(|line| is_end(line)) {
                code += &format!("{end}\n");
            }
        }
    }
    code
}

#[derive(Default)]
struct Splitter {
    depth: usize,
    commands: Vec<Vec<String>>,
    /// The words of the command we are in.
    words: Vec<String>,
    /// The word we are in. None between two words, because "" is a word as well.
    word: Option<String>,
    /// The next word only says where the output goes, like in `> file`.
    is_redirect: bool,
}

impl Splitter {
    fn read(&mut self, text: &str) {
        let mut letters = text.chars().peekable();
        while let Some(letter) = letters.next() {
            let next = letters.peek().copied().unwrap_or('\n');
            match letter {
                '"' | '\'' => self.read_quote(letter, &mut letters),
                // After a \ or a ` these letters mean nothing special. Before all others the \ is
                // part of a path on Windows.
                '\\' | '`' if " \"'&|;()<>#$\n".contains(next) => {
                    letters.next();
                    if next != '\n' {
                        self.add(next);
                    }
                }
                // Backtick command substitution in sh: `git commit -m x`.
                '`' if has_closing_backtick(&letters) => {
                    let mut inner = String::new();
                    for ch in letters.by_ref() {
                        if ch == '`' {
                            break;
                        }
                        inner.push(ch);
                    }
                    self.commands.extend(commands_in_depth(&inner, self.depth + 1));
                    self.word.get_or_insert_default().push_str(&format!("`{inner}`"));
                }
                '#' if self.word.is_none() => {
                    while letters.next_if(|next| *next != '\n').is_some() {}
                }
                '&' if next == '>' => {} // `&> file` does not end the command, and 2>&1 neither
                '<' | '>' => {
                    // The 2 in 2>&1 is not a word.
                    self.word
                        .take_if(|word| word.chars().all(|letter| "0123456789*".contains(letter)));
                    self.end_word();
                    while letters.next_if(|next| "<>&-".contains(*next)).is_some() {}
                    self.is_redirect = true;
                }
                '&' | '|' | ';' | '\n' => self.end_command(),
                '(' | ')' => {
                    self.end_command();
                    self.commands.push(vec![letter.to_string()]);
                }
                // { git commit; } in sh, and if ($?) {git commit} in PowerShell
                '{' if self.word.is_none() && self.words.is_empty() => {}
                _ if letter.is_whitespace() => self.end_word(),
                _ => self.add(letter),
            }
        }
        self.end_command();
    }

    fn add(&mut self, letter: char) {
        self.word.get_or_insert_default().push(letter);
    }

    /// Reads up to the end of a text in quotes, and adds it to the word.
    fn read_quote(&mut self, quote: char, letters: &mut Peekable<Chars>) {
        let word = self.word.get_or_insert_default();
        // In '...' a \ is just a \, but in $'a\nb' there is a line break.
        let is_special = quote == '\'' && word.ends_with('$');
        if is_special {
            word.pop();
        }
        let mut text = String::new();
        while let Some(letter) = letters.next_if(|letter| *letter != quote) {
            if letter != '\\' || (quote == '\'' && !is_special) {
                text.push(letter);
                continue;
            }
            match letters.next() {
                Some('n') if is_special => text.push('\n'),
                Some(next) if next == quote || next == '\\' => text.push(next),
                Some(next) => text.extend([letter, next]),
                None => {}
            }
        }
        letters.next();
        word.push_str(&text);
        // "$(git commit)" and "`git commit`" run, although they are in double quotes.
        if quote == '"' {
            if let Some(position) = text.find("$(") {
                self.commands.extend(commands_in_depth(&text[position + 1..], self.depth + 1));
            }
            for inner in backtick_commands(&text) {
                self.commands.extend(commands_in_depth(inner, self.depth + 1));
            }
        }
    }

    fn end_word(&mut self) {
        if let Some(word) = self.word.take() {
            if !self.is_redirect {
                self.words.push(word);
            }
            self.is_redirect = false;
        }
    }

    fn end_command(&mut self) {
        self.end_word();
        self.is_redirect = false;
        let mut words = std::mem::take(&mut self.words);
        strip_prefixes(&mut words);
        if is_runner(&words) {
            let git = words.iter().position(|word| word == "git");
            words.drain(..git.unwrap_or(0));
        }
        let Some(program) = words.first() else { return };
        words[0] = name_of(program);
        match script_in(&words) {
            // In parentheses, because a `cd` in there counts only in there.
            Some(script) => {
                self.commands.extend(commands_in_depth(&format!("({script})"), self.depth + 1))
            }
            None => self.commands.push(words),
        }
    }
}

fn has_closing_backtick(letters: &Peekable<Chars>) -> bool {
    letters.clone().take_while(|&ch| ch != '\n').any(|ch| ch == '`')
}

fn backtick_commands(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some((_, after)) = rest.split_once('`') {
        let Some((inner, tail)) = after.split_once('`') else { break };
        if inner.chars().any(char::is_whitespace) {
            found.push(inner);
        }
        rest = tail;
    }
    found
}

/// Strips wrappers and assignments that can stand in front of a command:
/// `sudo -u root git commit`, `env -C /repo A=1 git commit`, `timeout -s KILL 60 git commit`,
/// `then git commit`, `$output = git commit`.
fn strip_prefixes(words: &mut Vec<String>) {
    let mut index = 0;
    while index < words.len() {
        let word = words[index].as_str();
        if let Some(value_flags) = wrapper_value_flags(word) {
            index += 1;
            while index < words.len() {
                let flag = words[index].as_str();
                if value_flags.contains(&flag) {
                    index = (index + 2).min(words.len());
                } else if flag.starts_with('-')
                    || flag.starts_with(|ch: char| ch.is_ascii_digit())
                    || (word == "env" && flag.contains('='))
                {
                    index += 1;
                } else {
                    break;
                }
            }
        } else if is_prefix(word) {
            index += 1;
        } else {
            break;
        }
    }
    words.drain(..index);
}

fn wrapper_value_flags(word: &str) -> Option<&'static [&'static str]> {
    match word {
        "sudo" => Some(&["-u", "-g", "-C", "-D", "-h", "-p", "-r", "-t", "-T", "-U"]),
        "env" => Some(&["-u", "-C", "-S", "--unset", "--chdir", "--split-string"]),
        "timeout" => Some(&["-k", "-s", "--kill-after", "--signal"]),
        "nice" => Some(&["-n", "--adjustment"]),
        "xargs" => Some(&["-I", "-L", "-n", "-P", "-d", "-E", "-s"]),
        "wsl" => Some(&["-d", "-u", "--distribution", "--user", "--cd"]),
        _ => None,
    }
}

/// What can stand in front of a command without taking option values of its own.
fn is_prefix(word: &str) -> bool {
    let known = [
        "time", "nohup", "command", "builtin", "exec", "if", "then", "elif", "else", "do", "while",
        "until", "!",
    ];
    let is_number = word.starts_with(|letter: char| letter.is_ascii_digit());
    known.contains(&word) || is_number || word.starts_with(['-', '$']) || word.contains('=')
}

/// `uv run git commit`, `poetry run git commit`, `direnv exec . git commit`: a tool of the project
/// starts git. In a container, git would run in another repository.
fn is_runner(words: &[String]) -> bool {
    let is_container = |word: &str| ["docker", "podman", "kubectl"].contains(&word);
    words.len() > 2 && (words[1] == "run" || words[1] == "exec") && !is_container(&words[0])
}

/// The program without its folder: "git" for "C:\Program Files\Git\bin\git.exe".
fn name_of(program: &str) -> String {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program).to_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_string()
}

/// What another shell is told to run: bash -lc "...", powershell -Command "...", eval "...".
fn script_in(words: &[String]) -> Option<String> {
    let position = match words[0].as_str() {
        "eval" | "invoke-expression" | "iex" => 0,
        "sh" | "bash" | "zsh" | "dash" | "su" | "cmd" | "powershell" | "pwsh" => {
            let option = pattern(r"(?i)^[-/]\w*c(ommand)?$");
            words.iter().position(|word| option.is_match(word))?
        }
        _ => return None,
    };
    let rest = &words[position + 1..];
    match rest {
        [] => None,
        [single] => Some(single.clone()),
        many => {
            // Multiple arguments came from unquoted tokens, e.g. `powershell -Command git add "a b"`.
            // Re-quote words with spaces so splitting the inner script does not tear paths apart.
            let quoted: Vec<String> = many
                .iter()
                .map(|word| {
                    if !word.chars().any(char::is_whitespace) {
                        word.clone()
                    } else if !word.contains('\'') {
                        format!("'{word}'")
                    } else {
                        format!("\"{}\"", word.replace('\\', r"\\").replace('"', r#"\""#))
                    }
                })
                .collect();
            Some(quoted.join(" "))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(text: &str) -> Vec<String> {
        commands_in(text).iter().map(|words| words.join("|")).collect()
    }

    #[test]
    fn a_command_becomes_words() {
        assert_eq!(split(r#"cd "my app" && git add ."#), ["cd|my app", "git|add|."]);
        assert_eq!(split(r"cd my\ app; git commit -m 'a; b'"), ["cd|my app", "git|commit|-m|a; b"]);
        assert_eq!(split(r"cd C:\work\app | git status"), [r"cd|C:\work\app", "git|status"]);
        assert_eq!(split("git add a.py \\\n  b.py # and more\nls"), ["git|add|a.py|b.py", "ls"]);
        assert_eq!(split(r#"echo "say \"hi\\" ; ls"#), [r#"echo|say "hi\"#, "ls"]);
    }

    #[test]
    fn where_the_output_goes_does_not_count() {
        assert_eq!(split("git add a 2>&1 > log.txt && ls &> x"), ["git|add|a", "ls"]);
        assert_eq!(split("git commit -F - <<< 'a message' | cat"), ["git|commit|-F|-", "cat"]);
    }

    #[test]
    fn a_program_is_known_by_its_name() {
        for command in [
            r#"& "C:\Program Files\Git\bin\git.exe" push"#,
            "sudo -E /usr/bin/git push",
            "A=1 git push",
            "if true; then git push; fi",
            "if ($?) { git push }",
            "$output = git push",
            "poetry run git push",
            "conda run -n app git push",
        ] {
            assert!(split(command).iter().any(|found| found.starts_with("git|push")), "{command}");
        }
    }

    #[test]
    fn what_another_shell_runs_counts() {
        assert_eq!(
            split("bash -lc 'cd app && git push'; ls"),
            ["(", "cd|app", "git|push", ")", "ls"]
        );
        assert_eq!(split("cmd /c \"git push\""), ["(", "git|push", ")"]);
        assert_eq!(split("echo \"$(git push)\""), ["(", "git|push", ")", "echo|$(git push)"]);
        assert_eq!(split(r"bash -c $'ls\ngit push'"), ["(", "ls", "git|push", ")"]);
        assert_eq!(split("ssh server 'git push'"), ["ssh|server|git push"]);
        assert_eq!(split("docker exec app git push"), ["docker|exec|app|git|push"]);
        assert_eq!(split("out=`git push`"), ["git|push"]);
        assert_eq!(split("echo \"`git push`\""), ["git|push", "echo|`git push`"]);
        assert_eq!(split("sudo -u root git push"), ["git|push"]);
        assert_eq!(split("env -C /repo git push"), ["git|push"]);
        assert_eq!(split("timeout -s KILL 30 git push"), ["git|push"]);
        assert_eq!(
            split(r#"powershell -Command git add "my file.py""#),
            ["(", "git|add|my file.py", ")"]
        );
    }

    #[test]
    fn the_text_of_a_file_or_message_is_left_out() {
        let script = "cat > a.sh <<'EOF'\nit's \"\ngit push\nEOF\nls";
        assert_eq!(split(script), ["cat", "eof", "ls"]);
        let message = "git commit -m \"$(cat <<'EOF'\nSay \"hi\" && don't\nEOF\n)\" && ls";
        assert_eq!(split(message).last().map(String::as_str), Some("ls"));
        assert_eq!(split("git commit -m @'\ndon't\n'@; ls"), ["git|commit|-m|@\n@", "ls"]);
        assert_eq!(split("bash <<EOF\ngit push\nEOF"), ["bash", "git|push", "eof"]);
    }
}
