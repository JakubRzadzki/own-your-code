//! How risky code fails, and what prevents it. The skills read the same file, so people and agents
//! learn the same.

use std::cmp::Reverse;
use std::path::Path;

use crate::debt::root_of;
use crate::look::wrap;
use crate::risk::{pattern, question_about};
use crate::say;
use crate::stats::last_90_days;

const FAILURES: &str = include_str!("../plugin/skills/explain-back/failures.md");

/// A part of that file: everything about one kind of risk.
struct Kind {
    name: &'static str,
    /// What goes wrong, what prevents it, and how to test it.
    failures: Vec<[&'static str; 3]>,
    /// Something that really happened.
    story: &'static str,
}

fn kinds() -> Vec<Kind> {
    let kinds = FAILURES.split("\n## ").skip(1).map(|part| {
        let rows = part.lines().filter(|line| line.starts_with("| ")).skip(1);
        let cells = |row: &'static str| {
            let mut cells = row.trim_matches('|').split('|').map(str::trim);
            [(); 3].map(|()| cells.next().unwrap_or_default())
        };
        Kind {
            name: part.lines().next().unwrap_or_default(),
            failures: rows.map(cells).collect(),
            story: part
                .lines()
                .find_map(|line| line.strip_prefix("It happened: "))
                .unwrap_or_default(),
        }
    });
    kinds.collect()
}

/// Shows how code with one kind of risk fails. A part of its name is enough, and without a name
/// this lists all of them.
pub fn learn(name: &str, dir: Option<&Path>) -> Result<(), String> {
    let mut kinds = kinds();
    if name.is_empty() {
        list(&mut kinds, dir);
        return Ok(());
    }
    let name = name.to_lowercase();
    let found: Vec<_> = kinds.iter().filter(|kind| kind.name.contains(&name)).collect();
    if found.is_empty() {
        let names: Vec<_> = kinds.iter().map(|kind| format!("  {}", kind.name)).collect();
        let names = names.join("\n");
        return Err(format!("No kind of risk is called \"{name}\". Take one of these:\n{names}"));
    }
    for kind in found {
        show(kind);
    }
    Ok(())
}

/// What failed or was missed most comes first.
fn list(kinds: &mut [Kind], dir: Option<&Path>) {
    let known = last_90_days(&root_of(dir)).unwrap_or_default();
    let missed =
        |kind: &Kind| known.get(kind.name).map_or(0, |[failed, missed, ..]| failed + missed);
    kinds.sort_by_key(|kind| Reverse(missed(kind)));
    let is_new = missed(&kinds[0]) == 0;

    let example = if is_new { "money" } else { kinds[0].name };
    say(&format!(
        "How risky code fails, and what prevents it. Take one: own-your-code learn {example}\n"
    ));
    for kind in kinds.iter() {
        let number = Some(missed(kind)).filter(|number| *number > 0);
        let number = number.map(|number| number.to_string()).unwrap_or_default();
        say(&format!("{number:>5}  {:<35}{}", kind.name, question_about(kind.name)));
    }
    if !is_new {
        say("\nThe numbers say how often it failed or you missed it in the last 90 days.");
    }
}

fn show(kind: &Kind) {
    say(&wrap(&format!("{}: {}", kind.name, question_about(kind.name)), 0));
    say("");
    for cells in &kind.failures {
        let links: Vec<_> = cells.iter().filter_map(|cell| link_in(cell)).collect();
        let [failure, pattern, test] = cells.map(without_link);
        say(&format!("  {}", wrap(&failure, 2)));
        say(&format!("    Prevent it  {}", wrap(&pattern, 16)));
        for link in links {
            say(&format!("                {link}"));
        }
        say(&format!("    Test it     {}\n", wrap(&test, 16)));
    }
    say(&format!("It happened\n  {}", wrap(&without_link(kind.story), 2)));
    say(&format!("  {}\n", link_in(kind.story).unwrap_or_default()));
}

/// The source behind a text, which looks like "Send it twice ([AWS](https://aws.amazon.com))".
const LINK: &str = r" \(\[[^\]]+\]\((https://[^)]+)\)\)";

fn link_in(text: &'static str) -> Option<&'static str> {
    Some(pattern(LINK).captures(text)?.get(1)?.as_str())
}

fn without_link(text: &str) -> String {
    pattern(LINK).replace(text, "").into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::risk::QUESTIONS;

    #[test]
    fn every_kind_of_risk_has_its_part() {
        let names: Vec<_> = kinds().iter().map(|kind| kind.name).collect();
        let known = QUESTIONS.iter().map(|(label, _)| *label).chain(["other"]);
        assert_eq!(names, known.collect::<Vec<_>>());
    }

    #[test]
    fn every_part_is_complete() {
        for kind in kinds() {
            assert!(link_in(kind.story).is_some(), "{} has no story with a source", kind.name);
            for cells in kind.failures {
                assert!(cells.iter().all(|cell| !cell.is_empty()), "an empty cell: {cells:?}");
            }
        }
        let rows = FAILURES.lines().filter(|line| line.starts_with('|'));
        assert!(rows.clone().all(|row| row.matches('|').count() == 4), "a | inside of a cell");
    }
}
