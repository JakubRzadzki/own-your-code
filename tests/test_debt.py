"""Tests for what people did not understand: the list in .understanding and its reviews.
Run: cargo build, then python -m unittest discover tests

They set the date of today for the program, because nobody waits 60 days for a test.
"""

import json
import os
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


if __name__ == "__main__":
    unittest.main()
