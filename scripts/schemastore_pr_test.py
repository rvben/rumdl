"""Exercise two releases sharing an open SchemaStore pull request."""

import json
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from schemastore_pr import describe_changes, flavors, select_source, sync_pr


def schema(**flavor):
    return {"definitions": {"MarkdownFlavor": {"type": "string", **flavor}}}


class SchemaStorePrTest(unittest.TestCase):
    def test_flavors_are_read_from_the_shipped_schema(self):
        path = Path(__file__).resolve().parent.parent / "rumdl.schema.json"
        shipped = json.loads(path.read_text(encoding="utf-8"))
        names = flavors({"definitions": shipped["$defs"]})
        self.assertLessEqual({"standard", "mkdocs", "gh-aw"}, set(names))

    def test_moving_the_flavors_into_any_of_is_not_a_flavor_change(self):
        plain = schema(enum=["standard", "gfm"])
        nested = schema(anyOf=[{"enum": ["gfm", "standard"]}, {"pattern": "^x$"}])
        self.assertEqual(describe_changes(plain, nested), "- Synced with upstream rumdl schema")

        added = schema(anyOf=[{"enum": ["gfm", "standard", "hugo"]}, {"pattern": "^x$"}])
        self.assertEqual(describe_changes(plain, added), "- Updated MarkdownFlavor values: `gfm, hugo, standard`")

    def test_a_schema_without_flavor_names_is_an_error(self):
        with self.assertRaises(ValueError):
            flavors(schema(anyOf=[{"pattern": "^x$"}]))

    def test_release_uses_the_tagged_schema_even_when_main_is_ahead(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "rumdl.schema.json").write_bytes(b"unreleased")
            def fetch(args, *, stdout, check):
                self.assertTrue(check)
                self.assertIn("ref=v1.2.3", args)
                stdout.write(b"released")

            with patch("subprocess.check_output", return_value="v1.2.3\n"), patch("subprocess.run", side_effect=fetch):
                select_source(False, root)
            self.assertEqual((root / "schemastore-source.json").read_bytes(), b"released")
            self.assertEqual((root / "schemastore-tag.txt").read_text(), "v1.2.3")

            with patch("subprocess.check_output") as lookup:
                select_source(True, root)
            lookup.assert_not_called()
            self.assertEqual((root / "schemastore-source.json").read_bytes(), b"unreleased")

    def test_two_releases_refresh_one_pull_request(self):
        requests = {}

        def lookup(args, *, text):
            self.assertTrue(text)
            self.assertEqual(args, [
                "gh", "api", "--method", "GET", "repos/SchemaStore/schemastore/pulls",
                "-f", "state=open", "-f", "base=master", "-f", "head=rvben:rumdl-schema-update",
                "--jq", ".[0].number // empty",
            ])
            return "42\n" if requests else ""

        def write(args, *, check):
            self.assertTrue(check)
            self.assertEqual(args[:2], ["gh", "pr"])
            self.assertEqual(args[args.index("--repo") + 1], "SchemaStore/schemastore")
            if args[2] == "create":
                self.assertFalse(requests)
                self.assertEqual(args[3:7], ["--base", "master", "--head", "rvben:rumdl-schema-update"])
            else:
                self.assertEqual(args[2:4], ["edit", "42"])
                self.assertIn(42, requests)
            requests[42] = (args[args.index("--title") + 1], Path(args[args.index("--body-file") + 1]).read_text())

        with patch("subprocess.check_output", side_effect=lookup), patch("subprocess.run", side_effect=write):
            for version in ("1.2.3", "1.2.4"):
                sync_pr(f"v{version}", "rumdl-schema-update", f"- Changes for {version}")
                title, body = requests[42]
                self.assertEqual(title, f"feat(rumdl): update schema to v{version}")
                for expected in (f"- Changes for {version}", f"/blob/v{version}/", f"/releases/tag/v{version}"):
                    self.assertIn(expected, body)
            self.assertNotIn("1.2.3", body)

    def test_lookup_failure_does_not_create_a_pr(self):
        with patch("subprocess.check_output", side_effect=subprocess.CalledProcessError(1, "gh")), \
                patch("subprocess.run") as write, self.assertRaises(subprocess.CalledProcessError):
            sync_pr("v1.2.3", "rumdl-schema-update", "- Changes")
        write.assert_not_called()


if __name__ == "__main__":
    unittest.main()
