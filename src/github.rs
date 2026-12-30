//! Shows in a pull request on GitHub what `own-your-code check --github` has found.
//!
//! When a step prints "::warning file=job.py,line=12::text", GitHub puts the text below this line of
//! the diff. Nothing here may fail, because then the pull request would fail too.

use std::collections::HashSet;
use std::env;
use std::fs::OpenOptions;
use std::io::Write;

use crate::reminder::{Finding, count, questions};
use crate::risk::{SETTINGS, question_about, rank};
use crate::say;

/// GitHub keeps only this many warnings of a step.
const MAX_WARNINGS: usize = 10;

/// `mistakes` are the ones in the settings of the project.
pub fn show(found: Result<Vec<Finding>, String>, mistakes: &[String]) {
    for mistake in mistakes {
        say(&format!("::warning file={SETTINGS},title=own-your-code::{}", escape(mistake)));
    }
    let room = MAX_WARNINGS.saturating_sub(mistakes.len());
    if let Err(problem) = found.and_then(|findings| show_all(&findings, room)) {
        say(&format!("::error title=own-your-code::{}", escape(&problem)));
    }
}

fn show_all(findings: &[Finding], room: usize) -> Result<(), String> {
    if findings.is_empty() {
        say("No high-risk changes found.");
        return Ok(());
    }
    for finding in riskiest_first(findings).into_iter().take(room) {
        let Finding { path, line, label, .. } = finding;
        say(&format!(
            "::warning file={},line={line},title=own-your-code: {}::{}",
            escape_value(path),
            escape_value(label),
            question_about(label)
        ));
    }
    let places = count(findings.len());
    if findings.len() > room {
        say(&format!(
            "::notice title=own-your-code::The diff shows the {room} riskiest of {places}. \
             The summary of this run has all of them."
        ));
    }
    write_summary(findings, &places)
}

/// Ten lines of the same kind in one file say less than one line of each kind in each file. So the
/// first of a kind in a file comes before all the others.
fn riskiest_first(findings: &[Finding]) -> Vec<&Finding> {
    let mut known = HashSet::new();
    let mut sorted: Vec<_> = findings
        .iter()
        .map(|finding| {
            (!known.insert((&finding.path, &finding.label)), rank(&finding.label), finding)
        })
        .collect();
    sorted.sort_by_key(|(is_known, rank, _)| (*is_known, *rank));
    sorted.into_iter().map(|(_, _, finding)| finding).collect()
}

/// The page of the run on GitHub shows what is in this file, as Markdown.
fn write_summary(findings: &[Finding], places: &str) -> Result<(), String> {
    let Some(file) = env::var_os("GITHUB_STEP_SUMMARY") else { return Ok(()) };
    let lines: Vec<_> =
        findings.iter().map(|finding| format!("{}  {}", finding.place, finding.label)).collect();
    let text = format!(
        "### own-your-code found high-risk code in {places}\n\n```diff\n{}\n```\n\nAsk yourself:\n{}\n",
        lines.join("\n"),
        questions(findings.iter().map(|finding| finding.label.as_str()))
    );
    let opened = OpenOptions::new().create(true).append(true).open(file);
    opened
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .map_err(|e| format!("Cannot write the summary: {e}"))
}

/// A line break would end the command.
fn escape(text: &str) -> String {
    text.replace('%', "%25").replace('\r', "%0D").replace('\n', "%0A")
}

/// Before the second "::", these two signs have a meaning too.
fn escape_value(text: &str) -> String {
    escape(text).replace(':', "%3A").replace(',', "%2C")
}
