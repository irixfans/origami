"""build/sign/android-previous.sh fetches the APK the signed one must update, and fails when it cannot."""
import json
import os
import stat
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "sign" / "android-previous.sh"

# Stands in for gh: `release view` answers FAKE_VIEW through the real --jq filter, `release download`
# writes the --pattern file, and either fails when its FAKE_*_FAIL is set.
GH = """#!/bin/sh
echo "$*" >> "$FAKE_LOG"
case "$1 $2" in
"release view")
    [ -z "$FAKE_VIEW_FAIL" ] || { echo "HTTP 502" >&2; exit 1; }
    while [ $# -gt 0 ]; do [ "$1" = --jq ] && filter=$2; shift; done
    printf '%s' "$FAKE_VIEW" | jq -r "$filter" ;;
"release download")
    [ -z "$FAKE_DOWNLOAD_FAIL" ] || { echo "no assets match" >&2; exit 1; }
    while [ $# -gt 0 ]; do
        case $1 in --dir) dir=$2 ;; --pattern) pattern=$2 ;; esac
        shift
    done
    echo "$FAKE_LOG_TAG" > "$dir/$pattern" ;;
esac
"""


def release(tag, *assets):
    return json.dumps({"tagName": tag, "assets": [{"name": a} for a in assets]})


class AndroidPrevious(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        root = Path(self.tmp.name)
        self.bin, self.temp = root / "bin", root / "temp"
        for d in (self.bin, self.temp):
            d.mkdir()
        gh = self.bin / "gh"
        gh.write_text(GH)
        gh.chmod(gh.stat().st_mode | stat.S_IEXEC)
        self.log = root / "gh.log"
        self.env = {
            **os.environ,
            "PATH": f"{self.bin}:{os.environ['PATH']}",
            "RUNNER_TEMP": str(self.temp),
            "GITHUB_REPOSITORY": "o/r",
            "FAKE_LOG": str(self.log),
            "FAKE_VIEW": release("v0.7.0", "origami-0.7.0-android-arm64.apk", "SHA256SUMS"),
            "FAKE_VIEW_FAIL": "",
            "FAKE_DOWNLOAD_FAIL": "",
        }

    def tearDown(self):
        self.tmp.cleanup()

    def run_script(self):
        return subprocess.run([str(SCRIPT)], env=self.env, capture_output=True, text=True)

    def files(self):
        return sorted(p.name for p in (self.temp / "previous").iterdir())

    def test_the_last_releases_apk_is_fetched(self):
        done = self.run_script()
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual(self.files(), ["origami-0.7.0-android-arm64.apk"])

    def test_a_listing_without_an_apk_is_no_previous_apk(self):
        self.env["FAKE_VIEW"] = release("v0.7.0", "SHA256SUMS")
        done = self.run_script()
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual(self.files(), [])

    def test_a_gh_error_is_not_no_previous_apk(self):
        self.env["FAKE_VIEW_FAIL"] = "1"
        self.assertNotEqual(self.run_script().returncode, 0)
        self.assertEqual(self.files(), [])

    def test_a_failed_download_fails(self):
        self.env["FAKE_DOWNLOAD_FAIL"] = "1"
        self.assertNotEqual(self.run_script().returncode, 0)


if __name__ == "__main__":
    unittest.main()
