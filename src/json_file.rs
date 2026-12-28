//! Puts our hook into a JSON file that belongs to another program, and takes it out again.
//!
//! Writing such a file anew from parsed data would lose how its owner laid it out. So we look for
//! the right place in the text and change only that: every other byte stays as it is.

use serde_json::{Deserializer, Value};

/// One item of a JSON object or list, and where it is in the text.
struct Item {
    /// Empty in a list.
    key: String,
    value: Value,
    /// Where the item begins: at its key, or in a list at its value.
    start: usize,
    value_start: usize,
    end: usize,
}

/// The way from the outside to an item: where an object or list opens and the number of the item in
/// it, then the same one level deeper, and so on.
type Way = Vec<(usize, usize)>;

/// The text with our hook in it. Nothing changes if the hook is there and up to date.
/// None if the text is not JSON or has a different shape than we expect.
pub fn add(text: &str, hook: &Value) -> Option<String> {
    let ways = find_ours(text, hook)?;
    let mut text = text.to_string();
    let expected_event =
        hook["hooks"].as_object().and_then(|events| events.keys().next()).map(String::as_str);
    let keep = ways.iter().position(|way| {
        let event_key = &items(&text, way[1].0)[way[1].1].key;
        expected_event == Some(event_key.as_str())
    });
    // From the last to the first, so that the positions of the earlier ones stay right.
    for (number, way) in ways.iter().enumerate().rev() {
        if keep == Some(number) {
            update(&mut text, way, hook);
        } else {
            cut(&mut text, way);
        }
    }
    if keep.is_none() {
        let open = skip(&text, 0, "");
        merge(&mut text, open, hook);
    }
    Some(text)
}

/// The text without our hook. None as above.
pub fn remove(text: &str, hook: &Value) -> Option<String> {
    let ways = find_ours(text, hook)?;
    let mut text = text.to_string();
    for way in ways.iter().rev() {
        cut(&mut text, way);
    }
    Some(text)
}

/// Is our hook in the text?
pub fn contains(text: &str, hook: &Value) -> bool {
    find_ours(text, hook).is_some_and(|ways| !ways.is_empty())
}

/// Do two files say the same apart from our hook? The layout does not count.
pub fn same_without_hook(one: &str, other: &str, hook: &Value) -> bool {
    // First add it to both: taking it out again also takes the empty lists around it.
    let without = |text: &str| -> Option<Value> {
        let text = remove(&add(text, hook)?, hook)?;
        serde_json::from_str(&text).ok()
    };
    without(one).is_some_and(|one| Some(one) == without(other))
}

/// Has somebody pasted our hook into a file that we cannot read, for example because of comments?
/// Ignores hooks that are commented out with `//` or `/* ... */`.
pub fn is_pasted(text: &str) -> bool {
    serde_json::from_str::<Value>(text).is_err() && calls_us(&strip_comments(text))
}

fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    while let Some(ch) = chars.next() {
        if in_string {
            out.push(ch);
            if ch == '\\' {
                if let Some(escaped) = chars.next() {
                    out.push(escaped);
                }
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match (ch, chars.peek().copied()) {
            ('"', _) => {
                in_string = true;
                out.push(ch);
            }
            ('/', Some('/')) => {
                chars.next();
                for next in chars.by_ref() {
                    if next == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            ('/', Some('*')) => {
                chars.next();
                let mut prev = '\0';
                for next in chars.by_ref() {
                    if prev == '*' && next == '/' {
                        break;
                    }
                    prev = next;
                }
            }
            _ => out.push(ch),
        }
    }
    out
}

/// Does this start our program? The name alone does not say much: it is also in the path of a script
/// in a clone of our repository. `text` is a command, or a whole file with \\ in its paths.
pub fn calls_us(text: &str) -> bool {
    text.replace(r"\\", "/").replace('\\', "/").contains(".own-your-code/bin/own-your-code")
}

/// The ways to all our hooks.
fn find_ours(text: &str, hook: &Value) -> Option<Vec<Way>> {
    let file: Value = serde_json::from_str(text).ok()?;
    if !has_shape_of(hook, &file) {
        return None;
    }
    let mut found = Vec::new();
    let open = skip(text, 0, "");
    for (number, item) in items(text, open).iter().enumerate() {
        if item.key == "hooks" {
            for (event_number, event) in items(text, item.value_start).iter().enumerate() {
                let way = vec![(open, number), (item.value_start, event_number)];
                search(text, event.value_start, &way, &mut found);
            }
        }
    }
    Some(found)
}

/// Looks for our hook in the object or list that opens at `open`, and in everything inside it.
fn search(text: &str, open: usize, way: &Way, found: &mut Vec<Way>) {
    for (number, item) in items(text, open).iter().enumerate() {
        let mut way = way.clone();
        way.push((open, number));
        let command = item.value["command"].as_str().unwrap_or_default();
        if calls_us(command) {
            found.push(way);
        } else {
            search(text, item.value_start, &way, found);
        }
    }
}

/// Does the file have objects and lists where our hook needs them, or nothing yet?
fn has_shape_of(hook: &Value, file: &Value) -> bool {
    match (hook, file) {
        (Value::Object(hook), Value::Object(file)) => hook
            .iter()
            .all(|(key, inner)| file.get(key).is_none_or(|theirs| has_shape_of(inner, theirs))),
        (Value::Array(_), Value::Array(_)) => true,
        (Value::Object(_) | Value::Array(_), _) => false,
        _ => true,
    }
}

/// Adds what is missing: keys to an object, one more item to a list. Everything there stays.
fn merge(text: &mut String, open: usize, hook: &Value) {
    match hook {
        Value::Object(hook) => {
            for (key, inner) in hook {
                // When a key is there twice, programs take the last one.
                match items(text, open).iter().rfind(|item| item.key == *key) {
                    Some(item) => merge(text, item.value_start, inner),
                    None => append(text, open, key, inner),
                }
            }
        }
        Value::Array(hook) => append(text, open, "", &hook[0]),
        _ => {}
    }
}

/// Adds an item at the end of the object or list that opens at `open`, laid out like the others.
fn append(text: &mut String, open: usize, key: &str, value: &Value) {
    let items = items(text, open);
    let key = if key.is_empty() { String::new() } else { format!("\"{key}\": ") };
    let (start, end, comma) = match items.last() {
        Some(last) => (last.end, last.end, ","),
        None => (open + 1, end_of_value(text, open) - 1, ""),
    };

    let before = match items.first() {
        Some(first) => &text[open..first.start],
        // Nothing here shows how to lay it out, so look at the whole file.
        None => text.trim(),
    };
    let whole_file_is_empty = items.is_empty() && open == skip(text, 0, "");
    let new = if before.contains('\n') || whole_file_is_empty {
        let line_break = line_break(text);
        let outer = indentation(text, open);
        let inner = match items.first() {
            Some(first) => indentation(text, first.start),
            None => outer.clone() + &indentation_step(text),
        };
        let last = if items.is_empty() { line_break.to_string() + &outer } else { String::new() };
        format!("{comma}{line_break}{inner}{key}{}{last}", pretty(value, &inner, text))
    } else if items.is_empty() {
        format!("{key}{value}")
    } else {
        format!("{comma} {key}{value}")
    };
    text.replace_range(start..end, &new);
}

/// Brings our hook up to date where it is.
fn update(text: &mut String, way: &Way, hook: &Value) {
    let entry = hook["hooks"].as_object().and_then(|events| events.values().next()).map(|e| &e[0]);
    let Some(entry) = entry else { return };

    // Some agents put hooks into groups. If the user has moved ours into a group of theirs, only our
    // part of it is brought up to date, otherwise the whole group is ours.
    let last = way[way.len() - 1];
    let shares_a_group = way.len() > 3 && items(text, last.0).len() > 1;
    let our_part = entry.get("hooks").map_or(entry, |hooks| &hooks[0]);
    let (place, wanted) = if shares_a_group { (last, our_part) } else { (way[2], entry) };

    let item = &items(text, place.0)[place.1];
    if item.value == *wanted {
        return;
    }
    let new = if text[item.value_start..item.end].contains('\n') {
        pretty(wanted, &indentation(text, item.value_start), text)
    } else {
        wanted.to_string()
    };
    text.replace_range(item.value_start..item.end, &new);
}

/// Cuts our hook out, and everything around it that is of no use without it.
fn cut(text: &mut String, way: &Way) {
    for (open, number) in way.iter().rev() {
        let items = items(text, *open);
        let item = &items[*number];
        let (start, end) = if *number > 0 {
            (items[number - 1].end, item.end) // with the comma before it
        } else if items.len() > 1 {
            (item.start, items[1].start) // with the comma after it
        } else {
            (open + 1, end_of_value(text, *open) - 1)
        };
        text.replace_range(start..end, "");

        // Go on to the object or list around it if that is empty now, or a group without hooks.
        if items.len() > 1 && item.key != "hooks" {
            break;
        }
    }
}

/// The items of the object or list that opens at `open`. None if there is something else.
/// The text has to be valid JSON.
fn items(text: &str, open: usize) -> Vec<Item> {
    let mut items = Vec::new();
    let in_object = text[open..].starts_with('{');
    if !in_object && !text[open..].starts_with('[') {
        return items;
    }
    let mut position = skip(text, open + 1, "");
    while !text[position..].starts_with(['}', ']']) {
        let start = position;
        let mut key = String::new();
        if in_object {
            let (name, end) = read(text, start);
            key = name.as_str().unwrap_or_default().to_string();
            position = skip(text, end, ":");
        }
        let (value, end) = read(text, position);
        items.push(Item { key, value, start, value_start: position, end });
        position = skip(text, end, ",");
    }
    items
}

/// The JSON value that begins at `start`, and the position after it.
fn read(text: &str, start: usize) -> (Value, usize) {
    let mut values = Deserializer::from_str(&text[start..]).into_iter::<Value>();
    let value = values.next().and_then(Result::ok).unwrap_or_default();
    (value, start + values.byte_offset())
}

fn end_of_value(text: &str, start: usize) -> usize {
    read(text, start).1
}

/// The position after spaces, line breaks and one `sign`.
fn skip(text: &str, position: usize, sign: &str) -> usize {
    let rest = text[position..].trim_start();
    let rest = rest.strip_prefix(sign).unwrap_or(rest).trim_start();
    text.len() - rest.len()
}

/// A value over several lines, laid out like the rest of the file.
fn pretty(value: &Value, indentation: &str, file: &str) -> String {
    let step = indentation_step(file);
    let mut lines = Vec::new();
    // {:#} indents by two spaces. A string never contains a real line break, so every line
    // begins with nothing but its indentation.
    for line in format!("{value:#}").lines() {
        let content = line.trim_start();
        let depth = (line.len() - content.len()) / 2;
        let indentation = if lines.is_empty() { "" } else { indentation };
        lines.push(format!("{indentation}{}{content}", step.repeat(depth)));
    }
    lines.join(line_break(file))
}

/// What the line with this position begins with: spaces or tabs.
fn indentation(text: &str, position: usize) -> String {
    let line = text[..position].rfind('\n').map_or(0, |end| end + 1);
    text[line..].chars().take_while(|letter| *letter == ' ' || *letter == '\t').collect()
}

/// By how much this file indents one level more: usually 2 spaces, 4 spaces or a tab.
fn indentation_step(text: &str) -> String {
    let first = items(text, skip(text, 0, "")).first().map(|item| indentation(text, item.start));
    first.filter(|step| !step.is_empty()).unwrap_or("  ".to_string())
}

fn line_break(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// OURS stands for a command that starts our program.
    fn text(text: &str) -> String {
        text.replace("OURS", "/home/x/.own-your-code/bin/own-your-code hook")
    }

    /// A hook inside a group, like in Codex and Gemini CLI.
    fn in_group() -> Value {
        let json = r#"{"hooks": {"Before": [{"matcher": "x", "hooks": [{"command": "OURS"}]}]}}"#;
        serde_json::from_str(&text(json)).unwrap()
    }

    /// A hook without a group, like in Cursor.
    fn alone() -> Value {
        let json = r#"{"version": 1, "hooks": {"before": [{"command": "OURS"}]}}"#;
        serde_json::from_str(&text(json)).unwrap()
    }

    #[test]
    fn lays_the_hook_out_like_the_rest_of_the_file() {
        for (step, line_break) in [("  ", "\n"), ("    ", "\n"), ("\t", "\n"), ("  ", "\r\n")] {
            let layout = |json: &str| text(&json.replace("  ", step).replace('\n', line_break));
            let before = layout("{\n  \"b\": 1.50,\n  \"a\": [1, 2]\n}");
            let after = layout(
                "{\n  \"b\": 1.50,\n  \"a\": [1, 2],\n  \"version\": 1,\n  \"hooks\": {\n    \
                 \"before\": [\n      {\n        \"command\": \"OURS\"\n      }\n    ]\n  }\n}",
            );
            assert_eq!(add(&before, &alone()), Some(after));
        }
    }

    #[test]
    fn a_file_in_one_line_stays_in_one_line() {
        let after = text(r#"{"a": 1, "version": 1, "hooks": {"before":[{"command":"OURS"}]}}"#);
        assert_eq!(add(r#"{"a": 1}"#, &alone()), Some(after));
    }

    #[test]
    fn existing_hooks_keep_their_place_and_their_layout() {
        let before = "{\n  \"version\": 2,\n  \"hooks\": {\n    \"before\": [{ \"command\": \"x\" }]\n  }\n}\n";
        let after = text(&before.replace(" }]", " }, {\"command\":\"OURS\"}]"));
        assert_eq!(add(before, &alone()), Some(after.clone()));
        assert_eq!(remove(&after, &alone()).as_deref(), Some(before));
    }

    #[test]
    fn adding_twice_gives_one_hook() {
        for hook in [in_group(), alone()] {
            let once = add("{}", &hook).unwrap();
            assert_eq!(add(&once, &hook), Some(once));
        }
    }

    #[test]
    fn an_outdated_hook_is_replaced_where_it_is() {
        let json = r#"{"version": 1, "hooks": {"before": [{HOOK}, {"command": "x"}]}}"#;
        let before = text(&json.replace("HOOK", r#""command": "/old/OURS""#));
        let after = text(&json.replace("HOOK", r#""command":"OURS""#));
        assert_eq!(add(&before, &alone()), Some(after));
    }

    #[test]
    fn a_second_hook_of_ours_goes_away() {
        let json = r#"{"version": 1, "hooks": {"before": [{"command":"OURS"}SECOND]}}"#;
        let before = text(&json.replace("SECOND", r#", {"command": "OURS again"}"#));
        assert_eq!(add(&before, &alone()), Some(text(&json.replace("SECOND", ""))));
    }

    #[test]
    fn in_a_group_of_the_user_only_our_hook_is_touched() {
        for (hook, event) in [(in_group(), "Before"), (alone(), "before")] {
            let json = r#"{"version": 1, "hooks": {"EVENT": [{"matcher": "*", "hooks": [{"command": "x"}HOOK]}]}}"#
                .replace("EVENT", event);
            let outdated = text(&json.replace("HOOK", r#", {"command": "OURS", "timeout": 1}"#));
            let current = text(&json.replace("HOOK", r#", {"command":"OURS"}"#));
            assert_eq!(add(&outdated, &hook).as_ref(), Some(&current));
            assert_eq!(remove(&current, &hook), Some(json.replace("HOOK", "")));
        }
    }

    #[test]
    fn a_group_with_nothing_but_our_hook_goes_away_with_it() {
        let after = r#"{"hooks": {"Before": [{"matcher": "x", "hooks": [{"command": "x"}]}]}}"#;
        let with_hook = add(after, &in_group()).unwrap();
        assert_ne!(with_hook, after);
        assert_eq!(remove(&with_hook, &in_group()).as_deref(), Some(after));
        assert_eq!(remove(&add("{}", &in_group()).unwrap(), &in_group()).as_deref(), Some("{}"));
    }

    #[test]
    fn looks_only_at_hooks_that_start_our_program() {
        for json in [
            r#"{"mcpServers": {"x": {"command": "OURS"}}}"#,
            r#"{"hooks": {"Before": [{"hooks": [{"command": "/src/own-your-code/my-hook.sh"}]}]}}"#,
        ] {
            assert_eq!(remove(&text(json), &in_group()), Some(text(json)));
        }
    }

    #[test]
    fn does_not_understand_other_shapes() {
        for json in [
            "",
            "{",
            "[]",
            "// a comment\n{}",
            "\u{feff}{}",
            r#"{"hooks": []}"#,
            r#"{"hooks": {"Before": {}}}"#,
        ] {
            assert_eq!(add(json, &in_group()), None, "{json}");
            assert_eq!(remove(json, &in_group()), None, "{json}");
        }
    }

    #[test]
    fn knows_when_nobody_else_changed_the_file() {
        let original = r#"{"hooks": {}, "a": 1}"#;
        let with_hook = add(original, &in_group()).unwrap();
        assert!(same_without_hook(original, &with_hook, &in_group()));
        let changed = with_hook.replace("\"a\": 1", "\"a\": 2");
        assert!(!same_without_hook(original, &changed, &in_group()));
    }

    #[test]
    fn finds_our_hook_in_a_file_with_comments() {
        assert!(is_pasted(&text("// mine\n{\"command\": \"'OURS'\"}")));
        assert!(is_pasted(
            r"// mine
{'C:\\Users\\x\\.own-your-code\\bin\\own-your-code.exe'}"
        ));
        assert!(!is_pasted(&text("// commented out: \"OURS\"\n{}")));
        assert!(!is_pasted(&text("/* \"OURS\" */\n{}")));
        assert!(!is_pasted("// see /src/own-your-code\n{}"));
        assert!(!is_pasted(&text(r#"{"allowed": ["OURS"]}"#)));
    }

    #[test]
    fn moves_a_hook_from_a_stale_event_key_to_the_expected_one() {
        let before = text(r#"{"hooks": {"OldEvent": [{"hooks": [{"command": "OURS"}]}]}}"#);
        let after = add(&before, &in_group()).unwrap();
        let parsed: Value = serde_json::from_str(&after).unwrap();
        assert!(parsed["hooks"].get("OldEvent").is_none(), "{after}");
        assert!(parsed["hooks"]["Before"].is_array(), "{after}");
    }
}
