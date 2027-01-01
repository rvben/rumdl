#!/usr/bin/env python3
"""Bring fuzz/Cargo.lock in line with rumdl's own dependencies.

The fuzz workspace has its own lockfile and reaches rumdl's dependencies
through its path dependency on rumdl. Where an update needs a release the
fuzz lockfile lacks, Cargo locks the newest one, however recently it was
published. The main lockfile has a release of the same crate that did pass
the cooldown, so the fuzz lockfile takes that one instead.
"""

from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path
from typing import NamedTuple

RESOLVE = ["cargo", "update", "--quiet", "--workspace", "--manifest-path", "fuzz/Cargo.toml"]


class Release(NamedTuple):
    name: str
    version: str

    @property
    def line(self) -> tuple[str, str]:
        """The crate and the part of its version that Cargo locks one release of."""
        return self.name, re.match(r"(?:0\.){0,2}\d+", self.version)[0]


ENTRY = re.compile(r'\[\[package\]\]\nname = "(?P<name>[^"]+)"\nversion = "(?P<version>[^"]+)"\n(?:.+\n)*')


def entries(lock: str) -> dict[Release, str]:
    return {Release(entry["name"], entry["version"]): entry[0] for entry in ENTRY.finditer(lock)}


def with_edges(entry: str, lock: dict[Release, str]) -> str:
    """`entry` with the version of every dependency spelled out.

    Cargo leaves it out where `lock` has one release of a crate, which another
    lockfile need not.
    """
    versions = {release.name: release.version for release in lock}
    return re.sub(r'^ "([^" ]+)",$', lambda edge: f' "{edge[1]} {versions[edge[1]]}",', entry, flags=re.MULTILINE)


def update(root: Path) -> dict[Release, Release]:
    """Resolve the fuzz lockfile; return the releases replaced and by what."""
    path = root / "fuzz" / "Cargo.lock"
    main = entries((root / "Cargo.lock").read_text(encoding="utf-8"))
    known = main.keys() | entries(path.read_text(encoding="utf-8")).keys()

    subprocess.run(RESOLVE, cwd=root, check=True)
    lock = path.read_text(encoding="utf-8")
    in_main = {release.line: release for release in main}
    replaced = {
        release: in_main[release.line] for release in entries(lock).keys() - known if release.line in in_main
    }
    if replaced:
        for release, held in replaced.items():
            lock = lock.replace(entries(lock)[release], with_edges(main[held], main))
            lock = lock.replace(f'"{release.name} {release.version}"', f'"{held.name} {held.version}"')
        path.write_text(lock, encoding="utf-8")
        # Cargo drops what only the replaced releases needed.
        subprocess.run(RESOLVE, cwd=root, check=True)
        for release, held in sorted(replaced.items()):
            print(f"Held {release.name} at {held.version} in fuzz/Cargo.lock, as in Cargo.lock (Cargo chose {release.version}).")

    unknown = entries(path.read_text(encoding="utf-8")).keys() - known
    if unknown:
        names = ", ".join(f"{release.name} {release.version}" for release in sorted(unknown))
        sys.exit(f"fuzz/Cargo.lock took releases that did not pass the cooldown: {names}")
    return replaced


if __name__ == "__main__":
    sys.stdout.reconfigure(line_buffering=True)
    update(Path.cwd())
