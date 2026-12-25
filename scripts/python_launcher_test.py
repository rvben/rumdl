#!/usr/bin/env python3
"""Exercise python -m rumdl with a wheel-style installation and no Cargo build."""

import base64
import hashlib
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path


class PythonLauncherTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        site = self.root / "lib" / "python" / "site-packages"
        package = site / "rumdl"
        package.mkdir(parents=True)
        for name in ("__init__.py", "__main__.py"):
            shutil.copyfile(Path(__file__).parents[1] / "rumdl" / name, package / name)

        scripts = "Scripts" if os.name == "nt" else "bin"
        name = "rumdl.exe" if os.name == "nt" else "rumdl"
        self.binary = self.root / scripts / name
        self.binary.parent.mkdir()
        self.metadata = site / "rumdl-1.0.dist-info"
        self.metadata.mkdir()
        (self.metadata / "METADATA").write_text("Name: rumdl\nVersion: 1.0\n")
        (self.metadata / "RECORD").write_text(
            f"../../../{scripts}/{name},,\nrumdl/__main__.py,,\n"
        )
        self.env = {**os.environ, "PYTHONPATH": str(site), "PATH": str(self.root)}

    def install_probe(self, path):
        # A renamed interpreter lets us check the exact argv and exit status.
        if os.name == "nt":
            # Use the base interpreter and its DLLs even when running from a venv.
            shutil.copyfile(Path(sys.base_prefix) / "python.exe", path)
            self.env["PATH"] += os.pathsep + sys.base_prefix
            self.env["PYTHONHOME"] = sys.base_prefix
        else:
            path.symlink_to(sys.executable)

    def launch(self):
        return subprocess.run(
            [
                sys.executable,
                "-S",
                "-m",
                "rumdl",
                "-S",
                "-c",
                "import sys; print(sys.argv[1]); sys.exit(23)",
                "two words",
            ],
            check=False,
            cwd=self.root,
            env=self.env,
            capture_output=True,
            text=True,
            timeout=10,
        )

    def test_runs_recorded_binary_and_forwards_arguments_and_status(self):
        self.install_probe(self.binary)
        self.record_script(f"../../../{self.binary.parent.name}/{self.binary.name}", self.binary.read_bytes())
        result = self.launch()
        self.assertEqual(result.returncode, 23, result.stderr)
        self.assertEqual(result.stdout, "two words\n")

    def test_missing_binary_does_not_run_another_installation_on_path(self):
        self.install_probe(self.root / self.binary.name)
        result = self.launch()
        self.assertEqual(result.returncode, 1)
        self.assertIn("reinstall", result.stderr.lower())

    def test_recorded_script_takes_priority_over_a_leftover_target_install(self):
        self.install_probe(self.binary)
        self.record_script(f"../../../{self.binary.parent.name}/{self.binary.name}", self.binary.read_bytes())
        other = self.metadata.parent / self.binary.parent.name / self.binary.name
        other.parent.mkdir()
        other.write_bytes(b"unrelated executable")
        result = self.launch()
        self.assertEqual(result.returncode, 23, result.stderr)

    def test_missing_metadata_reports_the_installation_problem(self):
        self.metadata.rename(self.root / "unavailable")
        result = self.launch()
        self.assertEqual(result.returncode, 1)
        self.assertIn("reinstall", result.stderr.lower())
        self.assertNotIn("Traceback", result.stderr)

    def record_script(self, relative_path, contents):
        digest = hashlib.sha256(contents).digest()
        encoded = base64.urlsafe_b64encode(digest).rstrip(b"=").decode()
        (self.metadata / "RECORD").write_text(
            f"{relative_path},sha256={encoded},{len(contents)}\nrumdl/__main__.py,,\n"
        )

    def test_missing_target_rejects_an_unrelated_recorded_binary(self):
        self.install_probe(self.binary)
        self.record_script(f"../../../{self.binary.parent.name}/{self.binary.name}", b"missing script")
        result = self.launch()
        self.assertEqual(result.returncode, 1)
        self.assertIn("reinstall", result.stderr.lower())

    def test_recorded_script_without_a_checksum_is_not_verifiable(self):
        self.install_probe(self.binary)
        result = self.launch()
        self.assertEqual(result.returncode, 1)
        self.assertIn("reinstall", result.stderr.lower())

    def test_missing_script_rejects_a_leftover_with_another_digest(self):
        site = self.metadata.parent
        local = site / self.binary.parent.name / self.binary.name
        local.parent.mkdir()
        self.install_probe(local)
        self.record_script(f"../../../{local.parent.name}/{local.name}", b"missing script")
        result = self.launch()
        self.assertEqual(result.returncode, 1)
        self.assertIn("reinstall", result.stderr.lower())

    def test_target_install_uses_the_moved_script(self):
        # pip --target moves the scripts directory beside the package but
        # retains the relative path from its temporary installation.
        site = self.metadata.parent
        binary = site / self.binary.parent.name / self.binary.name
        binary.parent.mkdir()
        self.install_probe(binary)
        self.record_script(f"../../{binary.parent.name}/{binary.name}", binary.read_bytes())
        result = self.launch()
        self.assertEqual(result.returncode, 23, result.stderr)
        self.assertEqual(result.stdout, "two words\n")

    def test_target_install_when_staging_path_points_to_another_binary(self):
        site = self.metadata.parent
        local = site / self.binary.parent.name / self.binary.name
        local.parent.mkdir()
        self.install_probe(local)
        other = site.parents[1] / self.binary.parent.name / self.binary.name
        other.parent.mkdir()
        other.write_bytes(b"another binary")
        self.record_script(f"../../{local.parent.name}/{local.name}", local.read_bytes())
        result = self.launch()
        self.assertEqual(result.returncode, 23, result.stderr)
        self.assertEqual(result.stdout, "two words\n")


if __name__ == "__main__":
    unittest.main()
