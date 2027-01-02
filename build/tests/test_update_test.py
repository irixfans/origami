"""build/update-test.sh fails when the new package cannot run a machine the old one made."""
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "update-test.sh"
# A stand-in command that keeps each machine's state in its folder.
CLI = r"""#!/bin/sh
case $1 in
    create) mkdir "$2" ;;
    run) LOSE; echo running > "$4/state" ;;
    stop) rm "$3/state" ;;
    drive) touch "$4/disk" ;;
    ps) for s in "$(dirname "$0")"/../../machines/*/state; do
            [ ! -e "$s" ] || printf '%s\n' "$(dirname "$s")"
        done | jq -R '{state: "running", dir: .}' | jq -s . ;;
esac
"""


class UpdateTest(unittest.TestCase):
    def update(self, lose=":", old=":"):
        with tempfile.TemporaryDirectory() as t:
            packages = []
            for name, body in (("old", CLI.replace("LOSE", old)), ("new", CLI.replace("LOSE", lose))):
                exe = Path(t, name, "origami-1", "bin", "origami")
                exe.parent.mkdir(parents=True)
                exe.write_text(body)
                exe.chmod(0o755)
                packages.append(f"{t}/{name}.tar.gz")
                subprocess.run(["tar", "-czf", packages[-1], "-C", f"{t}/{name}", "origami-1"], check=True)
            env = {**os.environ, "RUNNER_TEMP": t, "ORIGAMI_UP_SECONDS": "0"}
            return subprocess.run([SCRIPT, *packages], env=env, capture_output=True, text=True)

    def test_every_machine_must_run_after_the_update(self):
        good = self.update()
        self.assertEqual(good.returncode, 0, good.stderr)
        self.assertIn("update test passed", good.stdout)
        # One that refuses to start, and one that starts and is gone a moment later.
        self.assertIn("o2 did not start", self.update('case $4 in */o2) exit 1 ;; esac').stderr)
        self.assertIn("indy is not running", self.update('case $4 in */indy) exit 0 ;; esac').stderr)
        # Only with the added disk.
        self.assertIn("o2 did not start", self.update('case $4 in */o2) [ ! -e "$4/disk" ] || exit 1 ;; esac').stderr)

    def test_a_broken_last_release_does_not_block_its_fix(self):
        broken = 'case $4 in */o2) exit 1 ;; esac'
        fixed = self.update(old=broken)
        self.assertEqual(fixed.returncode, 0, fixed.stderr)
        self.assertIn("::warning::", fixed.stdout)
        self.assertNotEqual(self.update(broken, old=broken).returncode, 0)


if __name__ == "__main__":
    unittest.main()
