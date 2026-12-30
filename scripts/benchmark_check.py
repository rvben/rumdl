"""Compare two release binaries with the lint cache disabled and warmed.

Run make benchmark-check BASELINE=/path/to/old/rumdl after building the
candidate. Select local files or repositories with CORPORA="...".
Use ARGS="--max-regression 5 --workers 4" to fail on a repeatable slowdown.
Each JSON line reports paired times and the median percentage change.
Run on an idle machine. The OS page cache is warm even when the lint cache is off.
"""

import argparse
import hashlib
import json
import os
import subprocess
import tempfile
import time
from pathlib import Path
from statistics import median


def check(binary, root, cache, verbose=False):
    command = [binary, "check", "--isolated", "--output-format", "json"]
    command.extend(["--cache-dir", cache] if cache else ["--no-cache"])
    if verbose:
        command.append("--verbose")
    start = time.perf_counter_ns()
    run = subprocess.run(
        [*command, root], capture_output=True, timeout=120, check=False
    )
    elapsed = (time.perf_counter_ns() - start) / 1e6
    if run.returncode not in (0, 1):
        raise RuntimeError(f"{binary} failed on {root}: {run.stderr[:500]!r}")
    log, output = [], run.stdout
    if verbose:
        prefix, separator, body = output.rpartition(b"\n[")
        if not separator:
            raise ValueError(f"No JSON report for {root}")
        log, output = prefix.splitlines(), b"[" + body
    data = json.loads(output)
    if not isinstance(data, list) or bool(data) != bool(run.returncode):
        raise ValueError(f"Inconsistent diagnostics and exit code for {root}")
    # File order can vary across workers. Keep duplicates and every diagnostic field.
    rows = sorted(json.dumps(d, sort_keys=True) for d in data)
    digest = hashlib.sha256("\n".join(rows).encode()).hexdigest()
    return elapsed, digest, log


def verify(binary, root, cache, expected=None):
    _, digest, log = check(binary, root, cache, verbose=True)
    files = sorted(line for line in log if line.startswith(b"Processing file: "))
    if not files:
        raise ValueError(f"No files checked in {root}")
    if expected is not None and (files, digest) != expected:
        raise ValueError(f"Different files or diagnostics for {binary} on {root}")
    if cache:
        hits = sum(line.startswith(b"Cache hit for ") for line in log)
        if hits != len(files) or any(
            line.startswith(b"Cache miss for ") for line in log
        ):
            raise ValueError(f"Only {hits}/{len(files)} cache hits on {root}")
    return files, digest


def summarize(pairs, limit):
    changes = [100 * (after / before - 1) for before, after in pairs]
    change = median(changes)
    slower = sum(delta > 0 for delta in changes)
    regression = limit is not None and change > limit and 5 * slower >= 4 * len(pairs)
    return {
        "baseline_ms": median(p[0] for p in pairs),
        "candidate_ms": median(p[1] for p in pairs),
        "change_pct": change,
        "slower": slower,
        "regression": regression,
    }


def compare(args, root, label):
    binaries = (args.baseline, args.candidate)
    files, digest = verify(args.baseline, root, None)
    failed = False
    for warm in (False, True):
        with tempfile.TemporaryDirectory() as tmp:
            caches = [Path(tmp) / str(i) if warm else None for i in range(2)]

            def sample(i, caches=caches):
                elapsed, result, _ = check(binaries[i], root, caches[i])
                if result != digest:
                    raise ValueError(f"Diagnostics changed for {binaries[i]} on {root}")
                return elapsed

            for i, binary in enumerate(binaries):
                sample(i)
                verify(binary, root, caches[i], (files, digest))
            pairs = []
            for n in range(args.pairs):
                first = n % 2
                a, b = sample(first), sample(1 - first)
                pairs.append((b, a) if first else (a, b))
            if warm:
                for i, binary in enumerate(binaries):
                    verify(binary, root, caches[i], (files, digest))
            summary = summarize(pairs, args.max_regression)
            failed |= summary["regression"]
            print(
                json.dumps(
                    dict(
                        root=label,
                        files=len(files),
                        workers=args.workers,
                        cache="warm" if warm else "off",
                        diagnostics_sha256=digest,
                        pairs_ms=pairs,
                        **summary,
                    )
                ),
                flush=True,
            )
    return failed


def workloads(directory):
    small = directory / "small"
    small.mkdir()
    for i in range(512):
        (small / f"{i}.md").write_text(
            f"# Page {i}\n\nSee [next]({(i + 1) % 512}.md).\n"
        )
    references = directory / "references.md"
    links = "".join(f"See [page {i}][ref{i}].\n\n" for i in range(1024))
    definitions = "".join(f"[ref{i}]: https://example.com/{i}\n" for i in range(1024))
    references.write_text("# References\n\n" + links + definitions)
    return [small, references, Path("docs"), Path("CHANGELOG.md")]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", required=True, type=Path)
    parser.add_argument("--candidate", default=Path("target/release/rumdl"), type=Path)
    parser.add_argument("--pairs", type=int, default=12)
    parser.add_argument("--workers", type=int, default=1)
    parser.add_argument(
        "--max-regression",
        type=float,
        help="Median slowdown in percent with at least 80%% slower pairs",
    )
    parser.add_argument("roots", nargs="*", type=Path)
    args = parser.parse_args()
    if args.pairs < 2 or args.pairs % 2 or args.workers < 1:
        parser.error("Use an even number of pairs >= 2 and a positive worker count")
    if args.max_regression is not None and not 0 <= args.max_regression < float("inf"):
        parser.error("Use a finite nonnegative percentage")
    args.baseline = args.baseline.resolve(strict=True)
    args.candidate = args.candidate.resolve(strict=True)
    os.environ.update(RAYON_NUM_THREADS=str(args.workers), NO_COLOR="1")
    failed = False
    with tempfile.TemporaryDirectory() as tmp:
        for root in args.roots or workloads(Path(tmp)):
            failed |= compare(args, root, str(root) if args.roots else root.name)
    return int(failed)


if __name__ == "__main__":
    raise SystemExit(main())
