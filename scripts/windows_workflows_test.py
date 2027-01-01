"""Check CI test partitions, tool installs, Windows bootstrap and Windows npm packaging."""

import json
import re
import subprocess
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

    def check_partitions(self, name, key, target, flags):
        root = Path(__file__).resolve().parents[1]
        jobs = yaml.safe_load((root / ".github/workflows/ci.yml").read_text(encoding="utf-8"))["jobs"]
        job = jobs[name]
        self.assertIn(name, jobs["all-checks-passed"]["needs"])
        self.assertFalse(job.get("continue-on-error", False))
        self.assertIn("strategy", job)
        self.assertIs(job["strategy"]["fail-fast"], False)
        shards = job["strategy"]["matrix"]["shard"]
        self.assertEqual(shards, list(range(1, len(shards) + 1)))
        self.assertGreater(len(shards), 1)
        cache = next(s for s in job["steps"] if s.get("uses", "").startswith("Swatinem/rust-cache@"))
        self.assertEqual(cache["with"]["shared-key"], key)
        self.assertEqual(cache["with"]["save-if"], "${{ matrix.shard == 1 }}")
        step = next(s for s in job["steps"] if s.get("run") == f"make {target}")
        self.assertEqual(step["env"]["CI_PARTITION"], "count:${{ matrix.shard }}/${{ strategy.job-total }}")
        for shard in shards:
            part = f"count:{shard}/{len(shards)}"
            result = subprocess.run(
                ["make", "-n", target, f"CI_PARTITION={part}"],
                cwd=root, check=True, capture_output=True, text=True,
            )
            self.assertIn(f"cargo nextest run --profile ci{flags} --partition {part}", result.stdout)

    def test_windows_cache_has_one_writer_and_no_test_symbols(self):
        path = Path(__file__).resolve().parents[1] / ".github/workflows/ci.yml"
        jobs = yaml.safe_load(path.read_text(encoding="utf-8"))["jobs"]
        for name in ("test-windows", "code-block-tools-windows"):
            job = jobs[name]
            self.assertEqual(job["env"]["CARGO_PROFILE_TEST_DEBUG"], "0")
            cache = next(s for s in job["steps"] if s.get("uses", "").startswith("Swatinem/rust-cache@"))
            self.assertEqual(cache["with"]["shared-key"], "ci-windows")
            if name == "code-block-tools-windows":
                self.assertEqual(cache["with"]["save-if"], "false")

    def test_windows_partitions(self):
        self.check_partitions("test-windows", "ci-windows", "test-ci-no-fail-fast", " --no-fail-fast")

    def test_linux_partitions(self):
        self.check_partitions("test", "ci", "test-ci", "")
        job = steps("ci.yml", "test")
        start = next(i for i, step in enumerate(job) if step.get("run") == "make test-ci")
        checks = job[start + 1:]
        self.assertCountEqual([step["run"] for step in checks], [
            "RUMDL=target/debug/rumdl python3 -m unittest discover -s examples/custom-rules",
            "make check-test-selection", "make test-doc", "make check-rule-docs",
            "make check-code-block-tools", "make check-schema", "make docs-check",
        ])
        for step in checks:
            self.assertIn(step.get("if"), ["matrix.shard == 1", "matrix.shard == 2"])
        lint = next(s for s in steps("ci.yml", "lint") if s.get("uses", "").startswith("Swatinem/rust-cache@"))
        self.assertEqual(lint["with"]["save-if"], "false")

    def test_only_linux_release_targets_bootstrap_cargo_zigbuild(self):
        installers = [
            step for step in steps("release.yml", "build")
            if step.get("with", {}).get("tool") == "cargo-binstall"
        ]
        self.assertEqual([step.get("if") for step in installers], ["runner.os == 'Linux'"])


class CargoToolInstalls(unittest.TestCase):
    def test_cargo_tools_are_requested_with_cargo_binstall(self):
        """mise finds cargo-binstall only when the same install requests it."""
        root = Path(__file__).resolve().parents[1]
        requests = {}
        for path in [root / "Makefile", *sorted((root / ".github/workflows").glob("*.yml"))]:
            for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
                tools = set(re.findall(r"\bcargo:([a-z][\w-]*)", line.split("#")[0]))
                if tools:
                    requests[f"{path.relative_to(root)}:{number}"] = tools
        self.assertIn({"cargo-binstall", "lychee"}, requests.values())
        self.assertEqual([where for where, tools in requests.items() if "cargo-binstall" not in tools], [])

    def test_link_check_installs_prebuilt_cargo_binstall(self):
        job = steps("links.yml", "external-links")
        setup = next(i for i, step in enumerate(job) if step.get("run") == "make setup-link-check")
        self.assertIn("cargo-binstall", [step.get("with", {}).get("tool") for step in job[:setup]])


class WindowsNpmPackage(unittest.TestCase):
    def test_windows_package_is_installable_on_both_launcher_architectures(self):
        npm = Path(__file__).resolve().parents[1] / "npm"
        launcher = json.loads((npm / "rumdl/package.json").read_text(encoding="utf-8"))
        binary = json.loads((npm / "cli-win32-x64/package.json").read_text(encoding="utf-8"))
        # npm filters optional dependencies before the launcher can select
        # the x64 binary for emulation on Windows 11 on Arm.
        self.assertEqual(launcher["optionalDependencies"][binary["name"]], binary["version"])
        self.assertEqual(binary["os"], ["win32"])
        self.assertCountEqual(binary["cpu"], ["x64", "arm64"])


if __name__ == "__main__":
    unittest.main()
