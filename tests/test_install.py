"""Tests for install, uninstall and status. Run: cargo build, then python -m unittest discover tests

They run the real program. Every test has its own home folder and a PATH without agents, so an
agent is found only when a test creates its folder.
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
SKILLS = ["explain-back", "plan-first", "project-notes", "session-notes", "silent-failures", "understanding-debt"]

# The files that belong to an agent and may hold hooks of others, and the event for our hook.
SHARED_FILES = {
    "codex": (".codex/hooks.json", "PreToolUse"),
    "cursor": (".cursor/hooks.json", "beforeShellExecution"),
    "gemini": (".gemini/settings.json", "BeforeTool"),
}

# The files with nothing but our hook.
OWN_FILES = [
    ".claude/skills/own-your-code/hooks/hooks.json",
    ".copilot/hooks/own-your-code.json",
    ".kiro/hooks/own-your-code.json",
]


def hash_of(content):
    """The hash that config.json has for every file: FNV-1a with 64 bits."""
    result = 0xCBF29CE484222325
    for byte in content:
        result = (result ^ byte) * 0x100000001B3 % 2**64
    return f"{result:016x}"


def shared_file(event):
    """A file with settings and a hook of somebody else, laid out in an unusual way."""
    return (
        '{\n    "version": 1, "ui": {"theme": "GitHub", "zoom": 1.50},\n'
        f'    "hooks": {{ "{event}": [ {{"command": "their-hook", "hooks": []}} ] }},\n'
        '    "name": "Żółw"\n}'
    ).encode()


class InstallTest(unittest.TestCase):
    def setUp(self):
        self.folder = Path(tempfile.mkdtemp()).resolve()
        self.addCleanup(shutil.rmtree, self.folder, ignore_errors=True)
        # Spaces, accents and quotes in a path have to work everywhere.
        self.home = self.folder / "Jan O'Żak"
        self.programs = self.folder / "programs"
        self.home.mkdir()
        self.programs.mkdir()
        self.env = {
            "HOME": str(self.home),
            "USERPROFILE": str(self.home),
            "PATH": str(self.programs),
            "TEMP": str(self.folder),
        }
        if WINDOWS:
            self.env["SYSTEMROOT"] = os.environ["SYSTEMROOT"]

    def run_program(self, *arguments, code=0, cwd=None, program=PROGRAM, **variables):
        """Runs own-your-code and returns everything it prints, with / in all paths."""
        result = subprocess.run(
            [program, *arguments], cwd=cwd or self.folder, env=self.env | variables,
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
            encoding="utf-8",
        )
        self.assertEqual(result.returncode, code, result.stdout)
        return result.stdout.replace("\\", "/")

    def install(self, *arguments, **options):
        return self.run_program("install", "--yes", *arguments, **options)

    def uninstall(self, *arguments, **options):
        return self.run_program("uninstall", "--yes", *arguments, **options)

    def write(self, path, content):
        file = self.home / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_bytes(content if isinstance(content, bytes) else content.encode())
        return file

    def add_program(self, name, script="exit 0"):
        """Puts a program into PATH."""
        file = self.programs / (f"{name}.cmd" if WINDOWS else name)
        file.write_text(f"@{script}\r\n" if WINDOWS else f"#!/bin/sh\n{script}\n", "utf-8")
        file.chmod(0o755)

    def everything(self, folder=None):
        """Every file and folder in the home folder, with content, permissions and time."""
        found = {}
        for path in (folder or self.home).rglob("*"):
            data = path.lstat()
            is_file = path.is_file()
            content = path.read_bytes() if is_file else None
            if path.name == PROGRAM.name and is_file:
                content = len(content)  # a failing test would print the whole program
            found[str(path)] = (content, data.st_mode, data.st_mtime_ns if is_file else None)
        return found

    def content(self):
        return {path: values[:2] for path, values in self.everything().items()}

    def exists(self, path):
        return os.path.lexists(self.home / path)

    # Which agents are here?

    def test_nothing_is_found_in_an_empty_home_folder(self):
        output = self.run_program("status")
        self.assertEqual(output.count("not found"), 7)
        self.assertIn("No agent was found", self.install(code=1))
        self.assertEqual(self.content(), {})

    def test_an_agent_is_found_by_its_folder(self):
        (self.home / ".kiro").mkdir()
        output = self.run_program("status")
        self.assertRegex(output, r"Kiro +found, not installed")
        self.assertEqual(output.count("not found"), 6)

    def test_an_agent_is_found_by_its_program(self):
        self.add_program("codex")
        self.assertRegex(self.run_program("status"), r"Codex +found, not installed")

    def test_copilot_is_found_by_its_vscode_extension(self):
        (self.home / ".vscode/extensions/github.copilot-chat-1.2").mkdir(parents=True)
        self.assertRegex(self.run_program("status"), r"GitHub Copilot +found, not installed")

    # Installing

    def test_every_agent_gets_the_skills_and_the_hook_where_it_looks_for_them(self):
        self.install("--agent", "claude,copilot,kiro,codex,cursor,gemini,opencode")
        for folder in (".claude/skills/own-your-code/skills", ".agents/skills", ".kiro/skills"):
            for skill in SKILLS:
                text = (self.home / folder / skill / "SKILL.md").read_text("utf-8")
                self.assertIn(f"name: {skill}", text)
        self.assertTrue(self.exists(".claude/skills/own-your-code/.claude-plugin/plugin.json"))
        for file in (
            ".claude/skills/own-your-code/hooks/hooks.json",
            ".copilot/hooks/own-your-code.json",
            ".kiro/hooks/own-your-code.json",
            *(file for file, _ in SHARED_FILES.values()),
        ):
            self.assertIn("own-your-code", json.dumps(json.loads((self.home / file).read_bytes())))

    def test_the_program_is_copied_to_where_the_hooks_point(self):
        self.install("--agent", "claude")
        hooks = json.loads((self.home / ".claude/skills/own-your-code/hooks/hooks.json").read_bytes())
        command = Path(hooks["hooks"]["PreToolUse"][0]["hooks"][0]["command"])
        self.assertEqual(command.parent, self.home / ".own-your-code/bin")
        self.assertIn("own-your-code", self.run_program("--version", program=command))

    def test_claude_code_also_calls_the_program_when_a_session_starts(self):
        self.install("--agent", "claude")
        hooks = self.read_json(".claude/skills/own-your-code/hooks/hooks.json")["hooks"]
        self.assertEqual(hooks["SessionStart"][0]["hooks"], hooks["PreToolUse"][0]["hooks"])
        # Also after Claude Code has shortened a long session, because the lessons may be gone then.
        self.assertIn("compact", hooks["SessionStart"][0]["matcher"])

    def test_a_second_installation_changes_nothing(self):
        for file, event in SHARED_FILES.values():
            self.write(file, shared_file(event))
        self.install("--agent", "claude,copilot,kiro,codex,cursor,gemini,opencode")
        before = self.everything()
        self.assertIn("Nothing to change.", self.install())
        self.assertEqual(self.everything(), before)

    def test_dry_run_shows_the_plan_and_changes_nothing(self):
        (self.home / ".kiro").mkdir()
        output = self.run_program("install", "--dry-run")
        self.assertIn("+ ~/.kiro/skills/explain-back (+5)", output)
        self.assertIn("+ ~/.kiro/hooks/own-your-code.json", output)
        self.assertEqual(len(self.everything()), 1)

    def test_without_a_terminal_it_says_which_option_to_use(self):
        (self.home / ".kiro").mkdir()
        self.assertIn("Add --yes", self.run_program("install", code=1))
        self.assertEqual(len(self.everything()), 1)

    def test_an_agent_is_added_to_those_that_are_installed(self):
        self.install("--agent", "claude")
        self.install("--agent", "kiro")
        self.assertTrue(self.exists(".claude/skills/own-your-code"))
        self.assertTrue(self.exists(".kiro/skills/explain-back"))

    def test_without_an_agent_it_keeps_the_ones_that_are_installed(self):
        self.install("--agent", "claude")
        (self.home / ".kiro").mkdir()
        self.install()
        self.assertFalse(self.exists(".kiro/skills"))

    def test_an_unknown_agent_is_an_error(self):
        self.assertIn("possible values: claude, copilot", self.install("--agent", "x", code=2))

    def pretend_an_older_version_wrote(self, path, content):
        """Writes a file and lists it in config.json, as an older version would have done."""
        file = self.write(path, content)
        config = self.read_json(".own-your-code/config.json")
        config["files"][str(file)] = hash_of(content.encode())
        config["created"].append(str(file.parent))
        self.write(".own-your-code/config.json", json.dumps(config))

    def test_an_older_version_is_replaced_completely(self):
        self.install("--agent", "kiro")
        new = self.content()
        self.pretend_an_older_version_wrote(".kiro/skills/explain-back/SKILL.md", "old")
        self.pretend_an_older_version_wrote(".kiro/skills/explain-back/scripts/remind.py", "old")
        self.pretend_an_older_version_wrote(".kiro/skills/old-skill/SKILL.md", "old")
        self.pretend_an_older_version_wrote(".kiro/hooks/own-your-code.json", "old")
        output = self.install()
        self.assertIn("~ ~/.kiro/skills/explain-back\n", output)
        self.assertIn("- ~/.kiro/skills/explain-back/scripts/remind.py", output)
        self.assertFalse(self.exists(".kiro/skills/old-skill/SKILL.md"))
        self.uninstall()
        self.install("--agent", "kiro")
        self.assertEqual(self.content(), new)

    def test_the_hook_of_the_old_python_version_is_replaced(self):
        old = '{"hooks": [{"name": "own-your-code", "command": "python3 remind.py"}]}'
        self.write(".kiro/hooks/own-your-code.json", old)
        self.install()
        self.assertNotIn("remind.py", (self.home / ".kiro/hooks/own-your-code.json").read_text("utf-8"))

    def test_an_installation_that_stopped_halfway_goes_on(self):
        self.write(".kiro/hooks", "a file in the way")
        output = self.install("--agent", "claude,kiro", code=1)
        self.assertIn("~/.kiro/hooks", output)
        self.assertIn("What is done so far stays.", output)
        self.assertRegex(self.run_program("status"), r"Not up to date(.|\n)*own-your-code.json")
        (self.home / ".kiro/hooks").unlink()
        output = self.install()
        self.assertIn("+ ~/.kiro/hooks/own-your-code.json", output)
        self.assertNotIn("skills", output)

    def test_an_agent_that_failed_is_not_forgotten(self):
        self.write(".kiro/skills", "a file in the way")
        self.install("--agent", "claude,kiro", code=1)
        (self.home / ".kiro/skills").unlink()
        self.install()
        self.assertTrue(self.exists(".kiro/skills/explain-back/SKILL.md"))
        self.assertTrue(self.exists(".kiro/hooks/own-your-code.json"))

    def test_an_update_changes_the_entry_of_an_older_version(self):
        self.install("--agent", "cursor")
        file = self.home / ".cursor/hooks.json"
        text = file.read_text("utf-8")
        self.assertIn('"commit|push"', text)
        file.write_text(text.replace("commit|push", "commit"), "utf-8")
        self.install("--agent", "cursor")
        self.assertEqual(file.read_text("utf-8"), text)

    def test_an_update_that_stopped_halfway_goes_on(self):
        self.install("--agent", "kiro")
        for skill in SKILLS:
            self.pretend_an_older_version_wrote(f".kiro/skills/{skill}/SKILL.md", "old")
        hooks = self.home / ".kiro/hooks"
        shutil.rmtree(hooks)
        hooks.write_text("a file in the way", "utf-8")
        self.install(code=1)  # the skills are new now, but it did not get to the end
        hooks.unlink()
        self.assertNotIn("changed", self.install())
        self.uninstall()
        self.assertFalse(self.exists(".kiro/skills"))

    def test_folders_that_moved_are_respected(self):
        moved = {
            name: str(self.home / folder)
            for name, folder in (
                ("CLAUDE_CONFIG_DIR", "c1"), ("CODEX_HOME", "c2"), ("COPILOT_HOME", "c3")
            )
        }
        self.install("--agent", "claude,codex,copilot", **moved)
        for path in (
            "c1/skills/own-your-code/hooks/hooks.json",
            "c2/hooks.json",
            "c3/hooks/own-your-code.json",
            "c3/skills/explain-back/SKILL.md",
        ):
            self.assertTrue(self.exists(path), path)
        self.uninstall(**moved)
        self.assertEqual(self.content(), {})

    def test_uninstall_also_finds_folders_that_moved_later(self):
        names = {"CLAUDE_CONFIG_DIR": "c1", "CODEX_HOME": "c2", "COPILOT_HOME": "c3"}
        moved = {name: str(self.home / folder) for name, folder in names.items()}
        self.install("--agent", "claude,codex,copilot", **moved)
        self.uninstall()  # without the variables
        self.assertEqual(self.content(), {})

    def test_a_home_folder_that_moved_keeps_its_installation(self):
        # For example on a new computer, where the user has another name.
        for path, event in SHARED_FILES.values():
            self.write(path, shared_file(event))
        before = {str(Path(path).relative_to(self.home)) for path in self.everything()}
        self.install("--agent", "claude,copilot,kiro,codex,cursor,gemini")
        self.home = self.home.rename(self.folder / "new home")
        self.env |= {"HOME": str(self.home), "USERPROFILE": str(self.home)}

        self.assertNotIn("stays as it is", self.install())
        self.assertNotIn("Not up to date", self.run_program("status"))
        self.uninstall()
        after = {str(Path(path).relative_to(self.home)) for path in self.everything()}
        self.assertEqual(after, before)
        for path, event in SHARED_FILES.values():
            self.assertEqual((self.home / path).read_bytes(), shared_file(event))

    def test_two_folders_of_the_same_agent_can_both_have_it(self):
        # Some people have one folder for work and one for themselves.
        work = {"CLAUDE_CONFIG_DIR": str(self.home / "work"), "CODEX_HOME": str(self.home / "work")}
        self.install("--agent", "claude,codex")
        self.install(**work)
        for folder in (".claude", "work"):
            self.assertTrue(self.exists(f"{folder}/skills/own-your-code/hooks/hooks.json"), folder)
        self.assertIn("own-your-code", (self.home / ".codex/hooks.json").read_text("utf-8"))
        self.assertIn("own-your-code", (self.home / "work/hooks.json").read_text("utf-8"))
        self.uninstall()
        self.assertEqual(self.content(), {})

    # The hooks, started the way each agent does it

    def start_hook(self, agent):
        """Runs what the installed file says, for a risky commit. Returns the code and output."""
        text = "git add . && git commit -m x"
        payload = {"cwd": str(self.repository), "tool_input": {"command": text}}
        if agent == "copilot":
            payload = {"cwd": str(self.repository), "toolName": "bash", "toolArgs": {"command": text}}
        if agent == "cursor":
            payload = {
                "hook_event_name": "beforeShellExecution", "cursor_version": "3.40",
                "workspace_roots": [str(self.repository)], "cwd": "", "command": text,
            }

        shell = ["powershell", "-NoProfile", "-Command"] if WINDOWS else ["sh", "-c"]
        if agent == "claude":
            hook = self.read_json(".claude/skills/own-your-code/hooks/hooks.json")
            hook = hook["hooks"]["PreToolUse"][0]["hooks"][0]
            command = [hook["command"], *hook["args"]]  # without a shell
        elif agent == "copilot":
            hook = self.read_json(".copilot/hooks/own-your-code.json")["hooks"]["preToolUse"][0]
            command = [*shell, hook["powershell" if WINDOWS else "bash"]]
        elif agent == "kiro":
            hook = self.read_json(".kiro/hooks/own-your-code.json")["hooks"][0]["action"]
            command = [*shell, hook["command"]]
            if WINDOWS:
                command = f'cmd.exe /d /s /c "{hook["command"]}"'
        else:
            path, event = SHARED_FILES[agent]
            hook = self.read_json(path)["hooks"][event][0]
            command = [*shell, hook.get("command") or hook["hooks"][0]["command"]]

        env = {**os.environ, "HOME": str(self.home), "USERPROFILE": str(self.home)}
        result = subprocess.run(
            command, input=json.dumps(payload).encode(), env=env, cwd=self.home, capture_output=True
        )
        return result.returncode, (result.stdout + result.stderr).decode("utf-8", "replace")

    def read_json(self, path):
        return json.loads((self.home / path).read_text("utf-8"))

    def make_risky_repository(self):
        self.repository = self.folder / "moje repo"
        self.repository.mkdir()
        subprocess.run(["git", "init", "-q"], cwd=self.repository, check=True)
        (self.repository / "job.py").write_text('db.execute("DELETE FROM a")\n', "utf-8")

    def test_the_hook_of_every_agent_pauses_once(self):
        # Copilot and Cursor take the answer from what is printed, the others from code 2.
        for agent, expected in (
            ("claude", 2), ("kiro", 2), ("codex", 2), ("gemini", 2), ("copilot", 0), ("cursor", 0)
        ):
            with self.subTest(agent):
                self.make_risky_repository()
                self.install("--agent", agent)
                code, output = self.start_hook(agent)
                self.assertEqual(code, expected, output)
                self.assertIn("job.py:1", output)
                self.assertEqual("deny" in output, expected == 0)
                code, output = self.start_hook(agent)
                self.assertEqual((code, output.strip()), (0, "{}" if agent == "cursor" else ""))
                self.uninstall()
                shutil.rmtree(self.repository, ignore_errors=True)
                self.folder = Path(tempfile.mkdtemp(dir=self.folder))

    def test_a_hook_without_its_program_blocks_nothing(self):
        self.make_risky_repository()
        self.install("--agent", "copilot,kiro,codex,cursor,gemini")
        shutil.rmtree(self.home / ".own-your-code/bin")
        for agent in ("copilot", "gemini"):  # they block a command after every other code
            self.assertEqual(self.start_hook(agent)[0], 0, agent)
        for agent in ("kiro", "codex", "cursor"):
            code, output = self.start_hook(agent)
            self.assertNotEqual(code, 2, agent)
            self.assertNotIn("deny", output)

    # Modes

    def test_quiet_means_only_skills(self):
        self.install("--agent", "claude,copilot,kiro,gemini", "--mode", "quiet")
        self.assertTrue(self.exists(".kiro/skills/explain-back"))
        for path in (
            ".kiro/hooks", ".gemini", ".copilot", ".claude/skills/own-your-code/hooks"
        ):
            self.assertFalse(self.exists(path), path)
        self.assertRegex(self.run_program("status"), r"Kiro +installed, skills only")

    def test_going_to_quiet_and_back(self):
        self.install("--agent", "claude,copilot,kiro,codex,cursor,gemini")
        with_hooks = self.content()
        self.install("--mode", "quiet")
        self.assertFalse(self.exists(".kiro/hooks"))
        self.assertFalse(self.exists(".codex"))
        self.install("--mode", "remind")
        self.assertEqual(self.content(), with_hooks)

    def test_another_mode_does_not_change_the_hooks(self):
        # Codex asks the user to trust a hook again whenever it changes.
        self.install("--agent", "claude,copilot,kiro,codex,cursor,gemini")
        before = self.everything()
        output = self.install("--mode", "strict")
        config = str(self.home / ".own-your-code/config.json")
        after = self.everything()
        self.assertEqual([path for path in after if after[path] != before[path]], [config])
        self.assertIn("~ ~/.own-your-code/config.json", output)
        self.assertIn("Mode: strict", self.run_program("status"))

    def test_the_mode_stays_when_an_agent_is_added(self):
        self.install("--agent", "claude", "--mode", "strict")
        self.install("--agent", "kiro")
        self.assertIn("Mode: strict", self.run_program("status"))

    def test_status_shows_the_mode_of_the_repository(self):
        app = self.write("app/.own-your-code.json", '{"mode": "strict"}').parent
        path = {"PATH": os.environ["PATH"]}  # with Git
        name = ("-c", "user.name=Test", "-c", "user.email=test@example.com")
        for command in (("init", "-q"), ("add", "."), (*name, "commit", "-qm", "settings")):
            subprocess.run(["git", *command], cwd=app, env=self.env | path, check=True)
        self.assertIn("Mode in this repository: strict", self.run_program("status", cwd=app, **path))
        # The reminder does not follow this one either, as long as it is not committed.
        self.write("app/.own-your-code.json", '{"mode": "quiet"}')
        self.assertIn("Mode in this repository: strict", self.run_program("status", cwd=app, **path))

    # Files of other programs

    def test_files_of_others_get_one_entry_and_keep_the_rest(self):
        for agent, (path, event) in SHARED_FILES.items():
            with self.subTest(agent):
                file = self.write(path, shared_file(event))
                self.install("--agent", agent)
                self.install("--agent", agent)
                text = file.read_text("utf-8")
                hooks = json.loads(text)["hooks"][event]
                self.assertEqual(hooks[0], {"command": "their-hook", "hooks": []})
                self.assertEqual(len(hooks), 2)
                self.assertIn('    "version": 1, "ui": {"theme": "GitHub", "zoom": 1.50},\n', text)

    def test_uninstall_leaves_the_home_folder_as_it_was(self):
        for file, event in SHARED_FILES.values():
            self.write(file, shared_file(event)).chmod(0o640)
        (self.home / ".kiro").mkdir()
        before = self.content()
        self.install("--agent", "claude,copilot,kiro,codex,cursor,gemini,opencode")
        self.assertNotEqual(self.content(), before)
        self.uninstall()
        self.assertEqual(self.content(), before)

    def test_changes_that_others_made_later_survive_uninstall(self):
        for agent, (path, event) in SHARED_FILES.items():
            with self.subTest(agent):
                file = self.write(path, shared_file(event))
                self.install("--agent", agent)
                settings = json.loads(file.read_text("utf-8"))
                settings["hooks"][event].append({"command": "added-later", "hooks": []})
                settings["new"] = True
                file.write_text(json.dumps(settings), "utf-8")
                self.uninstall("--agent", agent)
                expected = json.loads(shared_file(event))
                expected["hooks"][event].append({"command": "added-later", "hooks": []})
                expected["new"] = True
                self.assertEqual(json.loads(file.read_text("utf-8")), expected)

    def test_a_file_that_is_not_plain_json_is_not_touched(self):
        for agent, (path, _) in SHARED_FILES.items():
            for text in ("// my settings\n{}\n", "{", "", '{"hooks": []}'):
                with self.subTest(agent, text=text):
                    file = self.write(path, text)
                    output = self.install("--agent", agent)
                    self.assertIn("is not plain JSON", output)
                    self.assertIn(' hook', output)  # the entry to paste
                    self.assertRegex(self.run_program("status"), "installed, skills only")
                    self.uninstall()
                    self.assertEqual(file.read_text("utf-8"), text)

    def test_nothing_is_removed_while_a_file_with_our_hook_cannot_be_read(self):
        # The hook would stay in there and call a program that is gone.
        self.install("--agent", "codex")
        file = self.home / ".codex/hooks.json"
        file.write_text(file.read_text("utf-8"), "utf-16")
        before = self.everything()
        output = self.uninstall(code=1)
        self.assertIn("Cannot read ~/.codex/hooks.json", output)
        self.assertEqual(self.everything(), before)

    def test_an_entry_that_was_pasted_by_hand_is_enough(self):
        file = self.write(".codex/hooks.json", "// mine\n{}")
        entry = self.install("--agent", "codex").split("by hand:")[1]
        # The program printed a path with \\ on Windows, and run_program() made // out of that.
        text = "// mine\n" + (entry.replace("/", "\\") if WINDOWS else entry)
        file.write_text(text, "utf-8")
        self.assertRegex(self.run_program("status"), r"Codex +installed\n")
        self.assertNotIn("by hand", self.install())
        self.assertIn("Take own-your-code out by hand.", self.uninstall())
        self.assertEqual(file.read_text("utf-8"), text)

    def test_dry_run_shows_what_is_left_to_do_by_hand(self):
        self.write(".codex/hooks.json", "// mine\n{}")
        output = self.run_program("install", "--agent", "codex", "--dry-run")
        self.assertIn("add this to it by hand", output)

    def test_a_hook_of_somebody_else_with_our_name_in_it_stays(self):
        theirs = {"command": "bash ~/src/own-your-code/my-hook.sh", "hooks": []}
        for agent, (path, event) in SHARED_FILES.items():
            with self.subTest(agent):
                before = json.dumps({"hooks": {event: [theirs]}})
                file = self.write(path, before)
                self.install("--agent", agent)
                self.assertEqual(json.loads(file.read_text("utf-8"))["hooks"][event][0], theirs)
                self.uninstall()
                self.assertEqual(file.read_text("utf-8"), before)

    @unittest.skipIf(WINDOWS, "Windows has no such permissions")
    def test_the_copy_of_a_private_file_is_private(self):
        self.write(".gemini/settings.json", '{"key": "my-password"}').chmod(0o600)
        self.install("--agent", "gemini")
        files = [path for path in self.home.rglob("*.json") if "my-password" in path.read_text("utf-8")]
        self.assertEqual(len(files), 2)
        for file in files:
            self.assertEqual(file.stat().st_mode & 0o777, 0o600, file)

    @unittest.skipIf(WINDOWS, "links need special rights on Windows")
    def test_a_settings_file_that_is_a_link_stays_a_link(self):
        target = self.write("dotfiles/gemini.json", shared_file("BeforeTool"))
        link = self.home / ".gemini/settings.json"
        link.parent.mkdir()
        link.symlink_to(target)
        self.install("--agent", "gemini")
        self.assertIn("own-your-code", target.read_text("utf-8"))
        self.uninstall()
        self.assertTrue(link.is_symlink())
        self.assertEqual(target.read_bytes(), shared_file("BeforeTool"))

    @unittest.skipIf(WINDOWS, "links need special rights on Windows")
    def test_a_settings_file_that_became_a_link_later_loses_our_hook_too(self):
        self.install("--agent", "gemini")
        link = self.home / ".gemini/settings.json"
        target = self.home / "dotfiles.json"
        link.rename(target)
        link.symlink_to(target)
        self.uninstall()
        self.assertNotIn("own-your-code", target.read_text("utf-8"))

    # Skills of others, and skills of ours that the user has changed

    def test_a_different_skill_with_the_same_name_stays(self):
        file = self.write(".agents/skills/plan-first/SKILL.md", "---\nname: plan-first\n---\nmine")
        output = self.install("--agent", "codex")
        self.assertRegex(output, r"was there before stays as it is(.|\n)*~/.agents/skills/plan-first\n")
        self.assertTrue(self.exists(".agents/skills/explain-back/SKILL.md"))
        self.uninstall()
        self.assertIn("mine", file.read_text("utf-8"))
        self.assertFalse(self.exists(".agents/skills/explain-back"))

    def test_a_skill_that_the_user_changed_stays(self):
        self.install("--agent", "claude,kiro")
        for folder in (".kiro/skills", ".claude/skills/own-your-code/skills"):
            with self.subTest(folder):
                file = self.write(f"{folder}/explain-back/SKILL.md", "my own version")
                output = self.install()
                self.assertIn("Nothing to change.", output)
                self.assertIn("changed stays as it is", output)
                self.assertIn(f"~/{folder}/explain-back/SKILL.md", output)
                self.assertIn(f"~/{folder}/explain-back/SKILL.md", self.run_program("status"))
        output = self.uninstall()
        self.assertIn("changed stays", output)
        files = [path for path in self.home.rglob("*") if path.is_file()]
        self.assertEqual([path.read_text("utf-8") for path in files], ["my own version"] * 2)

    def test_a_hook_that_was_switched_off_goes_away_with_the_program(self):
        # Kiro writes to our file when you switch the hook off. It would call a missing program.
        self.install("--agent", "claude,copilot,kiro")
        for path in OWN_FILES:
            text = (self.home / path).read_text("utf-8")
            self.write(path, text.replace('"type"', '"enabled": false, "type"'))
        self.assertIn("What you have changed stays", self.install())
        self.uninstall()
        self.assertEqual(self.everything(), {})

    def test_a_hook_that_the_user_added_to_our_file_stays(self):
        self.install("--agent", "claude,copilot,kiro")
        for path in OWN_FILES:
            text = (self.home / path).read_text("utf-8")
            self.write(path, text.replace('"type"', '"mine": {"type": "command"}, "type"', 1))
        self.assertIn("What you have changed stays", self.uninstall())
        for path in OWN_FILES:
            self.assertTrue(self.exists(path), path)

    def test_a_changed_skill_can_be_replaced_by_deleting_it(self):
        self.install("--agent", "kiro")
        before = self.content()
        self.write(".kiro/skills/explain-back/SKILL.md", "my own version").unlink()
        self.install()
        self.assertEqual(self.content(), before)

    def test_a_file_that_the_user_added_to_a_skill_stays(self):
        self.install("--agent", "kiro")
        self.write(".kiro/skills/explain-back/notes.md", "mine")
        self.assertIn("Nothing to change.", self.install())
        self.uninstall()
        files = [path.name for path in (self.home / ".kiro").rglob("*") if path.is_file()]
        self.assertEqual(files, ["notes.md"])

    def test_the_same_skills_from_another_installer_stay(self):
        # For example from `npx skills`. The user can remove them with that.
        self.install("--agent", "opencode")
        self.write(".own-your-code/config.json", "{}")  # as if they were not from us
        before = {path: value for path, value in self.content().items() if ".agents" in path}
        self.install("--agent", "opencode,codex")
        self.uninstall()
        self.assertEqual(self.content(), before)

    def test_older_skills_from_another_installer_stay(self):
        self.write(".kiro/skills/explain-back/SKILL.md", "---\n  plugin: own-your-code\n---\n")
        self.assertRegex(self.run_program("status"), r"Kiro +found, not installed")
        self.assertIn("was there before", self.install())
        self.uninstall()
        self.assertTrue(self.exists(".kiro/skills/explain-back/SKILL.md"))

    def test_a_git_repository_in_place_of_the_plugin_stays(self):
        manifest = '{"name": "own-your-code"}'
        self.write(".claude/skills/own-your-code/.claude-plugin/plugin.json", manifest)
        self.write(".claude/skills/own-your-code/.git/HEAD", "my work")
        before = self.content()
        self.assertIn("was there before stays", self.install("--agent", "claude"))
        self.uninstall()
        self.assertEqual(self.content(), before)

    @unittest.skipIf(WINDOWS, "links need special rights on Windows")
    def test_what_a_link_points_to_stays(self):
        target = self.write("elsewhere/SKILL.md", "---\n  plugin: own-your-code\n---\n").parent
        link = self.home / ".kiro/skills/explain-back"
        link.parent.mkdir(parents=True)
        link.symlink_to(target)
        before = self.content()
        self.assertIn("was there before stays", self.install())
        self.uninstall()
        self.assertEqual(self.content(), before)

    @unittest.skipIf(WINDOWS, "links need special rights on Windows")
    def test_a_link_to_nowhere_does_not_stop_the_rest(self):
        # For example to a disk that is not connected right now.
        link = self.home / ".kiro/skills/explain-back"
        link.parent.mkdir(parents=True)
        link.symlink_to(self.home / "usb")
        self.assertIn("was there before stays", self.install("--agent", "kiro"))
        self.assertTrue(self.exists(".kiro/skills/plan-first/SKILL.md"))
        self.assertTrue(link.is_symlink())

    def test_shared_skills_stay_as_long_as_somebody_uses_them(self):
        self.install("--agent", "codex,opencode")
        self.uninstall("--agent", "codex")
        self.assertFalse(self.exists(".codex"))
        self.assertTrue(self.exists(".agents/skills/explain-back/SKILL.md"))
        self.uninstall("--agent", "opencode")
        self.assertEqual(self.content(), {})

    @unittest.skipIf(WINDOWS, "links need special rights on Windows")
    def test_the_same_for_a_folder_that_is_shared_through_a_link(self):
        shared = self.home / ".agents/skills"
        shared.mkdir(parents=True)
        (self.home / ".kiro").mkdir()
        (self.home / ".kiro/skills").symlink_to(shared)
        before = self.content()
        self.install("--agent", "kiro,codex")
        self.uninstall("--agent", "kiro")
        self.assertTrue((shared / "explain-back/SKILL.md").exists())
        self.uninstall()
        self.assertEqual(self.content(), before)

    # The copy from the Claude Code marketplace

    def put_marketplace_copy(self, **copy):
        plugins = {"other@x": [{"scope": "user"}], "own-your-code@own-your-code": [copy]}
        text = json.dumps({"version": 2, "plugins": plugins})
        self.write(".claude/plugins/installed_plugins.json", text)

    def test_the_marketplace_copy_is_replaced_because_it_would_win(self):
        self.put_marketplace_copy(scope="user")
        log = self.folder / "log"
        self.add_program("claude", f'echo %*>"{log}"' if WINDOWS else f'echo "$@" >"{log}"')
        output = self.install("--agent", "claude")
        self.assertIn("$ claude plugin uninstall own-your-code@own-your-code", output)
        self.assertEqual(
            log.read_text("utf-8").strip(), "plugin uninstall own-your-code@own-your-code"
        )

    def test_when_that_fails_it_says_why(self):
        self.put_marketplace_copy(scope="user")
        script = "echo Plugin is busy& exit /b 1" if WINDOWS else "echo Plugin is busy; exit 1"
        self.add_program("claude", script)
        output = self.install("--agent", "claude,kiro", code=1)
        self.assertIn("This command failed: claude plugin uninstall", output)
        self.assertIn("Plugin is busy", output)
        self.assertTrue(self.exists(".kiro/hooks/own-your-code.json"), "everything else is done")

    def test_without_the_claude_program_it_only_names_the_command(self):
        self.put_marketplace_copy(scope="user")
        output = self.install("--agent", "claude")
        self.assertIn("run: claude plugin uninstall own-your-code@own-your-code", output)

    def test_a_marketplace_copy_in_one_project_is_only_mentioned(self):
        self.add_program("claude", "exit 1")
        self.put_marketplace_copy(scope="project", projectPath="/work/app")
        self.assertIn("In /work/app, Claude Code uses", self.install("--agent", "claude"))

    # Repositories

    def test_a_repository_gets_only_skills(self):
        repository = self.folder / "app"
        repository.mkdir()
        self.install("--project", str(repository), "--agent", "claude,kiro,codex,gemini")
        files = {path.relative_to(repository).as_posix() for path in repository.rglob("*.*")}
        folders = {".claude", ".kiro", ".agents"}
        skills = {f"{folder}/skills/{skill}/SKILL.md" for folder in folders for skill in SKILLS}
        skills |= {f"{folder}/skills/explain-back/failures.md" for folder in folders}
        self.assertEqual(files, folders | skills)
        self.assertEqual(self.content(), {})
        self.assertIn(
            "Nothing to change.", self.install("--project", ".", cwd=repository)
        )
        self.uninstall("--project", str(repository), "--agent", "kiro")
        self.assertFalse((repository / ".kiro").exists())
        self.assertTrue((repository / ".agents/skills/explain-back").exists())
        self.uninstall("--project", str(repository))
        self.assertEqual(list(repository.iterdir()), [])

    def test_changes_to_the_skills_of_a_repository_stay_until_they_are_committed(self):
        repository = self.folder / "app"
        repository.mkdir()
        git = ["git", "-c", "user.name=x", "-c", "user.email=x", "-C", str(repository)]
        subprocess.run([*git, "init", "-q"], check=True)
        self.install("--project", str(repository), "--agent", "kiro", PATH=os.environ["PATH"])
        file = repository / ".kiro/skills/explain-back/SKILL.md"
        original = file.read_text("utf-8")
        file.write_text(original + "for our team", "utf-8")

        output = self.install("--project", str(repository), PATH=os.environ["PATH"])
        self.assertIn("changed stays", output)
        self.assertIn("for our team", file.read_text("utf-8"))

        subprocess.run([*git, "add", "."], check=True)
        subprocess.run([*git, "commit", "-qm", "x"], check=True)
        self.install("--project", str(repository), PATH=os.environ["PATH"])
        self.assertEqual(file.read_text("utf-8"), original)

    def test_status_shows_the_skills_of_the_repository(self):
        repository = self.folder / "app"
        (repository / ".git").mkdir(parents=True)
        self.assertNotIn("In this repository", self.run_program("status", cwd=repository))
        self.assertNotIn("In this repository", self.run_program("status"))
        self.install("--project", str(repository), "--agent", "kiro")
        output = self.run_program("status", cwd=repository)
        self.assertRegex(output, r"In this repository(.|\n)*app/.kiro/skills/explain-back \(\+5\)")

    def test_a_home_folder_in_git_is_not_a_project(self):
        # Some people have a repository there with their settings.
        (self.home / ".git").mkdir()
        self.install("--agent", "kiro")
        self.assertNotIn("In this repository", self.run_program("status", cwd=self.home))
        before = self.content()
        self.assertIn("your home folder", self.uninstall("--project", ".", code=1, cwd=self.home))
        self.assertEqual(self.content(), before)

    def test_a_repository_that_does_not_exist_is_an_error(self):
        output = self.install("--project", "nowhere", "--agent", "claude", code=1)
        self.assertIn("There is no folder", output)

    # Removing

    def test_uninstall_without_an_installation_changes_nothing(self):
        (self.home / ".kiro").mkdir()
        self.assertIn("Nothing to change.", self.uninstall())
        self.assertEqual(len(self.everything()), 1)

    def test_the_installed_program_can_remove_itself(self):
        self.install("--agent", "claude")
        installed = self.home / ".own-your-code/bin" / PROGRAM.name
        self.uninstall(program=installed)
        self.assertEqual(self.content(), {})

    def test_other_files_in_our_folder_stay(self):
        # Somebody may have cloned our repository to this place.
        file = self.write(".own-your-code/README.md", "a clone")
        self.install("--agent", "claude,codex")
        self.uninstall()
        self.assertEqual([path for path in self.home.rglob("*") if path.is_file()], [file])

    def test_uninstall_also_deletes_the_programs_that_updates_left(self):
        # On Windows install.ps1 cannot delete the old program while a hook runs.
        self.install("--agent", "kiro")
        self.write(".own-your-code/bin/own-your-code.old.x1y2.exe", "old")
        self.uninstall()
        self.assertEqual(self.everything(), {})

    def test_uninstall_works_without_our_config(self):
        self.install("--agent", "claude,copilot,kiro,codex,cursor,gemini")
        (self.home / ".own-your-code/config.json").unlink()
        self.uninstall()
        self.assertEqual([path for path in self.home.rglob("*") if path.is_file()], [])

    @unittest.skipIf(WINDOWS, "Windows has no sh")
    def test_nobody_has_to_read_the_output(self):
        for command in ("install --yes --agent kiro", "status"):
            script = f'"$0" {command} 2>errors | true; cat errors'
            result = subprocess.run(
                ["/bin/sh", "-c", script, PROGRAM], cwd=self.folder, capture_output=True,
                env=self.env | {"PATH": os.defpath},
            )
            self.assertEqual(result.stdout, b"")
        self.assertTrue(self.exists(".kiro/skills/explain-back/SKILL.md"))

    def test_status_shows_when_the_program_was_installed_and_how_to_update_it(self):
        self.assertNotIn("installed on", self.run_program("status"))
        self.install("--agent", "kiro", OWN_YOUR_CODE_TODAY="2026-12-01")
        self.assertIn("Nothing to change.", self.install(OWN_YOUR_CODE_TODAY="2026-12-30"))
        output = self.run_program("status", OWN_YOUR_CODE_TODAY="2026-12-30")
        self.assertRegex(output, r"^own-your-code \S+, installed on 2026-12-01\n")
        self.assertIn("install.ps1 | iex" if WINDOWS else "install.sh | sh", output)

        # The script has put a newer program there, but nobody went through the menu yet.
        config = self.read_json(".own-your-code/config.json")
        config["installed"] = "0.1.0 2026-01-01"
        self.write(".own-your-code/config.json", json.dumps(config))
        output = self.run_program("status")
        self.assertNotIn("installed on", output)
        self.assertIn("Not up to date", output)
        self.install(OWN_YOUR_CODE_TODAY="2026-12-30")
        self.assertIn("installed on 2026-12-30", self.run_program("status"))

    def test_status_notices_what_is_missing(self):
        self.install("--agent", "claude,kiro")
        self.assertNotIn("Not up to date", self.run_program("status"))
        shutil.rmtree(self.home / ".kiro/skills/plan-first")
        output = self.run_program("status")
        self.assertIn("Not up to date", output)
        self.assertIn("+ ~/.kiro/skills/plan-first", output)

    def test_status_warns_about_invalid_project_settings_and_shows_open_debt(self):
        (self.home / "app/.git").mkdir(parents=True)
        self.write("app/.own-your-code.json", '{"mode": "loud", "ignored": ["x"]}')
        self.write(
            "app/.understanding/debt.md",
            "# Understanding debt\n\n- [ ] 2026-12-27 | high | `a.py:1` | why\n",
        )
        self.write("app/.understanding/silent-failures.md", "| 1 | `a.py` | it is late |\n| 2 | `b.py` | it stops |\n")
        output = self.run_program("status", cwd=self.home / "app")
        self.assertIn('Warning: .own-your-code.json: unknown key "ignored"', output)
        self.assertIn("Understanding debt: 1 open (1 high risk).", output)
        self.assertIn("Silent failures: 2 open.", output)


if __name__ == "__main__":
    unittest.main()
