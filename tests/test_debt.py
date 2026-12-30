"""Tests for what people did not understand: the list in .understanding, its reviews, and what they
can learn from it.
Run: cargo build, then python -m unittest discover tests

They set the date of today for the program, because nobody waits 60 days for a test.
"""

import json
import os
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

WINDOWS = os.name == "nt"
ROOT = Path(__file__).resolve().parents[1]
PROGRAM = ROOT / "target/debug" / ("own-your-code.exe" if WINDOWS else "own-your-code")
HEADING = "# Understanding debt\n\n"
REFUND = "def refund(user):\n    pay(user)\n"

# In each of these files, clean() deletes data, and everything around it is about passwords.
CLEAN = {
    "python": ("a.py", """
def clean_up():
    check_password(user)

def clean():
    x = 1

    db.execute("DELETE FROM users")

check_password(user)
"""),
    "a call above it": ("a.py", """
clean()

def pay():
    if clean():
        check_password(user)

def clean():
    db.execute("DELETE FROM users")
"""),
    "a decorator": ("a.py", """
@app.post("/clean")
@retry
def clean():
    db.execute("DELETE FROM users")

def pay():
    check_password(user)
"""),
    "arguments": ("a.py", """
def clean(
    user,
) -> None:
    db.execute("DELETE FROM users")

def pay():
    check_password(user)
"""),
    "a method": ("a.py", """
class A:
    def pay(self):
        check_password(user)

    def clean(self):
        db.execute("DELETE FROM users")
"""),
    "braces": ("a.js", """
function pay() {
  check_password(user);
}
function clean() {
  db.execute("DELETE FROM users");
}
check_password(user);
"""),
    "braces below": ("A.cs", """
  void Pay()
  {
    check_password(user);
  }

  void clean()
  {
    db.execute("DELETE FROM users");
  }
"""),
    "one line": ("a.js", """
const pay = () => check_password(user);
const clean = () => db.execute("DELETE FROM users");
function run() {
  clean();
}
"""),
}
CLEAN["line ends of Windows"] = ("a.py", CLEAN["python"][1].replace("\n", "\r\n"))


class DebtTest(unittest.TestCase):
    def setUp(self):
        self.folder = Path(tempfile.mkdtemp()).resolve()
        self.addCleanup(shutil.rmtree, self.folder, ignore_errors=True)
        self.home = self.folder / "home"
        self.repo = self.folder / "my repo"
        self.home.mkdir()
        self.env = {**os.environ, "HOME": str(self.home), "USERPROFILE": str(self.home)}
        subprocess.run(["git", "init", "-q", str(self.repo)], env=self.env, check=True)
        self.today = "2026-12-30"
        self.list = self.repo / ".understanding/debt.md"

    def run_program(self, *arguments, cwd=None, code=0, **options):
        """Runs own-your-code and returns everything it prints."""
        result = subprocess.run(
            [PROGRAM, *arguments], cwd=cwd or self.repo, env={**self.env, "OWN_YOUR_CODE_TODAY": self.today},
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8",
            **({"stdin": subprocess.DEVNULL} | options),
        )
        self.assertEqual(result.returncode, code, result.stdout)
        return result.stdout

    def git(self, *words):
        who = ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"]
        subprocess.run(["git", *who, *words], cwd=self.repo, env=self.env, check=True)

    def write(self, path, text):
        file = self.repo / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text, "utf-8", newline="")

    def places(self):
        """What the list says about where the code is."""
        return [line.split("|")[2].strip() for line in self.list.read_text("utf-8").splitlines() if "|" in line]

    # Write down what was wrong

    def test_missed_writes_one_line(self):
        self.write("refunds.py", REFUND)
        output = self.run_program("missed", "--at", "refunds.py refund()", "a retry pays the user twice")
        self.assertEqual(
            self.list.read_text("utf-8"),
            HEADING + "- [ ] 2026-12-30 | medium | `refunds.py refund()` | a retry pays the user twice "
            "| review 2027-01-02\n",
        )
        self.assertEqual(len(output.splitlines()), 1)
        self.assertIn("2027-01-02", output)
        self.assertNotIn("no file", output)
        status = subprocess.run(["git", "status", "--porcelain"], cwd=self.repo, env=self.env, capture_output=True)
        self.assertEqual(status.stdout, b"?? refunds.py\n")

    def test_missed_adds_to_the_list(self):
        self.write("refunds.py", REFUND)
        old = HEADING + "- [ ] 2026-12-01 | high | `a.py:3 run()` | why it runs twice"
        self.write(".understanding/debt.md", old)  # without a line end
        self.run_program("missed", "--at", "refunds.py refund()", "first")
        self.run_program("missed", "--at", "refunds.py refund()", "second")
        text = self.list.read_text("utf-8")
        self.assertTrue(text.startswith(old + "\n- [ ] 2026-12-30 "))
        self.assertEqual(text.count("\n"), 5)

    def test_missed_stores_a_name_and_no_line_number(self):
        self.write("refunds.py", REFUND)
        self.write("my pay/refunds.py", REFUND)
        self.write("Makefile", "deploy:\n")
        for place, expected in {
            "refunds.py:12 refund()": "refunds.py refund()",
            "refunds.py:12-20 refund()": "refunds.py refund()",
            "refunds.py::refund": "refunds.py refund",
            "refunds.py:refund()": "refunds.py refund()",
            "refunds.py#refund()": "refunds.py refund()",
            "refunds.py:12": "refunds.py",
            "./refunds.py  refund(user, amount)": "refunds.py refund(user, amount)",
            "my pay/refunds.py refund()": "my pay/refunds.py refund()",
            f"{self.repo / 'my pay' / 'refunds.py'}:3 refund()": "my pay/refunds.py refund()",
            "Makefile deploy": "Makefile deploy",
            "Makefile": "Makefile",
        }.items():
            self.run_program("missed", "--at", place, "x")
            self.assertEqual(self.places()[-1], f"`{expected}`", place)

    def test_missed_in_a_folder_of_the_repository(self):
        self.write("pay/refunds.py", REFUND)
        for place in ("refunds.py refund()", "pay/refunds.py refund()", "../pay/refunds.py refund()"):
            self.run_program("missed", "--at", place, "x", cwd=self.repo / "pay")
        self.assertEqual(self.places(), ["`pay/refunds.py refund()`"] * 3)

    def test_missed_keeps_the_columns_apart(self):
        self.write("refunds.py", REFUND)
        self.run_program("missed", "--at", "refunds.py `refund|pay`", "- a | b\n  and `c`")
        line = self.list.read_text("utf-8").splitlines()[-1]
        self.assertEqual(
            line, "- [ ] 2026-12-30 | medium | `refunds.py refund/pay` | - a / b and `c` | review 2027-01-02"
        )

    def test_missed_says_when_the_file_is_not_there(self):
        output = self.run_program("missed", "--at", "new.py run()", "it runs twice")
        self.assertIn("no file new.py", output)
        self.assertEqual(self.places(), ["`new.py run()`"])  # it can come with a pull request

    def test_missed_needs_a_place_and_a_text(self):
        self.write("refunds.py", REFUND)
        self.run_program("missed", "a retry pays the user twice", code=2)
        self.run_program("missed", "--at", "refunds.py refund()", code=2)
        self.assertIn("own-your-code missed", self.run_program("missed", "--at", "refunds.py refund()", " ", code=1))
        self.assertIn("own-your-code missed", self.run_program("missed", "--at", " ", "x", code=1))
        self.assertFalse(self.list.exists())

    def test_missed_needs_a_repository(self):
        output = self.run_program("missed", "--at", "refunds.py refund()", "x", cwd=self.home, code=1)
        self.assertIn("Not inside a Git repository", output)

    def test_a_wrong_date_for_tests_is_today(self):
        self.today = "soon"
        self.run_program("missed", "--at", "refunds.py refund()", "x")
        self.assertRegex(self.list.read_text("utf-8"), r"- \[ \] \d{4}-\d\d-\d\d \|.*\| review \d{4}-\d\d-\d\d\n")

    # Ask again

    def make_list(self, *items):
        """A list with these items, and the code for them."""
        self.write("a.py", "def run():\n    pass\n")
        self.write(".understanding/debt.md", HEADING + "".join(f"- {item}\n" for item in items))

    def test_a_wrong_answer_comes_back_after_three_days(self):
        self.write("refunds.py", REFUND)
        self.run_program("missed", "--at", "refunds.py refund()", "a retry pays the user twice")
        for day in ("2026-12-30", "2027-01-01"):
            self.today = day
            output = self.run_program("review")
            self.assertNotIn("refund()", output)
            self.assertIn("2027-01-02", output)
        for day in ("2027-01-02", "2027-02-01"):
            self.today = day
            self.assertIn("1  refunds.py refund()\n", self.run_program("review"))

    def test_review_lists_what_is_due(self):
        self.make_list(
            "[ ] 2026-12-01 | high | `a.py:1 run()` | no date for a review",
            "[ ] 2026-12-27 | medium | `a.py run()` | due today | review 2026-12-30",
            "[X] 2026-12-02 | medium | `a.py run()` | closed | review 2026-12-03",
            "[ ] 2026-12-28 | medium | `a.py` | due tomorrow | review 2026-12-31",
            "[ ] 2026-12-02 | high | `a.py` | due long ago | review 2026-12-05",
        )
        output = self.run_program("review")
        self.assertIn("2 things to review", output)
        items = [line.strip() for line in output.splitlines() if line.startswith("  ")]
        self.assertEqual(items, ["2  a.py run()", "5  a.py"])
        self.assertNotIn("due", output)  # the notes are the answers
        self.today = "2026-12-04"
        self.assertIn("comes back on 2026-12-05", self.run_program("review"))

    def test_review_reads_lines_that_an_agent_wrote(self):
        self.make_list(
            "[ ] 2026-12-02 | medium | a.py run() | a | b | Review: 2026-12-05",
            "[ ] 2026-12-02 | medium | `a.py:1 run()` | review 2026-12-05 ",
            "[ ] 2026-12-02 | medium | `a.py` | c | review soon",
            "[ ] 2026-12-02 | medium | `a.py` | d | review 2026-13-45",
        )
        output = self.run_program("review")
        items = [line.strip() for line in output.splitlines() if line.startswith("  ")]
        self.assertEqual(items, ["1  a.py run()", "2  a.py:1 run()"])

    def test_review_without_dates(self):
        self.assertEqual(self.run_program("review"), "Nothing to review.\n")
        self.make_list("[ ] 2026-12-01 | high | `a.py:1 run()` | why it runs twice")
        self.assertEqual(self.run_program("review"), "Nothing to review.\n")
        self.assertIn("why it runs twice", self.run_program("debt"))

    def test_review_says_what_is_not_there_any_more(self):
        self.write("pay.py", "class Refund:\n    def pay_back(self): pass\n")
        self.write("Dockerfile", "FROM a AS build\n")
        for place, is_there in {
            "pay.py": True,
            "pay.py Refund.pay_back(user)": True,
            "pay.py Refund.pay()": False,
            "pay.py refund()": False,
            "old.py run()": False,
            "old.py": False,
            "Dockerfile build stage": True,
            "Dockerfile": True,
        }.items():
            self.make_list(f"[ ] 2026-12-01 | medium | `{place}` | x | review 2026-12-04")
            output = self.run_program("review")
            self.assertEqual("not there any more" not in output, is_there, place)
            self.assertEqual("--gone 1" not in output, is_there, place)

    def test_review_closes_what_is_gone(self):
        items = [
            "[ ] 2026-12-01 | medium | `a.py run()` | first | review 2026-12-04",
            "[ ] 2026-12-01 | medium | `b.py run()` | Żółw | review 2026-12-04",
            "[ ] 2026-12-01 | medium | `c.py run()` | third | review 2026-12-04",
        ]
        self.make_list(*items)
        text = "\ufeff" + self.list.read_text("utf-8").replace("\n", "\r\n") + "my own notes"
        self.list.write_text(text, "utf-8", newline="")
        self.assertIn("--gone 2\n", self.run_program("review"))
        self.run_program("review", "--gone", "2")
        closed = "[x] 2026-12-01 | medium | `b.py run()` | Żółw (gone 2026-12-30)"
        self.assertEqual(self.list.read_bytes().decode("utf-8"), text.replace(items[1], closed))
        self.assertIn("3  c.py run()", self.run_program("review"))  # still number 3
        self.assertIn(" 0 paid", self.run_program("debt"))

    @unittest.skipIf(WINDOWS, "needs links")
    def test_review_keeps_a_link_to_the_list(self):
        self.make_list("[ ] 2026-12-01 | medium | `b.py run()` | x | review 2026-12-04")
        notes = self.home / "debt.md"
        self.list.rename(notes)
        self.list.symlink_to(notes)
        self.run_program("review", "--gone", "1")
        self.assertTrue(self.list.is_symlink())
        self.assertIn("(gone 2026-12-30)", notes.read_text("utf-8"))

    def test_review_needs_the_number_of_an_open_item(self):
        self.make_list(
            "[ ] 2026-12-01 | high | `a.py:1 run()` | no date for a review",
            "[x] 2026-12-02 | medium | `a.py run()` | closed | review 2026-12-05",
        )
        before = self.list.read_bytes()
        for number in ("0", "1", "2", "3"):
            self.assertIn(f"no item {number}", self.run_program("review", "--gone", number, code=1))
        self.run_program("review", "--gone", "two", code=2)
        self.assertEqual(self.list.read_bytes(), before)

    def test_review_does_not_damage_a_list_in_another_encoding(self):
        self.make_list("[ ] 2026-12-01 | medium | `b.py run()` | \u017c\u00f3\u0142w | review 2026-12-04")
        content = self.list.read_text("utf-8").encode("cp1250")
        self.list.write_bytes(content)
        self.assertIn("debt.md", self.run_program("review", "--gone", "1", code=1))
        self.assertEqual(self.list.read_bytes(), content)

    # Space it out

    def test_three_right_answers_close_an_item(self):
        self.write("refunds.py", REFUND)
        self.run_program("missed", "--at", "refunds.py refund()", "it pays twice")
        start = "- [ ] 2026-12-30 | medium | `refunds.py refund()` | it pays twice"
        for before, day, line in (
            ("2027-01-01", "2027-01-02", f"{start} | review 2027-01-16 after 1 right answer"),
            ("2027-01-15", "2027-01-16", f"{start} | review 2027-03-17 after 2 right answers"),
            ("2027-03-16", "2027-03-17", f"{start.replace('[ ]', '[x]')} (paid 2027-03-17)"),
        ):
            self.today = before
            self.assertNotIn("refund()", self.run_program("review"))
            self.today = day
            self.assertIn("refund()", self.run_program("review"))
            self.run_program("review", "--right", "1")
            self.assertEqual(self.list.read_text("utf-8"), f"{HEADING}{line}\n")
        self.assertEqual(self.run_program("review"), "Nothing to review.\n")
        self.assertIn(" 1 paid", self.run_program("debt"))

    def test_a_wrong_answer_starts_over(self):
        self.make_list("[ ] 2026-12-01 | medium | `a.py run()` | x | review 2026-12-30 after 2 right answers")
        self.run_program("review", "--wrong", "1")
        self.assertIn("| x | review 2027-01-02\n", self.list.read_text("utf-8"))
        self.today = "2027-01-02"
        self.run_program("review", "--right", "1")
        self.assertIn("| x | review 2027-01-16 after 1 right answer\n", self.list.read_text("utf-8"))

    def test_the_next_review_counts_from_the_answer(self):
        self.make_list("[ ] 2026-12-01 | medium | `a.py run()` | x | review 2026-12-04")
        self.run_program("review", "--right", "1")
        self.assertIn("review 2027-01-13 after 1", self.list.read_text("utf-8"))

    def test_a_right_answer_counts_only_once(self):
        self.make_list("[ ] 2026-12-01 | medium | `a.py run()` | x | review 2026-12-04")
        self.run_program("review", "--right", "1")
        before = self.list.read_bytes()
        self.assertIn("2027-01-13", self.run_program("review", "--right", "1", code=1))
        self.assertEqual(self.list.read_bytes(), before)
        self.run_program("review", "--wrong", "1")  # but a mistake can be corrected at once
        self.assertIn("| x | review 2027-01-02\n", self.list.read_text("utf-8"))

    def test_only_one_answer_at_a_time(self):
        items = ["[ ] 2026-12-01 | medium | `a.py run()` | x | review 2026-12-04"] * 2
        self.make_list(*items)
        before = self.list.read_bytes()
        self.run_program("review", "--right", "1", "--wrong", "2", code=2)
        self.assertEqual(self.list.read_bytes(), before)
        self.run_program("review", "--right", "2")
        self.assertIn("1  a.py run()", self.run_program("review"))

    def test_the_note_is_shown_only_after_the_answer(self):
        items = [f"[ ] 2026-12-01 | medium | `a.py run()` | it runs | {n} times | review 2026-12-04" for n in "123"]
        items[2] += " after 9 right answers"
        self.make_list(*items)
        self.assertNotIn("it runs", self.run_program("review"))
        self.assertIn("it runs | 1 times", self.run_program("review", "--right", "1"))
        self.assertIn("it runs | 2 times", self.run_program("review", "--wrong", "2"))
        self.assertIn("it runs | 3 times", self.run_program("review", "--right", "3"))
        self.assertIn("(paid 2026-12-30)", self.list.read_text("utf-8"))

    # At the start of a session

    def start_session(self, **payload):
        """What Claude Code gets from our hook when a session starts. None if we have nothing to say."""
        payload = {"hook_event_name": "SessionStart", "source": "startup", "cwd": str(self.repo), **payload}
        output = self.run_program("hook", cwd=self.home, input=json.dumps(payload), stdin=None)
        return json.loads(output) if output else None

    def test_a_session_starts_with_what_comes_back_today(self):
        item = "[ ] 2026-12-01 | medium | `a.py run()` | it runs twice | review 2026-12-30"
        self.make_list(item, item, item.replace("-30", "-31"))
        message = self.start_session()
        self.assertEqual(list(message), ["systemMessage"])  # only the user sees this field
        self.assertIn("2 things to review in this repository", message["systemMessage"])
        self.assertNotIn("twice", message["systemMessage"])

    def test_a_session_says_it_once_a_day(self):
        self.make_list("[ ] 2026-12-01 | medium | `a.py run()` | x | review 2026-12-30")
        self.today = "2026-12-29"
        self.assertIsNone(self.start_session())
        for day in ("2026-12-30", "2026-12-31"):
            self.today = day
            self.assertIn("1 thing to review", self.start_session(source="resume")["systemMessage"])
            self.assertIsNone(self.start_session())
            self.assertIsNone(self.start_session(cwd=str(self.repo / ".understanding")))

    def test_every_worktree_has_its_own_list(self):
        item = "[ ] 2026-12-01 | medium | `a.py run()` | x | review 2026-12-30"
        self.make_list(item)
        other = self.home / "other tree"
        self.git("commit", "-q", "--allow-empty", "-m", "start")
        self.git("worktree", "add", "-q", "--detach", str(other))
        self.assertIsNone(self.start_session(cwd=str(other)))
        self.assertIn("1 thing", self.start_session()["systemMessage"])
        (other / ".understanding").mkdir()
        (other / ".understanding/debt.md").write_text(f"- {item}\n" * 2, "utf-8")
        self.assertIn("2 things", self.start_session(cwd=str(other))["systemMessage"])

    def test_a_session_says_nothing_in_quiet_mode(self):
        self.make_list("[ ] 2026-12-01 | medium | `a.py run()` | x | review 2026-12-30")
        self.write(".own-your-code.json", '{"mode": "quiet"}')
        self.git("add", ".own-your-code.json")
        self.git("commit", "-q", "-m", "quiet")
        self.assertIsNone(self.start_session())
        self.git("rm", "-q", ".own-your-code.json")
        self.git("commit", "-q", "-m", "not quiet")
        config = self.home / ".own-your-code/config.json"
        config.parent.mkdir()
        config.write_text('{"mode": "quiet"}', "utf-8")
        self.assertIsNone(self.start_session())
        config.write_text('{"mode": "strict"}', "utf-8")
        self.assertIsNotNone(self.start_session())

    def test_a_session_starts_as_always_when_there_is_no_list(self):
        self.assertIsNone(self.start_session())
        self.assertIsNone(self.start_session(cwd=str(self.home)))
        self.make_list("[ ] 2026-12-01 | medium | `a.py run()` | x | review 2026-12-30")
        self.list.write_bytes(b"\xff\xfe")
        self.assertIsNone(self.start_session())
        (self.repo / ".understanding/debt.md").unlink()
        self.list.mkdir()
        self.assertIsNone(self.start_session())

    def test_a_session_in_cursor_gets_its_empty_answer(self):
        self.make_list("[ ] 2026-12-01 | medium | `a.py run()` | x | review 2026-12-30")
        self.assertEqual(self.start_session(cursor_version="3.0"), {})
        self.assertIsNotNone(self.start_session())  # nobody has seen it yet

    # Show progress

    def events(self):
        """What history.tsv says, without the names of the columns."""
        names, *events = (self.repo / ".understanding/history.tsv").read_text("utf-8").splitlines()
        self.assertEqual(names, "date\tevent\tkind of risk")
        return events

    def pause(self):
        """A commit that waits in strict mode."""
        config = self.home / ".own-your-code/config.json"
        config.parent.mkdir(exist_ok=True)
        config.write_text('{"mode": "strict"}', "utf-8")
        payload = {"tool_input": {"command": "git add . && git commit -m x"}, "cwd": str(self.repo)}
        self.run_program("hook", cwd=self.home, code=2, input=json.dumps(payload), stdin=None)

    def test_explained_and_skip_write_down_the_kinds_of_risk(self):
        self.write("a.py", 'db.execute("DELETE FROM a")\ncheck_password(user)\n')
        self.write("b.py", 'db.execute("DELETE FROM b")\n')
        self.pause()
        self.run_program("explained")
        first = ["2026-12-30\texplained\twrites or deletes data", "2026-12-30\texplained\thandles access or secrets"]
        self.assertEqual(self.events(), first)
        self.run_program("explained")  # nothing is paused now
        self.assertEqual(self.events(), first)

        self.write("c.py", 'db.execute("DELETE FROM c")\n')
        self.pause()
        self.today = "2027-01-02"
        self.run_program("skip", "hotfix")
        self.assertEqual(self.events(), [*first, "2027-01-02\tskipped\twrites or deletes data"])
        status = subprocess.run(["git", "status", "--porcelain"], cwd=self.repo, env=self.env, capture_output=True)
        self.assertNotIn(b".understanding", status.stdout)

    def test_a_history_that_cannot_be_written_keeps_nothing_paused(self):
        self.write("a.py", 'db.execute("DELETE FROM a")\n')
        self.pause()
        self.write(".understanding/history.tsv/a folder", "")
        self.assertIn("history.tsv", self.run_program("explained"))
        self.assertIn("Nothing is paused", self.run_program("explained"))

    def test_missed_finds_the_kinds_of_risk_in_the_function(self):
        for name, (file, code) in CLEAN.items():
            with self.subTest(name):
                self.write(file, code)
                self.run_program("missed", "--at", f"{file} A.clean(user)", "x")
                self.assertEqual(self.events(), ["2026-12-30\tmissed\twrites or deletes data"])
                shutil.rmtree(self.repo / ".understanding")

    def test_missed_without_a_function_takes_the_whole_file(self):
        self.write("a.py", 'def f():\n    check_password(user)\n\ndb.execute("DELETE FROM a")\ndb.execute("DELETE FROM b")\n')
        both = ["2026-12-30\tmissed\thandles access or secrets", "2026-12-30\tmissed\twrites or deletes data"]
        for place in ("a.py", "a.py what happens at night"):
            self.run_program("missed", "--at", place, "x")
            self.assertEqual(self.events(), both)
            shutil.rmtree(self.repo / ".understanding")

    def test_missed_in_code_without_a_known_risk(self):
        self.write("a.py", 'def f():\n    return 1\n\ndb.execute("DELETE FROM a")\n')
        for place in ("a.py f()", "gone.py f()"):
            self.run_program("missed", "--at", place, "x")
        self.assertEqual(self.events(), ["2026-12-30\tmissed\tother"] * 2)

    def test_stats_sum_up_the_last_90_days(self):
        self.assertIn("Nothing", self.run_program("stats"))
        old, new = "2026-09-30", "2026-10-01"  # 91 and 90 days ago
        self.write(".understanding/history.tsv", "date\tevent\tkind of risk\r\n" + "".join(f"{line}\r\n" for line in (
            f"{old}\tmissed\thandles money", f"{new}\tmissed\tuses AI", "2026-12-30\tmissed\tuses AI",
            "2026-12-30\texplained\thandles money", "2026-12-29\texplained\thandles money", "2026-12-28\tskipped\tuses AI",
            "2026-12-28\tmissed\tour own kind", "yesterday\tmissed\tuses AI", "2026-12-28\tthought about\tuses AI", "", "x",
        )))
        output = self.run_program("stats")
        rows = [line.split(maxsplit=3) for line in output.splitlines() if line.strip()[:1].isdigit()]
        self.assertEqual(rows, [
            ["2", "0", "1", "uses AI"], ["1", "0", "0", "our own kind"], ["0", "2", "0", "handles money"],
        ])
        self.assertRegex(output, r"(?m)^ *missed +explained +skipped")
        self.today = "2027-06-01"
        self.assertIn("Nothing", self.run_program("stats"))

    # Learn how code like this fails

    def kinds(self):
        """The rows of `own-your-code learn`, as [(how often it was missed, kind of risk)]."""
        rows = re.findall(r"^ {,5}(\d*)  (\w.*?)  +\w.*\?$", self.run_program("learn"), re.MULTILINE)
        self.assertEqual(len(rows), 14, self.run_program("learn"))
        return rows

    def test_learn_lists_all_kinds_of_risk(self):
        kinds = self.kinds()
        self.assertEqual(kinds[0], ("", "changes what own-your-code checks"))
        self.assertEqual(kinds[-1], ("", "other"))
        output = self.run_program("learn")
        self.assertRegex(output, r"calculates money +Who rounds, when, and in which currency\?\n")
        self.assertIn("own-your-code learn money", output)
        self.assertEqual(self.run_program("learn", cwd=self.home), output)  # also without a repository

    def test_learn_begins_with_what_was_missed_most(self):
        for kind, day in (("calculates money", "12-01"), ("calculates money", "12-02"), ("other", "12-03"),
                          ("weakens a test", "01-01"), ("our own kind", "12-04")):
            self.write_history(f"2026-{day}\tmissed\t{kind}", f"2026-{day}\texplained\tdeploys or publishes")
        self.assertEqual(
            self.kinds()[:3], [("2", "calculates money"), ("1", "other"), ("", "changes what own-your-code checks")]
        )
        self.assertIn("own-your-code learn calculates money", self.run_program("learn"))

    def write_history(self, *lines):
        history = self.repo / ".understanding/history.tsv"
        old = history.read_text("utf-8") if history.exists() else "date\tevent\tkind of risk\n"
        self.write(".understanding/history.tsv", old + "".join(f"{line}\n" for line in lines))

    def test_learn_shows_what_goes_wrong_and_what_prevents_it(self):
        for _, kind in self.kinds():
            output = self.run_program("learn", *kind.split())
            with self.subTest(kind):
                self.assertTrue(output.startswith(f"{kind}: "), output)
                failures, story = output.split("\nIt happened\n")
                count = failures.count("    Prevent it  ")
                self.assertGreaterEqual(count, 2)
                self.assertEqual(failures.count("    Test it     "), count)
                self.assertRegex(failures, r"(?m)^ {16}https://\S+$")
                self.assertRegex(story, r"^  In |^  From |^  At ")
                self.assertRegex(story, r"(?m)^  https://\S+$")
                self.assertNotRegex(output, r"(?m)\]\(|\||^#| $")  # nothing is left of the Markdown
                lines = [line for line in output.splitlines() if "https://" not in line]
                self.assertLessEqual(max(map(len, lines)), 100)

    def test_learn_takes_a_part_of_the_name(self):
        money = self.run_program("learn", "Money")
        self.assertIn("calculates money: Who rounds", money)
        self.assertIn("idempotency key", self.run_program("learn", "deletes"))
        both = self.run_program("learn", "data")
        self.assertIn("writes or deletes data: ", both)
        self.assertIn("changes the database schema: ", both)
        unknown = self.run_program("learn", "coffee", code=1)
        self.assertIn("coffee", unknown)
        self.assertIn("calculates money", unknown)


if __name__ == "__main__":
    unittest.main()
