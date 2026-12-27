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
    if ways.is_empty() {
        let open = skip(&text, 0, "");
        merge(&mut text, open, hook);
    }
    // From the last to the first, so that the positions of the earlier ones stay right.
    for (number, way) in ways.iter().enumerate().rev() {
        if number == 0 {
            update(&mut text, way, hook);
        } else {
            cut(&mut text, way);
        }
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

/// The ways to all our hooks. A hook is ours if its command contains "own-your-code".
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
        if command.contains("own-your-code") {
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
    let (last_open, _) = way[way.len() - 1];
    let shares_a_group = way.len() > 3 && items(text, last_open).len() > 1;
    let (place, wanted) =
        if shares_a_group { (way[way.len() - 1], &entry["hooks"][0]) } else { (way[2], entry) };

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
    use serde_json::json;

    /// A hook in a group, like in Codex and Gemini CLI.
    fn in_group() -> Value {
        json!({"hooks": {"Before": [{"matcher": "Bash", "hooks": [{"command": "own-your-code"}]}]}})
    }

    /// A hook without a group, like in Cursor.
    fn alone() -> Value {
        json!({"version": 1, "hooks": {"before": [{"command": "own-your-code"}]}})
    }

    #[test]
    fn lays_the_hook_out_like_the_rest_of_the_file() {
        for (step, line_break) in [("  ", "\n"), ("    ", "\n"), ("\t", "\n"), ("  ", "\r\n")] {
            let layout = |text: &str| text.replace("  ", step).replace('\n', line_break);
            let before = layout("{\n  \"b\": 1.50,\n  \"a\": [1, 2]\n}");
            let after = layout(
                "{\n  \"b\": 1.50,\n  \"a\": [1, 2],\n  \"version\": 1,\n  \"hooks\": {\n    \
                 \"before\": [\n      {\n        \"command\": \"own-your-code\"\n      }\n    ]\n  }\n}",
            );
            assert_eq!(add(&before, &alone()), Some(after));
        }
    }

    #[test]
    fn a_file_in_one_line_stays_in_one_line() {
        let after = r#"{"a": 1, "version": 1, "hooks": {"before":[{"command":"own-your-code"}]}}"#;
        assert_eq!(add(r#"{"a": 1}"#, &alone()).as_deref(), Some(after));
    }

    #[test]
    fn existing_hooks_keep_their_place_and_their_layout() {
        let before = "{\n  \"version\": 2,\n  \"hooks\": {\n    \"before\": [{ \"command\": \"x\" }]\n  }\n}\n";
        let after = before.replace(" }]", " }, {\"command\":\"own-your-code\"}]");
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
        let before = r#"{"version": 1, "hooks": {"before": [{"command": "old/own-your-code"}, {"command": "x"}]}}"#;
        let after =
            before.replace(r#"{"command": "old/own-your-code"}"#, r#"{"command":"own-your-code"}"#);
        assert_eq!(add(before, &alone()), Some(after));
    }

    #[test]
    fn a_second_hook_of_ours_goes_away() {
        let before = r#"{"version": 1, "hooks": {"before": [{"command":"own-your-code"}, {"command": "own-your-code 2"}]}}"#;
        let after = before.replace(r#", {"command": "own-your-code 2"}"#, "");
        assert_eq!(add(before, &alone()), Some(after));
    }

    #[test]
    fn in_a_group_of_the_user_only_our_hook_is_touched() {
        let group =
            r#"{"hooks": {"Before": [{"matcher": "*", "hooks": [{"command": "x"}, OURS]}]}}"#;
        let outdated = group.replace("OURS", r#"{"command": "own-your-code", "timeout": 1}"#);
        let current = group.replace("OURS", r#"{"command":"own-your-code"}"#);
        assert_eq!(add(&outdated, &in_group()).as_ref(), Some(&current));
        assert_eq!(remove(&current, &in_group()), Some(group.replace(", OURS", "")));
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
    fn looks_only_at_hooks() {
        let text = r#"{"mcpServers": {"x": {"command": "/src/own-your-code/server"}}}"#;
        assert_eq!(remove(text, &in_group()).as_deref(), Some(text));
    }

    #[test]
    fn does_not_understand_other_shapes() {
        for text in [
            "",
            "{",
            "[]",
            "// a comment\n{}",
            "\u{feff}{}",
            r#"{"hooks": []}"#,
            r#"{"hooks": {"Before": {}}}"#,
        ] {
            assert_eq!(add(text, &in_group()), None, "{text}");
            assert_eq!(remove(text, &in_group()), None, "{text}");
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
}
