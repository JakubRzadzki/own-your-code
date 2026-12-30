"""Runs own-your-code check on small files. Run: cargo build && python -m unittest tests.test_samples

tests/samples/risky has a folder for each label, and every file in it must get exactly that label.
Nothing in tests/samples/harmless may be reported. Did own-your-code miss a line, or report a
harmless one? Add a file with that line first, then change the patterns in src/risk.rs.
"""

import os
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PROGRAM = ROOT / "target/debug" / ("own-your-code.exe" if os.name == "nt" else "own-your-code")


class SamplesTest(unittest.TestCase):
    def setUp(self):
        # Everything below a folder called "tests" is ignored, so the samples have to move.
        self.samples = Path(tempfile.mkdtemp()).resolve() / "samples"
        self.addCleanup(shutil.rmtree, self.samples.parent, ignore_errors=True)
        shutil.copytree(ROOT / "tests/samples", self.samples)

    def places(self, folder):
        """What is reported in each file of a folder, as {"job.py": [("1", "calculates money")]}."""
        files = [path.relative_to(folder).as_posix() for path in folder.rglob("*") if path.is_file()]
        self.assertTrue(files, "no samples")
        result = subprocess.run(
            [PROGRAM, "check", *files], cwd=folder, capture_output=True, encoding="utf-8"
        )
        self.assertEqual((result.returncode, result.stderr), (0, ""))
        places = {file: [] for file in sorted(files)}
        for file, line, label in re.findall(r"^(\S+):(\d+)  (.+)$", result.stdout, re.MULTILINE):
            places[file].append((line, label))
        return places

    def test_risky_samples_get_the_label_of_their_folder(self):
        for folder in sorted((self.samples / "risky").iterdir()):
            for file, places in self.places(folder).items():
                with self.subTest(f"{folder.name}/{file}"):
                    folders = [label.replace(",", "").replace(" ", "-") for _, label in places]
                    self.assertEqual(folders, [folder.name])

    def test_harmless_samples_stay_quiet(self):
        for file, places in self.places(self.samples / "harmless").items():
            with self.subTest(file):
                self.assertEqual(places, [])


if __name__ == "__main__":
    unittest.main()
