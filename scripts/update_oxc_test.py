#!/usr/bin/env python3
"""Regression tests for scripts/update_oxc.py.

Hermetic: `upd` and `cargo` are replaced, so nothing is fetched. Run with:

    python3 scripts/update_oxc_test.py
"""

import contextlib
import io
import json
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import update_oxc

MANIFEST = '[package]\nrust-version = "1.98.0"\n\n[dependencies]\noxc_parser = "0.164.0"\n'
OLD = ("oxc_parser", "0.164.0", "1.98.0")


class UpdateOxcTest(unittest.TestCase):
    def run_update(self, before, after):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "Cargo.toml").write_text(MANIFEST)
            (root / "Cargo.lock").write_text("lock 0.164.0")
            graph = before

            def run(args, *, cwd, check, stdout=None):
                nonlocal graph
                self.assertTrue(check)
                self.assertEqual(cwd, root)
                if args == update_oxc.UPDATE:
                    graph = after
                    (root / "Cargo.toml").write_text(MANIFEST.replace("0.164.0", "0.165.1"))
                    (root / "Cargo.lock").write_text("lock 0.165.1")
                    return None
                self.assertEqual(args, update_oxc.METADATA)
                packages = [dict(zip(("name", "version", "rust_version"), package)) for package in graph]
                return subprocess.CompletedProcess(args, 0, json.dumps({"packages": packages}).encode())

            output = io.StringIO()
            with patch("subprocess.run", side_effect=run), contextlib.redirect_stdout(output):
                update_oxc.update(root)
            return (root / "Cargo.toml").read_text(), (root / "Cargo.lock").read_text(), output.getvalue()

    def assert_held(self, after, *reasons):
        manifest, lock, output = self.run_update([OLD], after)
        self.assertEqual((manifest, lock), (MANIFEST, "lock 0.164.0"))
        self.assertIn("declared MSRV 1.98.0", output)
        for reason in reasons:
            self.assertIn(reason, output)

    def assert_applied(self, before, after):
        manifest, lock, output = self.run_update(before, after)
        self.assertIn('oxc_parser = "0.165.1"', manifest)
        self.assertEqual(lock, "lock 0.165.1")
        self.assertEqual(output, "")

    def test_oxc_above_the_msrv_is_undone(self):
        self.assert_held([("oxc_parser", "0.165.1", "1.99.0")], "oxc_parser 0.165.1 requires Rust 1.99.0")

    def test_a_new_transitive_dependency_above_the_msrv_is_undone(self):
        self.assert_held(
            [("oxc_parser", "0.165.1", "1.98.0"), ("smallvec", "2.0.0", "1.100")],
            "smallvec 2.0.0 requires Rust 1.100",
        )

    def test_an_update_within_the_msrv_is_kept(self):
        # 1.98 and 1.98.0 are the same version, and 1.9 is older than 1.98.
        self.assert_applied(
            [OLD],
            [("oxc_parser", "0.165.1", "1.98"), ("older", "1.0.0", "1.9"), ("undeclared", "1.0.0", None)],
        )

    def test_a_package_that_was_already_too_new_does_not_hold_oxc_back(self):
        other = ("tokio", "1.55.0", "1.99.0")
        self.assert_applied([OLD, other], [("oxc_parser", "0.165.1", "1.98.0"), other])

    def test_a_manifest_without_an_msrv_is_an_error(self):
        with self.assertRaises(ValueError):
            update_oxc.declared_msrv('[package]\nname = "x"\n')


if __name__ == "__main__":
    unittest.main()
