"""The release page names the one file to download, and only files the release has."""
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[2] / ".github" / "scripts" / "release-page.sh"
FILES = (
    "windows-x86_64-setup.exe", "windows-arm64-setup.exe", "macos-universal.zip",
    "linux-x86_64.tar.gz", "linux-arm64.tar.gz", "android-arm64.apk",
)


class ReleasePage(unittest.TestCase):
    def page(self, files, version="0.12.0"):
        with tempfile.TemporaryDirectory() as t:
            for name in files:
                (Path(t) / f"origami-{version}-{name}").touch()
            changelog = Path(t) / "CHANGELOG.md"
            changelog.write_text("## 0.12.0\n\nFixes:\n- One thing.\n")
            return subprocess.run([str(SCRIPT), version, t, str(changelog)], capture_output=True, text=True)

    def test_every_file_is_named_above_the_changelog(self):
        done = self.page(FILES)
        self.assertEqual(done.returncode, 0, done.stderr)
        downloads, news = done.stdout.split("## What's new")
        for name in FILES:
            self.assertIn(f"`origami-0.12.0-{name}`", downloads)
        self.assertIn("- One thing.", news)

    def test_a_missing_file_is_not_named(self):
        page = self.page(["linux-arm64.tar.gz", "windows-x86_64-setup.exe"]).stdout
        self.assertIn("- Linux (tried on Ubuntu 24.04) (Arm): `origami-0.12.0-linux-arm64.tar.gz`\n", page)
        self.assertIn("- Windows PC: `origami-0.12.0-windows-x86_64-setup.exe`\n", page)
        for name in ("Mac with", "Android 11", "linux-x86_64", "windows-arm64"):
            self.assertNotIn(name, page)

    def test_a_version_without_a_changelog_section_fails(self):
        self.assertNotEqual(self.page(FILES, "0.13.0").returncode, 0)


if __name__ == "__main__":
    unittest.main()
