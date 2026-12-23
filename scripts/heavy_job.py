#!/usr/bin/env python3
"""Run a build or test command while holding this user's heavy-job lock.

Usage: heavy_job.py [--tests] COMMAND [ARG...]

Every checkout shares one lock, so builds and test suites started from several
worktrees run one after another instead of exhausting memory together. The
kernel releases the lock when this process ends, however it ends. Compilation
defaults to half the CPUs, and so do parallel test threads with --tests. Leave
--tests off for a profile that sets its own thread count: nextest prefers
NEXTEST_TEST_THREADS over the profile.

RUMDL_HEAVY_LOCK overrides the lock file. CARGO_BUILD_JOBS and
NEXTEST_TEST_THREADS override the limits.
"""

import os
import signal
import subprocess
import sys

try:
    import fcntl
except ImportError:  # Windows
    fcntl = None

HELD = "RUMDL_HEAVY_LOCK_HELD"


def lock_path():
    # A fixed directory: TMPDIR can differ between sessions of one user.
    return os.environ.get("RUMDL_HEAVY_LOCK") or f"/tmp/rumdl-heavy-{os.getuid()}.lock"


def acquire():
    """Return the locked descriptor, or None where locking is unavailable."""
    if fcntl is None or HELD in os.environ:
        return None
    path = lock_path()
    try:
        fd = os.open(path, os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW, 0o600)
    except OSError as error:
        print(f"heavy_job: running without the lock: {error}", file=sys.stderr)
        return None
    try:
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        holder = os.pread(fd, 4096, 0).decode(errors="replace").strip() or "another job"
        print(f"heavy_job: waiting for {holder}", file=sys.stderr, flush=True)
        fcntl.flock(fd, fcntl.LOCK_EX)
    os.ftruncate(fd, 0)
    os.pwrite(fd, f"pid {os.getpid()} in {os.getcwd()}\n".encode(), 0)
    return fd


def limited_environment(tests):
    env = dict(os.environ)
    limit = str(max(1, (os.cpu_count() or 2) // 2))
    env.setdefault("CARGO_BUILD_JOBS", limit)
    if tests:
        env.setdefault("NEXTEST_TEST_THREADS", limit)
        env.setdefault("RUST_TEST_THREADS", limit)
    return env


def main(arguments):
    tests = arguments[:1] == ["--tests"]
    command = arguments[1:] if tests else arguments
    if not command:
        print("usage: heavy_job.py [--tests] COMMAND [ARG...]", file=sys.stderr)
        return 2
    env = limited_environment(tests)
    # The descriptor stays open until exit. Python does not pass it to the
    # command, so a process the command leaves behind cannot keep the lock.
    if acquire() is not None:
        env[HELD] = "1"

    child = None

    def forward(signum, _frame):
        if child is None:
            sys.exit(128 + signum)
        child.send_signal(signum)

    # The terminal already delivers Ctrl-C to the command, so only outlive it.
    signal.signal(signal.SIGTERM, forward)
    try:
        child = subprocess.Popen(command, env=env)
    except OSError as error:
        print(f"heavy_job: {error}", file=sys.stderr)
        return 127
    while True:
        try:
            status = child.wait()
            return status if status >= 0 else 128 - status
        except KeyboardInterrupt:
            continue


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except KeyboardInterrupt:
        sys.exit(130)
