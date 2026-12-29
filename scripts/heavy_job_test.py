#!/usr/bin/env python3
"""Tests for the wrapper that runs one heavy local job at a time."""

import os
from pathlib import Path
import re
import signal
import subprocess
import sys
import tempfile
import time
import unittest

ROOT = Path(__file__).resolve().parent.parent
WRAPPER = ROOT / "scripts" / "heavy_job.py"
MANAGED = (
    "RUMDL_HEAVY_LOCK_HELD",
    "CARGO_BUILD_JOBS",
    "NEXTEST_TEST_THREADS",
    "RUST_TEST_THREADS",
)


@unittest.skipIf(os.name == "nt", "the lock needs fcntl")
class HeavyJob(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.dir = Path(directory.name)
        self.env = {k: v for k, v in os.environ.items() if k not in MANAGED}
        self.env["RUMDL_HEAVY_LOCK"] = str(self.dir / "lock")
        # A held job runs while this file exists. Removing the directory removes
        # it too, so no job can outlive the test.
        self.running = self.dir / "running"
        self.running.touch()
        self.until_released = f"while [ -e '{self.running}' ]; do sleep 0.02; done"

    def start(self, *arguments, **env):
        process = subprocess.Popen(
            [sys.executable, str(WRAPPER), *arguments],
            env={**self.env, **env},
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        self.addCleanup(self.stop, process)
        return process

    def release(self):
        self.running.unlink(missing_ok=True)

    def stop(self, process):
        # Jobs that outlive a killed wrapper hold its pipes open; let them end.
        self.release()
        if process.poll() is None:
            process.kill()
        process.communicate()

    def run_job(self, *arguments, **env):
        process = self.start(*arguments, **env)
        out, err = process.communicate(timeout=30)
        return process.returncode, out, err

    def wait_for(self, path):
        deadline = time.monotonic() + 30
        while not path.exists():
            self.assertLess(time.monotonic(), deadline, f"{path} never appeared")
            time.sleep(0.01)

    def hold(self):
        """Start a job that runs until it is released."""
        started = self.dir / "started"
        process = self.start("sh", "-c", f"touch '{started}'; {self.until_released}")
        self.wait_for(started)
        return process

    def test_second_job_starts_only_after_the_first_ends(self):
        first = self.hold()
        ran = self.dir / "ran"
        second = self.start("touch", str(ran))
        # The message is printed once the lock is known to be taken.
        self.assertIn(f"waiting for pid {first.pid} in ", second.stderr.readline())
        time.sleep(0.3)
        self.assertFalse(ran.exists())
        self.release()
        self.assertEqual(second.wait(timeout=30), 0)
        self.assertTrue(ran.exists())

    def test_killed_holder_releases_the_lock(self):
        first = self.hold()
        first.kill()
        first.wait()
        self.assertEqual(self.run_job("true"), (0, "", ""))
        self.release()

    def test_process_left_behind_does_not_keep_the_lock(self):
        script = f"({self.until_released}) >/dev/null 2>&1 &"
        self.assertEqual(self.run_job("sh", "-c", script)[0], 0)
        self.assertEqual(self.run_job("true"), (0, "", ""))
        self.release()

    def test_nested_job_does_not_wait_for_its_parent(self):
        self.assertEqual(
            self.run_job(sys.executable, str(WRAPPER), "echo", "inner"), (0, "inner\n", "")
        )

    def test_reports_the_command_status(self):
        self.assertEqual(self.run_job("sh", "-c", "exit 7")[0], 7)
        self.assertEqual(self.run_job("sh", "-c", "kill -TERM $$")[0], 143)
        self.assertEqual(self.run_job("rumdl-no-such-command")[0], 127)
        self.assertEqual(self.run_job()[0], 2)

    def test_termination_reaches_the_command(self):
        started = self.dir / "started"
        process = self.start("sh", "-c", f"touch '{started}'; exec sleep 60")
        self.wait_for(started)
        process.send_signal(signal.SIGTERM)
        self.assertEqual(process.wait(timeout=30), 143)

    def test_runs_unlocked_when_the_lock_cannot_be_opened(self):
        code, out, err = self.run_job(
            "echo", "ran", RUMDL_HEAVY_LOCK=str(self.dir / "missing" / "lock")
        )
        self.assertEqual((code, out), (0, "ran\n"))
        self.assertIn("without the lock", err)

    def test_limits_are_defaults(self):
        show = ("sh", "-c", 'echo "$CARGO_BUILD_JOBS,$NEXTEST_TEST_THREADS"')
        half = max(1, (os.cpu_count() or 2) // 2)
        self.assertEqual(self.run_job(*show)[1], f"{half},\n")
        self.assertEqual(self.run_job("--tests", *show)[1], f"{half},{half}\n")
        chosen = {"CARGO_BUILD_JOBS": "3", "NEXTEST_TEST_THREADS": "5"}
        self.assertEqual(self.run_job("--tests", *show, **chosen)[1], "3,5\n")


@unittest.skipIf(os.name == "nt", "make targets run in a POSIX shell")
class MakeTargets(unittest.TestCase):
    def recipe(self, target, **env):
        base = {k: v for k, v in os.environ.items() if k not in ("CI", "MAKEFLAGS", "MAKELEVEL")}
        return subprocess.run(
            ["make", "-n", target],
            cwd=ROOT,
            env={**base, **env},
            check=True,
            capture_output=True,
            text=True,
        ).stdout

    def test_local_suites_take_the_lock_and_ci_does_not(self):
        for target in ("test", "test-quick", "test-prek", "test-push", "test-ci"):
            with self.subTest(target):
                self.assertIn("heavy_job.py --tests ", self.recipe(target))
                self.assertNotIn("heavy_job.py", self.recipe(target, CI="true"))

    def test_performance_targets_manage_their_own_thread_count(self):
        for target in ("test-performance", "test-complexity"):
            with self.subTest(target):
                recipe = self.recipe(target)
                self.assertIn("heavy_job.py cargo", recipe)
                self.assertNotIn("--tests", recipe)

    def test_complexity_bounds_workers_and_respects_overrides(self):
        with tempfile.TemporaryDirectory() as tmp:
            cargo = Path(tmp) / "cargo"
            cargo.write_text('#!/bin/sh\necho "workers=${NEXTEST_TEST_THREADS-unset}"\n')
            cargo.chmod(0o755)
            env = {k: v for k, v in os.environ.items() if k not in (*MANAGED, "CI", "MAKEFLAGS", "MAKELEVEL")}
            env.update(PATH=f"{tmp}:{env['PATH']}", RUMDL_HEAVY_LOCK=str(Path(tmp) / "lock"))
            for target, override, expected in (
                ("test-performance", {}, "unset"),
                ("test-complexity", {}, "2"),
                ("test-complexity", {"NEXTEST_TEST_THREADS": "1"}, "1"),
            ):
                with self.subTest(target=target, override=override):
                    result = subprocess.run(
                        ["make", target], cwd=ROOT, env={**env, **override},
                        capture_output=True, text=True, check=True, timeout=10,
                    )
                    self.assertIn(f"workers={expected}", result.stdout.splitlines())

    def test_concurrent_complexity_cases_use_the_measurement_clock(self):
        # The non-Unix fallback inside MeasurementClock is the only elapsed timer.
        source = (ROOT / "tests/perf/rule_complexity_regression_test.rs").read_text()
        fallback = r"#\[cfg\(not\(unix\)\)\]\s*\{\s*Self\(Instant::now\(\)\)\s*\}"
        for line in re.sub(fallback, "", source).splitlines():
            self.assertNotRegex(line, r"\bInstant\s*::\s*now\b")

    def test_push_archive_is_private_to_each_run(self):
        recipe = self.recipe("test-push")
        self.assertIn("mktemp -d", recipe)
        archives = re.findall(r"--archive-file (\S+)", recipe)
        self.assertEqual(len(archives), 2)
        self.assertEqual(set(archives), {'"$dir/tests.tar.zst"'})


if __name__ == "__main__":
    unittest.main()
