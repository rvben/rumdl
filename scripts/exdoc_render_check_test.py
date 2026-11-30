"""Exercise the shell wrapper without downloading runtimes or Hex packages."""

from pathlib import Path
import selectors
import shutil
import subprocess
import tempfile
import unittest


WRAPPER = Path(__file__).with_name("exdoc_render_check.sh").resolve()
ARGS = ["--mode", "exdoc", "one fixture.md"]


class RenderWrapperTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.bin = self.root / "bin"
        self.bin.mkdir()
        for name in ("dirname", "mkdir", "mktemp", "rm"):
            (self.bin / name).symlink_to(shutil.which(name))
        self.env = {
            "PATH": str(self.bin),
            "TMPDIR": temp.name,
            "RUMDL": "/example/rumdl",
            "EXDOC_ELIXIR": "test-elixir",
            "EXDOC_ERLANG": "test-erlang",
            "MISE_INSTALLS_DIR": str(self.root / "installed"),
        }
        self.tool("elixir", """
printf '%s\\n' "${MIX_HOME:-shared}" "${HEX_HOME:-shared}" "${MIX_INSTALL_DIR:-shared}" "$@"
if [ -n "${WAIT_FOR_INPUT:-}" ]; then
    mkdir -p "$MIX_HOME" "$HEX_HOME" "$MIX_INSTALL_DIR"
    echo ready >&2
    read -r release
    test -x "$ACTIVE_RUNTIME/bin/elixir" && test -d "$ACTIVE_ERLANG" || exit 53
    test -d "$MIX_HOME" && test -d "$HEX_HOME" && test -d "$MIX_INSTALL_DIR" || exit 54
fi
exit "${RENDER_STATUS:-0}"
""")

    def tool(self, name, body):
        path = self.bin / name
        path.write_text("#!/bin/sh\nset -eu\n" + body)
        path.chmod(0o755)

    def install_mise(self):
        self.tool("mise", """
case "$1" in
    where) test -d "$MISE_INSTALLS_DIR/$2" ;;
    uninstall) rm -rf "$MISE_INSTALLS_DIR/$2" ;;
    exec)
        ACTIVE_RUNTIME="$MISE_INSTALLS_DIR/$2"
        ACTIVE_ERLANG="$MISE_INSTALLS_DIR/$3"
        export ACTIVE_RUNTIME ACTIVE_ERLANG
        mkdir -p "$ACTIVE_RUNTIME/bin" "$ACTIVE_ERLANG"
        # Both renderers depend on the same installed executable until they exit.
        if [ ! -x "$ACTIVE_RUNTIME/bin/elixir" ]; then
            ln -s "$(command -v elixir)" "$ACTIVE_RUNTIME/bin/elixir"
        fi
        shift 4
        exec "$@" ;;
    *) exit 99 ;;
esac
""")
        (self.bin / "ln").symlink_to(shutil.which("ln"))

    def start_render(self, status):
        proc = subprocess.Popen(["/bin/sh", WRAPPER, *ARGS, "--cleanup"],
                                env={**self.env, "WAIT_FOR_INPUT": "1", "RENDER_STATUS": str(status)},
                                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                text=True)
        self.addCleanup(self.stop_render, proc)
        with selectors.DefaultSelector() as selector:
            selector.register(proc.stderr, selectors.EVENT_READ)
            self.assertTrue(selector.select(10), "renderer did not reach the overlap barrier")
        self.assertEqual(proc.stderr.readline(), "ready\n")
        return proc

    @staticmethod
    def stop_render(proc):
        if proc.poll() is None:
            proc.kill()
        proc.communicate()

    def finish_render(self, proc, status):
        stdout, stderr = proc.communicate("continue\n", timeout=10)
        self.assertEqual(proc.returncode, status, stderr)
        mix, hex_home, packages, *args = stdout.splitlines()
        self.assertEqual(args, ["scripts/exdoc_render_check.exs", "--rumdl", self.env["RUMDL"], *ARGS])
        paths = [Path(mix), Path(hex_home), Path(packages)]
        self.assertEqual(len(set(paths)), 3)
        scratch = paths[0].parent
        self.assertEqual(scratch.parent, self.root)
        self.assertTrue(all(path.parent == scratch for path in paths))
        self.assertFalse(scratch.exists(), "finished render left its Mix/Hex state behind")
        return scratch

    def test_overlapping_cleanup_keeps_the_runtime_for_both_renderers(self):
        self.install_mise()
        first = self.start_render(0)
        second = self.start_render(1)
        first_scratch = self.finish_render(first, 0)
        second_scratch = self.finish_render(second, 1)
        self.assertNotEqual(first_scratch, second_scratch)
        self.assertTrue((self.root / "installed/elixir@test-elixir/bin/elixir").is_file())
        self.assertTrue((self.root / "installed/erlang@test-erlang").is_dir())

    def test_shared_caches_and_system_elixir(self):
        for cleanup in (False, True):
            with self.subTest(cleanup=cleanup):
                options = ["--cleanup"] if cleanup else []
                run = subprocess.run(["/bin/sh", WRAPPER, *options, *ARGS], env=self.env,
                                     capture_output=True, text=True, timeout=10)
                self.assertEqual(run.returncode, 0, run.stderr)
                mix, hex_home, packages, *args = run.stdout.splitlines()
                self.assertEqual(args, ["scripts/exdoc_render_check.exs", "--rumdl", self.env["RUMDL"], *ARGS])
                if cleanup:
                    self.assertTrue(all(Path(path).parent.parent == self.root for path in (mix, hex_home, packages)))
                    self.assertFalse(Path(mix).parent.exists())
                else:
                    self.assertEqual([mix, hex_home, packages], ["shared"] * 3)


if __name__ == "__main__":
    unittest.main()
