"""Create or refresh the SchemaStore PR after pushing the validated schema."""

import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

REPO = "SchemaStore/schemastore"
OWNER = "rvben"


def select_source(dry_run, directory):
    source = directory / "schemastore-source.json"
    if dry_run:
        shutil.copyfile(directory / "rumdl.schema.json", source)
        return

    # A workflow_run checkout can be ahead of the release that triggered it.
    tag = subprocess.check_output(
        ["gh", "release", "view", "--repo", "rvben/rumdl", "--json", "tagName", "--jq", ".tagName"],
        text=True,
    ).strip()
    with source.open("wb") as output:
        subprocess.run(
            ["gh", "api", "--method", "GET", "repos/rvben/rumdl/contents/rumdl.schema.json",
             "-f", f"ref={tag}", "-H", "Accept: application/vnd.github.raw+json"],
            stdout=output, check=True,
        )
    (directory / "schemastore-tag.txt").write_text(tag, encoding="utf-8")


def flavors(schema):
    """Every flavor name in a SchemaStore-format schema, wherever the definition lists them."""
    definition = schema["definitions"]["MarkdownFlavor"]
    names = {name for part in [definition, *definition.get("anyOf", [])] for name in part.get("enum", [])}
    if not names:
        raise ValueError("MarkdownFlavor lists no flavor names")
    return sorted(names)


def describe_changes(old, new):
    names = flavors(new)
    if flavors(old) == names:
        return "- Synced with upstream rumdl schema"
    return f"- Updated MarkdownFlavor values: `{', '.join(names)}`"


def sync_pr(tag, branch, changes):
    head = f"{OWNER}:{branch}"
    # The REST pulls endpoint accepts an owner-qualified head and an exact base.
    number = subprocess.check_output(
        ["gh", "api", "--method", "GET", f"repos/{REPO}/pulls", "-f", "state=open",
         "-f", "base=master", "-f", f"head={head}", "--jq", ".[0].number // empty"],
        text=True,
    ).strip()

    title = f"feat(rumdl): update schema to {tag}"
    release = f"https://github.com/rvben/rumdl/releases/tag/{tag}"
    source = f"https://github.com/rvben/rumdl/blob/{tag}/rumdl.schema.json"
    body = (
        f"Updates the rumdl JSON schema to {tag}.\n\n"
        f"## Changes\n\n{changes}\n\n"
        "## Validation\n\nPassed `node cli.js check --schema-name=rumdl.json`.\n\n"
        f"[Source schema]({source}) · [Release notes]({release})\n"
    )
    with tempfile.TemporaryDirectory() as directory:
        path = Path(directory) / "body.md"
        path.write_text(body, encoding="utf-8")
        action = ["edit", number] if number else ["create", "--base", "master", "--head", head]
        subprocess.run(["gh", "pr", *action, "--repo", REPO, "--title", title, "--body-file", str(path)], check=True)


if __name__ == "__main__":
    if sys.argv[1:] == ["source"]:
        select_source(os.environ.get("DRY_RUN") == "true", Path.cwd())
    elif sys.argv[1:2] == ["changes"]:
        print(describe_changes(*(json.loads(Path(path).read_text(encoding="utf-8")) for path in sys.argv[2:])))
    else:
        sync_pr(*sys.argv[1:])
