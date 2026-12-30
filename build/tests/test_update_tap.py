"""update-tap.sh points the Homebrew tap at a release, and never back at an older one."""
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[2] / ".github" / "scripts" / "update-tap.sh"
CASK = '  version "0.9.0"\n  sha256 "0"\n  depends_on macos: :sonoma\n'
FORMULA = '  url "https://x/releases/download/v0.9.0/origami-cli-0.9.0-macos-universal.tar.gz"\n  sha256 "0"\n'


class UpdateTap(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        for name, text in (("Casks/origami.rb", CASK), ("Formula/origami-cli.rb", FORMULA)):
            (self.root / name).parent.mkdir()
            (self.root / name).write_text(text)

    def update(self, version):
        sums = self.root / "SHA256SUMS"
        sums.write_text(f"{'a' * 64}  origami-{version}-macos-universal.zip\n{'b' * 64}  origami-cli-{version}-macos-universal.tar.gz\n")
        subprocess.run([str(SCRIPT), f"v{version}", str(sums), str(self.root)], check=True, capture_output=True)
        return (self.root / "Casks/origami.rb").read_text() + (self.root / "Formula/origami-cli.rb").read_text()

    def test_the_tap_follows_a_release_and_a_second_run_changes_nothing(self):
        tap = self.update("0.10.0")
        self.assertIn('version "0.10.0"\n  sha256 "' + "a" * 64, tap)
        self.assertIn('/v0.10.0/origami-cli-0.10.0-macos-universal.tar.gz"\n  sha256 "' + "b" * 64, tap)
        self.assertEqual(self.update("0.10.0"), tap)

    def test_an_older_release_leaves_the_tap_alone(self):
        tap = self.update("0.10.0")
        self.assertEqual(self.update("0.9.1"), tap)


if __name__ == "__main__":
    unittest.main()
