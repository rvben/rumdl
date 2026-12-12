"""Check the Windows bootstrap on runners without an unzip executable."""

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

    def test_every_windows_partition_runs_and_gates_ci(self):
        root = Path(__file__).resolve().parents[1]
        jobs = yaml.safe_load((root / ".github/workflows/ci.yml").read_text(encoding="utf-8"))["jobs"]
        job = jobs["test-windows"]
        self.assertIn("test-windows", jobs["all-checks-passed"]["needs"])
        self.assertFalse(job.get("continue-on-error", False))
        self.assertIn("strategy", job)
        self.assertIs(job["strategy"]["fail-fast"], False)
        shards = job["strategy"]["matrix"]["shard"]
        self.assertEqual(shards, list(range(1, len(shards) + 1)))
        self.assertGreater(len(shards), 1)
        cache = next(s for s in job["steps"] if s.get("uses", "").startswith("Swatinem/rust-cache@"))
        self.assertEqual(cache["with"]["shared-key"], "ci-windows")
        self.assertEqual(cache["with"]["save-if"], "${{ matrix.shard == 1 }}")
        step = next(s for s in job["steps"] if s.get("run") == "make test-ci-no-fail-fast")
        self.assertEqual(step["env"]["CI_PARTITION"], "count:${{ matrix.shard }}/${{ strategy.job-total }}")
        for shard in shards:
            part = f"count:{shard}/{len(shards)}"
            result = subprocess.run(
                ["make", "-n", "test-ci-no-fail-fast", f"CI_PARTITION={part}"],
                cwd=root, check=True, capture_output=True, text=True,
            )
            self.assertIn(f"cargo nextest run --profile ci --no-fail-fast --partition {part}", result.stdout)

    def test_only_linux_release_targets_bootstrap_cargo_zigbuild(self):
        installers = [
            step for step in steps("release.yml", "build")
            if step.get("with", {}).get("tool") == "cargo-binstall"
        ]
        self.assertEqual([step.get("if") for step in installers], ["runner.os == 'Linux'"])


if __name__ == "__main__":
    unittest.main()
