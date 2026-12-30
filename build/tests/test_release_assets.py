"""A release has every platform's files, named for its version, and nothing else."""
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[2] / ".github" / "scripts" / "release-assets.sh"
FILES = [
    "origami-1.2.3-android-arm64.apk", "origami-1.2.3-macos-universal.zip", "origami-cli-1.2.3-macos-universal.tar.gz",
    *(f"{kind}-1.2.3-{platform}" for kind in ("origami", "origami-cli")
      for platform in ("linux-x86_64.tar.gz", "linux-arm64.tar.gz", "windows-x86_64.zip", "windows-arm64.zip")),
    "origami-1.2.3-windows-x86_64-setup.exe", "origami-1.2.3-windows-arm64-setup.exe",
]


class ReleaseAssets(unittest.TestCase):
    def check(self, files, version="1.2.3"):
        with tempfile.TemporaryDirectory() as t:
            for name in files:
                (Path(t) / name).write_text(name)
            done = subprocess.run([str(SCRIPT), version, t], capture_output=True, text=True)
            sums = Path(t) / "SHA256SUMS"
            return done.returncode, sorted(line.split()[1] for line in sums.read_text().splitlines()) if sums.exists() else None

    def test_all_the_files_are_summed_and_the_thin_mac_packages_are_not(self):
        self.assertEqual(self.check([*FILES, "origami-1.2.3-macos-arm64.zip"]), (0, sorted(FILES)))

    def test_any_missing_file_fails(self):
        for name in FILES:
            self.assertNotEqual(self.check([f for f in FILES if f != name])[0], 0, name)

    def test_another_version_or_an_extra_file_fails(self):
        self.assertNotEqual(self.check(FILES, "1.2.4")[0], 0)
        self.assertNotEqual(self.check([*FILES, "origami-1.2.3-5-gabc-linux-x86_64.tar.gz"])[0], 0)


if __name__ == "__main__":
    unittest.main()
