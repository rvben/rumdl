"""Command-line interface for rumdl."""

from __future__ import annotations

import base64
import csv
import hashlib
import io
import os
import subprocess
import sys
from importlib.metadata import PackageNotFoundError, distribution
from pathlib import Path


def matches_record(path: Path, checksum: str) -> bool:
    """Disambiguate a moved script from a different installation."""
    if not checksum.startswith("sha256="):
        return False
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    encoded = base64.urlsafe_b64encode(digest.digest()).rstrip(b"=").decode()
    return checksum == f"sha256={encoded}"


def find_native_binary() -> Path:
    """Use the script recorded by this installation, even outside an active venv."""
    name = "rumdl.exe" if sys.platform == "win32" else "rumdl"
    missing = "The rumdl binary is missing or does not match the wheel metadata. Please reinstall rumdl."
    try:
        installed = distribution("rumdl")
    except PackageNotFoundError as error:
        raise FileNotFoundError(missing) from error

    # pip --target moves scripts beside the package. Read RECORD directly
    # because Distribution.files can omit the missing staging path.
    scripts = "Scripts" if sys.platform == "win32" else "bin"
    local = installed.locate_file(Path(scripts) / name)
    record = installed.read_text("RECORD")
    if not record:
        raise FileNotFoundError(missing)
    for row in csv.reader(io.StringIO(record)):
        if len(row) != 3 or Path(row[0]).parts[-2:] != (scripts, name):
            continue
        # A stale staging path can point to another installation even if
        # the moved script is missing. Verify both against this wheel.
        for binary in dict.fromkeys((local, installed.locate_file(row[0]))):
            try:
                if binary.is_file() and matches_record(binary, row[1]):
                    return binary
            except OSError:
                continue

    raise FileNotFoundError(missing)


def main() -> int:
    try:
        binary = find_native_binary()
        args = [binary, *sys.argv[1:]]
        if sys.platform == "win32":
            return subprocess.run(args, check=False).returncode
        os.execv(binary, args)
    except OSError as error:
        print(f"Error: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
