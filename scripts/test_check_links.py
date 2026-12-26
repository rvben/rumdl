"""Exercise the link checks with Git revisions and a local HTTP server."""

from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
from threading import Thread
from time import sleep
import unittest


ROOT = Path(__file__).resolve().parents[1]


class LycheeLookupTest(unittest.TestCase):
    def test_only_link_checks_resolve_lychee_and_share_the_lookup(self):
        with tempfile.TemporaryDirectory() as directory:
            mise = Path(directory) / "mise"
            mise.write_text('#!/bin/sh\necho "$*" >> lookups\necho /tools/lychee\n')
            mise.chmod(0o755)
            lookups = Path(directory) / "lookups"
            lookups.touch()

            def recipes(*targets):
                return subprocess.run(
                    ["make", "-n", "-f", str(ROOT / "Makefile"), *targets],
                    cwd=directory,
                    env={"PATH": directory + os.pathsep + os.environ["PATH"]},
                    check=True,
                    capture_output=True,
                    text=True,
                    timeout=10,
                ).stdout

            self.assertIn("scripts/check-versions.py", recipes("check-versions"))
            self.assertEqual(lookups.read_text(), "")
            override = recipes("check-links", "LYCHEE=lychee --timeout 1")
            self.assertIn("scripts/check_links.py push lychee --timeout 1", override)
            self.assertEqual(lookups.read_text(), "")
            commands = recipes("check-links", "check-links-external")
            self.assertIn("scripts/check_links.py push /tools/lychee", commands)
            self.assertIn("scripts/check_links.py external /tools/lychee", commands)
            self.assertEqual(lookups.read_text().splitlines(), ["which lychee"])


class LinkCheckTest(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.repo = Path(temporary.name)
        for name in ("docs", "scripts", "assets"):
            (self.repo / name).mkdir()
        for name in (".lychee.toml", "Makefile", "scripts/check_links.py"):
            shutil.copyfile(ROOT / name, self.repo / name)

        self.requests = []
        requests = self.requests

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                requests.append(self.path)
                if self.path.endswith("/slow"):
                    sleep(3)
                self.send_response(int(self.path.split("/")[1]))
                self.end_headers()

            def log_message(self, *_):
                pass

        server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.addCleanup(server.server_close)
        Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.shutdown)
        self.url = f"http://127.0.0.1:{server.server_port}"

        self.git("init", "-q", "--template=")
        self.git("config", "user.email", "test@example.com")
        self.git("config", "user.name", "Test")
        self.git("config", "commit.gpgsign", "false")
        (self.repo / "docs/index.md").write_text("# Welcome\n", encoding="utf-8")
        (self.repo / "assets/target.txt").write_text("target\n", encoding="utf-8")
        self.write_readme("[Welcome](https://rumdl.dev/#welcome)\n[File](assets/target.txt)\n", 404)
        self.before = self.commit()

    def git(self, *args):
        return subprocess.check_output(["git", *args], cwd=self.repo, text=True).strip()

    def commit(self):
        self.git("add", "--", ".lychee.toml", "Makefile", "README.md", "docs/index.md", "scripts/check_links.py", "assets/target.txt")
        self.git("commit", "-qm", "Test snapshot")
        return self.git("rev-parse", "HEAD")

    def write_readme(self, local="", *codes):
        links = "".join(f"\n[External {code}]({self.url}/{code})\n" for code in codes)
        (self.repo / "README.md").write_text(f"# Readme\n\n{local}{links}", encoding="utf-8")

    def check_links(self, target="check-links", *make_args, **refs):
        env = os.environ.copy()
        for name in ("PRE_COMMIT_FROM_REF", "PRE_COMMIT_TO_REF", "PRE_COMMIT_REMOTE_NAME"):
            env.pop(name, None)
        env.update(refs)
        return subprocess.run(
            ["make", target, *make_args],
            cwd=self.repo,
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            check=False,
        )

    def test_unchanged_external_link_is_never_requested(self):
        result = self.check_links()
        self.assertEqual(result.returncode, 0, result.stdout)
        self.assertIn("No new external links", result.stdout)
        self.assertEqual(self.requests, [])

    def test_new_tag_uses_remote_default_branch_as_the_baseline(self):
        self.git("update-ref", "refs/remotes/origin/main", self.before)
        self.git("symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main")
        result = self.check_links(PRE_COMMIT_TO_REF=self.before, PRE_COMMIT_REMOTE_NAME="origin")
        self.assertEqual(result.returncode, 0, result.stdout)
        self.assertIn("No new external links", result.stdout)
        self.assertEqual(self.requests, [])

    def test_new_external_links_report_transient_statuses_and_fail_on_404(self):
        self.write_readme("", 404, 200, 408, 429, 503)
        result = self.check_links()
        self.assertEqual(result.returncode, 0, result.stdout)
        self.assertCountEqual(self.requests, ["/200", "/408", "/429", "/503"])
        for code in (408, 429, 503):
            self.assertIn(f"Inconclusive: {self.url}/{code} (HTTP {code})", result.stdout)

        self.write_readme(f"[New missing page]({self.url}/404/new)\n", 404)
        result = self.check_links()
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn("404 Not Found", result.stdout)
        self.assertEqual(self.requests.count("/404"), 0)

    def test_network_timeout_is_inconclusive_alongside_a_broken_link(self):
        slow = f"[Slow page]({self.url}/200/slow)\n"
        self.write_readme(slow, 404)
        result = self.check_links("check-links", "LYCHEE=lychee --timeout 1")
        self.assertEqual(result.returncode, 0, result.stdout)
        self.assertIn(f"Inconclusive: {self.url}/200/slow (Timeout)", result.stdout)

        self.write_readme(slow + f"[New missing page]({self.url}/404/new)\n", 404)
        result = self.check_links("check-links", "LYCHEE=lychee --timeout 1")
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn(f"Inconclusive: {self.url}/200/slow (Timeout)", result.stdout)
        self.assertIn("404 Not Found", result.stdout)

    def test_timeout_is_inconclusive_in_every_report_format(self):
        timeout = {"url": "https://example.com/slow", "status": {"text": "Timeout"}}
        missing = {
            "url": "https://example.com/missing",
            "status": {"text": "Rejected status code: 404 Not Found", "code": 404},
        }
        details = {
            "status": {"text": "Timeout", "details": "Request timed out"},
            "span": {"line": 1, "column": 1},
            "duration": {"secs": 1, "nanos": 277297750},
        }
        lychee = self.repo / "lychee"
        lychee.write_text('#!/bin/sh\ncat "$REPORT"\nexit 2\n', encoding="utf-8")
        lychee.chmod(0o755)
        saved = self.repo / "report.json"

        def scan(errors, **report):
            counts = {"successful": 0, "errors": errors, "timeouts": 1}
            saved.write_text(json.dumps({**counts, **report}), encoding="utf-8")
            return self.check_links("check-links-external", f"LYCHEE={lychee}", REPORT=str(saved))

        def in_error_map(*errors):
            return {"error_map": {"README.md": [timeout, *errors]}}

        def in_timeout_map(*errors):
            return {
                "error_map": {"README.md": list(errors)} if errors else {},
                "timeout_map": {"README.md": [{**timeout, **details}]},
            }

        for version, layout in (("0.23", in_error_map), ("0.24", in_timeout_map)):
            with self.subTest(lychee=version):
                result = scan(0, **layout())
                self.assertEqual(result.returncode, 0, result.stdout)
                self.assertIn("Inconclusive: https://example.com/slow (Timeout)", result.stdout)
                self.assertIn("0 reachable, 1 inconclusive, 0 failed", result.stdout)

                result = scan(1, **layout(missing))
                self.assertNotEqual(result.returncode, 0, result.stdout)
                self.assertIn("0 reachable, 1 inconclusive, 1 failed", result.stdout)

        with self.subTest("a timeout without a listed link"):
            result = scan(0, error_map={})
            self.assertNotEqual(result.returncode, 0, result.stdout)

    def test_site_link_checks_fragment_offline(self):
        self.write_readme("[Missing heading](https://rumdl.dev/#missing)\n", 404)
        result = self.check_links()
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn("#missing", result.stdout)
        self.assertEqual(self.requests, [])

    def test_local_file_is_checked_against_the_pushed_commit(self):
        (self.repo / "assets/target.txt").unlink()
        after = self.commit()
        self.git("switch", "--detach", self.before)
        self.assertTrue((self.repo / "assets/target.txt").is_file())
        result = self.check_links(PRE_COMMIT_FROM_REF=self.before, PRE_COMMIT_TO_REF=after)
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn("target.txt", result.stdout)
        self.assertEqual(self.requests, [])

    def test_scheduled_scan_checks_existing_external_links(self):
        result = self.check_links("check-links-external")
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn("404 Not Found", result.stdout)
        self.assertEqual(self.requests, ["/404"])


if __name__ == "__main__":
    unittest.main()
