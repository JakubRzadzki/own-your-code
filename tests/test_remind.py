"""Tests for the commit reminder. Run: python -m unittest discover tests

They only talk to the reminder through stdin and exit codes, so they can check any
implementation. Give the command with an absolute path:

    REMIND_CMD="$PWD/target/debug/own-your-code hook" python -m unittest discover tests
"""

import json
import os
import shlex
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parents[1] / "plugin/skills/explain-back/scripts"
OTHER = shlex.split(os.environ.get("REMIND_CMD", "").replace("\\", "/"))
REMIND = OTHER or [sys.executable, str(SCRIPTS / "remind.py")]
COMMIT = "git add . && git commit -m x"


class RemindTest(unittest.TestCase):
    def setUp(self):
        self.repo = Path(tempfile.mkdtemp()).resolve()
        self.addCleanup(shutil.rmtree, self.repo, ignore_errors=True)
        self.git("init", "-q")
        self.git("config", "user.email", "test@example.com")
        self.git("config", "user.name", "Test")
        self.git("commit", "-q", "--allow-empty", "-m", "start")

    def git(self, *args):
        return subprocess.run(["git", *args], cwd=self.repo, capture_output=True, text=True)

    def write(self, path, text):
        file = self.repo / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text, "utf-8")

    def hook(self, command=COMMIT, payload=None, runner=None, cwd=None):
        payload = payload or {"tool_name": "Bash", "tool_input": {"command": command}}
        return subprocess.run(
            runner or REMIND,
            input=json.dumps({"cwd": str(cwd or self.repo), **payload}),
            capture_output=True, text=True, cwd=tempfile.gettempdir(),
        )

    def test_pauses_once_and_then_lets_the_commit_through(self):
        self.write("job.py", 'df.write.mode("append").saveAsTable("costs")\n')
        first = self.hook()
        self.assertEqual(first.returncode, 2)
        self.assertIn("job.py:1 writes or deletes data", first.stderr)
        self.assertEqual(self.hook().returncode, 0)

    def test_reports_only_lines_added_since_the_last_reminder(self):
        self.write("job.py", 'db.execute("DELETE FROM a")\n')
        self.hook()
        self.write("job.py", 'db.execute("DELETE FROM a")\nx = 1\ndb.execute("DELETE FROM b")\n')
        result = self.hook()
        self.assertEqual(result.returncode, 2)
        self.assertIn("job.py:3", result.stderr)

    def test_notices_a_removed_line(self):
        self.write("auth.py", "if not user.is_admin:\n    raise Forbidden\nrun()\n")
        self.git("add", ".")
        self.git("commit", "-qm", "auth")
        self.write("auth.py", "run()\n")
        self.assertIn("handles access or secrets", self.hook().stderr)

    def test_ignores_harmless_changes(self):
        self.write("app.py", 'import os\nprint(", ".join(names))\np = os.path.join(a, b)\n')
        self.write("README.md", "DELETE FROM users\n")
        self.write("tests/test_db.py", 'db.execute("DELETE FROM users")\n')
        self.write("notes.py", "# DELETE FROM users\n")
        self.assertEqual(self.hook().returncode, 0)

    def test_ignores_other_commands(self):
        self.write("job.py", 'db.execute("DELETE FROM a")\n')
        for command in ("ls", "git status", "git log --grep commit", "npm run commit-lint"):
            self.assertEqual(self.hook(command).returncode, 0, command)

    def test_plain_commit_looks_only_at_staged_files(self):
        self.write("safe.py", "x = 1\n")
        self.git("add", "safe.py")
        self.write("job.py", 'db.execute("DELETE FROM a")\n')
        self.assertEqual(self.hook("git commit -m x").returncode, 0)
        self.git("add", "job.py")
        self.assertEqual(self.hook("git commit -m x").returncode, 2)

    def test_first_commit_in_a_new_repository(self):
        self.repo = self.repo / "new"
        self.repo.mkdir()
        self.git("init", "-q")
        self.write("job.py", 'db.execute("DELETE FROM a")\n')
        self.assertEqual(self.hook().returncode, 2)

    def test_follows_cd_and_git_c(self):
        self.write("job.py", 'db.execute("DELETE FROM a")\n')
        self.git("add", ".")
        outside = tempfile.gettempdir()
        command = f'git -C "{self.repo.as_posix()}" commit -m x'
        self.assertEqual(self.hook(command, cwd=outside).returncode, 2)
        self.write("job.py", 'db.execute("DELETE FROM b")\n')
        command = f'cd "{self.repo.as_posix()}" && {COMMIT}'
        self.assertEqual(self.hook(command, cwd=outside).returncode, 2)

    def test_project_settings(self):
        self.write("game/score.py", "score = 1\n")
        self.write("legacy/old.py", 'db.execute("DELETE FROM a")\n')
        self.write(".own-your-code.json", '{"high": ["game/*"], "ignore": ["legacy/*"]}')
        result = self.hook()
        self.assertIn("game/score.py:1 marked as high risk in this project", result.stderr)
        self.assertNotIn("legacy", result.stderr)

    def test_can_be_turned_off(self):
        self.write("job.py", 'db.execute("DELETE FROM a")\n')
        self.write(".own-your-code.json", '{"remind": false}')
        self.assertEqual(self.hook().returncode, 0)

    def test_understands_payloads_of_other_agents(self):
        payloads = [
            {"toolName": "bash", "toolArgs": json.dumps({"command": COMMIT})},
            {"toolName": "bash", "toolArgs": {"command": COMMIT}},
            {"tool_name": "execute_bash", "tool_input": {"script": COMMIT}},
        ]
        for number, payload in enumerate(payloads):
            self.write("job.py", f'db.execute("DELETE FROM t{number}")\n')
            self.assertEqual(self.hook(payload=payload).returncode, 2, payload)

    def test_editing_a_file_that_mentions_git_commit_is_not_a_commit(self):
        self.write("job.py", 'db.execute("DELETE FROM a")\n')
        payload = {"tool_name": "Write", "tool_input": {"file_path": "a.md", "content": COMMIT}}
        self.assertEqual(self.hook(payload=payload).returncode, 0)

    def test_never_blocks_when_something_is_broken(self):
        self.write("job.py", 'db.execute("DELETE FROM a")\n')
        self.write(".own-your-code.json", "{not json")
        self.assertEqual(self.hook().returncode, 0)
        self.assertEqual(self.hook(cwd="/does/not/exist").returncode, 0)
        broken = subprocess.run(REMIND, input="not json", text=True)
        self.assertEqual(broken.returncode, 0)

    def test_names_with_spaces_and_accents(self):
        self.write("moje pliki/koszty zażółć.py", 'db.execute("DELETE FROM a")\n')
        self.git("add", ".")
        result = self.hook("git commit -m x")
        self.assertEqual(result.returncode, 2)

    def test_tells_copilot_the_reason_on_stdout(self):
        claude_format = {"hook_event_name": "PreToolUse", "tool_input": {"command": COMMIT}}
        payloads = [
            {"timestamp": 1, "toolName": "bash", "toolArgs": {"command": COMMIT}},
            {"timestamp": "2026-12-27T00:00:00Z", **claude_format},
        ]
        for number, payload in enumerate(payloads):
            self.write("job.py", f'db.execute("DELETE FROM t{number}")\n')
            answer = json.loads(self.hook(payload=payload).stdout)
            self.assertEqual(answer["permissionDecision"], "deny")
            self.assertIn("job.py:1", answer["permissionDecisionReason"])
        self.write("job.py", 'db.execute("DELETE FROM claude")\n')
        self.assertEqual(self.hook(payload=claude_format).stdout, "")

    @unittest.skipIf(os.name == "nt" or OTHER, "only for remind.sh")
    def test_shell_wrapper(self):
        wrapper = ["sh", str(SCRIPTS / "remind.sh")]
        self.write("job.py", 'db.execute("DELETE FROM a")\n')
        self.assertEqual(self.hook("ls", runner=wrapper).returncode, 0)
        self.assertEqual(self.hook(runner=wrapper).returncode, 2)

    @unittest.skipIf(os.name == "nt" or OTHER, "only for remind.sh")
    def test_shell_wrapper_without_python_lets_everything_through(self):
        self.write("job.py", 'db.execute("DELETE FROM a")\n')
        tools = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, tools)
        for tool in ("cat", "dirname", "git"):
            (tools / tool).symlink_to(shutil.which(tool))
        result = subprocess.run(
            [shutil.which("sh"), str(SCRIPTS / "remind.sh")],
            input=json.dumps({"cwd": str(self.repo), "tool_input": {"command": COMMIT}}),
            text=True, capture_output=True, env={"PATH": str(tools)},
        )
        self.assertEqual(result.returncode, 0)

    def test_as_a_real_git_hook(self):
        hook = self.repo / ".git/hooks/pre-commit"
        hook.parent.mkdir(exist_ok=True)
        command = " ".join(shlex.quote(part.replace("\\", "/")) for part in REMIND)
        hook.write_text(f"#!/bin/sh\nexec {command} --git\n", "utf-8")
        hook.chmod(0o755)
        self.write("job.py", 'db.execute("DELETE FROM a")\n')
        self.git("add", ".")
        first = self.git("commit", "-m", "x")
        self.assertEqual(first.returncode, 1)
        self.assertIn("job.py:1", first.stderr)
        self.assertEqual(self.git("commit", "-m", "x").returncode, 0)


if __name__ == "__main__":
    unittest.main()
