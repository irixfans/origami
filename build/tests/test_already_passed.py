"""already-passed lists the checks a commit passed, over several pages of its status."""
import json
import subprocess
import sys
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[2] / ".github" / "actions" / "already-passed" / "passed.py"


def run(text):
    return subprocess.run([sys.executable, str(SCRIPT)], input=text, capture_output=True, text=True)


class AlreadyPassed(unittest.TestCase):
    def test_only_passed_checks_of_every_page_are_listed(self):
        page = lambda *s: json.dumps({"statuses": [{"context": c, "status": r} for c, r in s] or None})
        text = page(("a (pull_request)", "success"), ("b", "failure"), ("c", "skipped")) + "\n" + page(("d", "success")) + page()
        self.assertEqual(run(text).stdout, 'checks=["a (pull_request)", "d"]\n')

    def test_an_answer_that_is_not_a_status_fails(self):
        self.assertNotEqual(run("<html>").returncode, 0)


if __name__ == "__main__":
    unittest.main()
