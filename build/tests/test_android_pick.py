"""apps/android/ci/pick.py chooses the instrumented test classes a change can affect."""
import importlib.util
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("android_pick", ROOT / "apps" / "android" / "ci" / "pick.py")
pick = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pick)
TESTS = {
    pick.DEVICE + "NameTest.kt": "class NameTest {\n    @Test\n    fun named() = NameDialog()\n}\n",
    pick.DEVICE + "TwoTest.kt": "class OneTest {\n    @Test fun a() {}\n}\n\nclass TwoTest {\n    @Test fun b() {}\n}\n",
    pick.DEVICE + "Helper.kt": "fun openLibrary() = Library()\n",
    pick.DEVICE + "SmokeTest.kt": "class SmokeTest {\n    @Test fun a() = openLibrary()\n}\n",
    pick.DEVICE + "UnusedHelper.kt": "fun unused() {}\n",
}


class AndroidPick(unittest.TestCase):
    def one(self, path, text=""):
        return pick.pick({path: text}, TESTS)

    def test_the_class_that_always_runs_exists(self):
        found = set()
        for path in (ROOT / pick.DEVICE).rglob("*.kt"):
            found |= pick.classes(path.read_text())
        self.assertLessEqual(pick.ALWAYS, found)

    def test_a_source_file_runs_the_tests_that_name_what_it_declares(self):
        for declared in ("internal fun NameDialog(", "@Composable\nfun NameDialog(", "data class NameDialog(",
                         "fun <T : List<Int>> Map<String, T>.NameDialog(", "fun Outer.Inner.NameDialog(",
                         "fun interface NameDialog {", "sealed interface NameDialog", "typealias NameDialog =",
                         "internal const val NameDialog =", "val NameDialog by lazy { a.b }", "val Map<String, Int>.NameDialog get()",
                         "var NameDialog: Int", "val List<Int>.NameDialog get()",
                         "fun `NameDialog`(", "@file:JvmName(\"X\")\n@get:JvmName(\"x\") val NameDialog ="):
            self.assertEqual(self.one(pick.MAIN + "Name.kt", declared), ["ActivityScreenTest", "NameTest"], declared)

    def test_a_source_file_no_test_names_runs_everything(self):
        for declared in ("fun Unnamed(", "private fun NameDialog(", ""):
            self.assertIsNone(self.one(pick.MAIN + "Name.kt", declared), declared)

    def test_every_changed_file_and_every_test_that_names_it_counts(self):
        tests = TESTS | {pick.DEVICE + "MoreTest.kt": "class MoreTest {\n    @Test fun a() = NameDialog()\n}\n"}
        changed = {pick.MAIN + "Name.kt": "fun NameDialog(", pick.DEVICE + "TwoTest.kt": "", "README.md": ""}
        self.assertEqual(pick.pick(changed, tests), ["ActivityScreenTest", "MoreTest", "NameTest", "OneTest", "TwoTest"])

    def test_a_helper_passes_a_change_on_to_the_tests_that_use_it(self):
        self.assertEqual(self.one(pick.MAIN + "Library.kt", "class Library("), ["ActivityScreenTest", "SmokeTest"])
        self.assertEqual(self.one(pick.DEVICE + "Helper.kt", "fun openLibrary("), ["ActivityScreenTest", "SmokeTest"])

    def test_a_test_file_runs_its_own_classes_and_an_unused_helper_runs_everything(self):
        self.assertEqual(self.one(pick.DEVICE + "TwoTest.kt"), ["ActivityScreenTest", "OneTest", "TwoTest"])
        self.assertIsNone(self.one(pick.DEVICE + "UnusedHelper.kt", "fun unused("))

    def test_any_other_file_that_goes_into_the_app_runs_everything(self):
        for path in (pick.MAIN + "res/icon.png", pick.APP + "app/build.gradle.kts", pick.APP + "ci/pick.py", "ci.toml",
                     "ci/android.sh", ".github/workflows/check.yml", ".github/scripts/fetch-ghostty.sh",
                     "crates/origami-core/src/lib.rs", "resources/machines.toml", "xtask/src/main.rs", "Cargo.lock",
                     "Cargo.toml", "runtime.lock"):
            self.assertIsNone(self.one(path), path)

    def test_files_that_do_not_go_into_the_app_do_not_count(self):
        for path in ("crates/origami-gtk/src/main.rs", "apps/macos/build.sh", pick.APP + "README.md",
                     "crates/origami-core/README.md", pick.UNIT + "NameUnitTest.kt"):
            self.assertEqual(self.one(path), ["ActivityScreenTest"], path)

    def test_the_command_compares_with_the_base_and_counts_removed_names(self):
        with tempfile.TemporaryDirectory() as tmp:
            def git(*args):
                subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.com", *args], cwd=tmp, check=True,
                               capture_output=True)
            git("init", "-q")
            for path, text in {**TESTS, pick.MAIN + "Name.kt": "fun NameDialog() {}\n", pick.MAIN + "a.png": ""}.items():
                file = Path(tmp, path)
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_text(text)
            git("add", "-A")
            git("commit", "-qm", "base")
            Path(tmp, pick.MAIN + "Name.kt").write_text("fun Renamed() {}\n")
            git("commit", "-qam", "rename a function")
            command = [sys.executable, pick.__file__, "HEAD^"]
            self.assertEqual(subprocess.check_output(command, cwd=tmp, text=True), "ActivityScreenTest NameTest\n")
            Path(tmp, pick.MAIN + "New.kt").write_text("fun openLibrary() {}\n")
            git("add", "-A")
            git("commit", "-qm", "add a file")
            self.assertEqual(subprocess.check_output(command, cwd=tmp, text=True), "ActivityScreenTest SmokeTest\n")
            Path(tmp, pick.MAIN + "a.png").write_bytes(b"\x89PNG\xdc")
            git("commit", "-qam", "change a picture")
            self.assertEqual(subprocess.check_output(command, cwd=tmp, text=True), "\n")


if __name__ == "__main__":
    unittest.main()
