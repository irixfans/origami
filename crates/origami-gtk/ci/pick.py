#!/usr/bin/env python3
"""usage: pick.py BASE: the scenario sessions a change since BASE can affect, or nothing for all of them.

A file of the app that is not listed here runs everything. Files outside the app do not count, as they do not
start this check either: the nightly run and each release run every session."""
import ast
import re
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
APP = "crates/origami-gtk/"
SRC = APP + "src/"
DRIVER = APP + "ci/driver.py"
# How the check itself runs.
SETUP = ("ci.toml", "ci/", ".github/workflows/check.yml", ".github/scripts/fetch-ghostty.sh")
# Starts a machine and looks at its picture, whatever changed.
ALWAYS = {"first-light"}
COVERS = {
    "alerts.rs": "captures-alerts engines library-close modules remove restore settings",
    "card.rs": "captures-misc cards drops new-machine-return no-drawing upgrade",
    "console.rs": "console install keys no-drawing popout",
    "crash.rs": "crash-report",
    "credits.rs": "versions",
    "diagnostics.rs": "crash-report diagnostics versions",
    "disks.rs": "captures-misc downloaded-prom drops engines forms new-machine-return settings",
    "install.rs": "captures-misc install layout",
    "keys.rs": "keys",
    "modules.rs": "layout modules",
    "pointer_lock.rs": "capture-refused captures-alerts pointer-sway stop-captured",
    "prefs_dialog.rs": "captures-misc layout",
    "rename.rs": "captures-alerts remove restore settings",
    "settings.rs": "captures-misc downloaded-prom drops engines forms install layout model-line modules new-machine-return settings",
    "shortcuts.rs": "captures-misc shortcuts",
}


def sessions():
    text = (HERE / "native.sh").read_text()
    scenarios = re.search(r"SCEN=\$\{\*:-(.*?)\}", text)[1]
    return re.search(r'^ALL="\$SCEN (.*?)"', text, re.M)[1].split() + scenarios.split()


def functions(source):
    return {n.name: ast.dump(n) for n in ast.parse(source).body if isinstance(n, ast.FunctionDef)}


def names(node):
    return {n.id for n in ast.walk(node) if isinstance(n, ast.Name)}


def driver_sessions(old, new):
    """The sessions whose scenario reaches a function that differs, or None when something else does."""
    before, after = functions(old), functions(new)
    tree = ast.parse(new)
    table = next(n for n in tree.body if isinstance(n, ast.Assign) and names(n.targets[0]) == {"SCENARIOS"})

    def rest(source):
        return [ast.dump(n) for n in ast.parse(source).body
                if not isinstance(n, ast.FunctionDef)
                and not (isinstance(n, ast.Assign) and names(n.targets[0]) == {"SCENARIOS"})]
    if rest(old) != rest(new) or set(before) - set(after):
        return None
    changed = {name for name in after if after[name] != before.get(name)}
    calls = {n.name: names(n) & set(after) for n in tree.body if isinstance(n, ast.FunctionDef)}
    starts = {key.value: names(value) & set(after) for key, value in zip(table.value.keys, table.value.values)}

    def reaches(start):
        seen, todo = set(), list(start)
        while todo:
            name = todo.pop()
            if name not in seen:
                seen.add(name)
                todo.extend(calls[name])
        return seen
    # A session is a scenario, or one at another scale or under sway.
    scenario = lambda session: re.sub(r"-(2x|sway.*)$", "", session)
    return {s for s in sessions() if reaches(starts[scenario(s)]) & changed}


def pick(changed, old_driver, new_driver):
    picked = set(ALWAYS)
    for path in changed:
        name = path.removeprefix(SRC)
        if path == DRIVER:
            some = driver_sessions(old_driver, new_driver)
            if some is None:
                return None
            picked |= some
        elif path.startswith(SRC) and name in COVERS:
            picked |= set(COVERS[name].split())
        elif path.startswith(APP) and not path.endswith(".md") or path.startswith(SETUP):
            return None
    return sorted(picked)


def git(*args):
    return subprocess.run(["git", *args], check=True, capture_output=True, text=True).stdout


if __name__ == "__main__":
    base = git("merge-base", sys.argv[1], "HEAD").strip()
    changed = git("diff", "--name-only", "--no-renames", base, "HEAD").split("\n")[:-1]
    print(*pick(changed, git("show", f"{base}:{DRIVER}"), git("show", f"HEAD:{DRIVER}")) or [])
