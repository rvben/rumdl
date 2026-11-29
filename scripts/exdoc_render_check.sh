#!/bin/sh
# Build rumdl and show how ExDoc renders the ExDoc fixtures before and after
# `rumdl fmt` (issue #1023). Wraps scripts/exdoc_render_check.exs.
#
# Usage:
#
#     scripts/exdoc_render_check.sh [--cleanup] [exs options] [FIXTURE.md ...]
#
# With no fixture arguments, every tests/fixtures/exdoc/*.md is checked. Options
# are passed through to the Elixir script (--mode, --enable, --all-rules, --html).
#
# --cleanup undoes what the run installed, for a one-off check:
#
#   - The elixir and erlang versions that `mise exec` had to install are removed
#     afterwards. A version that was already installed is never touched.
#   - Mix.install's package cache, Mix's home and Hex's home live in a temporary
#     directory that is deleted at the end, so ~/.mix, ~/.hex and Mix's cache
#     directory are left as they were. Hex and the ExDoc dependencies are
#     downloaded again on every --cleanup run.
#
# Environment:
#
#     RUMDL          rumdl binary to use. When set, `cargo build` is skipped.
#     EXDOC_ELIXIR   mise elixir version (default: 1.20.5-otp-29)
#     EXDOC_ERLANG   mise erlang version (default: 29)
#
# Elixir and Erlang come from `mise exec` when mise is installed, so nothing is
# added to the project's tool set. Without mise, `elixir` must already be on PATH.
#
# Exit status: 0 when every fixture renders identically before and after
# formatting in every mode, 1 when any differs (expected in default mode, where
# MD001 rewrites ExDoc headings), 2 on a tooling error.
set -eu

cd "$(dirname "$0")/.."

elixir_version="${EXDOC_ELIXIR:-1.20.5-otp-29}"
erlang_version="${EXDOC_ERLANG:-29}"

# Pull --cleanup out of the arguments, keeping the order of the rest.
cleanup=no
count=$#
while [ "$count" -gt 0 ]; do
    arg=$1
    shift
    count=$((count - 1))
    if [ "$arg" = --cleanup ]; then
        cleanup=yes
    else
        set -- "$@" "$arg"
    fi
done

if [ -z "${RUMDL:-}" ]; then
    cargo build --quiet
    RUMDL="$PWD/target/debug/rumdl"
fi

# Add the default fixtures unless the caller named at least one Markdown file.
has_fixture=no
for arg in "$@"; do
    case "$arg" in
        *.md) has_fixture=yes ;;
    esac
done
if [ "$has_fixture" = no ]; then
    set -- "$@" tests/fixtures/exdoc/*.md
fi

have_mise=no
if command -v mise >/dev/null 2>&1; then
    have_mise=yes
fi

if [ "$have_mise" = no ] && ! command -v elixir >/dev/null 2>&1; then
    echo "exdoc_render_check: neither mise nor elixir found on PATH" >&2
    exit 2
fi

run_exs() {
    if [ "$have_mise" = yes ]; then
        mise exec "elixir@$elixir_version" "erlang@$erlang_version" -- \
            elixir scripts/exdoc_render_check.exs --rumdl "$RUMDL" "$@"
    else
        elixir scripts/exdoc_render_check.exs --rumdl "$RUMDL" "$@"
    fi
}

if [ "$cleanup" = no ]; then
    run_exs "$@"
    exit $?
fi

# --cleanup: remember what was already installed, run in a scratch directory,
# then remove only what this run added.
installed_elixir=yes
installed_erlang=yes
if [ "$have_mise" = yes ]; then
    mise where "elixir@$elixir_version" >/dev/null 2>&1 || installed_elixir=no
    mise where "erlang@$erlang_version" >/dev/null 2>&1 || installed_erlang=no
fi

scratch=$(mktemp -d "${TMPDIR:-/tmp}/exdoc-render-check.XXXXXX")

remove_what_this_run_added() {
    rm -rf "$scratch"
    if [ "$have_mise" = yes ]; then
        if [ "$installed_elixir" = no ]; then
            mise uninstall "elixir@$elixir_version" || true
        fi
        if [ "$installed_erlang" = no ]; then
            mise uninstall "erlang@$erlang_version" || true
        fi
    fi
}
trap remove_what_this_run_added EXIT
trap 'exit 130' INT TERM

MIX_INSTALL_DIR="$scratch/mix-install"
MIX_HOME="$scratch/mix"
HEX_HOME="$scratch/hex"
export MIX_INSTALL_DIR MIX_HOME HEX_HOME

status=0
run_exs "$@" || status=$?
exit "$status"
