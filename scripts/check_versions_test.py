"""Verify release version tracking in examples and the fuzz lockfile."""

import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
import unittest

ROOT = Path(__file__).resolve().parents[1]
OTHER = '[[package]]\nname = "other"\nversion = "1.2.3"\n\n'
RUMDL = '[[package]]\nname = "rumdl"\nversion = "1.2.3"\n'


class ExampleVersionsTest(unittest.TestCase):
    def test_examples_follow_the_next_release(self):
        current = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
        rules = tomllib.loads((ROOT / "vership.toml").read_text())["version_files"]
        # Find examples independently of vership.toml so a missing rule fails too.
        examples = [
            ROOT / "README.md",
            *sorted((ROOT / "docs").rglob("*.md")),
            ROOT / ".github/ISSUE_TEMPLATE/bug_report.yml",
            ROOT / "scripts/generate-downloads-table.sh",
        ]
        pins = re.compile(
            r'(uses: rvben/rumdl@v\d+\n +with:\n(?: +\S.*\n)*? +version: "'
            r"|repo: https://github.com/rvben/rumdl-pre-commit\n +rev: v"
            r"|ghcr.io/rvben/rumdl:|mise use rumdl@"
            r'|"name": "rumdl",\n +"version": "'
            r'|placeholder: "|Example: \$0 v)'
            r"\d+\.\d+\.\d+"
        )
        hook = re.compile(r"repo: https://github.com/rvben/rumdl-pre-commit\n(.*)")
        for path in examples:
            relative = path.relative_to(ROOT)
            before = path.read_text()
            after = before
            for rule in rules:
                if "search" in rule and path in ROOT.glob(rule["glob"]):
                    search = rule["search"].replace("{prev}", current)
                    replacement = rule["replace"].replace("{version}", "9.8.7")
                    after = after.replace(search, replacement)
            # Compare the whole example so unrelated versions and floating tags stay put.
            expected = pins.sub(r"\g<1>9.8.7", before)
            with self.subTest(path=relative):
                for revision in hook.findall(after):
                    self.assertIn("rev: v9.8.7", revision)
                self.assertEqual(after.splitlines(), expected.splitlines())


class VersionFilesTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        (self.root / "scripts").mkdir()
        (self.root / "fuzz").mkdir()
        self.lock = self.root / "fuzz/Cargo.lock"
        shutil.copyfile(ROOT / "scripts/check-versions.py", self.root / "scripts/check-versions.py")
        (self.root / "Cargo.toml").write_text('[package]\nname = "rumdl"\nversion = "1.2.4"\n')
        rules = tomllib.loads((ROOT / "vership.toml").read_text())["version_files"]
        (self.rule,) = (r for r in rules if r["glob"] == "fuzz/Cargo.lock")
        # Exercise the actual multiline search without requiring copies of the docs.
        keys = ("glob", "search", "replace")
        config = "[[version_files]]\n" + "".join(f"{key} = {json.dumps(self.rule[key])}\n" for key in keys)
        (self.root / "vership.toml").write_text(config)

    def check(self):
        return subprocess.run(
            [sys.executable, "scripts/check-versions.py"],
            cwd=self.root,
            capture_output=True,
            text=True,
            timeout=10,
        )

    def test_only_the_rumdl_package_tracks_the_release(self):
        self.lock.write_text(OTHER + RUMDL)
        stale = self.check()
        self.assertEqual(stale.returncode, 1, stale)
        self.assertIn("fuzz/Cargo.lock", stale.stderr)
        self.assertIn("found version 1.2.3, expected 1.2.4", stale.stderr)
        search = self.rule["search"].replace("{prev}", "1.2.3")
        replacement = self.rule["replace"].replace("{version}", "1.2.4")
        self.lock.write_text(self.lock.read_text().replace(search, replacement))
        self.assertEqual(self.lock.read_text(), OTHER + RUMDL.replace("1.2.3", "1.2.4"))
        current = self.check()
        self.assertEqual(current.returncode, 0, current)

    def test_missing_package(self):
        self.lock.write_text(OTHER)
        result = self.check()
        self.assertEqual(result.returncode, 1, result)
        self.assertIn("fuzz/Cargo.lock", result.stderr)
        self.assertIn("pattern not found", result.stderr)

    def test_missing_file(self):
        result = self.check()
        self.assertEqual(result.returncode, 1, result)
        self.assertIn("fuzz/Cargo.lock", result.stderr)
        self.assertIn("no matching files", result.stderr)


if __name__ == "__main__":
    unittest.main()
