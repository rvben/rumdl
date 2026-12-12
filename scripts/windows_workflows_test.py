"""Check the Windows bootstrap on runners without an unzip executable."""

import unittest
from pathlib import Path

import yaml


def steps(workflow, job):
    path = Path(__file__).resolve().parents[1] / ".github/workflows" / workflow
    return yaml.safe_load(path.read_text(encoding="utf-8"))["jobs"][job]["steps"]


class WindowsBootstrap(unittest.TestCase):
    def test_windows_uses_prebuilt_nextest_before_tests(self):
        job = steps("ci.yml", "test-windows")
        tests = next(i for i, step in enumerate(job) if step.get("run") == "make test-ci-no-fail-fast")
        for step in job[:tests]:
            self.assertNotEqual(step.get("with", {}).get("tool"), "cargo-binstall")
            self.assertNotIn("cargo:cargo-binstall", step.get("run", ""))
        self.assertTrue(any(
            step.get("uses", "").startswith("taiki-e/install-action@")
            and step.get("with", {}).get("tool", "").startswith("cargo-nextest@")
            and "if" not in step
            for step in job[:tests]
        ), "Windows needs the nextest tarball before the test suite")

    def test_only_linux_release_targets_bootstrap_cargo_zigbuild(self):
        installers = [
            step for step in steps("release.yml", "build")
            if step.get("with", {}).get("tool") == "cargo-binstall"
        ]
        self.assertEqual([step.get("if") for step in installers], ["runner.os == 'Linux'"])


if __name__ == "__main__":
    unittest.main()
