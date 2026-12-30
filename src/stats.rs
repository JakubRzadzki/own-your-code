//! What failed, and what people missed, explained and skipped: .understanding/history.tsv and its
//! summary. It shows them with which kind of risk they have the most trouble.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashSet};
use std::ops::Range;
use std::path::Path;

use chrono::{Days, NaiveDate};

use crate::debt::{add_to, root_of, today};
use crate::reminder::{Repository, find, read};
use crate::risk::pattern;
use crate::say;

const HISTORY: &str = ".understanding/history.tsv";
/// The columns of the summary.
const EVENTS: [&str; 4] = ["failed", "missed", "explained", "skipped"];

/// Writes down what happened to code with these kinds of risk, with one line for each of them. If
/// that does not work, it is no reason to stop anything.
pub fn remember<'a>(repo: &Repository, event: &str, kinds: impl Iterator<Item = &'a str>) {
    let today = today();
    let mut known = HashSet::new();
    let lines = kinds.filter(|kind| known.insert(*kind));
    let lines: String = lines.map(|kind| format!("{today}\t{event}\t{kind}\n")).collect();
    if let Err(problem) = add_to(HISTORY, "date\tevent\tkind of risk\n", repo, &lines) {
        eprintln!("Warning: `own-your-code stats` will not count this. {problem}");
    }
}

/// The kinds of risk in a function. A pause knows them, but `missed` can be about any code.
pub fn kinds_in(root: &Path, file: &str, name: &str) -> Vec<String> {
    let file = root.join(file);
    let lines = lines_of(&read(&file).unwrap_or_default(), name);
    let found = find(&[file], false, None, Some(root), &mut Vec::new()).unwrap_or_default();
    let found = found.into_iter().filter(|risk| lines.contains(&risk.line));
    let kinds: Vec<String> = found.map(|risk| risk.label).collect();
    if kinds.is_empty() { vec!["other".to_string()] } else { kinds }
}

/// The numbers of the lines of a function. Without a name, or if it is not there, they are those of
/// the whole file.
fn lines_of(code: &str, name: &str) -> Range<usize> {
    let lines: Vec<&str> = code.lines().collect();
    let name = name.split('(').next().unwrap_or_default();
    let whole_file = 1..lines.len() + 1;
    let Some(last_word) = pattern(r"(\w+)\W*$").captures(name) else { return whole_file };
    let last_word = pattern(&format!(r"\b{}\b", &last_word[1]));

    let depth = |line: &str| line.len() - line.trim_start().len();
    // How many lines below this one belong to it: they are indented more, or begin with a bracket.
    let below = |start: usize| {
        let own = depth(lines[start]);
        let belongs = |line: &&&str| {
            let text = line.trim_start();
            let is_bracket = text.starts_with(['{', '}', ')', ']']);
            text.is_empty() || depth(line) > own || (depth(line) == own && is_bracket)
        };
        let below: Vec<_> = lines[start + 1..].iter().take_while(belongs).collect();
        below.iter().rposition(|line| !line.trim().is_empty()).map_or(0, |last| last + 1)
    };
    // The name can also be in a comment, a decorator or a call. Nothing belongs to those lines.
    let named = (0..lines.len()).filter(|line| last_word.is_match(lines[*line]));
    let start = named.min_by_key(|line| (below(*line) == 0, depth(lines[*line])));
    start.map_or(whole_file, |start| start + 1..start + 2 + below(start))
}

/// How often each kind of risk failed, or was missed, explained or skipped, in the last 90 days.
pub fn last_90_days(root: &Path) -> Result<BTreeMap<String, [usize; EVENTS.len()]>, String> {
    let text = read(&root.join(HISTORY))?;
    let start = today() - Days::new(90);
    let mut kinds: BTreeMap<String, [usize; EVENTS.len()]> = BTreeMap::new();
    for line in text.lines() {
        let columns: Vec<&str> = line.splitn(3, '\t').collect();
        let [day, event, kind] = columns[..] else { continue };
        let is_new = day.parse::<NaiveDate>().is_ok_and(|day| day >= start);
        if is_new && let Some(event) = EVENTS.iter().position(|known| *known == event) {
            kinds.entry(kind.to_string()).or_default()[event] += 1;
        }
    }
    Ok(kinds)
}

/// Sums up the last 90 days. What failed or was missed most comes first.
pub fn stats(dir: Option<&Path>) -> Result<(), String> {
    let kinds = last_90_days(&root_of(dir))?;
    if kinds.is_empty() {
        say("Nothing failed, and nothing was missed, explained or skipped in the last 90 days.");
        return Ok(());
    }

    let mut kinds: Vec<_> = kinds.into_iter().collect();
    kinds.sort_by_key(|(_, [failed, missed, ..])| Reverse(failed + missed));
    say("The last 90 days. The kind of risk that failed or that you missed most comes first:\n");
    say("failed  missed  explained  skipped");
    for (kind, [failed, missed, explained, skipped]) in kinds {
        say(&format!("{failed:>6}  {missed:>6}  {explained:>9}  {skipped:>7}  {kind}"));
    }
    Ok(())
}
