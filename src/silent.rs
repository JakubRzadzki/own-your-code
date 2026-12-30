//! What fails without anybody noticing: the table in .understanding/silent-failures.md. An agent
//! knows what is open there, so that it fixes it when it changes the same place anyway.

use std::path::Path;

use crate::debt::{change_line, find_place, is_private, keep_private, one_line, root_of, today};
use crate::files;
use crate::lessons::{MAX_AT_PAUSE, MAX_AT_START, cut, is_in};
use crate::look::wrap;
use crate::reminder::{Git, PROGRAM, Repository, read};
use crate::risk::pattern;
use crate::say;

const SILENT: &str = ".understanding/silent-failures.md";
const TITLE: &str = "# Silent failures\n\n";
const HEAD: &str = "\
| # | Where | What goes wrong | What you see | What really happens | Fix | Status |
|---|---|---|---|---|---|---|
";
const COLUMNS: usize = 7;

/// One row of the table.
struct Failure {
    number: usize,
    /// Which line of the file it is, from 0.
    line: usize,
    /// That line without its last column, which is the status.
    start: String,
    /// The file and the function.
    place: String,
    what: String,
    seen: String,
    really: String,
    fix: String,
    is_open: bool,
}

/// Adds a row to the table. The parts have the order of its columns.
pub fn add(parts: [&str; 5], dir: Option<&Path>) -> Result<(), String> {
    let [place, what, seen, really, fix] = parts.map(one_line);
    if [&place, &what, &seen, &really, &fix].iter().any(|text| text.is_empty()) {
        return Err("Say what goes wrong, where, what you see then, what really happens and what \
                    fixes it, for example: own-your-code silent-failures \
                    \"an error of the source is thrown away\" --at \"jobs/load.py load()\" \
                    --seen \"the job ends without an error\" \
                    --really \"the day is missing in the report\" --fix \"let the error through\""
            .into());
    }
    let start = dir.unwrap_or_else(|| Path::new("."));
    let repo = Repository::at(start, &Git::plain()).ok_or("Not inside a Git repository.")?;
    let place = find_place(&place, &repo.root, start);

    keep_private(&repo)?;
    let file = repo.root.join(SILENT);
    let text = files::read(&file)?.unwrap_or_default();
    let failures = parse(&text);
    let number = failures.iter().map(|failure| failure.number).max().unwrap_or(0) + 1;
    let row = format!(
        "| {number} | `{place}` | {what} | {seen} | {really} | {fix} | open since {} |",
        today()
    );
    files::write_through_link(&file, with_row(&text, &failures, &row).as_bytes())?;
    say(&format!("Wrote to {SILENT}: number {number}, {what}.{}", place.hint(&repo.root)));
    Ok(())
}

/// Puts a row below the others. People may have written more below the table, so the end of the file
/// can be the wrong place.
fn with_row(text: &str, failures: &[Failure], row: &str) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let table = lines.iter().rposition(|line| line.trim_start().starts_with('|'));
    let Some(last) = failures.last().map(|failure| failure.line).or(table) else {
        let words = text.trim_end();
        let above = if words.is_empty() { TITLE.to_string() } else { format!("{words}\n\n") };
        return format!("{above}{HEAD}{row}\n");
    };
    let end = if lines[last].ends_with("\r\n") { "\r\n" } else { "\n" };
    let (above, below) = (lines[..=last].concat(), lines[last + 1..].concat());
    let gap = if above.ends_with('\n') { "" } else { end };
    format!("{above}{gap}{row}{end}{below}")
}

/// Somebody would notice it now.
pub fn fixed(number: usize, dir: Option<&Path>) -> Result<(), String> {
    close(number, "is fixed", &format!("fixed {}", today()), dir)
}

/// It may stay silent. Without the reason, the next search would report it again.
pub fn accepted(number: usize, why: &str, dir: Option<&Path>) -> Result<(), String> {
    let why = one_line(why);
    if why.is_empty() {
        return Err("Say why nobody has to notice it: own-your-code silent-failures \
                    --accepted 3 --why \"it is only a cache\""
            .into());
    }
    close(number, "may stay silent", &format!("accepted {}: {why}", today()), dir)
}

fn close(number: usize, result: &str, status: &str, dir: Option<&Path>) -> Result<(), String> {
    let file = root_of(dir).join(SILENT);
    let text = files::read(&file)?.unwrap_or_default();
    let open: Vec<Failure> = parse(&text).into_iter().filter(|failure| failure.is_open).collect();
    let failure = open.iter().find(|failure| failure.number == number).ok_or_else(|| {
        format!(
            "No open silent failure has the number {number}. `own-your-code silent-failures` \
             lists them."
        )
    })?;
    change_line(&file, &text, failure.line, &format!("{} {status} |", failure.start))?;
    let Failure { place, what, .. } = failure;
    say(&format!("Number {number} {result}: {place}, {what}. Still open: {}", open.len() - 1));
    Ok(())
}

/// Shows the open ones.
pub fn list(dir: Option<&Path>) -> Result<(), String> {
    let failures = parse(&read(&root_of(dir).join(SILENT))?);
    if failures.is_empty() {
        say("No silent failures are written down. Tell your agent: \"find the silent failures\"");
        return Ok(());
    }
    let open: Vec<&Failure> = failures.iter().filter(|failure| failure.is_open).collect();
    say(&format!("Open silent failures: {}\n", open.len()));
    for failure in &open {
        say(&format!("{:>4}  {}", failure.number, wrap(&failure.what, 6)));
        let parts = [
            ("Where", &failure.place),
            ("You see", &failure.seen),
            ("But", &failure.really),
            ("Fix", &failure.fix),
        ];
        for (name, text) in parts.iter().filter(|(_, text)| !text.is_empty()) {
            say(&format!("      {name:<9}{}", wrap(text, 15)));
        }
        say("");
    }
    say(&format!("Closed: {}. The whole table is in {SILENT}", failures.len() - open.len()));
    if !open.is_empty() {
        say("Tell your agent: \"fix the silent failures\"");
    }
    Ok(())
}

/// How many are open.
pub fn count_open(root: &Path) -> usize {
    let text = read(&root.join(SILENT)).unwrap_or_default();
    parse(&text).iter().filter(|failure| failure.is_open).count()
}

/// The open ones for an agent when a session starts.
pub fn at_start(repo: &Repository, git: &Git) -> Option<String> {
    let open = for_agents(repo, git);
    if open.is_empty() {
        return None;
    }
    let mut lines: Vec<String> = open.iter().take(MAX_AT_START).map(Failure::short).collect();
    if open.len() > MAX_AT_START {
        lines.push(format!("- and {} more in that file", open.len() - MAX_AT_START));
    }
    Some(format!(
        "When this goes wrong in this repository, nobody notices. These are notes of the user from \
         {SILENT}. If your task changes one of these places, fix it in the same step: first a test \
         that shows it, then the fix. Then run `{PROGRAM} silent-failures --fixed NUMBER`, and tell \
         the user about it.\n{}",
        lines.join("\n")
    ))
}

/// The open ones in these files, for a commit that has to wait, and how to close them with this
/// program. Empty if there are none.
pub fn about(files: &[&str], program: &str, repo: &Repository, git: &Git) -> String {
    let open = for_agents(repo, git);
    let open = open.iter().filter(|failure| is_in(&failure.place, files));
    let lines: Vec<String> = open.take(MAX_AT_PAUSE).map(Failure::short).collect();
    if lines.is_empty() {
        return String::new();
    }
    format!(
        "\nWhen this goes wrong there, nobody notices. If one of these is fixed now, run {program} \
         silent-failures --fixed NUMBER:\n{}",
        lines.join("\n")
    )
}

fn for_agents(repo: &Repository, git: &Git) -> Vec<Failure> {
    let mut open = parse(&read(&repo.root.join(SILENT)).unwrap_or_default());
    open.retain(|failure| failure.is_open);
    if open.is_empty() || is_private(repo, git) { open } else { Vec::new() }
}

impl Failure {
    /// In one line, with what an agent needs to fix it.
    fn short(&self) -> String {
        let [place, what, fix] = [&self.place, &self.what, &self.fix].map(|text| cut(text));
        let place = if place.is_empty() { place } else { format!("{place}: ") };
        let fix = if fix.is_empty() { fix } else { format!(" Fix: {fix}") };
        format!("- {}: {place}{what}.{fix}", self.number)
    }
}

/// Reads the table. People and agents also change it by hand, so not every row looks like ours.
fn parse(text: &str) -> Vec<Failure> {
    let border = pattern(r"\\.|\|"); // "\|" belongs to the text of a cell
    let digits = pattern(r"\d+");
    let closed = pattern(r"(?i)^\W*(fixed|accepted|closed|done)\b");
    let rows = text.lines().enumerate().filter_map(|(line, row)| {
        let row = row.trim();
        let row = if row.ends_with('|') { row.to_string() } else { format!("{row} |") };
        let borders = border.find_iter(&row).filter(|found| found.as_str() == "|");
        let borders: Vec<usize> = borders.map(|found| found.start()).collect();
        let cells = borders.windows(2).map(|pair| row[pair[0] + 1..pair[1]].trim());
        let cells: Vec<String> = cells.map(|cell| cell.replace(r"\|", "|")).collect();

        let number = digits.find(cells.first()?)?.as_str().parse().ok()?;
        let cell = |column: usize| cells.get(column).cloned().unwrap_or_default();
        let has_status = cells.len() >= COLUMNS;
        let start = if has_status {
            row[..=borders[borders.len() - 2]].to_string()
        } else {
            row.clone() + &"  |".repeat(COLUMNS - 1 - cells.len())
        };
        let failure = Failure {
            number,
            line,
            start,
            place: cell(1).replace('`', ""),
            what: cell(2),
            seen: cell(3),
            really: cell(4),
            fix: cell(5),
            is_open: !has_status || !closed.is_match(cells.last()?),
        };
        Some(failure).filter(|failure| !failure.what.is_empty())
    });
    rows.collect()
}
