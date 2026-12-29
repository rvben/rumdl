#!/usr/bin/env python3
"""Update the Oxc crates to their current release, within the declared MSRV.

Oxc raises its minimum Rust version often, and so do the crates it depends on.
An update that needs a newer Rust than `rust-version` in Cargo.toml is undone
and reported, so the other updates of the same refresh can still be proposed.
"""

from __future__ import annotations

import json
import re
import subprocess
import sys
from pathlib import Path

UPDATE = [
    "upd", "--apply", "--only-bump", "major,minor,patch", "--strict-bump",
    "--package", "oxc_parser,oxc_allocator,oxc_span",
    "--min-age", "0", "--lock", "--no-color", "--format", "text", "Cargo.toml",
]
METADATA = ["cargo", "metadata", "--locked", "--format-version", "1"]


def rust_version(text: str) -> tuple[int, int, int]:
    match = re.fullmatch(r"(\d+)\.(\d+)(?:\.(\d+))?(?:-.+)?", text)
    if match is None:
        raise ValueError(f"not a Rust version: {text!r}")
    return int(match[1]), int(match[2]), int(match[3] or 0)


def declared_msrv(manifest: str) -> str:
    match = re.search(r'^rust-version\s*=\s*"([^"]+)"', manifest, re.MULTILINE)
    if match is None:
        raise ValueError("Cargo.toml declares no rust-version")
    return match[1]


def needing_newer_rust(metadata: dict, msrv: str) -> set[tuple[str, str, str]]:
    """Packages whose declared Rust version is above `msrv`."""
    floor = rust_version(msrv)
    return {
        (package["name"], package["version"], package["rust_version"])
        for package in metadata["packages"]
        if package["rust_version"] and rust_version(package["rust_version"]) > floor
    }


def resolved(root: Path) -> dict:
    return json.loads(subprocess.run(METADATA, cwd=root, stdout=subprocess.PIPE, check=True).stdout)


def update(root: Path) -> set[tuple[str, str, str]]:
    """Apply the update, or undo it and return the packages that rule it out."""
    files = [root / "Cargo.toml", root / "Cargo.lock"]
    saved = [path.read_bytes() for path in files]
    msrv = declared_msrv(files[0].read_text(encoding="utf-8"))
    # A package that was already too new is for `make msrv-check` to report.
    before = needing_newer_rust(resolved(root), msrv)

    subprocess.run(UPDATE, cwd=root, check=True)
    too_new = needing_newer_rust(resolved(root), msrv) - before
    if too_new:
        for path, content in zip(files, saved):
            path.write_bytes(content)
        print(f"Held back the Oxc update: it needs a newer Rust than the declared MSRV {msrv}.")
        for name, version, needs in sorted(too_new):
            print(f"  {name} {version} requires Rust {needs}")
    return too_new


if __name__ == "__main__":
    sys.stdout.reconfigure(line_buffering=True)
    update(Path.cwd())
