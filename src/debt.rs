//! What people did not understand: the list in .understanding/debt.md. It is their own, so git never
//! sees it.

use std::env;
use std::path::Path;

use chrono::{Days, Local, NaiveDate};

use crate::reminder::{Git, Repository, append, read};
use crate::risk::pattern;
use crate::say;

pub const DEBT: &str = ".understanding/debt.md";
/// How many days until the first review.
const FIRST_REVIEW: Days = Days::new(3);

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

    let (file, name) = split_place(&place);
    let file = path_in(&repo.root, start, file);
    let place = format!("{file} {name}");
    let place = place.trim();
    let today = today();
    let review = today + FIRST_REVIEW;
    add(&repo, &format!("- [ ] {today} | medium | `{place}` | {what} | review {review}\n"))?;
    let hint = if repo.root.join(&file).exists() {
        String::new()
    } else {
        format!(" There is no file {file} here yet, so check that this is its path.")
    };
    say(&format!("Wrote to {DEBT}: {place}. It comes back on {review}.{hint}"));
    Ok(())
}

/// Splits "refunds.py:12 refund()" into the file and the name. The number of the line is left out,
/// because it is wrong after the next commit.
fn split_place(place: &str) -> (&str, &str) {
    let parts = pattern(r"^(.*?\.\w+|\S+?)(:\d+(-\d+)?)?([:#\s]+(.+))?$").captures(place);
    let part = |number| Some(parts.as_ref()?.get(number)?.as_str());
    (part(1).unwrap_or(place), part(5).unwrap_or_default())
}

/// The path of a file from the root of the repository. The agent can stand in a folder inside of it.
fn path_in(root: &Path, start: &Path, file: &str) -> String {
    let full = start.join(file).canonicalize().ok();
    let inside = full.as_deref().zip(root.canonicalize().ok());
    let inside = inside.and_then(|(full, root)| full.strip_prefix(root).ok());
    inside.unwrap_or_else(|| Path::new(file)).display().to_string().replace('\\', "/")
}

/// Adds items to the list of the understanding-debt skill. It is private, so git must not see it.
pub fn add(repo: &Repository, items: &str) -> Result<(), String> {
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
    let today = today();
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
