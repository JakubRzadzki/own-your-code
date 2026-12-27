//! What counts as high risk: patterns for changed lines, and for the files they are in.

use regex::Regex;
use serde_json::Value;

/// Files that are never risky. A project can add its own with "ignore".
const IGNORED: &str = "*.md *.txt *.rst *.lock *-lock.* *.svg *.csv *.snap *.min.* \
    test/* tests/* */test/* */tests/* test_* */test_* *.test.* *.spec.* .own-your-code.json";

const COMMENT: &str = r#"^\s*(#|//|/\*|\*\s|--\s|<!--|""")"#;

/// What makes a changed line high risk. The first match wins.
/// `(?x)` is like re.VERBOSE in Python: spaces and line breaks are only there for the reader.
const RISKY_LINES: [(&str, &str); 6] = [
    (
        "writes or deletes data",
        r#"(?x)
        (?i: \b( insert\s+into | delete\s+from | merge\s+into | truncate\s+table | alter\s+table
            | drop\s+(table|column|database|index) | update\s+\S+\s+set )\b )
        | \.( saveAsTable | insertInto | writeTo | to_sql | bulk_create | deleteMany | delete_many
            | updateMany | update_many | delete_object | put_object )\(
        | mode\(\s*["'](append|overwrite)
        | \brm\s+-\w*r | \brmtree\( | \bos\.remove\( | \.unlink\("#,
    ),
    (
        "joins, deduplicates or aggregates",
        r#"(?x)
        \bJOIN\s+\w | \bGROUP\s+BY\b | (?i: \brow_number\b )
        | \b(dropDuplicates|drop_duplicates)\( | \.group_?[bB]y\( | \.merge\(\s*\w+\s*,
        | (^|[^"'])\.join\(\s*\w+\s*,"#,
    ),
    (
        "handles access or secrets",
        r"(?xi)
        password | passwd | secret | api_?key | access_?token | private_?key | \bjwt\b | \boauth
        | \biam\b | assume_?role | is_?admin | authori[sz]e | authenticate | \bpermissions?\s*[:=]",
    ),
    (
        "calculates money",
        r"(?xi)
        (^|[^a-z]) (price|cost|amount|invoice|refund|payment|billing|currency) s? ([^a-z]|$)",
    ),
    (
        "retries, locks or transactions",
        r"(?xi)
        \bretr(y|ies)\b | \block\( | \bmutex\b | \bsemaphore\b | \btransaction\b | \brollback\b
        | \bidempoten",
    ),
    ("gives an agent a tool", r"(?x) @tool\b | @\w+\.tool\b | \bregisterTool\( | \bserver\.tool\("),
];

/// Files where other lines count too: every line, or only those that match the last item.
const RISKY_FILES: [(&str, &str, &str); 3] = [
    ("changes the database schema", "*migrations/* *migration/*", ""),
    ("changes infrastructure", "*.tf *cloudformation*", ""),
    ("deploys or publishes", ".github/workflows/* *.gitlab-ci.yml", "(?i)deploy|publish"),
];

/// The patterns above, ready to use. Preparing them is the slowest part of the reminder.
pub struct Rules {
    high: Vec<Regex>,
    ignored: Vec<Regex>,
    comment: Regex,
    files: Vec<(&'static str, Vec<Regex>, Regex)>,
    lines: Vec<(&'static str, Regex)>,
}

impl Rules {
    /// `project` is the content of .own-your-code.json.
    pub fn new(project: &Value) -> Rules {
        let paths =
            |text: &str| -> Vec<Regex> { text.split(' ').filter_map(path_pattern).collect() };
        let from_project = |key: &str| -> Vec<Regex> {
            let items = project[key].as_array().cloned().unwrap_or_default();
            items.iter().filter_map(|item| path_pattern(item.as_str()?)).collect()
        };
        let mut ignored = paths(IGNORED);
        ignored.extend(from_project("ignore"));
        Rules {
            high: from_project("high"),
            ignored,
            comment: pattern(COMMENT),
            files: RISKY_FILES
                .map(|(label, files, line)| (label, paths(files), pattern(line)))
                .into(),
            lines: RISKY_LINES.map(|(label, line)| (label, pattern(line))).into(),
        }
    }

    /// Why this changed line is high risk. None if it is not.
    pub fn risk_of(&self, path: &str, text: &str) -> Option<&'static str> {
        let path_is = |patterns: &[Regex]| patterns.iter().any(|pattern| pattern.is_match(path));

        if text.trim().is_empty() {
            return None;
        }
        if path_is(&self.high) {
            return Some("marked as high risk in this project");
        }
        if path_is(&self.ignored) || self.comment.is_match(text) {
            return None;
        }
        for (label, paths, line) in &self.files {
            if path_is(paths) && line.is_match(text) {
                return Some(label);
            }
        }
        // os.path.join(a, b) puts a path together. Only a join of tables is risky.
        let text = text.replace("path.join(", "path(");
        for (label, line) in &self.lines {
            if line.is_match(&text) {
                return Some(label);
            }
        }
        None
    }
}

/// For the patterns that are written in this program. If one is broken, that is a bug.
pub fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("the pattern is valid")
}

/// Turns a path pattern into a regular expression, like fnmatch in Python: `*` is any text, also
/// with slashes, `?` is one character, `[ab]` is one of these and `[!ab]` is any other.
/// None if it makes no sense, for example "[z-a]".
fn path_pattern(text: &str) -> Option<Regex> {
    // Windows does not care about upper and lower case, or which slash it is.
    let (options, text) =
        if cfg!(windows) { ("(?si)", text.replace('\\', "/")) } else { ("(?s)", text.to_string()) };
    let mut regex = format!("{options}^");
    let mut rest = text.as_str();
    while let Some(letter) = rest.chars().next() {
        rest = &rest[letter.len_utf8()..];
        match letter {
            '*' => regex.push_str(".*"),
            '?' => regex.push('.'),
            '[' => {
                let (not, letters) = match rest.strip_prefix('!') {
                    Some(letters) => ("^", letters),
                    None => ("", rest),
                };
                // The "]" at the end, but in "[]a]" the first one is a letter like any other.
                match letters.char_indices().skip(1).find(|(_, letter)| *letter == ']') {
                    Some((end, _)) => {
                        // escape() also changes the "-" in "a-z".
                        let choice = regex::escape(&letters[..end]).replace(r"\-", "-");
                        regex.push_str(&format!("[{not}{choice}]"));
                        rest = &letters[end + 1..];
                    }
                    None => regex.push_str(r"\["),
                }
            }
            _ => regex.push_str(&regex::escape(&letter.to_string())),
        }
    }
    Regex::new(&format!("{regex}$")).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_patterns_work_like_fnmatch() {
        let matches = |text: &str, path: &str| path_pattern(text).is_some_and(|p| p.is_match(path));
        assert!(matches("src/*.py", "src/jobs/load.py"));
        assert!(!matches("src/*.py", "app/src/load.py"));
        assert!(matches("v?.sql", "v1.sql") && !matches("v?.sql", "v10.sql"));
        assert!(matches("[ab-d].py", "c.py") && !matches("[!ab-d].py", "c.py"));
        assert!(matches("[]].py", "].py") && matches("[x.py", "[x.py"));
        assert_eq!(matches("*.PY", "load.py"), cfg!(windows));
    }
}
