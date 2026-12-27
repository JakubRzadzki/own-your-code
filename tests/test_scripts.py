"""Tests for install.sh and install.ps1. Run: python -m unittest discover tests

The scripts get a release that lies in a folder, with a small fake program in it, and a
temporary home folder. RealReleaseTest at the end uses the real program: release.yml runs it.
"""

import functools
import hashlib
import http.server
import json
import os
import re
import shutil
import subprocess
import tarfile
import tempfile
import threading
import time
import unittest
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
INSTALL_SH = (ROOT / "install.sh").read_text("utf-8")
INSTALL_PS1 = (ROOT / "install.ps1").read_text("utf-8")
WINDOWS = os.name == "nt"
# "powershell" is 5.1 and comes with Windows, "pwsh" is 7 and runs everywhere.
POWERSHELLS = [path for name in ("powershell", "pwsh") if (path := shutil.which(name))]

# It says how it was started, so that a test can see what a script did with it.
FAKE = """
use std::io::{IsTerminal, stdin};

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    match words.join(" ").as_str() {
        "--version" => println!("own-your-code 9.9.9"),
        "fail" => std::process::exit(7),
        "wait" => drop(stdin().read_line(&mut String::new())),
        other => println!("started with [{other}], keyboard: {}", stdin().is_terminal()),
    }
}
"""


def run_in_terminal(command, env):
    """Run it as if somebody had typed it into a terminal, and return what they see."""
    if WINDOWS:
        import winpty  # pip install pywinpty

        process = winpty.PtyProcess.spawn(command, env=env, dimensions=(50, 250))
        seen = ""
        try:
            while True:
                seen += process.read()
        except EOFError:
            return seen

    import pty

    program = shutil.which(command[0])
    child, screen = pty.fork()
    if child == 0:
        os.execve(program, command, env)  # the child becomes the command and never comes back
    seen = b""
    try:
        while part := os.read(screen, 1024):
            seen += part
    except OSError:
        pass  # this is how Linux says that the command has ended
    os.waitpid(child, 0)
    os.close(screen)
    return seen.decode()


class QuietHandler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass


class ScriptTest(unittest.TestCase):
    """What the tests of both scripts need."""

    @classmethod
    def setUpClass(cls):
        folder = Path(tempfile.mkdtemp())
        cls.addClassCleanup(shutil.rmtree, folder, ignore_errors=True)
        cls.fake = folder / "fake.exe"
        rustc = ["rustc", "--crate-name", "fake", "-C", "strip=symbols", "-o", str(cls.fake), "-"]
        subprocess.run(rustc, input=FAKE, text=True, check=True)

    def setUp(self):
        self.folder = Path(tempfile.mkdtemp()).resolve()
        self.addCleanup(shutil.rmtree, self.folder, ignore_errors=True)
        for name in ("home", "release", "temp", "tools"):
            (self.folder / name).mkdir()
            setattr(self, name, self.folder / name)

    def write_checksum(self, archive):
        checksum = hashlib.sha256(archive.read_bytes()).hexdigest()
        (self.release / "SHA256SUMS").write_text(f"{checksum}  {archive.name}\n", "utf-8")

    def put_old_program(self):
        self.program.parent.mkdir(parents=True)
        self.program.write_text("old", "utf-8")

    def serve(self, folder, handler=QuietHandler):
        """Put a folder on a web address."""
        handler = functools.partial(handler, directory=folder)
        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        threading.Thread(target=server.serve_forever).start()
        return f"http://127.0.0.1:{server.server_port}"

    def assert_installed(self, output):
        self.assertIn("Installed own-your-code 9.9.9", output)
        self.assertEqual(self.program.read_bytes(), self.fake.read_bytes())


@unittest.skipIf(WINDOWS, "install.sh is for Linux and macOS")
class InstallShTest(ScriptTest):
    def setUp(self):
        super().setUp()
        self.program = self.home / ".own-your-code/bin/own-your-code"
        self.archive = self.make_archive("x86_64-unknown-linux-musl")
        self.pretend_to_be("Linux", "x86_64")
        self.env = {
            "PATH": f"{self.tools}:{os.defpath}",
            "HOME": str(self.home),
            "TMPDIR": str(self.temp),
            "OWN_YOUR_CODE_DOWNLOAD": str(self.release),
        }

    def make_archive(self, target, program=None):
        archive = self.release / f"own-your-code-{target}.tar.gz"
        with tarfile.open(archive, "w:gz") as tar:
            tar.add(program or self.fake, "own-your-code")
        self.write_checksum(archive)
        return archive

    def add_tool(self, name, text):
        """A command that the script finds before the real one."""
        tool = self.tools / name
        tool.write_text(f"#!/bin/sh\n{text}\n", "utf-8")
        tool.chmod(0o755)

    def pretend_to_be(self, system, machine):
        self.add_tool("uname", f'[ "$1" = -s ] && echo "{system}" || echo "{machine}"')

    def install(self, *words, shell=("sh",), script=INSTALL_SH, **env):
        """Do what `curl ... | sh -s -- words` does, without a terminal."""
        return subprocess.run(
            [*shell, "-s", "--", *words],
            input=script, env={**self.env, **env}, text=True, start_new_session=True,
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        )

    def test_installs_the_program(self):
        result = self.install()
        self.assertEqual(result.returncode, 0, result.stdout)
        self.assert_installed(result.stdout)

    def test_works_in_every_shell(self):
        for name in ("dash", "bash", "busybox", "ksh"):
            if program := shutil.which(name):
                with self.subTest(name):
                    shell = [program, "sh"] if name == "busybox" else [program]
                    self.assert_installed(self.install(shell=shell).stdout)

    def test_home_folder_with_a_space(self):
        home = self.home / "Jakub R"
        home.mkdir()
        result = self.install("status", HOME=str(home))
        self.assertIn("started with [status]", result.stdout)
        self.assertTrue((home / ".own-your-code/bin/own-your-code").exists())

    def test_without_a_home_folder_it_stops(self):
        del self.env["HOME"]
        result = self.install()
        self.assertEqual(result.returncode, 1)
        self.assertIn("HOME is not set", result.stdout)

    def test_replaces_an_old_program_in_one_step(self):
        self.put_old_program()
        with self.program.open() as running:
            self.assert_installed(self.install().stdout)
            # Whoever had the old file open still has all of it.
            self.assertEqual(running.read(), "old")
        self.assertEqual(os.listdir(self.program.parent), ["own-your-code"])

    def test_wrong_checksum_keeps_the_old_program(self):
        self.put_old_program()
        self.archive.write_bytes(b"not what was released")
        result = self.install()
        self.assertEqual(result.returncode, 1)
        self.assertIn("checksum", result.stdout)
        self.assertEqual(self.program.read_text("utf-8"), "old")

    def test_missing_checksum_installs_nothing(self):
        (self.release / "SHA256SUMS").write_text("", "utf-8")
        result = self.install()
        self.assertEqual(result.returncode, 1)
        self.assertEqual(os.listdir(self.home), [])

    def test_no_tool_for_checksums_installs_nothing(self):
        for tool in ("sh", "mktemp", "rm", "cp", "grep", "cut"):
            (self.tools / tool).symlink_to(shutil.which(tool, path=os.defpath))
        result = self.install(PATH=str(self.tools))
        self.assertEqual(result.returncode, 1)
        self.assertIn("sha256sum or shasum", result.stdout)
        self.assertEqual(os.listdir(self.home), [])

    def test_program_that_does_not_start_is_not_installed(self):
        self.put_old_program()
        broken = self.folder / "broken"
        broken.write_text("exit 1\n", "utf-8")
        self.make_archive("x86_64-unknown-linux-musl", program=broken)
        result = self.install()
        self.assertEqual(result.returncode, 1)
        self.assertIn("does not start", result.stdout)
        self.assertEqual(self.program.read_text("utf-8"), "old")
        self.assertEqual(os.listdir(self.program.parent), ["own-your-code"])

    def test_missing_download_says_what_it_can_be(self):
        self.archive.unlink()
        result = self.install()
        self.assertEqual(result.returncode, 1)
        self.assertIn("Is this computer online", result.stdout)
        self.assertEqual(os.listdir(self.home), [])

    def test_downloads_from_the_web_with_curl(self):
        address = self.serve(self.release)
        self.assert_installed(self.install(OWN_YOUR_CODE_DOWNLOAD=address).stdout)

    @unittest.skipUnless(shutil.which("wget"), "wget is not installed")
    def test_downloads_from_the_web_with_wget(self):
        tools = "sh mktemp rm cp mv mkdir chmod grep cut tar gzip sha256sum shasum wget".split()
        for tool in tools:
            found = shutil.which(tool, path=f"{os.defpath}:{os.environ['PATH']}")
            if found:
                (self.tools / tool).symlink_to(found)
        address = self.serve(self.release)
        result = self.install(PATH=str(self.tools), OWN_YOUR_CODE_DOWNLOAD=address)
        self.assert_installed(result.stdout)

    def test_error_404_says_that_there_is_no_release(self):
        result = self.install(OWN_YOUR_CODE_DOWNLOAD=self.serve(self.release) + "/nothing")
        self.assertEqual(result.returncode, 1)
        self.assertIn("Error 404 means that there is no release", result.stdout)

    def test_takes_the_program_for_this_system(self):
        targets = {
            ("Linux", "x86_64"): "x86_64-unknown-linux-musl",
            ("Linux", "aarch64"): "aarch64-unknown-linux-musl",
            ("Darwin", "x86_64"): "x86_64-apple-darwin",
            ("Darwin", "arm64"): "aarch64-apple-darwin",
        }
        for (system, machine), target in targets.items():
            self.pretend_to_be(system, machine)
            self.assertIn(f"Downloading own-your-code-{target}.tar.gz", self.install().stdout)

    def test_notices_the_intel_emulation_on_an_apple_chip(self):
        self.pretend_to_be("Darwin", "x86_64")
        self.add_tool("sysctl", '[ "$2" = sysctl.proc_translated ] && echo 1')
        self.assertIn("aarch64-apple-darwin", self.install().stdout)

    def test_unknown_system_gets_an_alternative(self):
        for system, machine in (("FreeBSD", "amd64"), ("Linux", "armv7l")):
            self.pretend_to_be(system, machine)
            result = self.install()
            self.assertEqual(result.returncode, 1)
            self.assertIn(f"There is no program for {system} {machine}", result.stdout)
            self.assertIn("npx skills add JakubRzadzki/own-your-code", result.stdout)

    def test_shell_on_windows_points_to_powershell(self):
        self.pretend_to_be("MINGW64_NT-10.0-26100", "x86_64")
        result = self.install()
        self.assertEqual(result.returncode, 1)
        self.assertIn("install.ps1 | iex", result.stdout)

    def test_prints_the_line_for_path(self):
        export = r"""printf '\n%s\n' 'export PATH="$HOME/.own-your-code/bin:$PATH"' >> ~/"""
        lines = {
            "/bin/zsh": export + ".zshrc",
            "/bin/bash": export + ".bashrc",
            "/usr/bin/fish": "fish_add_path -U ~/.own-your-code/bin",
        }
        for shell, line in lines.items():
            self.assertEqual(self.install(SHELL=shell).stdout.splitlines()[-1].strip(), line)

    def test_bash_on_macos_reads_another_file(self):
        self.pretend_to_be("Darwin", "arm64")
        self.make_archive("aarch64-apple-darwin")
        self.assertIn(">> ~/.profile", self.install(SHELL="/bin/bash").stdout)
        (self.home / ".bash_profile").touch()
        self.assertIn(">> ~/.bash_profile", self.install(SHELL="/bin/bash").stdout)

    def test_the_line_for_path_works(self):
        for name in ("bash", "zsh", "fish"):
            if shell := shutil.which(name):
                with self.subTest(name):
                    line = self.install(SHELL=shell).stdout.splitlines()[-1]
                    subprocess.run([shell, "-c", line], env=self.env, check=True)
                    new_terminal = subprocess.run(
                        [shell, "-ic", "own-your-code status"],
                        env=self.env, capture_output=True, text=True, start_new_session=True,
                    )
                    self.assertIn("started with [status]", new_terminal.stdout)

    def test_the_line_for_path_does_not_change_the_last_line_of_the_settings(self):
        settings = self.home / ".bashrc"
        settings.write_text("export LAST_LINE=mine", "utf-8")  # without a line break at the end
        line = self.install(SHELL="/bin/bash").stdout.splitlines()[-1]
        subprocess.run(["sh", "-c", line], env=self.env, check=True)
        self.assertIn("export LAST_LINE=mine\n", settings.read_text("utf-8"))

    def test_says_nothing_about_path_when_it_is_there(self):
        result = self.install(PATH=f"{self.env['PATH']}:{self.program.parent}")
        self.assert_installed(result.stdout)
        self.assertNotIn("PATH", result.stdout)

    def test_without_a_terminal_it_prints_the_next_command(self):
        result = self.install()
        self.assertEqual(result.returncode, 0)
        self.assertIn("  ~/.own-your-code/bin/own-your-code install --yes\n", result.stdout)
        self.assertNotIn("started with", result.stdout)

    def test_opens_the_menu_in_a_terminal(self):
        # The keyboard has to work although the script itself comes through a pipe.
        seen = run_in_terminal(["sh", "-c", f'cat "{ROOT}/install.sh" | sh'], self.env)
        self.assertIn("started with [], keyboard: true", seen)

    def test_gives_words_to_the_program(self):
        result = self.install("install", "--agent", "kiro,claude", "--yes")
        self.assertIn("started with [install --agent kiro,claude --yes]", result.stdout)

    def test_ends_with_the_code_of_the_program(self):
        self.assertEqual(self.install("fail").returncode, 7)

    def test_half_a_download_does_nothing(self):
        lines = INSTALL_SH.splitlines(keepends=True)
        halves = ["".join(lines[:count]) for count in range(len(lines))]
        halves += [INSTALL_SH.rstrip()[:-count] for count in range(1, len(lines[-1]))]
        for half in halves:
            self.assertNotIn("Downloading", self.install("status", script=half).stdout, half)
        self.assertEqual(os.listdir(self.home), [])

    def test_removes_its_temporary_folder(self):
        self.install()
        self.assertEqual(os.listdir(self.temp), [])
        self.archive.unlink()
        self.install()
        self.assertEqual(os.listdir(self.temp), [])


@unittest.skipUnless(POWERSHELLS, "PowerShell is not installed")
class InstallPs1Test(ScriptTest):
    """On Linux and macOS these tests run too, where PowerShell 7 is installed."""

    # What `irm ... | iex` does.
    RUN = f"Get-Content -Raw -LiteralPath '{ROOT / 'install.ps1'}' | Invoke-Expression"

    def setUp(self):
        super().setUp()
        self.program = self.home / ".own-your-code/bin/own-your-code.exe"
        self.archive = self.release / "own-your-code-x86_64-pc-windows-msvc.zip"
        with zipfile.ZipFile(self.archive, "w") as archive:
            archive.write(self.fake, "own-your-code.exe")
        self.write_checksum(self.archive)
        self.env = {
            **os.environ,
            "OS": "Windows_NT",  # so that the script also runs in PowerShell on Linux and macOS
            "USERPROFILE": str(self.home),
            "OWN_YOUR_CODE_DOWNLOAD": str(self.release),
            "TEMP": str(self.temp),
            "TMP": str(self.temp),
            "TMPDIR": str(self.temp),
            "HOME": str(self.folder),  # PowerShell keeps files there on Linux and macOS
            # Without a real home folder, PowerShell 5.1 would write this one into the repository.
            "PSModuleAnalysisCachePath": str(self.folder / "ModuleAnalysisCache"),
        }

    def command(self, text, shell=POWERSHELLS[0] if POWERSHELLS else ""):
        # Restricted is what a fresh Windows has: no script files, but this is not a file.
        return [shell, "-NoProfile", "-ExecutionPolicy", "Restricted", "-Command", text]

    def install(self, text=RUN, **env):
        """Return the exit code and everything on the screen, without the line breaks."""
        result = subprocess.run(
            self.command(text), env={**self.env, **env}, stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace",
        )
        return result.returncode, " ".join(result.stdout.split())

    def test_installs_the_program(self):
        code, output = self.install()
        self.assertEqual(code, 0, output)
        self.assert_installed(output)

    def test_works_in_every_powershell(self):
        for shell in POWERSHELLS:
            with self.subTest(shell):
                command = self.command(self.RUN, shell)
                result = subprocess.run(command, env=self.env, capture_output=True, text=True)
                self.assert_installed(result.stdout)

    def test_home_folder_with_a_space(self):
        home = self.home / "Jakub R"
        home.mkdir()
        self.install(USERPROFILE=str(home))
        self.assertTrue((home / ".own-your-code/bin/own-your-code.exe").exists())

    def test_replaces_a_program_that_is_running(self):
        self.program.parent.mkdir(parents=True)
        self.program.write_bytes(self.fake.read_bytes() + b"old")
        self.program.chmod(0o755)
        with subprocess.Popen([self.program, "wait"], stdin=subprocess.PIPE):
            self.assert_installed(self.install()[1])
        # It has ended now, so the next update can delete the last of it.
        self.install()
        self.assertEqual(os.listdir(self.program.parent), ["own-your-code.exe"])

    def test_wrong_checksum_keeps_the_old_program(self):
        self.put_old_program()
        self.archive.write_bytes(b"not what was released")
        code, output = self.install()
        self.assertEqual(code, 1)
        self.assertIn("checksum", output)
        self.assertEqual(self.program.read_text("utf-8"), "old")

    def test_missing_checksum_installs_nothing(self):
        (self.release / "SHA256SUMS").write_text("", "utf-8")
        code, output = self.install()
        self.assertEqual(code, 1)
        self.assertFalse(self.program.exists())

    def test_program_that_does_not_start_is_not_installed(self):
        self.put_old_program()
        with zipfile.ZipFile(self.archive, "w") as archive:
            archive.writestr("own-your-code.exe", "not a program")
        self.write_checksum(self.archive)
        self.assertEqual(self.install()[0], 1)
        self.assertEqual(self.program.read_text("utf-8"), "old")
        self.assertEqual(os.listdir(self.program.parent), ["own-your-code.exe"])

    def test_missing_download_says_what_it_can_be(self):
        self.archive.unlink()
        code, output = self.install()
        self.assertEqual(code, 1)
        self.assertIn("Is this computer online", output)

    def test_downloads_from_the_web(self):
        self.assert_installed(self.install(OWN_YOUR_CODE_DOWNLOAD=self.serve(self.release))[1])

    def test_error_404_says_that_there_is_no_release(self):
        address = self.serve(self.release) + "/nothing"
        code, output = self.install(OWN_YOUR_CODE_DOWNLOAD=address)
        self.assertEqual(code, 1)
        self.assertIn("Error 404 means that there is no release", output)

    def test_other_systems_get_the_other_script(self):
        code, output = self.install(OS="")
        self.assertEqual(code, 1)
        self.assertIn("install.sh | sh", output)

    def test_prints_the_line_for_path(self):
        self.assertIn("Set-ItemProperty HKCU:\\Environment Path", self.install()[1])

    @unittest.skipUnless(WINDOWS and "CI" in os.environ, "changes the PATH of this user")
    def test_the_line_for_path_keeps_the_variables_in_it(self):
        import winreg

        line = re.search("Set-ItemProperty .*", self.install()[1]).group()
        access = winreg.KEY_READ | winreg.KEY_WRITE
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, "Environment", access=access) as key:
            before, kind = winreg.QueryValueEx(key, "Path")
            try:
                for shell in POWERSHELLS:
                    winreg.SetValueEx(key, "Path", 0, winreg.REG_EXPAND_SZ, r"%JAVA_HOME%\bin")
                    subprocess.run(self.command(line, shell), env=self.env, check=True)
                    now = winreg.QueryValueEx(key, "Path")
                    expected = r"%JAVA_HOME%\bin;%USERPROFILE%\.own-your-code\bin"
                    self.assertEqual(now, (expected, winreg.REG_EXPAND_SZ))
            finally:
                winreg.SetValueEx(key, "Path", 0, kind, before)

    def test_says_nothing_about_path_when_it_is_there(self):
        code, output = self.install(PATH=f"{os.environ['PATH']};{self.program.parent}")
        self.assert_installed(output)
        self.assertNotIn("Set-ItemProperty", output)

    def test_without_a_terminal_it_prints_the_next_command(self):
        code, output = self.install()
        self.assertIn(r"\.own-your-code\bin\own-your-code.exe\" install --yes".replace("\\\"", '"'), output)
        self.assertNotIn("started with", output)

    def test_tries_again_when_the_connection_breaks(self):
        class BreaksOnce(QuietHandler):
            broken = False

            def do_GET(self):
                if BreaksOnce.broken:
                    super().do_GET()
                BreaksOnce.broken = True  # the first time there is no answer at all

        address = self.serve(self.release, BreaksOnce)
        self.assert_installed(self.install(OWN_YOUR_CODE_DOWNLOAD=address)[1])
        self.assertTrue(BreaksOnce.broken)

    @unittest.skipUnless(WINDOWS, "other systems move a file that is in use")
    def test_waits_for_an_antivirus(self):
        # Somebody opens the new file as soon as it is there, and keeps it for 2 seconds.
        new = self.program.with_name("own-your-code.new.exe")
        installed, locked = threading.Event(), threading.Event()

        def lock():
            while not installed.is_set() and not locked.is_set():
                try:
                    with open(new, "rb"):
                        locked.set()
                        time.sleep(2)
                except OSError:
                    time.sleep(0.001)  # not there yet, or still being written

        other = threading.Thread(target=lock)
        other.start()
        output = self.install()[1]
        installed.set()
        other.join()
        self.assertTrue(locked.is_set())
        self.assert_installed(output)

    def test_opens_the_menu_in_a_terminal(self):
        # The keyboard has to work although the script itself comes through a pipe.
        seen = run_in_terminal(["sh", "-c", f'cat "{ROOT}/install.sh" | sh'], self.env)
        self.assertIn("started with [], keyboard: true", seen)

    def test_gives_words_to_the_program(self):
        result = self.install("install", "--agent", "kiro,claude", "--yes")
        self.assertIn("started with [install --agent kiro,claude --yes]", result.stdout)

    def test_ends_with_the_code_of_the_program(self):
        self.assertEqual(self.install("fail").returncode, 7)

    def test_half_a_download_does_nothing(self):
        lines = INSTALL_SH.splitlines(keepends=True)
        halves = ["".join(lines[:count]) for count in range(len(lines))]
        halves += [INSTALL_SH.rstrip()[:-count] for count in range(1, len(lines[-1]))]
        for half in halves:
            self.assertNotIn("Downloading", self.install("status", script=half).stdout, half)
        self.assertEqual(os.listdir(self.home), [])

    def test_removes_its_temporary_folder(self):
        self.install()
        self.assertEqual(os.listdir(self.temp), [])
        self.archive.unlink()
        self.install()
        self.assertEqual(os.listdir(self.temp), [])


@unittest.skipUnless(POWERSHELLS, "PowerShell is not installed")
class InstallPs1Test(ScriptTest):
    """On Linux and macOS these tests run too, where PowerShell 7 is installed."""

    # What `irm ... | iex` does.
    RUN = f"Get-Content -Raw -LiteralPath '{ROOT / 'install.ps1'}' | Invoke-Expression"

    def setUp(self):
        super().setUp()
        self.program = self.home / ".own-your-code/bin/own-your-code.exe"
        self.archive = self.release / "own-your-code-x86_64-pc-windows-msvc.zip"
        with zipfile.ZipFile(self.archive, "w") as archive:
            archive.write(self.fake, "own-your-code.exe")
        self.write_checksum(self.archive)
        self.env = {
            **os.environ,
            "OS": "Windows_NT",  # so that the script also runs in PowerShell on Linux and macOS
            "USERPROFILE": str(self.home),
            "OWN_YOUR_CODE_DOWNLOAD": str(self.release),
            "TEMP": str(self.temp),
            "TMP": str(self.temp),
            "TMPDIR": str(self.temp),
            "HOME": str(self.folder),  # PowerShell keeps files there on Linux and macOS
            # Without a real home folder, PowerShell 5.1 would write this one into the repository.
            "PSModuleAnalysisCachePath": str(self.folder / "ModuleAnalysisCache"),
        }

    def command(self, text, shell=POWERSHELLS[0] if POWERSHELLS else ""):
        # Restricted is what a fresh Windows has: no script files, but this is not a file.
        return [shell, "-NoProfile", "-ExecutionPolicy", "Restricted", "-Command", text]

    def install(self, text=RUN, **env):
        """Return the exit code and everything on the screen, without the line breaks."""
        result = subprocess.run(
            self.command(text), env={**self.env, **env}, stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace",
        )
        return result.returncode, " ".join(result.stdout.split())

    def test_installs_the_program(self):
        code, output = self.install()
        self.assertEqual(code, 0, output)
        self.assert_installed(output)

    def test_works_in_every_powershell(self):
        for shell in POWERSHELLS:
            with self.subTest(shell):
                command = self.command(self.RUN, shell)
                result = subprocess.run(command, env=self.env, capture_output=True, text=True)
                self.assert_installed(result.stdout)

    def test_home_folder_with_a_space(self):
        home = self.home / "Jakub R"
        home.mkdir()
        self.install(USERPROFILE=str(home))
        self.assertTrue((home / ".own-your-code/bin/own-your-code.exe").exists())

    def test_replaces_a_program_that_is_running(self):
        self.program.parent.mkdir(parents=True)
        self.program.write_bytes(self.fake.read_bytes() + b"old")
        self.program.chmod(0o755)
        with subprocess.Popen([self.program, "wait"], stdin=subprocess.PIPE):
            self.assert_installed(self.install()[1])
        # It has ended now, so the next update can delete the last of it.
        self.install()
        self.assertEqual(os.listdir(self.program.parent), ["own-your-code.exe"])

    def test_wrong_checksum_keeps_the_old_program(self):
        self.put_old_program()
        self.archive.write_bytes(b"not what was released")
        code, output = self.install()
        self.assertEqual(code, 1)
        self.assertIn("checksum", output)
        self.assertEqual(self.program.read_text("utf-8"), "old")

    def test_missing_checksum_installs_nothing(self):
        (self.release / "SHA256SUMS").write_text("", "utf-8")
        code, output = self.install()
        self.assertEqual(code, 1)
        self.assertFalse(self.program.exists())

    def test_program_that_does_not_start_is_not_installed(self):
        self.put_old_program()
        with zipfile.ZipFile(self.archive, "w") as archive:
            archive.writestr("own-your-code.exe", "not a program")
        self.write_checksum(self.archive)
        self.assertEqual(self.install()[0], 1)
        self.assertEqual(self.program.read_text("utf-8"), "old")
        self.assertEqual(os.listdir(self.program.parent), ["own-your-code.exe"])

    def test_missing_download_says_what_it_can_be(self):
        self.archive.unlink()
        code, output = self.install()
        self.assertEqual(code, 1)
        self.assertIn("Is this computer online", output)

    def test_downloads_from_the_web(self):
        self.assert_installed(self.install(OWN_YOUR_CODE_DOWNLOAD=self.serve(self.release))[1])

    def test_error_404_says_that_there_is_no_release(self):
        address = self.serve(self.release) + "/nothing"
        code, output = self.install(OWN_YOUR_CODE_DOWNLOAD=address)
        self.assertEqual(code, 1)
        self.assertIn("Error 404 means that there is no release", output)

    def test_other_systems_get_the_other_script(self):
        code, output = self.install(OS="")
        self.assertEqual(code, 1)
        self.assertIn("install.sh | sh", output)

    def test_prints_the_line_for_path(self):
        self.assertIn("Set-ItemProperty HKCU:\\Environment Path", self.install()[1])

    @unittest.skipUnless(WINDOWS and "CI" in os.environ, "changes the PATH of this user")
    def test_the_line_for_path_keeps_the_variables_in_it(self):
        import winreg

        line = re.search("Set-ItemProperty .*", self.install()[1]).group()
        access = winreg.KEY_READ | winreg.KEY_WRITE
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, "Environment", access=access) as key:
            before, kind = winreg.QueryValueEx(key, "Path")
            try:
                for shell in POWERSHELLS:
                    winreg.SetValueEx(key, "Path", 0, winreg.REG_EXPAND_SZ, r"%JAVA_HOME%\bin")
                    subprocess.run(self.command(line, shell), env=self.env, check=True)
                    now = winreg.QueryValueEx(key, "Path")
                    expected = r"%JAVA_HOME%\bin;%USERPROFILE%\.own-your-code\bin"
                    self.assertEqual(now, (expected, winreg.REG_EXPAND_SZ))
            finally:
                winreg.SetValueEx(key, "Path", 0, kind, before)

    def test_says_nothing_about_path_when_it_is_there(self):
        code, output = self.install(PATH=f"{os.environ['PATH']};{self.program.parent}")
        self.assert_installed(output)
        self.assertNotIn("Set-ItemProperty", output)

    def test_without_a_terminal_it_prints_the_next_command(self):
        code, output = self.install()
        self.assertIn(r"\.own-your-code\bin\own-your-code.exe\" install --yes".replace("\\\"", '"'), output)
        self.assertNotIn("started with", output)

    def test_tries_again_when_the_connection_breaks(self):
        class BreaksOnce(QuietHandler):
            broken = False

            def do_GET(self):
                if BreaksOnce.broken:
                    super().do_GET()
                BreaksOnce.broken = True  # the first time there is no answer at all

        address = self.serve(self.release, BreaksOnce)
        self.assert_installed(self.install(OWN_YOUR_CODE_DOWNLOAD=address)[1])
        self.assertTrue(BreaksOnce.broken)

    @unittest.skipUnless(WINDOWS, "other systems move a file that is in use")
    def test_waits_for_an_antivirus(self):
        # Another program opens the new file as soon as it is there, and keeps it for 2 seconds.
        new = self.program.with_name("own-your-code.new.exe")
        lock = (
            f"while (-not (Test-Path -LiteralPath '{new}')) {{ Start-Sleep -Milliseconds 5 }}; "
            "while (-not $file) { try { $file = [IO.File]::Open("
            f"'{new}', 'Open', 'Read', 'Read') }} catch {{ Start-Sleep -Milliseconds 5 }} }}; "
            "'locked'; Start-Sleep 2; $file.Close()"
        )
        with subprocess.Popen(self.command(lock), env=self.env, stdout=subprocess.PIPE) as other:
            output = self.install()[1]
            self.assertIn(b"locked", other.communicate(timeout=30)[0])
        self.assert_installed(output)

    def test_opens_the_menu_in_a_terminal(self):
        seen = run_in_terminal(self.command(self.RUN), self.env)
        self.assertIn("started with [], keyboard: true", seen)

    def test_gives_words_to_the_program(self):
        script = f"[scriptblock]::Create((Get-Content -Raw '{ROOT / 'install.ps1'}'))"
        output = self.install(f"& ({script}) install --agent kiro,claude --yes")[1]
        self.assertIn("started with [install --agent kiro,claude --yes]", output)

    def test_fails_when_the_program_fails(self):
        script = f"[scriptblock]::Create((Get-Content -Raw '{ROOT / 'install.ps1'}'))"
        code, output = self.install(f"& ({script}) fail")
        self.assertEqual(code, 1)
        self.assertIn("own-your-code ended with code 7", output)

    def test_an_error_does_not_close_the_window(self):
        self.archive.unlink()
        # An "exit" in the script would end PowerShell here, an error does not. The lines do not come
        # from stdin, because some builds of PowerShell 5.1 print nothing after an error there.
        output = self.install(f"try {{ {self.RUN} }} catch {{ \"$_\" }}; 'still open'")[1]
        self.assertIn("Cannot download", output)
        self.assertIn("still open", output)

    def test_half_a_download_does_nothing(self):
        # From a file, because an antivirus can block a command line with a whole script in it.
        script = self.folder / "half.ps1"
        run = f"Get-Content -Raw -LiteralPath '{script}' | Invoke-Expression"
        half = INSTALL_PS1.splitlines(keepends=True)[:-1]
        script.write_text("".join(half), "utf-8")
        self.assertEqual(self.install(run), (0, ""))
        script.write_text("".join(half[: len(half) // 2]), "utf-8")
        self.assertEqual(self.install(run)[0], 1)
        self.assertFalse((self.home / ".own-your-code").exists())

    def test_is_plain_ascii(self):
        self.assertTrue(INSTALL_PS1.isascii())

    def test_removes_its_temporary_folder(self):
        self.install()
        self.archive.unlink()
        self.install()
        self.assertEqual([name for name in os.listdir(self.temp) if "own-your-code" in name], [])


@unittest.skipUnless("OWN_YOUR_CODE_DOWNLOAD" in os.environ, "needs a real release")
class RealReleaseTest(unittest.TestCase):
    """What a user does, with the programs that we release and with the script for this system."""

    def setUp(self):
        self.home = Path(tempfile.mkdtemp()).resolve()
        self.addCleanup(shutil.rmtree, self.home, ignore_errors=True)
        self.env = {**os.environ, "HOME": str(self.home), "USERPROFILE": str(self.home)}
        for name in ("CLAUDE_CONFIG_DIR", "CODEX_HOME", "COPILOT_HOME"):
            self.env.pop(name, None)

    def run_script(self, words):
        if WINDOWS:
            script = f"[scriptblock]::Create((Get-Content -Raw '{ROOT / 'install.ps1'}'))"
            command = [
                "powershell", "-NoProfile", "-ExecutionPolicy", "Restricted",
                "-Command", f"& ({script}) {words}",
            ]
        else:
            command = ["sh", "-c", f"cat '{ROOT}/install.sh' | sh -s -- {words}"]
        return self.check(command)

    def check(self, command):
        result = subprocess.run(
            command, env=self.env, stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8", errors="replace",
        )
        self.assertEqual(result.returncode, 0, result.stdout)
        print(result.stdout)
        return result.stdout

    def test_install_status_uninstall(self):
        everybody = "claude,copilot,kiro,codex,cursor,gemini,opencode"
        self.run_script(f"install --agent {everybody} --yes")
        program = self.home / ".own-your-code/bin" / ("own-your-code.exe" if WINDOWS else "own-your-code")
        status = self.check([program, "status"])
        self.assertEqual(status.count(" installed"), 7)
        self.assertNotIn("Not up to date", status)
        self.check([program, "uninstall", "--yes"])
        left = [name for name in os.listdir(self.home) if name != "AppData"]  # PowerShell makes it
        self.assertEqual(left, [])


if __name__ == "__main__":
    unittest.main()
