//! Finds the docstrings of a Python file. Whenever something is unclear, there are none: then their
//! lines are treated as code, and a risky one is still reported.

use std::collections::HashMap;

pub fn is_python(path: &str) -> bool {
    let name = path.to_ascii_lowercase();
    [".py", ".pyi", ".pyw"].iter().any(|ending| name.ends_with(ending))
}

/// The lines of all docstrings, by number and without the spaces at their end. A docstring is a
/// statement in triple quotes at the top of the file, or right after a `def` or `class` line.
pub fn docstring_lines(content: &[u8]) -> HashMap<usize, &str> {
    let Ok(text) = std::str::from_utf8(content) else { return HashMap::new() };
    let ranges = Scanner::new(text).docstrings().unwrap_or_default();
    let mut ranges = ranges.into_iter().peekable();
    let mut found = HashMap::new();
    for (index, line) in text.split('\n').enumerate() {
        let number = index + 1;
        while ranges.next_if(|(_, last)| *last < number).is_some() {}
        if ranges.peek().is_some_and(|(first, _)| *first <= number) {
            found.insert(number, line.trim_end());
        }
    }
    found
}

/// What is known about the statement that is being read.
#[derive(Default)]
struct Statement {
    /// How many names, strings and other characters it has so far.
    parts: usize,
    indent: usize,
    /// It starts with `def`, `async def` or `class`.
    is_definition: bool,
    starts_with_async: bool,
    ends_with_colon: bool,
    /// The first and last line of the string in triple quotes that it starts with.
    string: Option<(usize, usize)>,
}

struct Scanner<'a> {
    bytes: &'a [u8],
    at: usize,
    line: usize,
    line_start: usize,
    /// The closing brackets that are still to come.
    brackets: Vec<u8>,
    statement: Statement,
    /// The indent of the `def` or `class` that the next statement belongs to. None if the next
    /// statement cannot be a docstring. The file itself counts as -1.
    owner: Option<isize>,
    found: Vec<(usize, usize)>,
}

impl<'a> Scanner<'a> {
    fn new(text: &'a str) -> Scanner<'a> {
        let start = if text.starts_with('\u{feff}') { 3 } else { 0 };
        Scanner {
            bytes: text.as_bytes(),
            at: start,
            line: 1,
            line_start: start,
            brackets: Vec::new(),
            statement: Statement::default(),
            owner: Some(-1),
            found: Vec::new(),
        }
    }

    fn peek(&self, ahead: usize) -> u8 {
        self.bytes.get(self.at + ahead).copied().unwrap_or_default()
    }

    /// The first and last line of every docstring. None if this does not look like valid Python.
    fn docstrings(mut self) -> Option<Vec<(usize, usize)>> {
        while self.at < self.bytes.len() {
            match self.peek(0) {
                b' ' | b'\t' | b'\x0c' => self.at += 1,
                b'\r' | b'\n' => {
                    self.line_end()?;
                    if self.brackets.is_empty() {
                        self.end_statement();
                    }
                }
                b'#' => {
                    while self.at < self.bytes.len() && !matches!(self.peek(0), b'\r' | b'\n') {
                        self.at += 1;
                    }
                }
                b'\\' => {
                    self.at += 1;
                    self.line_end()?;
                }
                b'"' | b'\'' => self.string("")?,
                letter if is_name(letter) => self.name()?,
                symbol => self.symbol(symbol)?,
            }
        }
        self.end_statement();
        self.brackets.is_empty().then_some(self.found)
    }

    /// Goes past "\n" or "\r\n". For Python, "\r" alone ends a line too, but not for git.
    fn line_end(&mut self) -> Option<()> {
        self.at += match (self.peek(0), self.peek(1)) {
            (b'\n', _) => 1,
            (b'\r', b'\n') => 2,
            _ => return None,
        };
        self.line += 1;
        self.line_start = self.at;
        Some(())
    }

    /// Counts one more part of the statement.
    fn part(&mut self) {
        if self.statement.parts == 0 {
            self.statement.indent = self.at - self.line_start;
        }
        self.statement.parts += 1;
        self.statement.ends_with_colon = false;
    }

    fn end_statement(&mut self) {
        let statement = std::mem::take(&mut self.statement);
        // Empty lines and comments may stand in front of a docstring.
        if statement.parts == 0 {
            return;
        }
        let indent = statement.indent as isize;
        if let (Some(owner), Some(lines), 1) = (self.owner, statement.string, statement.parts)
            && (if owner < 0 { indent == 0 } else { indent > owner })
        {
            self.found.push(lines);
        }
        let opens_body = statement.is_definition && statement.ends_with_colon;
        self.owner = opens_body.then_some(indent);
    }

    fn name(&mut self) -> Option<()> {
        let bytes = self.bytes;
        let start = self.at;
        let length = bytes[start..].iter().take_while(|letter| is_name(**letter)).count();
        let name = std::str::from_utf8(&bytes[start..start + length]).ok()?;
        if matches!(self.peek(length), b'"' | b'\'') {
            let prefix = name.to_ascii_lowercase();
            let known = ["r", "u", "b", "br", "rb", "f", "fr", "rf", "t", "tr", "rt"];
            if known.contains(&prefix.as_str()) {
                return self.string(name);
            }
        }
        self.part();
        let statement = &mut self.statement;
        match (statement.parts, name) {
            (1, "async") => statement.starts_with_async = true,
            (1, "def" | "class") => statement.is_definition = true,
            (2, "def") => statement.is_definition = statement.starts_with_async,
            _ => {}
        }
        self.at += length;
        Some(())
    }

    fn string(&mut self, prefix: &str) -> Option<()> {
        self.part();
        self.at += prefix.len();
        let first_line = self.line;
        let quote = self.peek(0);
        let is_triple = self.peek(1) == quote && self.peek(2) == quote;
        let size = if is_triple { 3 } else { 1 };
        self.at += size;
        loop {
            // At the end of the file, the quote was never closed.
            match *self.bytes.get(self.at)? {
                b'\\' => {
                    self.at += 1;
                    if matches!(self.peek(0), b'\r' | b'\n') {
                        self.line_end()?;
                    } else {
                        self.at += 1;
                    }
                }
                b'\r' | b'\n' if is_triple => self.line_end()?,
                b'\r' | b'\n' => return None,
                letter if letter == quote => {
                    if !is_triple || (self.peek(1) == quote && self.peek(2) == quote) {
                        self.at += size;
                        break;
                    }
                    self.at += 1;
                }
                _ => self.at += 1,
            }
        }
        // Python does not take bytes and f-strings as docstrings.
        if is_triple && matches!(prefix, "" | "r" | "R" | "u" | "U") {
            self.statement.string.get_or_insert((first_line, self.line));
        }
        Some(())
    }

    fn symbol(&mut self, symbol: u8) -> Option<()> {
        self.part();
        match symbol {
            b'(' => self.brackets.push(b')'),
            b'[' => self.brackets.push(b']'),
            b'{' => self.brackets.push(b'}'),
            b')' | b']' | b'}' if self.brackets.pop() != Some(symbol) => return None,
            b':' => self.statement.ends_with_colon = self.brackets.is_empty(),
            // Not Python: a notebook, a template or a merge conflict in the middle of a string.
            b'$' | b'?' | b'`' | 0 => return None,
            _ => {}
        }
        self.at += 1;
        Some(())
    }
}

fn is_name(letter: u8) -> bool {
    letter.is_ascii_alphanumeric() || letter == b'_' || !letter.is_ascii()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(text: &str) -> Vec<usize> {
        let mut numbers: Vec<usize> = docstring_lines(text.as_bytes()).into_keys().collect();
        numbers.sort();
        numbers
    }

    #[test]
    fn finds_docstrings() {
        for (text, expected) in [
            ("\"\"\"a\nb\n\"\"\"\nx = 1\n", vec![1, 2, 3]),
            ("\u{feff}#!/bin/python\n\n'''a\nb'''", vec![3, 4]),
            ("\"\"\"a\r\nb\"\"\"\r\nx = 1\r\n", vec![1, 2]),
            ("def f():\n    # why\n\n    r\"\"\"a\"\"\"  # c\n    x()\n", vec![4]),
            ("async def f(\n    a: int = {1: 2}[1],\n) -> int:\n    '''a\n    '''\n", vec![4, 5]),
            (
                "class A(B):\n    \"\"\"a\"\"\"\n    def f(self): \\\n\n        '''b'''\n",
                vec![2, 5],
            ),
            ("\"\"\"a \\\"\"\" 'b' \"\"\n# )\n\"\"\"\n", vec![1, 2, 3]),
            ("x = f\"{d[\"a\"]}\"\ndef f():\n    \"\"\"a\"\"\"\n", vec![3]),
        ] {
            assert_eq!(numbers(text), expected, "{text}");
        }
    }

    #[test]
    fn other_strings_are_not_docstrings() {
        for text in [
            "x = \"\"\"a\nb\"\"\"\n",
            "run(\n\"\"\"a\nb\"\"\"\n)\n",
            "(\"\"\"a\nb\"\"\")\n",
            "import os\n\"\"\"a\nb\"\"\"\n",
            "\"\"\"a\nb\"\"\".run()\n",
            "\"\"\"a\nb\"\"\"; run()\n",
            "\"\"\"a\"\"\" \"\"\"b\"\"\"\n",
            "f\"\"\"a\n{run()}\"\"\"\n",
            "b\"\"\"a\nb\"\"\"\n",
            "\"a\"\n",
            "if x:\n    \"\"\"a\nb\"\"\"\n",
            "async with x:\n    \"\"\"a\nb\"\"\"\n",
            "def f(): return 1\n\"\"\"a\nb\"\"\"\n",
            "def f():\n    x = 1\n    \"\"\"a\nb\"\"\"\n",
            "def f():\n\"\"\"a\nb\"\"\"\n",
        ] {
            assert!(numbers(text).is_empty(), "{text}");
        }
    }

    #[test]
    fn a_file_that_cannot_be_parsed_has_no_docstrings() {
        for end in
            ["'''a\n", "x = 'a\n", "f(\n", "f(]\n", ")\n", "a \\ b\n", "a\rb\n", "$a\n", "'\\"]
        {
            assert!(numbers(&format!("\"\"\"a\nb\"\"\"\n{end}")).is_empty(), "{end}");
        }
        assert!(docstring_lines(b"\"\"\"a \xff\"\"\"\n").is_empty());
    }
}
