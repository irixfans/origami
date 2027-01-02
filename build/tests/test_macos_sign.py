"""The macOS signing helpers refuse a package with a missing part and a key that stays behind."""
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

SIGN = Path(__file__).resolve().parents[1] / "sign"
VERSION = "Origami 1.0.0\nQEMU (sgi-origami 11)\nIris 189b6c6\nInstigator 0.7.1\n"


UP = """echo '{"ok":true,"step":"start-returns"}'
echo '{"ok":true,"state":"Running","step":"emulator-up-by-event"}'
"""
# A stand-in QEMU: a process whose command line has the app's directory and QEMU's name.
# The sleeps outlive the script, so they must not hold the test's pipes open.
QEMU = """sh -c 'sleep 30; :' "$(dirname "$0")/qemu-system-mips64" >/dev/null 2>&1 &
sleep 30 2>/dev/null
"""


def script(path, body):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("#!/bin/sh\n" + body)
    path.chmod(0o755)


class MacosSign(unittest.TestCase):
    def setUp(self):
        t = tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        self.dir = Path(t.name)
        script(self.dir / "bin/codesign", "exit 0\n")
        # The stand-in zip is a tar file.
        script(self.dir / "bin/ditto", 'exec tar -xf "$3" -C "$4"\n')

    def run_script(self, name, *args, **extra):
        env = {"PATH": f"{self.dir / 'bin'}:{os.environ['PATH']}", "RUNNER_TEMP": str(self.dir), **extra}
        return subprocess.run([SIGN / name, *args], env=env, capture_output=True, text=True)

    def start(self, app, cli, selftest=UP + QEMU, create="exit 0", indy="running"):
        tree = self.dir / "tree"
        for exe, out in (("Origami.app/Contents/MacOS/origami", app), ("origami-cli-1/bin/origami", cli)):
            script(tree / exe, f"[ \"$1\" != create ] || {{ {create}; exit; }}\n"
                   f"[ \"$1\" != ps ] || {{ echo '[{{\"state\":\"{indy}\",\"dir\":\"/m/indy\"}}]'; exit; }}\ncat <<'E'\n{out}E\n")
        script(tree / "Origami.app/Contents/MacOS/OrigamiApp", selftest)
        for name, top in (("origami-1-macos-universal.zip", "Origami.app"),
                          ("origami-cli-1-macos-universal.tar.gz", "origami-cli-1")):
            subprocess.run(["tar", "-czf", self.dir / name, "-C", tree, top], check=True)
        return self.run_script("macos-start.sh", self.dir, ORIGAMI_START_SECONDS="3", ORIGAMI_UP_SECONDS="0")

    def test_both_programs_must_find_every_part(self):
        self.assertEqual(self.start(VERSION, VERSION).returncode, 0)
        missing = self.start(VERSION, VERSION.replace("Instigator 0.7.1", "Instigator not found"))
        self.assertNotEqual(missing.returncode, 0)
        self.assertIn("no Instigator", missing.stderr)
        self.assertNotEqual(self.start(VERSION.replace("Iris 189b6c6\n", ""), VERSION).returncode, 0)

    def test_the_app_must_start_a_machine(self):
        # A later step that fails, such as a pixel comparison, does not count.
        picture = """echo '{"ok":false,"step":"qemu-pixel-compare"}'\n"""
        self.assertEqual(self.start(VERSION, VERSION, UP + picture + QEMU).returncode, 0)
        missing = """echo '{"error":"packaged QEMU missing","ok":false,"step":"start-returns"}'\n"""
        for selftest in (missing, UP.replace('true,"state"', 'false,"state"') + QEMU, UP, "sleep 30 2>/dev/null\n"):
            result = self.start(VERSION, VERSION, selftest)
            self.assertNotEqual(result.returncode, 0, selftest)
            self.assertIn("did not start a machine", result.stderr)

    def test_an_indy_must_keep_running(self):
        result = self.start(VERSION, VERSION, indy="stopped")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("did not keep an Indy running", result.stderr)

    def test_a_failed_download_is_retried_and_named(self):
        script(self.dir / "bin/sleep", "exec /bin/sleep 0\n")
        tries = self.dir / "tries"
        result = self.start(VERSION, VERSION, create=f"echo . >> '{tries}'; false")
        self.assertIn("PROM download", result.stderr)
        self.assertEqual(len(tries.read_text().split()), 3)

    def test_cleanup_fails_when_the_keychain_stays(self):
        keychain, key = self.dir / "origami-signing.keychain-db", self.dir / "AuthKey_X.p8"
        script(self.dir / "bin/security", 'rm -f "$2"\n')
        self.assertEqual(self.run_script("macos-cleanup.sh").returncode, 0)
        keychain.touch()
        key.touch()
        self.assertEqual(self.run_script("macos-cleanup.sh").returncode, 0)
        self.assertFalse(keychain.exists() or key.exists())
        script(self.dir / "bin/security", "exit 1\n")
        keychain.touch()
        self.assertNotEqual(self.run_script("macos-cleanup.sh").returncode, 0)


if __name__ == "__main__":
    unittest.main()
