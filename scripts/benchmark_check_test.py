"""Controls for the paired CLI benchmark."""

import subprocess
import unittest
from unittest.mock import patch

from benchmark_check import summarize, verify


class BenchmarkTests(unittest.TestCase):
    def test_slowdown_requires_magnitude_and_consistency(self):
        slow = [(100, 110)] * 3
        fast = [(100, 90)]
        self.assertFalse(summarize(slow + fast * 2, 5)["regression"])
        self.assertFalse(summarize(slow, 12)["regression"])
        self.assertTrue(summarize(slow * 2 + fast, 5)["regression"])
        self.assertFalse(summarize(fast, 5)["regression"])

    def test_use_paired_changes(self):
        result = summarize([(1, 2), (100, 200), (1000, 3)], None)
        self.assertEqual(result["change_pct"], 100)
        self.assertFalse(result["regression"])

    @patch("benchmark_check.subprocess.run")
    def test_require_the_same_files_diagnostics_and_warm_hits(self, run):
        def probe(file=b"a.md", state=b"hit", report=b"[]", expected=None):
            stdout = (
                b"Processing file: "
                + file
                + b"\nCache "
                + state
                + b" for "
                + file
                + b"\n"
                + report
            )
            run.return_value = subprocess.CompletedProcess(
                [], int(report != b"[]"), stdout
            )
            return verify("rumdl", ".", "cache", expected)

        expected = probe()
        self.assertEqual(probe(expected=expected), expected)
        with self.assertRaisesRegex(ValueError, "cache hits"):
            probe(state=b"miss", expected=expected)
        with self.assertRaisesRegex(ValueError, "Different files"):
            probe(file=b"b.md", expected=expected)
        with self.assertRaisesRegex(ValueError, "diagnostics"):
            probe(report=b'[{"rule":"MD001"}]', expected=expected)


if __name__ == "__main__":
    unittest.main()
