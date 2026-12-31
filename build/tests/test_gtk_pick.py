"""crates/origami-gtk/ci/pick.py chooses the Linux app scenarios a change can affect."""
import importlib.util
import unittest
from pathlib import Path

CI = Path(__file__).resolve().parents[2] / "crates" / "origami-gtk" / "ci"
spec = importlib.util.spec_from_file_location("pick", CI / "pick.py")
pick = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pick)
DRIVER = (CI / "driver.py").read_text()


class GtkPick(unittest.TestCase):
    def picked(self, *changed, driver=DRIVER):
        return pick.pick(changed, DRIVER, driver)

    def test_the_table_names_real_files_and_sessions(self):
        for name, sessions in pick.COVERS.items():
            self.assertTrue((CI.parent / "src" / name).is_file(), name)
            self.assertLessEqual(set(sessions.split()), set(pick.sessions()), name)
        self.assertLessEqual(pick.ALWAYS, set(pick.sessions()))

    def test_a_listed_file_runs_its_sessions(self):
        self.assertEqual(self.picked(pick.SRC + "shortcuts.rs"), ["captures-misc", "first-light", "shortcuts"])

    def test_any_other_file_of_the_app_runs_everything(self):
        for path in (pick.SRC + "window.rs", pick.APP + "Cargo.toml", pick.APP + "ci/native.sh", pick.WORKFLOW):
            self.assertIsNone(self.picked(pick.SRC + "shortcuts.rs", path), path)

    def test_files_outside_the_app_do_not_count(self):
        self.assertEqual(self.picked("crates/origami-core/src/lib.rs", "apps/macos/build.sh"), ["first-light"])

    def test_a_changed_scenario_runs_with_its_other_scales(self):
        changed = DRIVER.replace("def hidpi():", "def hidpi():\n    print()", 1)
        self.assertEqual(self.picked(pick.DRIVER, driver=changed),
                         ["first-light", "hidpi", "hidpi-2x", "hidpi-sway-1.25x", "hidpi-sway-2x"])

    def test_a_changed_helper_runs_every_scenario_that_reaches_it(self):
        changed = DRIVER.replace("def modules():", "def helper():\n    pass\n\n\ndef modules():\n    helper()", 1)
        self.assertEqual(self.picked(pick.DRIVER, driver=changed), ["first-light", "modules"])
        changed = DRIVER.replace("def create_machine(", "def create_machine(unused=0, *, ", 1)
        self.assertGreater(len(self.picked(pick.DRIVER, driver=changed)), 30)

    def test_a_change_outside_the_scenarios_runs_everything(self):
        self.assertIsNone(self.picked(pick.DRIVER, driver="import wave\n" + DRIVER))


if __name__ == "__main__":
    unittest.main()
