"""Tests for the menu. Run: cargo build, then python -m unittest discover tests

They start the real program in a pseudo terminal, wait for a text on the screen and press a key.
Every test has its own home folder, in which only Kiro is found, and a PATH without agents.
On Windows they need one package: pip install pywinpty
"""

import codecs
import json
import os
import re
import select
import shutil
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

WINDOWS = os.name == "nt"
if WINDOWS:
    try:
        import winpty
    except ImportError:
        winpty = None
else:
    import fcntl
    import pty
    import struct
    import termios

FOLDER = Path(__file__).resolve().parents[1] / "target/debug"
PROGRAM = FOLDER / ("own-your-code.exe" if WINDOWS else "own-your-code")

DOWN, SPACE, ENTER, ESC, CTRL_C = "\x1b[B", " ", "\r", "\x1b", "\x03"

COLOUR = r"\x1b\[[0-9;]*[1-9][0-9;]*m"
# Colours, cursor movements, and the window title that Windows adds.
CONTROL_CODE = r"\x1b\[[0-9;?]*[A-Za-z]|\x1b\][^\x07\x1b]*(\x07|\x1b\\)"


class UnixTerminal:
    """A program in a pseudo terminal, with the methods that winpty.PtyProcess has on Windows."""

    def __init__(self, command, cwd, env, dimensions):
        self.decoder = codecs.getincrementaldecoder("utf-8")()
        self.child, self.screen = pty.fork()
        if self.child == 0:  # this copy of the test becomes the program
            try:
                fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", *dimensions, 0, 0))
                os.chdir(cwd)
                os.execve(command[0], command, env)
            finally:
                os._exit(127)

    def fileno(self):
        return self.screen

    def read(self):
        try:
            data = os.read(self.screen, 1024)
        except OSError:  # this is how Linux says that the program has ended
            data = b""
        if not data:
            raise EOFError
        return self.decoder.decode(data)

    def write(self, keys):
        os.write(self.screen, keys.encode())

    def wait(self):
        return os.waitstatus_to_exitcode(os.waitpid(self.child, 0)[1])

    def close(self, force):
        os.close(self.screen)  # a program that still runs loses its terminal and ends


class Menu:
    """The running menu: everything it has drawn, and its exit code when it has ended."""

    def __init__(self, terminal):
        self.terminal = terminal
        self.drawn = ""
        self.before_key = 0  # how long self.drawn was at the last key
        self.code = None
        self.deadline = time.monotonic() + 30

    def text(self, start=0):
        text = re.sub(CONTROL_CODE, "", self.drawn[start:])
        return text.replace("\r\n", "\n").replace("\\", "/")

    def read(self):
        """Returns False when nothing was drawn for a moment, so the menu waits for a key."""
        if self.code is not None or time.monotonic() > self.deadline:
            raise AssertionError(f"The menu ended or hangs. Its code: {self.code}\n{self.text()}")
        if not select.select([self.terminal.fileno()], [], [], 0.1)[0]:
            return False
        try:
            part = self.terminal.read()
        except EOFError:
            self.code = self.terminal.wait()
            return False
        if "\x1b[c" in part:
            # Windows asks the terminal what it can do and waits 3 seconds for this answer.
            self.terminal.write("\x1b[?1;0c")
        self.drawn += part
        return True

    def press(self, key, after):
        """Presses the key when this text has been drawn since the last key."""
        while self.read() or after not in self.text(self.before_key):
            pass
        self.before_key = len(self.drawn)
        self.terminal.write(key)

    def wait_for_the_end(self):
        while self.code is None:
            self.read()


def setUpModule():
    if not PROGRAM.exists():
        raise FileNotFoundError(f"{PROGRAM} is missing. Run cargo build first.")


class MenuTest(unittest.TestCase):
    def setUp(self):
        self.home = Path(tempfile.mkdtemp()).resolve()
        self.addCleanup(shutil.rmtree, self.home, ignore_errors=True)
        (self.home / ".kiro").mkdir()
        self.env = {
            "HOME": str(self.home),
            "USERPROFILE": str(self.home),
            "PATH": str(self.home / "no-programs"),
            "TERM": "xterm-256color",
            "LANG": "C.UTF-8",
        }
        if WINDOWS:
            # WT_SESSION means Windows Terminal: it gets the same symbols as Linux and macOS.
            self.env |= {"SYSTEMROOT": os.environ["SYSTEMROOT"], "WT_SESSION": "test"}

    def menu(self, *answers, command=None, folder=None, rows=40, columns=80, **variables):
        """Goes through the menu. ("Which agents?", DOWN, SPACE) presses both keys there."""
        if WINDOWS and winpty is None:
            self.skipTest("needs pywinpty")
        start = winpty.PtyProcess.spawn if WINDOWS else UnixTerminal
        env = self.env | variables
        env = {key: value for key, value in env.items() if value is not None}
        terminal = start(
            list(command or (str(PROGRAM),)),
            cwd=str(folder or self.home),
            env=env,
            dimensions=(rows, columns),
        )
        self.addCleanup(terminal.close, force=True)
        menu = Menu(terminal)
        for text, *keys in answers:
            for key in keys:
                menu.press(key, after=text)
        menu.wait_for_the_end()
        return menu

    def install(self):
        """What the user gets who only presses Enter."""
        return self.menu(("Which agents?", ENTER), ("How strict?", ENTER), ("Go ahead?", ENTER))

    def mode(self):
        return json.loads((self.home / ".own-your-code/config.json").read_text("utf-8"))["mode"]

    def is_installed(self, skill):
        return (self.home / skill).exists()

    def test_found_agents_are_selected_and_yes_installs_them(self):
        menu = self.menu(("■ Kiro", ENTER), ("● Remind", ENTER), ("Go ahead?", ENTER))
        self.assertEqual(menu.code, 0)
        self.assertIn("□ Claude Code         not found", menu.text())
        self.assertIn("□ Cursor (Grok Build) not found", menu.text())
        self.assertTrue(self.is_installed(".kiro/skills/explain-back/SKILL.md"))
        self.assertFalse(self.is_installed(".claude"))
        self.assertEqual(self.mode(), "remind")

    def test_an_agent_that_was_not_found_can_be_selected(self):
        self.menu(
            ("Which agents?", DOWN, SPACE),
            ("■ Claude Code", ENTER),
            ("How strict?", ENTER),
            ("Go ahead?", ENTER),
        )
        self.assertTrue(self.is_installed(".claude/skills/own-your-code"))

    def test_no_changes_nothing(self):
        menu = self.menu(("Which agents?", ENTER), ("How strict?", ENTER), ("Go ahead?", "n"))
        self.assertEqual(menu.code, 0)
        self.assertIn("Nothing was changed.", menu.text())
        self.assertEqual(list(self.home.rglob("*")), [self.home / ".kiro"])

    def test_ctrl_c_and_esc_change_nothing(self):
        for key in (CTRL_C, ESC):
            menu = self.menu(("Which agents?", ENTER), ("How strict?", ENTER), ("Go ahead?", key))
            self.assertEqual(menu.code, 1)
            self.assertIn("Nothing was changed.", menu.text())
            self.assertEqual(list(self.home.rglob("*")), [self.home / ".kiro"])

    def test_ctrl_c_shows_the_cursor_again(self):
        menu = self.menu(("Which agents?", CTRL_C))
        shown, hidden = menu.drawn.rfind("\x1b[?25h"), menu.drawn.rfind("\x1b[?25l")
        self.assertGreater(shown, hidden)

    def test_a_second_run_starts_from_the_current_settings(self):
        (self.home / ".claude").mkdir()
        self.menu(
            ("■ Claude Code", SPACE),
            ("□ Claude Code", ENTER),
            ("How strict?", DOWN),
            ("● Strict", ENTER),
            ("Go ahead?", ENTER),
        )
        second = self.menu(("■ Kiro", ENTER), ("● Strict", ENTER))
        self.assertIn("□ Claude Code         found", second.text())
        self.assertIn("Everything is already set up.", second.text())
        self.assertEqual(second.code, 0)

    def test_a_second_run_can_change_the_mode(self):
        self.install()
        self.menu(
            ("Which agents?", ENTER),
            ("How strict?", DOWN),
            ("● Strict", ENTER),
            ("Go ahead?", ENTER),
        )
        self.assertEqual(self.mode(), "strict")

    def test_an_agent_that_is_no_longer_selected_is_removed(self):
        (self.home / ".claude").mkdir()
        self.install()
        self.menu(
            ("■ Claude Code", SPACE),
            ("□ Claude Code", ENTER),
            ("How strict?", ENTER),
            ("Go ahead?", ENTER),
        )
        self.assertFalse(self.is_installed(".claude/skills/own-your-code"))
        self.assertTrue(self.is_installed(".kiro/skills/explain-back/SKILL.md"))

    def test_selecting_nobody_removes_everything(self):
        self.install()
        menu = self.menu(
            ("■ Kiro", SPACE), ("□ Kiro", ENTER), ("Remove own-your-code completely?", ENTER)
        )
        self.assertEqual(menu.code, 0)
        self.assertEqual([path for path in self.home.rglob("*") if path.is_file()], [])

    def test_selecting_nobody_on_a_new_computer_does_nothing(self):
        menu = self.menu(("■ Kiro", SPACE), ("□ Kiro", ENTER))
        self.assertEqual(menu.code, 0)
        self.assertIn("there is nothing to do", menu.text())

    def test_a_repository_gets_only_the_skills(self):
        (self.home / "my-app/.git").mkdir(parents=True)
        (self.home / "my-app/src").mkdir()
        menu = self.menu(
            ("Where should it work?", DOWN),
            ("● In this repository", ENTER),
            ("Which agents?", ENTER),
            ("Go ahead?", ENTER),
            folder=self.home / "my-app/src",
        )
        self.assertNotIn("How strict?", menu.text())
        self.assertTrue(self.is_installed("my-app/.kiro/skills/explain-back/SKILL.md"))
        self.assertFalse(self.is_installed("my-app/.kiro/hooks"))
        self.assertFalse(self.is_installed(".own-your-code"))

    def test_no_color_turns_off_every_colour(self):
        self.assertRegex(self.menu(("Which agents?", ESC)).drawn, COLOUR)
        # An empty NO_COLOR does not disable colours per no-color.org.
        self.assertRegex(self.menu(("Which agents?", ESC), NO_COLOR="").drawn, COLOUR)
        # CLICOLOR_FORCE asks for colours, but NO_COLOR has to win.
        menu = self.menu(
            ("Which agents?", ENTER),
            ("How strict?", ENTER),
            ("Go ahead?", ENTER),
            NO_COLOR="1",
            CLICOLOR_FORCE="1",
        )
        self.assertNotRegex(menu.drawn, COLOUR)

    def test_the_owl_is_there_when_there_is_room(self):
        self.assertIn("▀", self.menu(("Which agents?", ESC)).text())
        narrow = self.menu(("Which agents?", ESC), columns=60).text()
        self.assertNotIn("▀", narrow)
        self.assertIn("(o,o)", narrow)

    def test_the_owl_renders_in_truecolor_in_a_vscode_panel(self):
        # VS Code's bottom terminal panel is typically ~16-20 rows tall and sets TERM_PROGRAM=vscode
        # without WT_SESSION or COLORTERM on Windows.
        menu = self.menu(
            ("Which agents?", ESC),
            rows=18,
            columns=85,
            TERM_PROGRAM="vscode",
            WT_SESSION=None,
            COLORTERM=None,
        )
        self.assertIn("▀", menu.text())
        self.assertIn("\x1b[38;2;", menu.drawn)

    def test_it_uses_only_characters_that_common_fonts_have(self):
        # A font without a character shows a box with a question mark. These are in Cascadia,
        # Consolas and JetBrains Mono.
        menu = self.menu(("Which agents?", ENTER), ("How strict?", ENTER), ("Go ahead?", ENTER))
        self.assertEqual({c for c in menu.text() if ord(c) > 126} - set("╭│╰●○■□›·▀▄"), set())

    def test_every_option_fits_on_one_line_of_a_narrow_terminal(self):
        menu = self.menu(("Which agents?", ENTER), ("How strict?", ESC), columns=40)
        for line in menu.text().splitlines():
            if line.startswith("│"):
                self.assertLessEqual(len(line), 40)

    def test_the_question_before_removing_fits_on_one_line_too(self):
        repository = self.home / "my-app"
        (repository / ".git").mkdir(parents=True)
        place = [("Where should it work?", DOWN), ("● In this repository", ENTER)]
        self.menu(*place, ("■ Kiro", ENTER), ("Go ahead?", ENTER), folder=repository)
        for columns in (40, 30):
            menu = self.menu(
                *place, ("■ Kiro", SPACE), ("□ Kiro", ENTER), ("● Yes", DOWN), ("● No", ESC),
                folder=repository, columns=columns,
            )
            questions = [line for line in menu.text().splitlines() if "Remove it" in line]
            self.assertTrue(questions)
            for line in questions:
                self.assertLessEqual(len(line), columns)

    @unittest.skipIf(WINDOWS, "Windows has no sh and no /dev/tty")
    def test_a_script_from_a_pipe_can_start_the_menu(self):
        # As in curl ... | sh: stdin is the script, so install.sh takes the keys from /dev/tty.
        script = f"echo '\"{PROGRAM}\" </dev/tty' | /bin/sh"
        self.menu(
            ("Which agents?", ENTER),
            ("How strict?", ENTER),
            ("Go ahead?", ENTER),
            command=["/bin/sh", "-c", script],
        )
        self.assertTrue(self.is_installed(".kiro/skills/explain-back/SKILL.md"))

    def test_a_terminal_that_cannot_draw_is_none(self):
        # For example the one inside Emacs.
        menu = self.menu(TERM="dumb")
        self.assertEqual(menu.code, 1)
        self.assertIn("The menu needs a terminal.", menu.text())

    def test_without_a_terminal_it_names_a_command_instead(self):
        result = subprocess.run(
            [PROGRAM], stdin=subprocess.DEVNULL, capture_output=True, text=True,
            env=self.env, cwd=self.home,
        )
        self.assertEqual(result.returncode, 1)
        self.assertIn("The menu needs a terminal.", result.stderr)
        self.assertIn("own-your-code install --agent claude,kiro --mode remind", result.stderr)


if __name__ == "__main__":
    unittest.main()
