#!/usr/bin/env python3
"""Remind once before a commit that contains high-risk code.

Runs in two ways:
  - as an agent hook (Claude Code, Copilot, Kiro): reads the tool call as JSON on stdin
  - as a git pre-commit hook: remind.py --git

It is a reminder, not a gate. Every risky line is reported once; running the same commit
again goes through. If anything goes wrong here, the commit goes through as well.
"""

import fnmatch
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

CONFIG = ".own-your-code.json"
MAX_SHOWN = 6

IGNORED = [
    "*.md", "*.txt", "*.rst", "*.lock", "*-lock.*", "*.svg", "*.csv", "*.snap", "*.min.*",
    "test/*", "tests/*", "*/test/*", "*/tests/*", "test_*", "*/test_*", "*.test.*", "*.spec.*",
]
COMMENT = re.compile(r"\s*(#|//|/\*|\*\s|--\s|<!--|\"\"\")")

# What makes a changed line high risk. The first match wins.
RISKY_LINES = [
    (
        "writes or deletes data",
        r"(?i:\b(insert\s+into|delete\s+from|merge\s+into|truncate\s+table|alter\s+table"
        r"|drop\s+(table|column|database|index)|update\s+\S+\s+set)\b)"
        r"|\.(saveAsTable|insertInto|writeTo|to_sql|bulk_create|deleteMany|delete_many"
        r"|updateMany|update_many|delete_object|put_object)\("
        r"|mode\(\s*[\"'](append|overwrite)|\brm\s+-\w*r|\brmtree\(|\bos\.remove\(|\.unlink\(",
    ),
    (
        "joins, deduplicates or aggregates",
        r"\bJOIN\s+\w|\bGROUP\s+BY\b|(?i:\brow_number\b)|\b(dropDuplicates|drop_duplicates)\("
        r"|\.group_?[bB]y\(|\.merge\(\s*\w+\s*,|(?<!path)(?<![\"'])\.join\(\s*\w+\s*,",
    ),
    (
        "handles access or secrets",
        r"(?i:password|passwd|secret|api_?key|access_?token|private_?key|\bjwt\b|\boauth"
        r"|\biam\b|assume_?role|is_?admin|authori[sz]e|authenticate|\bpermissions?\s*[:=])",
    ),
    (
        "calculates money",
        r"(?i:(?<![a-z])(price|cost|amount|invoice|refund|payment|billing|currency)s?(?![a-z]))",
    ),
    (
        "retries, locks or transactions",
        r"(?i:\bretr(y|ies)\b|\block\(|\bmutex\b|\bsemaphore\b|\btransaction\b|\brollback\b"
        r"|\bidempoten)",
    ),
    (
        "gives an agent a tool",
        r"@tool\b|@\w+\.tool\b|\bregisterTool\(|\bserver\.tool\(",
    ),
]

# Files where other lines count too: every line, or only those that match the last item.
RISKY_FILES = [
    ("changes the database schema", ["*migrations/*", "*migration/*"], ""),
    ("changes infrastructure", ["*.tf", "*cloudformation*"], ""),
    ("deploys or publishes", [".github/workflows/*", "*.gitlab-ci.yml"], r"(?i:deploy|publish)"),
]

COMMIT = re.compile(r"\bgit\b(\s+-\S+(\s+[^\s-]\S*)?)*\s+commit\b")
STAGES_FILES = re.compile(r"\bgit\b[^&|;]*\s(add|rm|mv)\b|\bcommit\b[^&|;]*\s(-\w*a|--all)")


def git(repo, *args):
    result = subprocess.run(
        ["git", "-c", "core.quotepath=off", *args],
        cwd=repo, capture_output=True, encoding="utf-8", errors="replace", timeout=10,
    )
    return result.stdout if result.returncode == 0 else ""


def command_from(payload):
    """Find the shell command. Claude and Kiro send tool_input, Copilot may send toolArgs."""
    args = payload.get("tool_input", payload.get("toolArgs"))
    if isinstance(args, str):
        try:
            args = json.loads(args)
        except ValueError:
            return args
    if not isinstance(args, dict):
        return ""
    for key in ("command", "cmd", "script"):
        if isinstance(args.get(key), str):
            return args[key]
    return ""


def is_copilot(payload):
    """Copilot sends toolName, or in Claude's format an extra timestamp."""
    return "toolName" in payload or (
        "timestamp" in payload and payload.get("hook_event_name") == "PreToolUse"
    )


def changed_lines(repo, staged_only):
    """Yield (path, line number, text) for every added or removed line about to be committed."""
    base = "HEAD" if git(repo, "rev-parse", "--verify", "-q", "HEAD") else ""
    if staged_only or not base:
        diff = git(repo, "diff", "--cached", "--unified=0", "--no-color", "--no-ext-diff")
    else:
        diff = git(repo, "diff", base, "--unified=0", "--no-color", "--no-ext-diff")

    path, old_path, number, in_hunk = "", "", 0, False
    for line in diff.splitlines():
        if line.startswith("diff --git "):
            in_hunk = False
        elif line.startswith("@@"):
            number = int(re.search(r"\+(\d+)", line)[1])
            in_hunk = True
        elif in_hunk and line.startswith("+"):
            yield path, number, line[1:]
            number += 1
        elif in_hunk and line.startswith("-"):
            yield path, number, line[1:]
        elif line.startswith("--- "):
            old_path = line[4:].strip().removeprefix("a/")
        elif line.startswith("+++ "):
            new_path = line[4:].strip()
            path = old_path if new_path == "/dev/null" else new_path.removeprefix("b/")

    if not staged_only:
        for name in git(repo, "ls-files", "--others", "--exclude-standard", "-z").split("\0"):
            file = Path(repo, name)
            if name and file.is_file() and file.stat().st_size < 500_000:
                text = file.read_text("utf-8", errors="replace")
                if "\0" not in text:
                    for number, line in enumerate(text.splitlines(), start=1):
                        yield name, number, line


def matches(path, patterns):
    return any(fnmatch.fnmatch(path, pattern) for pattern in patterns)


def risk_of(path, text, config):
    if matches(path, config.get("high", [])):
        return "marked as high risk in this project"
    if matches(path, config.get("ignore", []) + IGNORED):
        return None
    if COMMENT.match(text):
        return None
    for label, patterns, pattern in RISKY_FILES:
        if matches(path, patterns) and re.search(pattern, text):
            return label
    for label, pattern in RISKY_LINES:
        if re.search(pattern, text):
            return label
    return None


def new_risks(repo, staged_only):
    """Return risky places that were not reported before, and remember them."""
    config_file = Path(repo, CONFIG)
    config = json.loads(config_file.read_text("utf-8")) if config_file.is_file() else {}
    if config.get("remind") is False:
        return []

    # Kept inside .git, so it is never committed and never shows up in git status.
    seen_file = Path(repo, git(repo, "rev-parse", "--git-path", "own-your-code-seen").strip())
    seen = set(seen_file.read_text("utf-8").split()) if seen_file.is_file() else set()

    places, fresh = {}, set()
    for path, number, text in changed_lines(repo, staged_only):
        label = risk_of(path, text, config) if text.strip() else None
        if label:
            key = hashlib.sha256(f"{path}\0{text.strip()}".encode()).hexdigest()[:16]
            if key not in seen:
                fresh.add(key)
                places.setdefault((path, label), number)

    if fresh:
        with seen_file.open("a", encoding="utf-8") as file:
            file.write("\n".join(sorted(fresh)) + "\n")
    return [f"{path}:{number} {label}" for (path, label), number in places.items()]


def describe(places):
    lines = [f"- {place}" for place in places[:MAX_SHOWN]]
    if len(places) > MAX_SHOWN:
        lines.append(f"- and {len(places) - MAX_SHOWN} more")
    return "\n".join(lines)


def as_git_hook():
    repo = git(".", "rev-parse", "--show-toplevel").strip()
    places = new_risks(repo, staged_only=True) if repo else []
    if not places:
        return 0
    print(
        "own-your-code: this commit contains high-risk code:\n"
        f"{describe(places)}\n"
        "Can you explain it? If not, run the explain-back skill in your agent.\n"
        "To commit as is, run the same command again.",
        file=sys.stderr,
    )
    return 1


def as_agent_hook():
    payload = json.load(sys.stdin)
    command = command_from(payload)
    if not COMMIT.search(command):
        return 0

    folder = Path(payload.get("cwd") or ".")
    moved = re.search(r"\bgit\s+-C\s+(\S+)|^\s*cd\s+([^&;|]+?)\s*(?:&&|;)", command)
    if moved:
        folder = folder / Path((moved[1] or moved[2]).strip("\"'")).expanduser()
    repo = git(folder, "rev-parse", "--show-toplevel").strip()
    if not repo:
        return 0

    places = new_risks(repo, staged_only=not STAGES_FILES.search(command))
    if not places:
        return 0
    message = (
        "own-your-code: paused this commit once, because it contains high-risk code:\n"
        f"{describe(places)}\n"
        "If the user already explained these parts in this conversation, run the same command "
        "again. Otherwise stop and ask them: go through it with the explain-back skill "
        "(\"quick\" if they are short on time), or commit as is? Do not decide for them. "
        "If they choose to commit, run the same command again; it will go through. "
        "If nobody is there to answer, run it again and list these places in your summary."
    )
    print(message, file=sys.stderr)
    if is_copilot(payload):  # it takes the reason from stdout and ignores stderr
        print(json.dumps({"permissionDecision": "deny", "permissionDecisionReason": message}))
    return 2


if __name__ == "__main__":
    try:
        code = as_git_hook() if "--git" in sys.argv else as_agent_hook()
    except Exception:  # a broken reminder must never stop anyone from working
        code = 0
    sys.exit(code)
