//! What people did not understand: the list in .understanding/debt.md. It is their own, so git never
//! sees it.

use std::path::{Path, PathBuf};
use std::{env, fmt, fs};

use chrono::{Days, Local, NaiveDate};

use crate::files;
use crate::reminder::{Git, Repository, append, read};
use crate::risk::pattern;
use crate::say;
use crate::stats::{kinds_in, remember};

pub const DEBT: &str = ".understanding/debt.md";
/// How many days until the next review, after 0, 1 or 2 right answers in a row. A third one closes
/// the item.
const PAUSES: [u64; 3] = [3, 14, 60];

/// The date of today. Tests set another one, because nobody waits 60 days for a test.
pub fn today() -> NaiveDate {
    let set = env::var("OWN_YOUR_CODE_TODAY").ok().and_then(|day| day.parse().ok());
    set.unwrap_or_else(|| Local::now().date_naive())
}

/// Every item of the list is one line, and "|" separates its columns.
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").replace('|', "/")
}

/// Writes down what somebody got wrong about a piece of code, so that it comes back for a review.
pub fn missed(place: &str, what: &str, dir: Option<&Path>) -> Result<(), String> {
    let (place, what) = (one_line(place).replace('`', ""), one_line(what));
    if place.is_empty() || what.is_empty() {
        return Err("Say where it is and what was wrong, for example: own-your-code missed \
                    --at \"refunds.py refund()\" \"a retry pays the user twice\""
            .into());
    }
    let start = dir.unwrap_or_else(|| Path::new("."));
    let repo = Repository::at(start, &Git::plain()).ok_or("Not inside a Git repository.")?;

    let place = find_place(&place, &repo.root, start);
    let today = today();
    let review = today + Days::new(PAUSES[0]);
    add(&repo, &format!("- [ ] {today} | medium | `{place}` | {what} | review {review}\n"))?;
    let kinds = kinds_in(&repo.root, &place.file, &place.name);
    remember(&repo, "missed", kinds.iter().map(String::as_str));
    let hint = place.hint(&repo.root);
    say(&format!("Wrote to {DEBT}: {place}. It comes back on {review}.{hint}"));
    Ok(())
}

/// Where a piece of code is.
pub struct Place {
    /// The path from the root of the repository.
    pub file: String,
    /// The function, or whatever somebody wrote after the file.
    pub name: String,
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(format!("{} {}", self.file, self.name).trim())
    }
}

impl Place {
    pub fn hint(&self, root: &Path) -> String {
        if root.join(&self.file).exists() {
            return String::new();
        }
        format!(" There is no file {} here yet, so check that this is its path.", self.file)
    }
}

/// Reads a place like "refunds.py:12 refund()". The agent can stand in a folder inside of the
/// repository.
pub fn find_place(text: &str, root: &Path, start: &Path) -> Place {
    let text = text.replace('`', "");
    let (file, name) = split_place(text.trim());
    Place { file: path_in(root, start, file), name: name.to_string() }
}

/// Splits "refunds.py:12 refund()" into the file and the name. The number of the line is left out,
/// because it is wrong after the next commit.
fn split_place(place: &str) -> (&str, &str) {
    let parts = pattern(r"^(.*?\.\w+|\S+?)(:\d+(-\d+)?)?([:#\s]+(.+))?$").captures(place);
    let part = |number| Some(parts.as_ref()?.get(number)?.as_str());
    (part(1).unwrap_or(place), part(5).unwrap_or_default())
}

/// The path of a file from the root of the repository.
fn path_in(root: &Path, start: &Path, file: &str) -> String {
    let full = start.join(file).canonicalize().ok();
    let inside = full.as_deref().zip(root.canonicalize().ok());
    let inside = inside.and_then(|(full, root)| full.strip_prefix(root).ok());
    inside.unwrap_or_else(|| Path::new(file)).display().to_string().replace('\\', "/")
}

/// How the review of an item ended.
pub enum Answer {
    Right,
    Wrong,
    /// Nobody can answer, because the code does not exist any more.
    Gone,
}

/// Writes down how the review of an item ended, and works out when it comes back.
pub fn answer(number: usize, answer: Answer, dir: Option<&Path>) -> Result<(), String> {
    let file = root_of(dir).join(DEBT);
    let text = files::read(&file)?.unwrap_or_default();
    let reviews = reviews(&text);
    let item = reviews.iter().find(|item| item.number == number).ok_or_else(|| {
        format!("There is no item {number} to review. `own-your-code review` shows the numbers.")
    })?;
    let today = today();
    let again = |right: usize| {
        let day = today + Days::new(PAUSES[right]);
        let after = match right {
            0 => String::new(),
            1 => " after 1 right answer".to_string(),
            _ => format!(" after {right} right answers"),
        };
        (format!("{} | review {day}{after}", item.start), format!("comes back on {day}"))
    };
    let close = |why: &str, result: &str| {
        (format!("{} ({why} {today})", item.start.replacen("[ ]", "[x]", 1)), result.to_string())
    };
    let (line, result) = match answer {
        Answer::Right if item.day > today => {
            let day = item.day;
            return Err(format!("Item {number} comes back on {day}. Until then, nothing counts."));
        }
        Answer::Right if item.right + 1 < PAUSES.len() => again(item.right + 1),
        Answer::Right => close("paid", "closed after 3 right answers in a row"),
        Answer::Wrong => again(0),
        Answer::Gone => close("gone", "closed, because the code is gone"),
    };
    change_line(&file, &text, item.line, &line)?;
    say(&format!("{}: {result}. The note was: {}", item.place, item.note));
    Ok(())
}

/// Lists what comes back today, but not the notes, because they are the answers.
pub fn review(dir: Option<&Path>) -> Result<(), String> {
    let root = root_of(dir);
    let text = files::read(&root.join(DEBT))?.unwrap_or_default();
    let reviews = reviews(&text);
    let today = today();
    let due: Vec<_> = reviews.iter().filter(|item| item.day <= today).collect();
    if due.is_empty() {
        say(&match reviews.iter().map(|item| item.day).min() {
            Some(day) => format!("Nothing to review today. The next one comes back on {day}."),
            None => "Nothing to review.".to_string(),
        });
        return Ok(());
    }
    say(&format!("{} to review:\n", things(due.len())));
    let mut gone = None;
    for item in due {
        let mut hint = "";
        if !is_there(&root, item.place) {
            hint = " (not there any more)";
            gone = gone.or(Some(item.number));
        }
        say(&format!("{:>4}  {}{hint}", item.number, item.place));
    }
    say(&format!(
        "\nWhat does this code do, and how can it fail? The notes in {DEBT} are the answers, so look \
         at them last.\nOr let your agent ask you: \"review my understanding debt\""
    ));
    if let Some(number) = gone {
        say(&format!(
            "If the code did not only move, close its item: own-your-code review --gone {number}"
        ));
    }
    Ok(())
}

/// How many items come back today.
pub fn due_today(root: &Path) -> usize {
    let text = read(&root.join(DEBT)).unwrap_or_default();
    let today = today();
    reviews(&text).iter().filter(|item| item.day <= today).count()
}

pub fn things(number: usize) -> String {
    if number == 1 { "1 thing".to_string() } else { format!("{number} things") }
}

/// An open item that comes back, like
/// - [ ] 2026-12-30 | medium | `refunds.py refund()` | a retry pays the user twice | review 2027-01-02
struct Review<'a> {
    /// Its place in the list. Closed items count too, so an item always keeps its number.
    number: usize,
    /// Where its line is in the file, from 0.
    line: usize,
    /// The line without its last column.
    start: &'a str,
    place: &'a str,
    note: &'a str,
    day: NaiveDate,
    /// How many answers in a row were right.
    right: usize,
}

fn reviews(text: &str) -> Vec<Review<'_>> {
    let review = pattern(r"(?i)^\s*review:?\s+(\S+)(\s+after\s+(\d)\s+right\s+answers?)?\s*$");
    let lines = text.lines().enumerate();
    let items = lines.filter_map(|(line, text)| Some((line, text, read_item(text)?)));
    let reviews = items.zip(1..).filter_map(|((line, text, (is_open, _)), number)| {
        let (start, last) = text.rsplit_once('|').filter(|_| is_open)?;
        let review = review.captures(last)?;
        let day = review[1].parse().ok()?;
        let right = review.get(3).and_then(|right| right.as_str().parse().ok()).unwrap_or(0);
        let start = start.trim_end();
        let mut columns = start.splitn(4, '|').skip(2).map(str::trim);
        let place = columns.next()?.trim_matches('`');
        let note = columns.next().unwrap_or("there is none");
        Some(Review { number, line, start, place, note, day, right })
    });
    reviews.collect()
}

/// Is the code still there? Of a name like "Refund.pay_back(user)", the last word has to be in the
/// file.
fn is_there(root: &Path, place: &str) -> bool {
    let (file, name) = split_place(place);
    let Ok(content) = fs::read(root.join(file)) else { return false };
    let content = String::from_utf8_lossy(&content);
    let last_word = pattern(r"(\w+)\W*$");
    let name = name.split('(').next().unwrap_or_default();
    let mut words = name.split_whitespace().filter_map(|part| last_word.captures(part));
    name.is_empty() || words.any(|word| pattern(&format!(r"\b{}\b", &word[1])).is_match(&content))
}

/// Changes one line of the list, and nothing else in the file.
pub fn change_line(file: &Path, text: &str, line: usize, new: &str) -> Result<(), String> {
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
    let end = &lines[line][lines[line].trim_end_matches(['\r', '\n']).len()..];
    let new = format!("{new}{end}");
    lines[line] = &new;
    files::write_through_link(file, lines.concat().as_bytes())
}

/// The folder with the list: the root of the repository, or this folder if there is none.
pub fn root_of(dir: Option<&Path>) -> PathBuf {
    let start = dir.unwrap_or_else(|| Path::new("."));
    Repository::at(start, &Git::plain()).map_or_else(|| start.to_path_buf(), |repo| repo.root)
}

/// Is this item open, and what comes after the box? None if the line is not an item.
fn read_item(line: &str) -> Option<(bool, &str)> {
    let (mark, rest) = line.trim().strip_prefix("- [")?.split_once("] ")?;
    match mark {
        " " => Some((true, rest)),
        "x" | "X" => Some((false, rest)),
        _ => None,
    }
}

/// Adds items to the list of the understanding-debt skill.
pub fn add(repo: &Repository, items: &str) -> Result<(), String> {
    add_to(DEBT, "# Understanding debt\n\n", repo, items)
}

/// Adds lines to a file in .understanding, with a heading if it is new.
pub fn add_to(file: &str, heading: &str, repo: &Repository, lines: &str) -> Result<(), String> {
    keep_private(repo)?;
    let file = repo.root.join(file);
    let heading = if read(&file)?.is_empty() { heading } else { "" };
    append(&file, &format!("{heading}{lines}"))
}

/// The folder .understanding is private, so git must not see it.
pub fn keep_private(repo: &Repository) -> Result<(), String> {
    let git = Git::plain();
    let exclude = git
        .run(&repo.root, "rev-parse --git-path info/exclude", &[])
        .ok_or("Cannot ask git where info/exclude is")?;
    let exclude = repo.root.join(exclude.trim());
    if !read(&exclude)?.lines().any(|line| line.trim() == ".understanding/") {
        append(&exclude, ".understanding/\n")?;
    }
    Ok(())
}

/// Did this user or their agent write what is in .understanding? What is in Git can come from
/// somebody else, and then it could tell the agent anything. That is also true for a link or a
/// submodule with the name of our folder, and on Windows and macOS for a name with capital letters.
pub fn is_private(repo: &Repository, git: &Git) -> bool {
    let in_git = git.run(&repo.root, "ls-files -- :(icase).understanding", &[]);
    in_git.is_some_and(|files| files.is_empty())
}

/// Lists open items in `.understanding/debt.md`, high risk first then oldest first, with a 30-day
/// summary.
pub fn debt(dir: Option<&Path>) -> Result<(), String> {
    let text = read(&root_of(dir).join(DEBT))?;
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
    let today = today();
    let cutoff = today.checked_sub_days(Days::new(30)).unwrap_or(today);
    let mut open = Vec::new();
    let mut opened_30d = 0;
    let mut paid_30d = 0;

    for line in text.lines() {
        let trimmed = line.trim();
        let Some((is_open, rest)) = read_item(trimmed) else { continue };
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
