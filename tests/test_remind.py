"""Tests for the commit reminder. Run: cargo build && python -m unittest discover tests

They only talk to the program through stdin, its output and its exit codes, so they can check any
other build too. Give the command with an absolute path:

    REMIND_CMD="$PWD/target/release/own-your-code hook" python -m unittest discover tests
"""

import json
import os
import re
import shlex
import shutil
import subprocess
import tempfile
import unittest
from datetime import date
from pathlib import Path

NAME = "own-your-code.exe" if os.name == "nt" else "own-your-code"
ROOT = Path(__file__).resolve().parents[1]
README = ROOT / "README.md"
BUILT = ROOT / "target/debug" / NAME
REMIND = shlex.split(os.environ.get("REMIND_CMD", "").replace("\\", "/")) or [str(BUILT), "hook"]
REMIND_IN_SH = " ".join(shlex.quote(part.replace("\\", "/")) for part in REMIND)
PROGRAM = REMIND[0]
COMMIT = "git add . && git commit -m x"
RISKY = 'db.execute("DELETE FROM a")\n'


class RemindTest(unittest.TestCase):
    def setUp(self):
        self.repo = Path(tempfile.mkdtemp()).resolve()
        self.addCleanup(shutil.rmtree, self.repo, ignore_errors=True)
        # An empty home folder, so that your own settings cannot change the result.
        self.home = Path(tempfile.mkdtemp()).resolve()
        self.addCleanup(shutil.rmtree, self.home, ignore_errors=True)
        self.env = {**os.environ, "HOME": str(self.home), "USERPROFILE": str(self.home)}
        self.git("init", "-q")
        self.git("config", "user.email", "test@example.com")
        self.git("config", "user.name", "Test")
        self.git("commit", "-q", "--allow-empty", "-m", "start")

    def run_program(self, command, **options):
        options = {"cwd": self.repo, "encoding": "utf-8", **options}
        return subprocess.run(command, capture_output=True, env=self.env, **options)

    def git(self, *args):
        return self.run_program(["git", *args])

    def write(self, path, text):
        file = self.repo / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text, "utf-8")

    def commit(self, files):
        for path, text in files.items():
            self.write(path, text)
        self.git("add", "-A")
        self.git("commit", "-qm", "files")

    def hook(self, command=COMMIT, payload=None, cwd=None):
        payload = payload or {"tool_name": "Bash", "tool_input": {"command": command}}
        text = json.dumps({"cwd": str(cwd or self.repo), **payload})
        return self.run_program(REMIND, input=text, cwd=tempfile.gettempdir())

    def set_mode(self, mode):
        """What the installer writes into the home folder."""
        file = self.home / ".own-your-code/config.json"
        file.parent.mkdir(exist_ok=True)
        file.write_text(json.dumps({"mode": mode}), "utf-8")

    def set_project(self, settings):
        """The settings of the project. They count only once they are committed."""
        self.write(".own-your-code.json", settings)
        self.git("add", ".own-your-code.json")
        self.git("commit", "-qm", "settings")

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

    def test_ignores_bundled_javascript(self):
        self.write("app.js", "eval(text);" + "a(1);" * 400 + "\n")
        self.assertEqual(self.hook().stderr, "")
        self.write("app.js", "eval(text);" + "a(1);" * 390 + "\n")
        self.assertIn("app.js:1 trusts outside input", self.hook().stderr)
        self.write("app.js", 'db.run("DELETE FROM a");' + "a(1);" * 400 + "\n")
        self.assertIn("app.js:1 writes or deletes data", self.hook().stderr)

    def test_ignores_a_python_docstring(self):
        self.write(
            "orders.py",
            '"""Place orders against user balances stored in SQLite.\n\n'
            'All money amounts are integer cents: 1999 means 19.99.\n"""\n',
        )
        result = self.hook()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_ignores_a_docstring_in_single_quotes(self):
        doc = "'''Total amount.\n\n{0}The amount is in cents.\n{0}'''\n"
        self.write(
            "orders.py",
            doc.format("") + "class Order:\n    " + doc.format("    ")
            + "\n    def pay(self):\n        " + doc.format(" " * 8),
        )
        result = self.hook()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_ignores_a_docstring_edited_in_the_middle(self):
        text = 'def pay():\n    """Pay.\n\n    One.\n    The amount is in {}.\n    Two.\n    """\n'
        self.write("orders.py", text.format("euros"))
        self.git("add", ".")
        self.git("commit", "-qm", "orders")
        # The diff has the old and the new line, but none of the quotes around them.
        self.write("orders.py", text.format("cents"))
        result = self.hook()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_reports_sql_in_triple_quotes(self):
        update = '"""\nUPDATE users SET balance = 0\n"""'
        files = {
            "call.py": (f"cursor.execute({update})\n", 2),
            "variable.py": (f"SQL = {update}\n", 2),
            "function.py": (f'def pay():\n    """Pay."""\n    cursor.execute({update})\n', 4),
        }
        for path, (text, line) in files.items():
            self.write(path, text)
            self.assertIn(f"{path}:{line} writes or deletes data", self.hook().stderr)

    def test_reports_sql_over_two_lines(self):
        self.write("job.py", 'run("""\n    UPDATE users\n    SET active = false\n""")\n')
        self.assertIn("job.py:2 writes or deletes data", self.hook().stderr)
        self.git("add", ".")
        self.git("commit", "-qm", "job")
        self.write("job.py", "")
        self.assertIn("job.py:2 writes or deletes data", self.hook().stderr, "removed")

    def test_two_lines_count_together_only_if_they_follow_each_other(self):
        # In all of these, "UPDATE" and "SET" stand next to each other in the diff.
        cases = {
            "another line in between": {"a.sql": ("x\n", "UPDATE a\nx\nSET b = 1\n")},
            "one removed, one added": {"a.sql": ("x\nUPDATE a\n", "new\nx\nSET b = 1\n")},
            "two files": {"a.sql": ("", "UPDATE a\n"), "b.sql": ("x\n", "x\nSET b = 1\n")},
        }
        for name, files in cases.items():
            for path, (before, _) in files.items():
                self.write(path, before)
            self.git("add", ".")
            self.git("commit", "-qm", "before")
            for path, (_, after) in files.items():
                self.write(path, after)
            self.assertEqual(self.hook().stderr, "", name)

    def test_the_next_statement_with_the_same_first_line_is_new(self):
        text = 'run("""\nUPDATE users\nSET {} = false\n""")\n'
        self.write("job.py", text.format("active"))
        self.assertEqual([self.hook().returncode, self.hook().returncode], [2, 0])
        self.write("job.py", text.format("active") + text.format("paid"))
        self.assertIn("job.py:6 writes or deletes data", self.hook().stderr)

    def test_ignores_two_lines_of_a_docstring(self):
        self.write(
            "users.py",
            'def sync():\n    """Sync the users.\n\n'
            '    Update users\n    set by the importer.\n    """\n',
        )
        result = self.hook()
        self.assertEqual(result.returncode, 0, result.stderr)
        check = self.run_program([PROGRAM, "check", "users.py"])
        self.assertEqual(check.stdout, "No high-risk changes found.\n")

    def test_reports_an_error_that_disappears(self):
        self.write("job.py", "try:\n    load()\nexcept Exception:\n    # it is fine\n\n    pass\n")
        self.assertIn("job.py:3 hides an error", self.hook().stderr)
        self.assertEqual(self.hook().returncode, 0)

    def test_every_error_that_disappears_is_new(self):
        hidden = "try:\n    {}()\nexcept Exception:\n    pass\n"
        self.write("job.py", hidden.format("load"))
        self.assertIn("job.py:3", self.hook().stderr)
        self.write("job.py", hidden.format("load") + hidden.format("save"))
        self.assertIn("job.py:7 hides an error", self.hook().stderr)
        # The lines above it may change afterwards.
        self.write("job.py", "import os\n\n" + hidden.format("load") + hidden.format("save"))
        self.assertEqual(self.hook().returncode, 0)

    def test_an_error_that_shows_up_again_is_no_risk(self):
        self.commit({"job.py": "try:\n    load()\nexcept Exception:\n    pass\n"})
        self.write("job.py", "try:\n    load()\nexcept Exception:\n    report()\n    raise\n")
        self.assertEqual(self.hook().stderr, "")
        self.write("job.py", "load()\n")
        self.assertEqual(self.hook().stderr, "")

    def test_a_hidden_error_that_moves_is_not_new(self):
        hidden = "try:\n    load()\nexcept Exception:\n    pass\n"
        self.commit({"job.py": hidden + "x = 1\n" * 9})
        self.write("job.py", "x = 1\n" * 9 + hidden)
        self.write("other.py", "y = 2\n")
        self.assertEqual(self.hook().stderr, "")

    def test_ignores_a_hidden_error_in_a_docstring(self):
        self.write("job.py", 'def load():\n    """Do not write\n\n    except Exception:\n        pass\n    """\n')
        self.assertEqual(self.hook().stderr, "")

    def test_a_check_less_weakens_a_test(self):
        test = "def test_total():\n    assert total([]) == 0\n    assert total([3]) == 3\n"
        cases = {
            "tests/test_deleted.py": ("    assert total([3]) == 3\n", ""),
            "tests/test_only_a_comment_now.py": ("    assert total([3])", "    # assert total([3])"),
            "tests/test_always_true_now.py": ("total([3]) == 3", "True"),
        }
        for path, change in cases.items():
            self.commit({path: test})
            self.write(path, test.replace(*change))
            self.assertIn(f"- {path}:3 weakens a test\n", self.hook().stderr)
            self.assertEqual(self.hook().returncode, 0)

    def test_deleting_all_tests_weakens_them_in_one_place(self):
        test = "def test_a():\n    assert a() == 1\n    assert b() == 2\n"
        self.commit({"tests/test_a.py": test, "tests/test_b.py": test})
        for path in ("tests/test_a.py", "tests/test_b.py"):
            (self.repo / path).unlink()
        result = self.hook()
        self.assertIn("- tests/test_a.py:2 weakens a test\n", result.stderr)
        self.assertNotIn("test_b.py", result.stderr)

    def test_skipping_a_test_weakens_it(self):
        skip = "@pytest.mark.skip\n"
        first = "def test_a():\n    assert a() == 1\n"
        second = "def test_b():\n    assert b() == 1\n"
        self.commit({"tests/test_a.py": first + second})
        self.write("tests/test_a.py", skip + first + second)
        self.assertIn("- tests/test_a.py:1 weakens a test\n", self.hook().stderr)
        self.assertEqual(self.hook().returncode, 0)
        self.git("commit", "-qam", "skip the first")
        self.write("tests/test_a.py", skip + first + skip + second)
        self.assertIn("- tests/test_a.py:4 weakens a test\n", self.hook().stderr)

    def test_new_checks_elsewhere_do_not_hide_a_skipped_test(self):
        self.commit({"tests/test_a.py": "def test_a():\n    assert a()\n\ndef test_b():\n    b()\n"})
        self.write(
            "tests/test_a.py",
            "@pytest.mark.skip\ndef test_a():\n    assert a()\n\ndef test_b():\n    assert b()\n",
        )
        self.assertIn("- tests/test_a.py:1 weakens a test\n", self.hook().stderr)

    def test_turning_a_test_on_does_not_hide_a_deleted_check(self):
        test = "@pytest.mark.skip\ndef test_a():\n    assert a()\n    assert b()\n"
        self.commit({"tests/test_a.py": test})
        self.write("tests/test_a.py", "def test_a():\n    assert a()\n")
        self.assertIn("- tests/test_a.py:4 weakens a test\n", self.hook().stderr)

    def test_these_changes_do_not_weaken_a_test(self):
        total = "def test_total():\n    assert total([3]) == 3\n"
        name = "def test_name():\n    assert name() == 'a'\n"
        skipped = "@pytest.mark.skip\ndef test_user():\n    assert user()\n"
        before = {
            "tests/test_shop.py": total + name,
            "tests/test_user.py": skipped,
            "tests/data.md": "assert x\n",
            "shop.py": "assert x\n",
        }
        cases = {
            "another result": {"tests/test_shop.py": (total + name).replace("3", "4")},
            "two checks instead of one": {
                "tests/test_shop.py": total
                + "def test_name():\n    assert name()\n    assert len(name()) == 1\n"
            },
            "in another file": {"tests/test_shop.py": total, "tests/test_name.py": name},
            "a skipped test in another file": {"tests/test_user.py": "", "tests/test_b.py": skipped},
            "no longer skipped": {"tests/test_user.py": skipped.replace("@pytest.mark.skip\n", "")},
            "a new test that is skipped on Windows": {
                "tests/test_new.py": "@pytest.mark.skipif(WINDOWS)\ndef test_c():\n    assert c()\n"
            },
            "not in a test": {"shop.py": ""},
            "in a text": {"tests/data.md": ""},
        }
        for case, after in cases.items():
            with self.subTest(case):
                self.commit(before)
                for path, text in after.items():
                    self.write(path, text)
                self.assertEqual(self.hook().stderr, "")
                self.git("reset", "-q", "--hard")
                self.git("clean", "-qfd")

    def test_a_test_file_with_a_new_name_is_not_weaker(self):
        test = "def test_a():\n    assert a() == 1\n    assert b() == 2\n" + "# more\n" * 9
        self.commit({"tests/test_a.py": test})
        self.git("mv", "tests/test_a.py", "tests/test_b.py")
        self.write("tests/test_b.py", test.replace("b() == 2", "b() == 3"))
        self.assertEqual(self.hook().returncode, 0)

    def test_a_new_package_pauses(self):
        package_json = '{\n  "version": "1.2.0",\n  "dependencies": {\n    "vite": "8.0.0"%s\n  }\n}\n'
        self.commit({"requirements.txt": "flask==3.0\n", "ui/package.json": package_json % ""})
        self.write("requirements.txt", "flask==3.1\nrequests==2.0\n")
        self.assertIn("- requirements.txt:2 adds a package\n", self.hook().stderr)
        self.assertEqual(self.hook().returncode, 0)
        self.write("ui/package.json", package_json % ',\n    "left-pad": "1.0.0"')
        self.assertIn("- ui/package.json:5 adds a package\n", self.hook().stderr)

    def test_a_new_list_of_packages_pauses(self):
        # Also in a folder with tests, because their packages run on the same computer.
        self.write("tests/requirements.txt", "# only here\npytest\nruff\n")
        result = self.hook("git add . && git commit -m x")
        self.assertIn(":\n- tests/requirements.txt:2 adds a package\nIf", result.stderr)

    def test_these_changes_add_no_package(self):
        before = {
            "requirements.txt": "flask==3.0\nPyJWT==2.0\n",
            "package.json": '{"version": "1.2.0",\n"dependencies": {\n"vite": "8.0.0"\n},\n'
            '"devDependencies": {\n"passport-oauth2": "1.0.0"\n}}\n',
            "go.mod": "module x\n\nrequire (\n\tgolang.org/x/oauth2 v0.1.0\n)\n",
        }
        package_json, go_mod = before["package.json"], before["go.mod"]
        cases = {
            "a new version": {
                "requirements.txt": "flask==3.1\nPyJWT>=2.1\n",
                "package.json": package_json.replace("1.0.0", "1.1.0"),
                "go.mod": go_mod.replace("v0.1.0", "v0.2.0"),
            },
            "a new version of the project": {"package.json": package_json.replace("1.2.0", "1.3.0")},
            "another part of the list": {
                "package.json": '{"version": "1.2.0",\n"dependencies": {\n"passport-oauth2": "1.0.0",\n'
                '"vite": "8.0.0"\n}}\n'
            },
            "another order": {"requirements.txt": "PyJWT==2.0\nflask==3.0\n"},
            "one less": {"requirements.txt": "flask==3.0\n"},
            "what a package needs": {"go.mod": go_mod.replace(")", "\tgolang.org/x/net v0.1.0 // indirect\n)")},
            "a comment": {"requirements.txt": "# later:\n# requests\nflask==3.0\nPyJWT==2.0\n"},
            "in another list": {"requirements.txt": "", "pyproject.toml": '[project]\ndependencies = ["flask", "PyJWT"]\n'},
            "a lock file": {"package-lock.json": '{"packages": {"node_modules/left-pad": {"version": "1.0.0"}}}\n'},
        }
        for case, after in cases.items():
            with self.subTest(case):
                self.commit(before)
                for path, text in after.items():
                    self.write(path, text)
                self.assertEqual(self.hook("git add . && git commit -m x").stderr, "")
                self.git("reset", "-q", "--hard")
                self.git("clean", "-qfd")

    def test_a_list_of_packages_with_a_new_name_is_not_new(self):
        packages = "flask\nrequests\nhttpx\nruff\n"
        self.commit({"requirements.txt": packages})
        self.write("requirements/base.txt", packages + "pytest\n")
        (self.repo / "requirements.txt").unlink()
        result = self.hook("git add -A && git commit -m move")
        self.assertIn(":\n- requirements/base.txt:5 adds a package\nIf", result.stderr)

    def test_a_package_of_another_language_is_new(self):
        self.commit({"requirements.txt": "redis==5.0\n", "package.json": '{"dependencies": {}}\n'})
        self.write("requirements.txt", "redis==6.0\n")
        self.write("package.json", '{"dependencies": {"redis": "5.0.0"}}\n')
        self.assertIn(":\n- package.json:1 adds a package\nIf", self.hook().stderr)

    def test_a_list_that_is_too_big_adds_no_package(self):
        self.commit({"requirements.txt": "flask\n" + "# more\n" * 80_000})
        self.write("requirements.txt", "flask\nrequests\n")
        self.assertEqual(self.hook().stderr, "")

    def test_a_project_can_ignore_a_list_of_packages(self):
        self.set_project(
            '{"ignore": ["requirements.txt"], "patterns": [{"label": "uses Stripe", "match": "stripe"}]}'
        )
        package_json = '{"dependencies": {\n"stripe": "1.0.0"\n}}\n'
        self.commit({"requirements.txt": "flask\n", "package.json": package_json})
        self.write("requirements.txt", "flask\nrequests\n")
        self.assertEqual(self.hook().stderr, "")
        result = self.run_program([PROGRAM, "check", "requirements.txt"])
        self.assertEqual(result.stdout, "No high-risk changes found.\n")
        self.write("package.json", package_json.replace("1.0.0", "2.0.0"))
        self.assertIn("- package.json:2 uses Stripe\n", self.hook().stderr)

    def test_strict_an_explained_package_can_get_another_version(self):
        self.set_mode("strict")
        self.commit({"requirements.txt": "flask==3.0\n"})
        self.write("requirements.txt", "flask==3.0\nrequests==2.0\n")
        self.assertEqual(self.hook().returncode, 2)
        self.run_program([PROGRAM, "explained"])
        self.write("requirements.txt", "flask==3.0\nrequests==2.1\n")
        self.assertEqual(self.hook().returncode, 0)

    def test_a_project_can_ignore_its_tests(self):
        self.set_project('{"ignore": ["tests/*"]}')
        self.commit({"tests/test_a.py": "def test_a():\n    assert a() == 1\n"})
        self.write("tests/test_a.py", "")
        self.assertEqual(self.hook().returncode, 0)

    def test_reports_everything_when_a_quote_is_not_closed(self):
        self.write("orders.py", '"""Place orders.\n\nAll amounts are in cents.\n')
        self.assertIn("orders.py:3 calculates money", self.hook().stderr)

    def test_looks_for_docstrings_in_the_staged_version(self):
        # The staged line is code. Only the file on disk, which is not committed, has quotes.
        self.write("orders.py", "\n\namount = 1\n")
        self.git("add", ".")
        self.write("orders.py", '"""Orders.\n\namount = 1\n"""\n')
        self.assertIn("orders.py:3 calculates money", self.hook("git commit -m x").stderr)

    def test_reports_sql_on_the_line_of_the_quotes(self):
        self.write("job.py", 'db.execute(\n    """UPDATE users SET balance = 0"""\n)\n')
        self.assertIn("job.py:2 writes or deletes data", self.hook().stderr)

    def test_reports_docstrings_of_files_marked_as_high_risk(self):
        self.set_project('{"high": ["game/*"]}')
        self.write("game/score.py", '"""Score."""\n')
        self.assertIn("game/score.py:1 marked as high risk", self.hook().stderr)

    def test_ignores_docstrings_in_many_staged_and_renamed_files(self):
        text = '"""Orders.\n\nThe amount is in {}.\n"""\n' + "x = 1\n" * 20
        for number in range(150):
            self.write(f"old {number}.py", text.format("euros"))
        self.git("add", ".")
        self.git("commit", "-qm", "orders")
        for number in range(150):
            self.git("mv", f"old {number}.py", f"żółw {number}.py") if number < 3 else None
            name = "żółw" if number < 3 else "old"
            self.write(f"{name} {number}.py", text.format("cents"))
        self.git("add", ".")
        result = self.hook("git commit -m x")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.write("old 9.py", text.format("cents") + "amount = 1\n")
        self.git("add", ".")
        self.assertIn("old 9.py:25 calculates money", self.hook("git commit -m x").stderr)

    def test_check_command_ignores_docstrings(self):
        self.write("orders.py", '"""Orders.\n\nThe amount.\n"""\namount = 1\n')
        for arguments in (["orders.py"], []):
            result = self.run_program([PROGRAM, "check", *arguments])
            self.assertIn("orders.py:5", result.stdout)
            self.assertNotIn("orders.py:3", result.stdout)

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

    def test_first_commit_after_staged_files_changed(self):
        self.repo = self.repo / "new"
        self.repo.mkdir()
        self.git("init", "-q")
        self.write("job.py", "x = 1\n")
        self.git("add", "job.py")
        self.write("job.py", RISKY)
        self.assertEqual(self.hook("git add job.py && git commit -m x").returncode, 2)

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
        self.set_project('{"high": ["game/*"], "ignore": ["legacy/*"]}')
        self.write("game/score.py", "score = 1\n")
        self.write("legacy/old.py", 'db.execute("DELETE FROM a")\n')
        result = self.hook()
        self.assertIn("game/score.py:1 marked as high risk in this project", result.stderr)
        self.assertNotIn("legacy", result.stderr)

    def test_a_project_can_turn_it_off(self):
        self.set_project('{"mode": "quiet"}')
        self.write("job.py", RISKY)
        self.assertEqual(self.hook().returncode, 0)

    def test_a_project_can_switch_off_a_label(self):
        self.commit({"requirements.txt": "flask\n", "test_a.py": "assert total(2) == 4\n"})
        changes = {
            "calculates money": {"shop.py": "price = 2\n"},
            "writes or deletes data": {"job.py": RISKY, "sql.py": 'q = """\nUPDATE a\nSET b = 1\n"""\n'},
            "changes infrastructure": {"main.tf": "count = 2\n"},
            "weakens a test": {"test_a.py": "total(2)\n"},
            # Without a look at the packages, this name would handle access.
            "adds a package": {"requirements.txt": "flask\nrequests-oauthlib\n"},
        }
        for label, files in changes.items():
            with self.subTest(label):
                for name, text in files.items():
                    self.write(name, text)
                self.set_project("{}")
                self.assertIn(label, self.run_program([PROGRAM, "check"]).stdout)
                self.set_project(json.dumps({"off": [label]}))
                self.assertEqual(self.hook().returncode, 0)
                whole_files = self.run_program([PROGRAM, "check", *files])
                self.assertIn("No high-risk changes found.", whole_files.stdout)
                self.git("add", ".")
                self.git("commit", "-m", "x")

    def test_other_labels_count_when_one_is_off(self):
        self.write("shop.py", "price = eval(text)\n")
        self.assertIn("shop.py:1 calculates money", self.hook().stderr)
        self.set_project('{"off": ["calculates money"]}')
        self.write("shop.py", "price = eval(answer)\n")
        self.assertIn("shop.py:1 trusts outside input", self.hook().stderr)

    def test_a_wrong_off_changes_nothing(self):
        for number, off in enumerate(('"calculates money"', '["calculates"]', "[1, null]", "{}")):
            with self.subTest(off):
                self.set_project(f'{{"off": {off}}}')
                self.write("shop.py", f"price = {number}\n")
                self.assertIn("calculates money", self.hook().stderr)
                result = self.run_program([PROGRAM, "check"])
                self.assertEqual(result.returncode, 1)
                self.assertIn('"off"', result.stderr)
        self.set_project('{"off": ["calculates"]}')
        self.assertIn('"calculates money"', self.run_program([PROGRAM, "check"]).stderr)
        self.set_project('{"off": ["calculates money", "adds a package"]}')
        self.assertEqual(self.run_program([PROGRAM, "check"]).stderr, "")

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
        self.set_project("{not json")
        self.write("job.py", 'db.execute("DELETE FROM a")\n')
        self.assertEqual(self.hook().returncode, 0)
        self.assertEqual(self.hook(cwd="/does/not/exist").returncode, 0)
        self.assertEqual(self.run_program(REMIND, input="not json").returncode, 0)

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

    def test_as_a_real_git_hook(self):
        # The one from the README.
        script = re.search(r"```sh\n(.*?)```", README.read_text("utf-8"), re.DOTALL)[1]
        installed = '"$HOME/.own-your-code/bin/own-your-code" hook'
        self.assertIn(installed, script)
        hook = self.repo / ".git/hooks/pre-commit"
        hook.parent.mkdir(exist_ok=True)
        hook.write_text(script.replace(installed, REMIND_IN_SH), "utf-8", newline="\n")
        hook.chmod(0o755)
        self.write("job.py", RISKY)
        self.git("add", ".")
        first = self.git("commit", "-m", "x")
        self.assertEqual(first.returncode, 1)
        self.assertIn("job.py:1", first.stderr)
        self.assertEqual(self.git("commit", "-m", "x").returncode, 0)

        # Without the program it must not stop anybody.
        hook.write_text(script, "utf-8", newline="\n")
        self.write("job.py", RISKY * 2)
        self.assertEqual(self.git("commit", "-a", "-m", "y").returncode, 0)

    def test_the_entry_for_the_pre_commit_framework(self):
        entry = re.search(r"entry: (.*)", (ROOT / ".pre-commit-hooks.yaml").read_text("utf-8"))[1]
        name, *words = entry.split()
        program = shutil.which(name, path=str(Path(PROGRAM).parent))
        self.write("job.py", RISKY)
        self.git("add", ".")
        first = self.run_program([program, *words])
        self.assertEqual(first.returncode, 1)
        self.assertIn("job.py:1", first.stderr)
        self.assertEqual(self.run_program([program, *words]).returncode, 0)

    def test_git_asks_one_question_for_each_label(self):
        self.commit({"requirements.txt": "flask\n"})
        self.set_project('{"high": ["pricing/*"]}')
        self.write("job.py", RISKY)
        self.write("jobs/sync.py", RISKY * 2)
        self.write("pricing/vat.py", "vat = 23\n")
        self.write("requirements.txt", "flask\nrequests\n")
        self.git("add", ".")
        message = self.run_program([*REMIND, "--git"]).stderr
        questions = [
            "- writes or deletes data: What is in there if this runs twice, or stops halfway?",
            "- marked as high risk in this project: What breaks first if this is wrong?",
            "- adds a package: Who publishes it, and have you opened its page?",
        ]
        self.assertEqual([line for line in message.splitlines() if line.endswith("?")], questions)

    def test_an_agent_asks_its_own_questions(self):
        self.write("job.py", RISKY)
        self.assertNotIn("runs twice", self.hook().stderr)

    # Which files belong to the commit?

    def test_a_named_file_is_reported_and_other_files_are_not(self):
        self.write("job.py", RISKY)
        self.write("other.py", RISKY)
        result = self.hook("git add job.py && git commit -m x")
        self.assertIn("job.py:1", result.stderr)
        self.assertNotIn("other.py", result.stderr)

    def test_a_file_that_was_left_out_is_reported_when_its_turn_comes(self):
        self.write("job.py", RISKY)
        self.write("other.py", RISKY)
        self.hook("git add job.py && git commit -m x")
        self.assertIn("other.py:1", self.hook("git add other.py && git commit -m x").stderr)

    def test_a_named_file_comes_on_top_of_what_is_staged(self):
        self.write("job.py", RISKY)
        self.write("staged.py", RISKY)
        self.git("add", "staged.py")
        result = self.hook("git add job.py && git commit -m x")
        self.assertIn("job.py:1", result.stderr)
        self.assertIn("staged.py:1", result.stderr)

    def test_a_named_folder(self):
        self.write("jobs/load.py", RISKY)
        self.write("other.py", RISKY)
        result = self.hook("git add jobs && git commit -m x")
        self.assertIn("jobs/load.py:1", result.stderr)
        self.assertNotIn("other.py", result.stderr)

    def test_a_named_file_with_a_space(self):
        self.write("moje pliki/a.py", RISKY)
        self.write("other.py", RISKY)
        result = self.hook('git add "moje pliki/a.py" && git commit -m x')
        self.assertIn("moje pliki/a.py:1", result.stderr)
        self.assertNotIn("other.py", result.stderr)

    def test_a_name_starts_in_the_folder_of_the_command(self):
        self.write("sub/a.py", RISKY)
        self.write("a.py", RISKY)
        result = self.hook("cd sub && git add a.py && git commit -m x")
        self.assertIn("- sub/a.py:1", result.stderr)
        self.assertNotIn("- a.py", result.stderr)

    def test_a_folder_with_a_space(self):
        self.write("a.py", RISKY)
        moves = ('cd "my project"', "cd my\\ project", "(cd 'my project'", "ls; cd 'my project'")
        for number, move in enumerate(moves):
            self.write("my project/a.py", f'db.execute("DELETE FROM t{number}")\n')
            result = self.hook(f"{move} && git add a.py && git commit -m x")
            self.assertIn("- my project/a.py:1", result.stderr, move)

    def test_a_file_named_after_commit(self):
        self.write("job.py", "x = 1\n")
        self.write("other.py", RISKY)
        self.git("add", "job.py")
        self.git("commit", "-qm", "job")
        self.write("job.py", RISKY)
        result = self.hook("git commit job.py -m x")
        self.assertIn("job.py:1", result.stderr)
        self.assertNotIn("other.py", result.stderr)

    def test_anything_unclear_means_every_file(self):
        commands = ("git add *.py", "git add -A", "git add $FILES", "git add {other,job}.py")
        for number, command in enumerate(commands):
            self.write("other.py", f'db.execute("DELETE FROM t{number}")\n')
            result = self.hook(f"{command} && git commit -m x")
            self.assertIn("other.py:1", result.stderr, command)

    def test_commit_all_means_every_file_that_git_knows(self):
        self.write("other.py", "x = 1\n")
        self.git("add", ".")
        self.git("commit", "-qm", "other")
        commands = ("commit -am x", "commit --all -m x", 'commit -m "x" -a', "add -u && git commit -m x")
        for number, command in enumerate(commands):
            self.write("other.py", f'db.execute("DELETE FROM t{number}")\n')
            self.write("scratch.py", f'db.execute("DELETE FROM t{number}")\n')
            result = self.hook(f"git {command}")
            self.assertIn("other.py:1", result.stderr, command)
            self.assertNotIn("scratch.py", result.stderr, command)

    def test_a_deleted_file_can_be_named(self):
        self.write("old.py", "x = 1\n")
        self.git("add", ".")
        self.git("commit", "-qm", "old")
        (self.repo / "old.py").unlink()
        self.write("scratch.py", RISKY)
        self.assertEqual(self.hook("git add old.py && git commit -m x").returncode, 0)

    # Lines that are in the repository already

    def test_a_merge_does_not_report_the_lines_of_the_other_branch(self):
        self.write("a.py", "x = 1\n")
        self.write("test_a.py", "assert x\n")
        self.write("requirements.txt", "flask\n")
        self.git("add", ".")
        self.git("commit", "-qm", "1")
        self.git("checkout", "-qb", "feature")
        self.write("a.py", "x = 2\n")
        self.git("commit", "-qam", "mine")
        self.git("checkout", "-q", "-")
        self.write("a.py", "x = 3\n")
        self.write("billing.py", RISKY)
        self.write("users.sql", "UPDATE users\nSET active = false;\n")
        self.write("test_a.py", "")
        self.write("requirements.txt", "flask\nrequests\n")
        self.git("add", ".")
        self.git("commit", "-qm", "of a colleague")
        self.git("checkout", "-q", "feature")
        self.git("merge", "-")
        self.write("a.py", "x = 4\n")
        for command in (COMMIT, "git add a.py && git commit --no-edit", "git commit -am merge"):
            self.assertEqual(self.hook(command).returncode, 0, command)
        self.write("a.py", "os.remove(path)\n")
        result = self.hook()
        self.assertIn("a.py:1", result.stderr)
        self.assertNotIn("billing.py", result.stderr)

    def test_a_moved_file_is_not_new(self):
        self.write("job.py", RISKY)
        self.git("add", ".")
        self.git("commit", "-qm", "job")
        (self.repo / "job.py").rename(self.repo / "moved.py")
        self.assertEqual(self.hook("git add -A && git commit -m move").returncode, 0)

    def test_a_line_that_moves_to_another_file_is_not_new(self):
        self.write("job.py", RISKY + "x = 1\n")
        self.git("add", ".")
        self.git("commit", "-qm", "job")
        self.write("job.py", "x = 1\n")
        self.git("add", ".")
        self.write("other.py", RISKY)
        self.assertEqual(self.hook("git add job.py other.py && git commit -m x").returncode, 0)

    def test_a_statement_over_two_lines_can_move_too(self):
        self.write("jobs/old.sql", "UPDATE users\nSET active = false;\n")
        self.git("add", ".")
        self.git("commit", "-qm", "old")
        self.write("jobs/old.sql", "SELECT 1;\n")
        self.write("jobs/new.sql", "SELECT 2;\nUPDATE users\nSET active = false;\n")
        self.assertEqual(self.hook().returncode, 0)

    def test_other_line_ends_are_not_new(self):
        self.write("job.py", RISKY)
        self.git("add", ".")
        self.git("commit", "-qm", "job")
        (self.repo / "job.py").write_bytes(RISKY.replace("\n", "\r\n").encode())
        self.assertEqual(self.hook().returncode, 0)

    def test_words_in_the_message_are_not_commands(self):
        self.write("job.py", RISKY)
        for message in ("feat: add login", "use rm -a", "explain git add"):
            self.assertEqual(self.hook(f'git commit -m "{message}"').returncode, 0, message)

    def test_searching_for_the_words_is_not_a_commit(self):
        self.write("job.py", RISKY)
        self.git("add", ".")
        for command in (
            'grep -rn "git commit" .', "rg 'git commit' docs", 'echo "git commit"',
            'rg "git add|git commit"', 'grep -c "git commit" job.py', "git --no-pager grep -n commit",
            "git --no-pager log --grep commit", "git status  # before git commit",
            'gh pr create --body "First run git commit"', "git commit --dry-run",
            "cat > release.sh <<'EOF'\ngit commit -m release\nEOF\nchmod +x release.sh",
        ):
            self.assertEqual(self.hook(command).returncode, 0, command)
        result = self.hook('grep "git commit" job.py; git commit -m x')
        self.assertEqual(result.returncode, 2)

    def test_a_commit_in_another_shell_is_a_commit(self):
        for number, command in enumerate((
            'bash -c "git commit -m x"', "bash -lc 'git commit -m x'", '"git" commit -m x',
            'powershell -Command "git commit -m x"', 'cmd /c "git commit -m x"',
            "bash <<'EOF'\ngit commit -m x\nEOF", 'eval "git commit -m x"',
            "# don't forget\ngit commit -m \"it's\"", 'out="$(git commit -m x 2>&1)"',
        )):
            self.write("job.py", f'db.execute("DELETE FROM t{number}")\n')
            self.git("add", ".")
            self.assertEqual(self.hook(command).returncode, 2, command)

    def test_similar_commands_are_not_a_commit(self):
        self.write("job.py", RISKY)
        self.git("add", ".")
        for command in ("git commit-tree HEAD", "git commit-graph write"):
            self.assertEqual(self.hook(command).returncode, 0, command)

    def test_other_ways_to_go_to_a_folder(self):
        folder = self.home / "project"
        folder.mkdir()
        self.run_program(["git", "init", "-q"], cwd=folder)
        for number, command in enumerate((
            f'cd "$HOME/project" && {COMMIT}', f"cd ${{HOME}}/project; {COMMIT}",
            f"bash -lc 'cd ~/project && {COMMIT}'", f"pushd ~/project && {COMMIT}",
            f"Set-Location ~/project; {COMMIT}", f"cat > ~/x <<EOF\nit's\nEOF\ncd ~/project && {COMMIT}",
        )):
            (folder / "job.py").write_text(f'db.execute("DELETE FROM t{number}")\n', "utf-8")
            result = self.hook(command, cwd=tempfile.gettempdir())
            self.assertEqual(result.returncode, 2, command)

    def test_gemini_and_kiro_name_the_folder_next_to_the_command(self):
        for number, folder in enumerate(({"dir_path": self.repo.name}, {"cwd": str(self.repo)})):
            self.write("job.py", f'db.execute("DELETE FROM t{number}")\n')
            payload = {"tool_input": {"command": COMMIT, **folder}}
            result = self.hook(payload=payload, cwd=self.repo.parent)
            self.assertEqual(result.returncode, 2, folder)

    def test_a_folder_that_only_the_shell_knows(self):
        self.write("job.py", RISKY)
        self.assertEqual(self.hook(f'cd "$PROJECT" && {COMMIT}').returncode, 2)

    def test_a_new_repository_somewhere_else_is_not_this_one(self):
        self.write("job.py", RISKY)
        self.assertEqual(self.hook(f"mkdir app && cd app && git init && {COMMIT}").returncode, 0)

    # What agents send and what they want to hear

    def test_powershell_separates_commands_with_a_semicolon(self):
        command = {"command": "git add . ; git commit -m x"}
        payloads = [
            {"tool_name": "PowerShell", "tool_input": command},
            {"toolName": "powershell", "toolArgs": command},
        ]
        for number, payload in enumerate(payloads):
            self.write("job.py", f'db.execute("DELETE FROM t{number}")\n')
            self.assertEqual(self.hook(payload=payload).returncode, 2, payload)

    def test_ignores_byte_order_marks(self):
        payload = json.dumps({"cwd": str(self.repo), "tool_input": {"command": COMMIT}})
        for number, marks in enumerate(("\ufeff", "\ufeff\ufeff")):
            self.write("job.py", f'db.execute("DELETE FROM t{number}")\n')
            self.assertEqual(self.run_program(REMIND, input=marks + payload).returncode, 2)

    def test_reads_a_command_that_is_not_valid_utf_8(self):
        self.write("job.py", RISKY)
        payload = {"cwd": str(self.repo), "tool_input": {"command": f"{COMMIT} -m MESSAGE"}}
        broken = json.dumps(payload).encode().replace(b"MESSAGE", b"\xbf\xf3\xb3w")
        self.assertEqual(self.run_program(REMIND, input=broken, encoding=None).returncode, 2)

    def test_ignores_arguments_it_does_not_know(self):
        result = self.run_program([*REMIND, "--new", "option"], input="{}")
        self.assertEqual((result.returncode, result.stdout, result.stderr), (0, "", ""))

    def cursor(self, command, **changes):
        event = {"hook_event_name": "beforeShellExecution", "command": command, **changes}
        result = self.hook(payload=event)
        self.assertEqual(result.returncode, 0)
        return json.loads(result.stdout)

    def test_cursor_gets_its_answer_on_stdout(self):
        self.write("job.py", RISKY)
        answer = self.cursor(COMMIT)
        self.assertEqual(answer["permission"], "deny")
        self.assertIn("job.py:1", answer["user_message"])
        self.assertIn("job.py:1", answer["agent_message"])

    def test_cursor_gets_an_empty_answer_when_there_is_nothing_to_say(self):
        self.assertEqual(self.cursor("ls"), {})
        self.assertEqual(self.cursor(COMMIT), {})

    def test_cursor_gets_an_empty_answer_after_an_error(self):
        self.set_project("{not json")
        self.write("job.py", RISKY)
        self.assertEqual(self.cursor(COMMIT), {})

    def test_cursor_can_leave_the_folder_empty(self):
        self.write("job.py", RISKY)
        answer = self.cursor(COMMIT, cwd="", workspace_roots=[str(self.repo)])
        self.assertEqual(answer["permission"], "deny")

    def test_cursor_can_use_the_format_of_claude_code(self):
        self.write("job.py", RISKY)
        payload = {
            "hook_event_name": "preToolUse",
            "cursor_version": "2.0",
            "tool_input": {"command": COMMIT},
        }
        answer = json.loads(self.hook(payload=payload).stdout)
        self.assertEqual(answer["permission"], "deny")

    def test_cursor_can_leave_out_the_word_hook(self):
        # From a hook of Claude Code it takes the "command", but not the "args".
        self.write("job.py", RISKY)
        payload = {"cursor_version": "2.0", "cwd": str(self.repo), "tool_input": {"command": COMMIT}}
        result = self.run_program([PROGRAM], input=json.dumps(payload))
        self.assertEqual((result.returncode, result.stderr), (0, ""))
        self.assertEqual(json.loads(result.stdout)["permission"], "deny")

    # Whatever goes wrong, the commit goes through

    def test_a_file_that_cannot_be_written_never_blocks(self):
        self.write("job.py", RISKY)
        (self.repo / ".git/own-your-code-seen").mkdir()
        for mode in ("remind", "strict"):
            self.set_mode(mode)
            self.assertEqual(self.hook().returncode, 0, mode)

    def test_a_missing_git_never_blocks(self):
        self.write("job.py", RISKY)
        self.env["PATH"] = str(self.home)
        self.assertEqual(self.hook().returncode, 0)

    def test_an_agent_that_never_closes_stdin_does_not_wait_forever(self):
        program = subprocess.Popen(REMIND, stdin=subprocess.PIPE, env=self.env)
        self.addCleanup(program.stdin.close)
        self.assertEqual(program.wait(timeout=10), 0)

    def test_an_agent_that_never_closes_stdin_gets_its_answer_at_once(self):
        self.write("job.py", RISKY)
        payload = {"cwd": str(self.repo), "tool_input": {"command": COMMIT}}
        program = subprocess.Popen(
            REMIND, stdin=subprocess.PIPE, stderr=subprocess.DEVNULL, env=self.env
        )
        self.addCleanup(program.stdin.close)
        program.stdin.write(json.dumps(payload).encode())
        program.stdin.flush()
        self.assertEqual(program.wait(timeout=10), 2)

    # Modes

    def test_your_own_mode_counts_in_every_project(self):
        self.write("job.py", RISKY)
        self.set_mode("quiet")
        self.assertEqual(self.hook().returncode, 0)
        self.set_mode("remind")
        self.assertEqual(self.hook().returncode, 2)

    def test_the_mode_of_the_project_wins(self):
        self.set_project('{"mode": "remind"}')
        self.write("job.py", RISKY)
        self.set_mode("quiet")
        self.assertEqual(self.hook().returncode, 2)

    def test_an_unknown_mode_in_the_project_does_not_count(self):
        self.set_project('{"mode": "loud"}')
        self.write("job.py", RISKY)
        self.set_mode("quiet")
        self.assertEqual(self.hook().returncode, 0)

    def test_an_empty_settings_file_changes_nothing(self):
        for number, settings in enumerate(("", "\n")):
            self.set_project(settings)
            self.write("job.py", f'db.execute("DELETE FROM t{number}")\n')
            self.assertEqual(self.hook().returncode, 2, repr(settings))

    # An agent must not switch the reminder off on its way to a commit

    def test_settings_do_not_count_before_they_are_committed(self):
        self.set_mode("strict")
        for number, settings in enumerate(('{"mode": "quiet"}', '{"ignore": ["*"]}', "{not json")):
            self.write(".own-your-code.json", settings)
            self.write("job.py", f'db.execute("DELETE FROM t{number}")\n')
            for command in (COMMIT, "git add job.py && git commit -m x"):
                self.assertIn("job.py:1", self.hook(command).stderr, settings)

    def test_uncommitted_settings_do_not_replace_the_committed_ones(self):
        self.set_project('{"mode": "strict", "high": ["game/*"]}')
        self.write(".own-your-code.json", '{"mode": "quiet"}')
        self.write("game/score.py", "score = 1\n")
        for _ in range(2):
            self.assertIn("game/score.py:1", self.hook("git add game && git commit -m x").stderr)

    def test_a_commit_that_changes_the_settings_is_paused(self):
        place = ".own-your-code.json:1 changes what own-your-code checks"
        self.write(".own-your-code.json", '{"mode": "strict"}\n')
        self.assertIn(place, self.hook().stderr, "new")
        self.set_project('{"mode": "strict"}\n')
        self.write(".own-your-code.json", '{"mode": "quiet"}\n')
        self.assertIn(place, self.hook().stderr, "changed")
        (self.repo / ".own-your-code.json").unlink()
        self.assertIn(place, self.hook("git add -A && git commit -m x").stderr, "deleted")

    def test_a_project_cannot_ignore_its_own_settings(self):
        self.set_project('{"ignore": ["*.json"]}\n')
        self.write(".own-your-code.json", '{"ignore": ["*.json"], "mode": "quiet"}\n')
        self.write("package.json", '{"scripts": {"clean": "rm -rf dist"}}\n')
        result = self.hook()
        self.assertIn(".own-your-code.json:1", result.stderr)
        self.assertNotIn("package.json", result.stderr)

    def test_an_entry_that_moves_within_the_settings_is_reported(self):
        # Anywhere else, a line that is removed here and added there has only moved.
        self.set_project('{\n"high": [\n"pay/*",\n"a/*"\n],\n"ignore": [\n"b/*"\n]\n}\n')
        self.write(
            ".own-your-code.json", '{\n"high": [\n"a/*"\n],\n"ignore": [\n"pay/*",\n"b/*"\n]\n}\n'
        )
        self.assertIn("changes what own-your-code checks", self.hook().stderr)

    # Strict mode

    def test_strict_keeps_the_commit_paused(self):
        self.set_mode("strict")
        self.write("job.py", RISKY)
        self.assertEqual(self.hook().returncode, 2)
        self.assertEqual(self.hook().returncode, 2)

    def test_strict_shows_both_commands(self):
        self.set_mode("strict")
        self.write("job.py", RISKY)
        lines = self.hook().stderr.splitlines()
        self.assertIn("~/.own-your-code/bin/own-your-code explained", lines)
        self.assertIn('~/.own-your-code/bin/own-your-code skip "their reason"', lines)

    def test_strict_lets_an_explained_commit_through(self):
        self.set_mode("strict")
        self.write("job.py", RISKY)
        self.hook()
        result = self.run_program([PROGRAM, "explained"])
        self.assertEqual((result.returncode, len(result.stdout.splitlines())), (0, 1))
        self.assertEqual(self.hook().returncode, 0)

    def test_strict_lets_a_skipped_commit_through(self):
        self.set_mode("strict")
        self.write("job.py", RISKY)
        self.hook()
        result = self.run_program([PROGRAM, "skip", "hotfix for the demo"])
        self.assertEqual((result.returncode, len(result.stdout.splitlines())), (0, 1))
        self.assertEqual(self.hook().returncode, 0)

    def test_skip_writes_the_reason_down(self):
        self.set_mode("strict")
        self.write("job.py", RISKY)
        self.hook()
        self.run_program([PROGRAM, "skip", "hotfix\nfor | the demo"])
        self.assertEqual(
            (self.repo / ".understanding/debt.md").read_text("utf-8"),
            f"# Understanding debt\n\n- [ ] {date.today()} | high | `job.py:1` | "
            "writes or deletes data, committed without explaining: hotfix for / the demo\n",
        )

    def test_git_does_not_see_the_debt(self):
        self.set_mode("strict")
        self.write("job.py", RISKY)
        self.hook()
        self.run_program([PROGRAM, "skip", "hotfix"])
        self.assertEqual(self.git("status", "--porcelain").stdout, "?? job.py\n")

    def test_skip_needs_a_reason(self):
        self.set_mode("strict")
        self.write("job.py", RISKY)
        self.hook()
        self.assertEqual(self.run_program([PROGRAM, "skip", " "]).returncode, 1)
        self.assertEqual(self.hook().returncode, 2)

    def test_a_reason_needs_no_quotes(self):
        self.set_mode("strict")
        self.write("job.py", RISKY)
        self.hook()
        self.run_program([PROGRAM, "skip", "-", "hotfix", "for", "today"])
        self.assertEqual(self.hook().returncode, 0)
        debt = (self.repo / ".understanding/debt.md").read_text("utf-8")
        self.assertIn("explaining: - hotfix for today\n", debt)

    def test_skip_works_when_the_list_cannot_be_written(self):
        self.set_mode("strict")
        self.write("job.py", RISKY)
        (self.repo / ".understanding/debt.md").mkdir(parents=True)
        self.hook()
        result = self.run_program([PROGRAM, "skip", "hotfix"])
        self.assertEqual((result.returncode, len(result.stdout.splitlines())), (0, 1))
        self.assertEqual(self.hook().returncode, 0)

    def test_nothing_paused_is_not_an_error(self):
        for command in (["explained"], ["skip", "hotfix"]):
            result = self.run_program([PROGRAM, *command])
            self.assertEqual(result.returncode, 0)
            self.assertIn("Nothing is paused", result.stdout)

    def test_strict_pauses_again_for_a_new_risky_line(self):
        self.set_mode("strict")
        self.write("job.py", RISKY)
        self.hook()
        self.run_program([PROGRAM, "explained"])
        self.write("job.py", RISKY + "os.remove(path)\n")
        self.assertIn("job.py:2", self.hook().stderr)

    def test_strict_accepts_the_answer_and_the_commit_in_one_command(self):
        self.set_mode("strict")
        self.write("job.py", RISKY)
        self.hook()
        for answer in ("explained", 'skip "hotfix"'):
            command = f"~/.own-your-code/bin/own-your-code {answer} && {COMMIT}"
            self.assertEqual(self.hook(command).returncode, 0, answer)

    def test_strict_checks_the_lines_when_the_answer_comes_in_the_same_command(self):
        self.set_mode("strict")
        command = f"~/.own-your-code/bin/own-your-code explained && {COMMIT}"
        self.write("job.py", RISKY)
        self.assertEqual(self.hook(command).returncode, 2, "never paused before")
        self.write("job.py", RISKY + "os.remove(path)\n")
        self.assertEqual(self.hook(command).returncode, 2, "a new line")

    @unittest.skipUnless(shutil.which("sh"), "needs sh")
    def test_strict_the_command_in_the_message_works_from_another_folder(self):
        self.set_mode("strict")
        (self.home / ".own-your-code/bin").mkdir()
        shutil.copy(PROGRAM, self.home / ".own-your-code/bin")
        self.write("job.py", RISKY)
        self.git("add", ".")
        outside = tempfile.gettempdir()
        commit = f'git -C "{self.repo.as_posix()}" commit -m x'
        message = self.hook(commit, cwd=outside).stderr
        command = next(line for line in message.splitlines() if line.endswith(" explained"))
        self.run_program(["sh", "-c", command], cwd=outside)
        self.assertEqual(self.hook(commit, cwd=outside).returncode, 0)

    def test_strict_as_a_git_hook(self):
        self.set_mode("strict")
        self.write("job.py", RISKY)
        self.git("add", ".")
        self.assertEqual(self.run_program([*REMIND, "--git"]).returncode, 1)
        self.assertEqual(self.run_program([*REMIND, "--git"]).returncode, 1)
        self.run_program([PROGRAM, "explained"])
        self.assertEqual(self.run_program([*REMIND, "--git"]).returncode, 0)

    def test_strict_git_shows_a_command_that_works_without_an_installation(self):
        # The pre-commit framework keeps its own copy of the program, and that can be the only one.
        self.set_mode("strict")
        copy = self.home / ".cache/pre-commit" / NAME
        installed = self.home / ".own-your-code/bin" / NAME
        self.write("job.py", RISKY)
        self.git("add", ".")
        for file in (copy, installed):
            file.parent.mkdir(parents=True)
            shutil.copy(PROGRAM, file)
            message = self.run_program([copy, "hook", "--git"]).stderr
            command = next(line for line in message.splitlines() if line.endswith(" explained"))
            self.assertIn(f"~/{file.relative_to(self.home).parent.as_posix()}/own-your-code", command)
            self.run_program(["sh", "-c", command])
            self.assertEqual(self.run_program([copy, "hook", "--git"]).returncode, 0)
            (self.repo / ".git/own-your-code-seen").unlink()

    def test_notices_a_removed_line_even_after_hook_saw_it_added(self):
        self.write("auth.py", "if not user.is_admin:\n    raise Forbidden\nrun()\n")
        self.assertEqual(self.hook().returncode, 2)
        self.git("add", ".")
        self.git("commit", "-qm", "auth")
        self.write("auth.py", "run()\n")
        result = self.hook()
        self.assertEqual(result.returncode, 2)
        self.assertIn("auth.py:1 handles access or secrets", result.stderr)

    def test_removed_line_in_deleted_file_reports_original_line_number(self):
        self.write("job.py", "x = 1\ny = 2\n" + RISKY)
        self.git("add", ".")
        self.git("commit", "-qm", "job")
        (self.repo / "job.py").unlink()
        result = self.hook("git add -A && git commit -m rm")
        self.assertEqual(result.returncode, 2)
        self.assertIn("job.py:3 writes or deletes data", result.stderr)

    def test_replacing_one_risky_line_with_two_identical_lines_still_pauses(self):
        self.write("job.py", RISKY + "x = 1\n")
        self.git("add", ".")
        self.git("commit", "-qm", "job")
        self.write("job.py", "x = 1\n" + RISKY + RISKY)
        self.assertEqual(self.hook().returncode, 2)

    def test_camelcase_money_and_orm_writes_are_detected(self):
        cases = [
            ("app.ts", "const totalPrice = qty * unitPrice;\n", "calculates money"),
            ("routes/tickets.js", "await db.ticket.create({ data: { eventId } });\n", "writes or deletes data"),
            ("routes/tickets.js", "app.post('/buy', requireLogin, handler);\n", "handles access or secrets"),
            ("src/files.rs", "fs::remove_file(&path)?;\n", "writes or deletes data"),
            ("src/mcp.rs", "#[rmcp::tool]\nfn run() {}\n", "gives an agent a tool"),
        ]
        for path, content, expected in cases:
            self.write(path, content)
            result = self.hook(f'git add "{path}" && git commit -m x')
            self.assertEqual(result.returncode, 2, path)
            self.assertIn(expected, result.stderr, path)
            (self.repo / path).unlink()
        self.write("safe.ts", "const costume = accost(); const COSTLY = false;\n")
        self.assertEqual(self.hook("git add safe.ts && git commit -m x").returncode, 0)

    def test_custom_patterns_in_project_settings(self):
        self.set_project(
            json.dumps({"patterns": [{"label": "touches ledger", "match": r"LedgerEntry\."}]})
        )
        self.write("ledger.py", "LedgerEntry.post(1)\n")
        result = self.hook()
        self.assertEqual(result.returncode, 2)
        self.assertIn("ledger.py:1 touches ledger", result.stderr)

    def test_strict_empty_skip_in_same_command_does_not_bypass(self):
        self.set_mode("strict")
        self.write("job.py", RISKY)
        self.hook()
        command = f'~/.own-your-code/bin/own-your-code skip ""; {COMMIT}'
        self.assertEqual(self.hook(command).returncode, 2)

    def test_wrappers_with_flag_values_and_backticks_are_commits(self):
        for number, command in enumerate((
            "sudo -u root git commit -m x",
            "env -C /tmp git commit -m x",
            "timeout -s KILL 30 git commit -m x",
            "out=`git commit -m x`",
        )):
            self.write("job.py", f'db.execute("DELETE FROM w{number}")\n')
            self.git("add", ".")
            self.assertEqual(self.hook(command).returncode, 2, command)

    def test_check_command_previews_risks_and_validates_settings(self):
        self.write("job.py", RISKY)
        result = self.run_program([PROGRAM, "check"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("job.py:1", result.stdout)
        self.assertIn("writes or deletes data", result.stdout)
        self.assertIn("What is in there if this runs twice", result.stdout)
        # Dry-run must not record lines as seen.
        self.assertFalse((self.repo / ".git/own-your-code-seen").exists())

        staged_only = self.run_program([PROGRAM, "check", "--staged"])
        self.assertEqual(staged_only.returncode, 0)
        self.assertIn("No high-risk changes found.", staged_only.stdout)

        direct = self.run_program([PROGRAM, "check", "job.py"])
        self.assertEqual(direct.returncode, 0)
        self.assertIn("job.py:1", direct.stdout)
        self.assertEqual(direct.stdout.count("?"), 1)

        self.write(".own-your-code.json", '{"mode": "loud", "ignored": ["a"]}')
        invalid = self.run_program([PROGRAM, "check"])
        self.assertEqual(invalid.returncode, 1)
        self.assertIn('unknown key "ignored"', invalid.stderr)

    # git push

    def add_server(self):
        """A server that has everything up to now, and a branch called main."""
        server = self.home / "server.git"
        self.git("init", "-q", "--bare", str(server))
        self.git("checkout", "-q", "-B", "main")
        self.git("remote", "add", "origin", str(server))
        self.git("push", "-q", "-u", "origin", "main")

    def add_branch(self, files, name="agent"):
        """A branch that nobody here has looked at, for example of an agent in the cloud."""
        self.git("checkout", "-q", "-b", name)
        self.commit(files)
        self.git("checkout", "-q", "-")

    def test_a_push_pauses_for_a_merged_branch(self):
        self.add_server()
        self.add_branch({"job.py": RISKY})
        self.git("merge", "-q", "--no-ff", "--no-edit", "agent")
        first = self.hook("git push")
        self.assertEqual(first.returncode, 2)
        self.assertIn("paused this push once", first.stderr)
        self.assertIn("- job.py:1 writes or deletes data\n", first.stderr)
        self.assertNotIn("commit", first.stderr)
        self.assertEqual(self.hook("git push").returncode, 0)

    def test_strict_a_push_waits_until_it_is_explained(self):
        self.set_mode("strict")
        self.add_server()
        self.add_branch({"job.py": RISKY})
        self.git("merge", "-q", "agent")
        for _ in range(2):
            result = self.hook("git push")
            self.assertEqual(result.returncode, 2)
            self.assertIn("this push stays paused", result.stderr)
        self.run_program([PROGRAM, "explained"])
        self.assertEqual(self.hook("git push").returncode, 0)

    def test_what_paused_a_commit_does_not_pause_the_push(self):
        self.commit({
            "requirements.txt": "flask\n",
            "tests/test_a.py": "assert a()\nassert b()\n",
            "tests/test_b.py": "def test_b():\n    assert b()\n",
        })
        self.add_server()
        changes = [
            {"job.py": RISKY, "auth.py": "check_permission(user)\n"},
            {"users.sql": "UPDATE users\nSET active = false;\n"},
            {"requirements.txt": "flask\nrich\n"},
            {"tests/test_a.py": "assert b()\n"},
            {"tests/test_b.py": "@pytest.mark.skip\ndef test_b():\n    assert b()\n"},
        ]
        for files in changes:
            for path, text in files.items():
                self.write(path, text)
            self.assertEqual(self.hook().returncode, 2)
            self.git("add", ".")
            self.git("commit", "-qm", "x")
        # Now all of these lines have other numbers.
        moved = {path: "\n" * 3 + (self.repo / path).read_text("utf-8")
                 for path in ("job.py", "users.sql", "requirements.txt", "tests/test_b.py")}
        self.commit(moved)
        result = self.hook("git push")
        self.assertEqual((result.returncode, result.stderr), (0, ""))
        self.add_branch({"tests/test_a.py": "", "tests/test_b.py": "def test_b():\n    b()\n"})
        self.git("merge", "-q", "agent")
        message = self.hook("git push").stderr
        self.assertIn("- tests/test_a.py:2 weakens a test\n", message)
        self.assertNotIn("test_b.py", message)

    def test_a_push_looks_at_the_branches_that_it_names(self):
        self.add_server()
        self.add_branch({"job.py": RISKY})
        self.add_branch({"notes.py": "x = 1\n"}, "harmless")
        for command in (
            "git push", "git push origin main", "git push origin harmless HEAD", "git push origin -o agent main",
        ):
            self.assertEqual(self.hook(command).returncode, 0, command)
        for command in (
            "git push origin agent",
            "git push -u origin main +agent:refs/heads/other",
            "git push -o ci.skip origin agent --tags",
            "git checkout agent && git push",
            "git switch agent && git push origin HEAD:main",
            "git checkout -b new && git push origin new agent",
        ):
            self.assertIn("job.py:1", self.hook(command).stderr, command)
            (self.repo / ".git/own-your-code-seen").unlink()

    def test_a_push_of_a_branch_that_does_not_exist_yet(self):
        self.add_server()
        self.commit({"job.py": RISKY})
        for command in (
            "git checkout -b new && git push -u origin new",
            'git push origin "$(git branch --show-current)"',
            "git push origin $BRANCH",
        ):
            self.assertIn("job.py:1", self.hook(command).stderr, command)
            (self.repo / ".git/own-your-code-seen").unlink()

    def test_a_push_compares_with_the_right_branch_of_the_server(self):
        self.add_server()
        self.git("checkout", "-q", "-b", "release")
        self.commit({"old.py": RISKY})
        self.git("push", "-q", "-u", "origin", "release")
        # From now on a branch goes to one with its own name, wherever it began.
        self.git("config", "push.default", "current")
        self.git("checkout", "-q", "-b", "fix", "origin/release")
        self.commit({"notes.py": "x = 1\n"})
        self.assertEqual(self.hook("git push").stderr, "")
        self.commit({"job.py": RISKY})
        self.git("push", "-q")
        self.commit({"notes.py": "x = 2\n"})
        self.assertEqual(self.hook("git push").stderr, "")

    def test_a_push_without_code_passes(self):
        self.add_server()
        self.write("job.py", RISKY)
        self.git("add", ".")
        self.assertEqual(self.hook("git push").returncode, 0)  # that stays here
        self.git("commit", "-qm", "x")
        for command in (
            "git push --tags",
            "git push origin --tags",
            "git push --delete origin old",
            "git push -d origin old",
            "git push origin :old",
            "git push --dry-run",
            "git push -n origin main",
            "git push --help",
            "git stash push",
            "docker push app",
            'git log -m "git push"',
        ):
            self.assertEqual(self.hook(command).returncode, 0, command)
        self.assertEqual(self.hook("git push --follow-tags").returncode, 2)

    def test_a_commit_and_a_push_in_one_command(self):
        self.commit({"requirements.txt": "flask==3.0\n"})
        self.add_server()
        self.add_branch({"requirements.txt": "flask==3.0\nrich\n", "job.py": RISKY})
        self.git("merge", "-q", "agent")
        self.write("requirements.txt", "flask==3.1\nrich\n")
        self.write("other.py", RISKY)
        message = self.hook("git add . && git commit -m x && git push").stderr
        self.assertIn("paused this push once", message)
        places = re.findall(r"^- (\S+)", message, re.MULTILINE)
        self.assertEqual(sorted(places), ["job.py:1", "other.py:1", "requirements.txt:2"])
        self.assertEqual(self.hook("git add . && git commit -m x && git push").returncode, 0)

    def test_a_merge_and_a_push_in_one_command(self):
        self.add_server()
        self.add_branch({"job.py": RISKY})
        self.git("push", "-q", "-u", "origin", "agent")
        self.commit({"auth.py": "check_permission(user)\n"})  # the branch is older than this
        self.git("push", "-q")
        self.git("checkout", "-q", "agent")
        self.assertEqual(self.hook("git push").returncode, 0)
        for command in (
            "git checkout main && git merge agent && git push",
            'git switch main && git merge --no-ff -m "Merge it" origin/agent && git push origin main',
            "git checkout main; git cherry-pick agent; git push",
        ):
            message = self.hook(command).stderr
            self.assertIn("job.py:1", message, command)
            self.assertNotIn("auth.py", message)
            (self.repo / ".git/own-your-code-seen").unlink()

    def test_what_the_main_branch_has_already_does_not_pause_a_push(self):
        self.commit({"requirements.txt": "flask\n"})
        self.add_server()
        self.git("checkout", "-q", "-b", "feature")
        self.git("push", "-q", "-u", "origin", "feature")
        self.git("checkout", "-q", "main")
        self.commit({
            "of_a_colleague.py": RISKY,
            "requirements.txt": "flask\nrich\n",
            ".own-your-code.json": '{"high": ["pay/*"]}\n',
        })
        self.git("push", "-q")
        self.git("checkout", "-q", "feature")
        self.commit({"mine.py": "x = 1\n"})
        self.git("merge", "-q", "--no-edit", "origin/main")
        self.assertEqual(self.hook("git push").stderr, "")
        self.commit({"pay/tax.py": "tax = 23\n"})
        self.assertIn("- pay/tax.py:1 ", self.hook("git push").stderr)

    def test_the_first_push_of_a_branch(self):
        self.commit({"old.py": RISKY})
        self.add_server()
        self.git("checkout", "-q", "-b", "feature")
        self.commit({"job.py": RISKY})
        message = self.hook("git push -u origin feature").stderr
        self.assertIn("job.py:1", message)
        self.assertNotIn("old.py", message)

    def test_a_push_passes_without_anything_to_compare(self):
        self.commit({"job.py": RISKY})
        self.assertEqual(self.hook("git push").returncode, 0)
        self.git("remote", "add", "origin", str(self.home / "server.git"))
        self.assertEqual(self.hook("git push -u origin main").returncode, 0)

    def test_settings_of_a_merged_branch_do_not_count_for_its_push(self):
        self.add_server()
        self.add_branch({".own-your-code.json": '{"mode": "quiet"}', "job.py": RISKY})
        self.git("merge", "-q", "agent")
        message = self.hook("git push").stderr
        self.assertIn("- job.py:1 ", message)
        self.assertIn("- .own-your-code.json:1 changes what own-your-code checks", message)

    def test_the_settings_of_the_server_count_until_new_ones_are_seen(self):
        self.add_server()
        self.add_branch({".own-your-code.json": '{"mode": "quiet"}', "pay/tax.py": "tax = 23\n"})
        self.commit({".own-your-code.json": '{"high": ["pay/*"]}'})
        self.git("push", "-q")
        self.git("checkout", "-q", "agent")
        message = self.hook("git checkout main && git merge agent && git push").stderr
        self.assertIn("- pay/tax.py:1 ", message)

    def test_settings_count_for_a_push_after_their_commit_was_paused(self):
        self.add_server()
        self.write(".own-your-code.json", '{\n\n"ignore": ["generated/*"]}\n')
        self.assertEqual(self.hook().returncode, 2)
        self.git("add", ".")
        self.git("commit", "-qm", "settings")
        self.commit({"generated/job.py": RISKY})
        self.assertEqual(self.hook("git push").stderr, "")

    def test_a_push_knows_what_was_paused_in_a_worktree(self):
        self.add_server()
        folder = self.home / "worktree"
        self.git("worktree", "add", "-q", "-b", "agent", str(folder))
        (folder / "job.py").write_text(RISKY, "utf-8")
        self.assertEqual(self.hook(cwd=folder).returncode, 2)
        self.assertEqual(self.hook(cwd=folder).returncode, 0)
        self.git("-C", str(folder), "add", ".")
        self.git("-C", str(folder), "commit", "-qm", "job")
        self.git("merge", "-q", "agent")
        self.assertEqual(self.hook("git push").stderr, "")

    # Compare with another branch

    def places(self, *arguments, **options):
        """The places that `own-your-code check` finds, like "+ job.py:1 writes or deletes data"."""
        result = self.run_program([PROGRAM, "check", *arguments], **options)
        self.assertEqual((result.returncode, result.stderr), (0, ""))
        lines = re.findall(r"^.*:\d+  .+$", result.stdout, re.MULTILINE)
        return sorted(line.replace("  ", " ") for line in lines)

    def test_check_compares_with_a_branch(self):
        self.commit({"auth.py": "check_permission(user)\nrun()\n", "requirements.txt": "flask\n"})
        self.git("branch", "trunk")
        self.git("checkout", "-q", "-b", "feature")
        self.commit({"auth.py": "run()\n"})
        self.commit({"jobs/job.py": RISKY, "requirements.txt": "flask\nrich\n"})
        self.git("checkout", "-q", "trunk")
        self.commit({"after_the_fork.py": RISKY})
        self.git("checkout", "-q", "feature")
        self.write("not_committed.py", RISKY)
        self.write("jobs/job.py", "")
        expected = [
            "+ jobs/job.py:1 writes or deletes data",
            "+ requirements.txt:2 adds a package",
            "- auth.py:1 handles access or secrets",
        ]
        self.assertEqual(self.places("--base", "trunk"), expected)
        self.assertEqual(self.places("--base", "trunk", cwd=self.repo / "jobs"), expected)
        self.assertEqual(self.places("--base", "HEAD"), [])
        self.assertFalse((self.repo / ".git/own-your-code-seen").exists())

    def test_check_reads_docstrings_of_both_branches(self):
        text = '"""Pays users.\n\nThe price is in {}.\n"""\n'
        self.commit({"added.py": "run()\n", "removed.py": text.format("cents")})
        self.git("branch", "trunk")
        self.commit({"added.py": text.format("euros"), "removed.py": "run()\n"})
        # On the disk, the same lines are no docstrings any more.
        self.write("added.py", "price\n" * 5)
        self.write("removed.py", "price\n" * 5)
        self.assertEqual(self.places("--base", "trunk"), [])

    def test_a_branch_cannot_change_the_settings_for_its_own_check(self):
        self.git("checkout", "-q", "-b", "trunk")
        self.git("branch", "feature")
        self.commit({".own-your-code.json": '{"ignore": ["old/*"]}'})
        self.git("checkout", "-q", "feature")
        self.commit({".own-your-code.json": '{"ignore": ["*"]}', "job.py": RISKY, "old/job.py": RISKY})
        places = self.places("--base", "trunk")
        self.assertIn("+ job.py:1 writes or deletes data", places)
        self.assertIn("+ .own-your-code.json:1 changes what own-your-code checks", places)
        self.assertNotIn("old/job.py", " ".join(places))

    def test_check_works_in_a_clone_like_the_one_of_github_actions(self):
        self.git("checkout", "-q", "-b", "trunk")
        self.git("checkout", "-q", "-b", "feature")
        self.commit({"job.py": RISKY})
        self.git("checkout", "-q", "trunk")
        self.commit({"after_the_fork.py": RISKY})
        # GitHub merges the pull request for the check, and actions/checkout fetches only this.
        self.git("merge", "-q", "--no-edit", "feature")
        for depth in ("1", "2"):
            with self.subTest(depth):
                clone = self.home / depth
                self.git("clone", "-q", "--depth", depth, self.repo.as_uri(), str(clone))
                if depth == "2":
                    found = ["+ job.py:1 writes or deletes data"]
                    self.assertEqual(self.places("--base", "HEAD^1", cwd=clone), found)
                    continue
                result = self.run_program([PROGRAM, "check", "--base", "HEAD^1"], cwd=clone)
                self.assertEqual((result.returncode, result.stdout), (1, ""))
                self.assertIn("HEAD^1", result.stderr)
                self.assertIn("fetch-depth: 2", result.stderr)

    # The last commits

    def history(self, **options):
        result = self.run_program([PROGRAM, "history"], **options)
        self.assertEqual((result.returncode, result.stderr), (0, ""))
        return result.stdout

    def git_reads(self, text, *words):
        """Gives Git exactly this text. Otherwise Python changes the line ends on Windows."""
        return self.run_program(["git", *words], input=text.encode(), encoding=None).stdout.decode()

    def test_history_counts_the_commits_that_would_have_been_paused(self):
        def commit(files):
            self.commit(files)
            return self.git("rev-parse", "--short", "HEAD").stdout.strip()

        first = commit({"job.py": RISKY, "requirements.txt": "flask\n"})
        self.git("checkout", "-q", "-b", "feature")
        second = commit({
            "auth.py": "check_permission(user)\n",
            "jobs/load.py": "x = 1\n" + RISKY,
            "jobs/report.py": RISKY,
        })
        self.git("checkout", "-q", "-")
        commit({"notes.py": '"""\nDELETE FROM a\n"""\n'})
        self.git("merge", "-q", "--no-edit", "feature")  # does not count, because its commits do
        self.git("mv", "job.py", "jobs/job.py")
        commit({})
        commit({"notes.py": ""})
        third = commit({"auth.py": ""})
        commit({"auth.py": "check_permission(user)\n"})  # paused before, so not again
        self.write("not_committed.py", RISKY)

        output = self.history(cwd=self.repo / "jobs")
        self.assertIn("3 of the last 8 commits", output)
        self.assertEqual([line.strip() for line in output.splitlines() if line.startswith("  ")], [
            f"2  writes or deletes data     jobs/load.py:2 in {second}",
            f"2  handles access or secrets  auth.py:1 in {third}",
            f"1  adds a package             requirements.txt:1 in {first}",
        ])
        self.assertFalse((self.repo / ".git/own-your-code-seen").exists())

    def test_history_has_the_same_order_every_time(self):
        labels = ["five", "four", "one", "three", "two"]
        self.commit({f"{label}.py": label for label in labels})
        patterns = [{"label": label, "match": label} for label in reversed(labels)]
        self.write(".own-your-code.json", json.dumps({"patterns": patterns}))
        rows = [line.split() for line in self.history().splitlines() if line.startswith("  ")]
        self.assertEqual([row[1] for row in rows], labels)

    def test_history_uses_the_settings_on_the_disk(self):
        self.commit({"job.py": RISKY})
        self.write(".own-your-code.json", '{"ignore": ["*.py"]}')
        self.assertEqual(self.history(), "None of the last 2 commits would have been paused.\n")

    def test_history_shows_what_is_wrong_in_the_settings(self):
        self.commit({"job.py": RISKY})
        self.write(".own-your-code.json", '{"ignored": ["*.py"]}')
        result = self.run_program([PROGRAM, "history"])
        self.assertEqual(result.returncode, 1)
        self.assertIn('unknown key "ignored"', result.stderr)
        self.assertIn("1 of the last 2 commits", result.stdout)

    def test_history_stops_after_200_commits(self):
        def commits(count, files=""):
            who = "committer T <t@example.com> 0 +0000"
            return "".join(f"commit refs/heads/long\n{who}\ndata 0\n{files}\n" for _ in range(count))

        stream = commits(1, f"M 644 inline job.py\ndata {len(RISKY)}\n{RISKY}") + commits(199)
        self.git_reads(stream, "fast-import", "--quiet")
        self.git("checkout", "-q", "long")
        self.assertIn("1 of the last 200 commits", self.history())
        self.git("commit", "-q", "--allow-empty", "-m", "x")
        self.assertIn("None of the last 200 commits", self.history())

    def test_history_without_commits_or_repository(self):
        empty = self.home / "empty"
        empty.mkdir()
        outside = self.run_program([PROGRAM, "history"], cwd=empty)
        self.assertEqual((outside.returncode, outside.stdout), (1, ""))
        self.assertIn("Not inside a Git repository", outside.stderr)
        self.git("init", "-q", str(empty))
        self.assertIn("no commits", self.history(cwd=empty))

    def test_history_does_not_depend_on_the_settings_of_git(self):
        self.commit({"job.py": RISKY})
        for setting in (
            "color.ui=always", "diff.noprefix=true", "log.showSignature=true", "log.showRoot=false",
            "diff.mnemonicPrefix=true", "log.date=raw", "format.pretty=oneline", "diff.external=false",
        ):
            self.git("config", *setting.split("="))
        self.git("checkout", "-q", "--orphan", "root")
        self.git("commit", "-qm", "root")
        signature = "gpgsig -----BEGIN PGP SIGNATURE-----\n -----END PGP SIGNATURE-----"
        signed = self.git("cat-file", "commit", "HEAD").stdout.replace("\n\n", f"\n{signature}\n\n", 1)
        root = self.git_reads(signed, "hash-object", "-t", "commit", "-w", "--stdin").strip()
        self.git("reset", "-q", "--soft", root)
        output = self.history()
        self.assertIn("1 of the last 1 commits", output)
        self.assertIn(f"job.py:1 in {root[:7]}\n", output)

    # In a pull request on GitHub

    def on_github(self, *arguments):
        """What the step prints, and what it adds to the summary of the run. It must never fail."""
        summary = self.home / "summary.md"
        summary.write_text("before\n", "utf-8")
        self.env["GITHUB_STEP_SUMMARY"] = str(summary)
        result = self.run_program([PROGRAM, "check", "--github", *arguments])
        self.assertEqual((result.returncode, result.stderr), (0, ""))
        before, _, added = summary.read_text("utf-8").partition("before\n")
        self.assertEqual(before, "")
        return result.stdout, added

    def test_github_shows_the_places_in_the_diff(self):
        self.commit({"auth.py": "a()\nb()\ncheck_permission(user)\nrun()\n", "top.py": "price = 1\n"})
        self.git("branch", "trunk")
        self.commit({
            "auth.py": "x()\ny()\na()\nb()\nrun()\n",
            "jobs/a, 50%.py": f'x = 1\n{RISKY}y = 2\ndb.execute("DELETE FROM b")\n',
            "join.sql": "SELECT * FROM a JOIN b USING (id)\n",
            "top.py": "",
        })
        output, summary = self.on_github("--base", "trunk")
        data = "title=own-your-code: writes or deletes data::What is in there if this runs twice, or stops halfway?"
        self.assertEqual(output.splitlines(), [
            f"::warning file=jobs/a%2C 50%25.py,line=2,{data}",
            # This line is gone, so there is only the place where it was.
            "::warning file=auth.py,line=4,title=own-your-code: handles access or secrets"
            "::Who can do something now that they could not do before?",
            "::warning file=top.py,line=1,title=own-your-code: calculates money"
            "::Who rounds, when, and in which currency?",
            "::warning file=join.sql,line=1,title=own-your-code: joins%2C deduplicates or aggregates"
            "::Which rows disappear or double when a key is missing or duplicated?",
            # The second line of a kind in the same file says less than any other.
            f"::warning file=jobs/a%2C 50%25.py,line=4,{data}",
        ])
        places, questions = self.run_program([PROGRAM, "check", "--base", "trunk"]).stdout.split("\n\n")
        self.assertEqual(places.count("\n"), 4)
        self.assertIn(f"```diff\n{places}\n```\n", summary)
        self.assertIn(questions, summary)

    def test_github_shows_the_ten_riskiest_places(self):
        self.set_project('{"patterns": [{"label": "50%: a, b", "match": "Ledger\\\\("}]}')
        self.git("branch", "trunk")
        self.commit({
            "a.py": "".join(f'db.execute("DELETE FROM a{n}")\n' for n in range(5)),
            **{f"money{n}.py": f"price_{n} = {n}\n" for n in range(6)},
            **{f"user{n}.py": f"check_permission({n})\n" for n in range(5)},
            "z.py": "Ledger()\n",
            ".own-your-code.json": "{}",
        })
        output, summary = self.on_github("--base", "trunk")
        found = re.findall(r"^::warning file=(.*),line=1,title=own-your-code: (.*?)::", output, re.MULTILINE)
        self.assertEqual([file for file, _ in found], [
            "z.py", ".own-your-code.json", "a.py",
            "user0.py", "user1.py", "user2.py", "user3.py", "user4.py", "money0.py", "money1.py",
        ])
        self.assertEqual(found[0][1], "50%25%3A a%2C b")
        self.assertIn("::notice title=own-your-code::", output)
        self.assertIn("19 places", output)
        self.assertEqual(len(re.findall(r"^[+-] \S+:\d+  ", summary, re.MULTILINE)), 19)

    def test_github_never_fails_the_pull_request(self):
        self.assertEqual(self.on_github("--base", "HEAD"), ("No high-risk changes found.\n", ""))
        output, _ = self.on_github("--base", "no such branch")
        self.assertIn('::error title=own-your-code::Cannot compare with "no such branch"', output)
        self.write("job.py", RISKY)
        self.write(".own-your-code.json", '{"off": ["50%"]}')
        output, _ = self.on_github("job.py")
        self.assertRegex(output, r'(?m)^::warning file=.own-your-code.json,title=own-your-code::.* label "50%25"')
        self.assertIn("::warning file=job.py,line=1,", output)
        # More than ten warnings are lost, so these count too.
        self.write(".own-your-code.json", json.dumps({"off": [f"label {n}" for n in range(9)]}))
        self.write("other.py", RISKY)
        output, _ = self.on_github("job.py", "other.py")
        self.assertEqual(output.count("::warning "), 10)
        for summary in (str(self.home), None):  # a folder, and not on GitHub at all
            self.env["GITHUB_STEP_SUMMARY"] = summary
            if summary is None:
                del self.env["GITHUB_STEP_SUMMARY"]
            result = self.run_program([PROGRAM, "check", "--github", "job.py"])
            self.assertEqual((result.returncode, result.stderr), (0, ""))
            self.assertEqual("::error title=own-your-code::" in result.stdout, summary is not None)

    def test_debt_command_lists_high_first_and_summarises_30_days(self):
        today = date.today().isoformat()
        self.write(
            ".understanding/debt.md",
            "\n".join([
                "# Understanding debt",
                "",
                f"- [ ] {today} | medium | `a.py:1` | medium item",
                f"- [ ] 2026-01-01 | high | `b.py:2` | old high item",
                f"- [ ] {today} | high | `c.py:3` | new high item",
                f"- [x] {today} | medium | `d.py:4` | done item (paid {today})",
            ]) + "\n",
        )
        result = self.run_program([PROGRAM, "debt"])
        self.assertEqual(result.returncode, 0, result.stderr)
        lines = [line for line in result.stdout.splitlines() if line.startswith("- [ ]")]
        self.assertEqual(
            [line.split("|")[2].strip() for line in lines],
            ["`b.py:2`", "`c.py:3`", "`a.py:1`"],
        )
        self.assertIn("Last 30 days: 3 opened, 1 paid.", result.stdout)
        self.assertIn("More debt was opened than paid", result.stdout)


if __name__ == "__main__":
    unittest.main()
