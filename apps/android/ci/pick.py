#!/usr/bin/env python3
"""usage: pick.py BASE: the instrumented test classes a change since BASE can affect, or nothing for all of them.

A test covers a file when it names something the file declares, itself or through another test file. A changed
file that no test names runs everything, as does any other file that goes into the app. The nightly run runs
every class."""
import re
import subprocess
import sys

APP = "apps/android/"
MAIN, DEVICE, UNIT = (f"{APP}app/src/{kind}/" for kind in ("main", "androidTest", "test"))
# How the check itself runs.
SETUP = ("ci.toml", "ci/", ".github/workflows/check.yml", ".github/scripts/fetch-ghostty.sh")
# Starts a machine and opens its screen, whatever changed.
ALWAYS = {"ActivityScreenTest"}
# The Rust that the app does not link.
OTHER_RUST = tuple(f"crates/{name}/" for name in (
    "display-conformance", "origami-debug", "origami-gtk", "origami-gui", "origami-spawn-bench", "origami-vnc"))
BUILD = ("crates/", "resources/", "xtask/", "Cargo.toml", "Cargo.lock", "runtime.lock")
# A function's name is the word before its first bracket, after any receiver.
DECLARED = re.compile(
    r"^(?:@[\w:.]+(?:\([^)\n]*\))? )*(?:(?!private )[a-z]+ )*?"
    r"(?:fun (?!interface )[^(\n]*?(\w+)`?\(|(?:class|interface|object|typealias) (\w+)"
    r"|(?:val|var) (?:<[^=\n]*> )?(?:[\w.]+(?:<[^=\n]*>)?\??\.)?(\w+))", re.M)
CLASS = re.compile(r"^(?:(?:open|abstract|internal) )?class (\w+)", re.M)


def classes(text):
    """The classes of a test file that own tests."""
    parts = CLASS.split(text)
    return {name for name, body in zip(parts[1::2], parts[2::2]) if re.search(r"^ *@Test", body, re.M)}


def declared(text):
    return {name for names in DECLARED.findall(text) for name in names if name}


def covering(names, tests):
    """The classes that name one of these, or name what a test file that does so declares."""
    found, todo = set(), dict(tests)
    while hit := [path for path, text in todo.items() if names & set(re.findall(r"\w+", text))]:
        for path in hit:
            text = todo.pop(path)
            found |= classes(text)
            names = names | declared(text)
    return found


def pick(changed, tests):
    """`changed` maps each changed path to its text before and after, `tests` each device test file to its text."""
    picked = set(ALWAYS)
    for path, texts in changed.items():
        if path.endswith(".md") or path.startswith((UNIT, *OTHER_RUST)):
            continue
        if path.startswith((*SETUP, *BUILD)):
            return None
        if not path.startswith(APP):
            continue
        found = set()
        if path.startswith((MAIN, DEVICE)) and path.endswith(".kt"):
            found = covering(declared(texts), tests)
        if path.startswith(DEVICE):
            found |= classes(tests.get(path, ""))
        if not found:
            return None
        picked |= found
    return sorted(picked)


def git(*args, check=True):
    return subprocess.run(["git", *args], check=check, capture_output=True).stdout.decode(errors="replace")


if __name__ == "__main__":
    base = git("merge-base", sys.argv[1], "HEAD").strip()
    paths = git("diff", "--name-only", "--no-renames", base, "HEAD").split("\n")[:-1]
    # A path that one side does not have reads as empty there.
    changed = {p: git("show", f"{base}:{p}", check=False) + "\n" + git("show", f"HEAD:{p}", check=False) for p in paths}
    tests = {p: git("show", f"HEAD:{p}") for p in git("ls-files", DEVICE).split("\n")[:-1] if p.endswith(".kt")}
    print(*pick(changed, tests) or [])
