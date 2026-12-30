//! What went wrong, how it was solved and how to avoid it: the notes in .understanding/lessons.md.
//! Developers read them, and the next session of the agent starts with them.

use std::path::Path;

use crate::debt::{add_to, find_place, one_line, root_of, today};
use crate::look::wrap;
use crate::reminder::{Git, Repository, read};
use crate::risk::pattern;
use crate::say;
use crate::stats::{kinds_in, remember};

const LESSONS: &str = ".understanding/lessons.md";
/// How much an agent gets to read. More of it costs more and does not help more.
const MAX_AT_START: usize = 10;
const MAX_AT_PAUSE: usize = 3;
const MAX_LETTERS: usize = 150;

/// One note, as it is in the file.
#[derive(Default)]
struct Lesson {
    date: String,
    what: String,
    /// The file and the function.
    place: String,
    solution: String,
    avoid: String,
}

/// Writes down what went wrong in a session, so that it does not happen again.
pub fn lesson(
    what: &str,
    place: &str,
    solution: &str,
    avoid: &str,
    dir: Option<&Path>,
) -> Result<(), String> {
    let [what, place, solution, avoid] = [what, place, solution, avoid].map(one_line);
    if [&what, &place, &solution, &avoid].iter().any(|text| text.is_empty()) {
        return Err("Say what went wrong, where, how it was solved and how to avoid it, for example: \
                    own-your-code lesson \"a retry paid the user twice\" --at \"refunds.py refund()\" \
                    --solution \"every refund has an idempotency key\" \
                    --avoid \"run every test that moves money twice\""
            .into());
    }
    let start = dir.unwrap_or_else(|| Path::new("."));
    let repo = Repository::at(start, &Git::plain()).ok_or("Not inside a Git repository.")?;
    let place = find_place(&place, &repo.root, start);

    let text = format!(
        "\n## {} {what}\n\n- Where: `{place}`\n- Solution: {solution}\n- Avoid: {avoid}\n",
        today()
    );
    add_to(LESSONS, "# Lessons\n", &repo, &text)?;
    let kinds = kinds_in(&repo.root, &place.file, &place.name);
    remember(&repo, "failed", kinds.iter().map(String::as_str));
    say(&format!("Wrote to {LESSONS}: {what}.{}", place.hint(&repo.root)));
    Ok(())
}

/// Shows all of them, the newest first.
pub fn list(dir: Option<&Path>) -> Result<(), String> {
    let lessons = parse(&read(&root_of(dir).join(LESSONS))?);
    if lessons.is_empty() {
        say("No lessons yet. At the end of a session, tell your agent: \"session-notes\"");
    }
    for lesson in lessons {
        say(&format!("{:<12}{}", lesson.date, wrap(&lesson.what, 12)));
        let parts =
            [("Where", lesson.place), ("Solution", lesson.solution), ("Avoid", lesson.avoid)];
        for (name, text) in parts.iter().filter(|(_, text)| !text.is_empty()) {
            say(&format!("  {name:<10}{}", wrap(text, 12)));
        }
        say("");
    }
    Ok(())
}

/// The lessons for an agent when a session starts.
pub fn at_start(repo: &Repository, git: &Git) -> Option<String> {
    let lessons: Vec<String> = own(repo, git).iter().filter_map(Lesson::short).collect();
    if lessons.is_empty() {
        return None;
    }
    let newest = lessons[..lessons.len().min(MAX_AT_START)].join("\n");
    Some(format!(
        "These are notes of the user about what went wrong in this repository before, from \
         {LESSONS}. Do not make the same mistakes again:\n{newest}"
    ))
}

/// The lessons about these files, for a commit that has to wait. Empty if there are none.
pub fn about(files: &[&str], repo: &Repository, git: &Git) -> String {
    let is_about = |lesson: &Lesson| {
        files.iter().any(|file| {
            let rest = lesson.place.strip_prefix(file);
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', ':']))
        })
    };
    let lessons = own(repo, git);
    let lessons = lessons.iter().filter(|lesson| is_about(lesson)).filter_map(Lesson::short);
    let lessons: Vec<String> = lessons.take(MAX_AT_PAUSE).collect();
    if lessons.is_empty() {
        return String::new();
    }
    format!("\nThis went wrong there before:\n{}", lessons.join("\n"))
}

/// The lessons that this user or their agent wrote. What is in Git can come from somebody else, and
/// then it could tell the agent anything. That is also true for a link or a submodule with the name
/// of our folder, and on Windows and macOS for a name with capital letters.
fn own(repo: &Repository, git: &Git) -> Vec<Lesson> {
    let lessons = parse(&read(&repo.root.join(LESSONS)).unwrap_or_default());
    if lessons.is_empty() {
        return lessons;
    }
    let in_git = git.run(&repo.root, "ls-files -- :(icase).understanding", &[]);
    if in_git.is_some_and(|files| files.is_empty()) { lessons } else { Vec::new() }
}

impl Lesson {
    /// In one line, without the solution, because that is in the code already. None if it does not
    /// say how to avoid the mistake.
    fn short(&self) -> Option<String> {
        if self.avoid.is_empty() {
            return None;
        }
        let [place, what, avoid] = [&self.place, &self.what, &self.avoid].map(|text| cut(text));
        let place = if place.is_empty() { place } else { format!("{place}: ") };
        Some(format!("- {place}{what}. Avoid: {avoid}"))
    }
}

fn cut(text: &str) -> String {
    let mut short: String = text.chars().take(MAX_LETTERS).collect();
    if short.len() < text.len() {
        short.push('…');
    }
    short
}

/// Reads the file, the newest lesson first. An agent without our program writes it by hand, so not
/// every line looks like ours.
fn parse(text: &str) -> Vec<Lesson> {
    let title = pattern(r"^##\s+(\d{4}-\d\d-\d\d)?\W*(.+?)\s*$");
    let part = pattern(r"(?i)^\s*[-*]\s+\W*(where|solution|avoid)\W*:\W*?([^\s*].*?)\s*$");
    let mut lessons: Vec<Lesson> = Vec::new();
    for line in text.lines() {
        if let Some(title) = title.captures(line) {
            let date = title.get(1).map_or("", |date| date.as_str()).to_string();
            lessons.push(Lesson { date, what: title[2].to_string(), ..Lesson::default() });
        } else if let Some(part) = part.captures(line)
            && let Some(lesson) = lessons.last_mut()
        {
            let text = part[2].to_string();
            match part[1].to_ascii_lowercase().as_str() {
                "where" => lesson.place = text.replace('`', ""),
                "solution" => lesson.solution = text,
                _ => lesson.avoid = text,
            }
        }
    }
    lessons.reverse();
    lessons
}
