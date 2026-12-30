"""The macOS signing helpers refuse a package with a missing part and a key that stays behind."""
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

SIGN = Path(__file__).resolve().parents[1] / "sign"
VERSION = "Origami 1.0.0\nQEMU (sgi-origami 11)\nIris 189b6c6\nInstigator 0.7.1\n"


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

    def run_script(self, name, *args):
        env = {"PATH": f"{self.dir / 'bin'}:{os.environ['PATH']}", "RUNNER_TEMP": str(self.dir)}
        return subprocess.run([SIGN / name, *args], env=env, capture_output=True, text=True)

    def start(self, app, cli):
        tree = self.dir / "tree"
        for exe, out in (("Origami.app/Contents/MacOS/origami", app), ("origami-cli-1/bin/origami", cli)):
            script(tree / exe, f"cat <<'E'\n{out}E\n")
        for name, top in (("origami-1-macos-universal.zip", "Origami.app"),
                          ("origami-cli-1-macos-universal.tar.gz", "origami-cli-1")):
            subprocess.run(["tar", "-czf", self.dir / name, "-C", tree, top], check=True)
        return self.run_script("macos-start.sh", self.dir)

    def test_both_programs_must_find_every_part(self):
        self.assertEqual(self.start(VERSION, VERSION).returncode, 0)
        missing = self.start(VERSION, VERSION.replace("Instigator 0.7.1", "Instigator not found"))
        self.assertNotEqual(missing.returncode, 0)
        self.assertIn("no Instigator", missing.stderr)
        self.assertNotEqual(self.start(VERSION.replace("Iris 189b6c6\n", ""), VERSION).returncode, 0)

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
