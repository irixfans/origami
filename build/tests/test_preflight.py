""".github/scripts/preflight.sh stops a release that cannot finish, and never prints a secret."""
import base64
import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[2] / ".github" / "scripts" / "preflight.sh"
SECRET = "hunter2"
CERT = "AB:" * 31 + "AB"

FAKES = {
    # The published releases, one per line, or an error.
    "gh": '[ -z "$FAKE_GH_FAIL" ] || { echo "HTTP 502" >&2; exit 1; }\nprintf "%s\\n" "$FAKE_RELEASES"\n',
    # Keeps the header it was given on stdin and answers FAKE_CODE.
    "curl": 'cat > "$FAKE_HEADER"\necho "$*" > "$FAKE_ARGS"\nwhile [ $# -gt 0 ]; do [ "$1" = -o ] && echo "Apple says no" > "$2"; shift; done\n'
            'printf "%s" "$FAKE_CODE"\n',
    # Opens a keystore whose content is "good" with the right password.
    "keytool": 'eval "pass=\\$$6"\n[ "$(cat "$4") $pass" = "good hunter2" ] || { echo "keytool error: password was incorrect"; exit 1; }\n'
               'printf "\\t SHA1: 11:22\\n\\t SHA256: %s\\n" "$FAKE_CERT"\n',
}


def b64(data):
    return base64.b64encode(data).decode()


class Preflight(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        (self.root / "bin").mkdir()
        for name, body in FAKES.items():
            tool = self.root / "bin" / name
            tool.write_text("#!/bin/sh\n" + body)
            tool.chmod(0o755)
        self.env = {
            "PATH": f"{self.root}/bin:{os.environ['PATH']}", "HOME": tmp.name, "TMPDIR": tmp.name,
            "GIT_CONFIG_GLOBAL": "/dev/null", "GIT_CONFIG_SYSTEM": "/dev/null",
            "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@example.com",
            "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "t@example.com",
        }

    def tool(self, *args, **kw):
        return subprocess.run(args, cwd=self.root, env=self.env, check=True, capture_output=True, **kw).stdout

    def check(self, *args, **env):
        done = subprocess.run([str(SCRIPT), *args], cwd=self.root, env={**self.env, **env}, capture_output=True, text=True)
        self.assertNotIn(SECRET, done.stdout + done.stderr)
        self.assertEqual([p.name for p in self.root.glob("tmp.*")], [], "a decoded secret was left behind")
        return done

    def passes(self, *args, **env):
        done = self.check(*args, **env)
        self.assertEqual(done.returncode, 0, done.stderr)

    def fails(self, why, *args, **env):
        done = self.check(*args, **env)
        self.assertNotEqual(done.returncode, 0)
        self.assertIn(why, done.stderr)

    def test_the_tag(self):
        (self.root / "CHANGELOG.md").write_text("## 0.12.0 - 2026-12-30\n\nNew machines.\n")
        self.tool("git", "init", "-q")
        self.tool("git", "commit", "-q", "--allow-empty", "-m", "one")
        self.tool("git", "update-ref", "refs/remotes/origin/main", "HEAD")
        env = {"GITHUB_REF_NAME": "v0.12.0", "GITHUB_REPOSITORY": "o/r", "FAKE_RELEASES": "v0.11.1\nv0.12.0-rc1"}
        self.passes("tag", **env)
        self.passes("tag", **{**env, "GITHUB_REF_NAME": "v0.12.0-rc2"})
        self.fails("no ## 0.13.0 section", "tag", **{**env, "GITHUB_REF_NAME": "v0.13.0"})
        self.fails("already public", "tag", **{**env, "FAKE_RELEASES": "v0.12.0\nv0.11.1"})
        self.fails("HTTP 502", "tag", **env, FAKE_GH_FAIL="1")

        # A patch release may be on its own version's branch.
        self.tool("git", "commit", "-q", "--allow-empty", "-m", "two")
        self.fails("push release-0.12.0 to GitHub", "tag", **env)
        self.tool("git", "update-ref", "refs/remotes/origin/release-0.12.1", "HEAD")
        self.fails("neither main nor release-0.12.0", "tag", **env)
        self.tool("git", "update-ref", "refs/remotes/origin/release-0.12.0", "HEAD")
        self.passes("tag", **env)
        self.passes("tag", **{**env, "GITHUB_REF_NAME": "v0.12.0-rc2"})

    def test_a_release_branch_has_its_changelog_section(self):
        (self.root / "CHANGELOG.md").write_text("## 0.12.0 - 2026-12-30\n\nNew machines.\n")
        self.passes("branch", GITHUB_REF_NAME="release-0.12.0")
        self.passes("branch", GITHUB_REF_NAME="release-0.0.0")
        self.fails("no ## 0.12.1 section", "branch", GITHUB_REF_NAME="release-0.12.1")

    def test_every_missing_name_is_listed(self):
        self.passes("set", "A", "B", A="1", B=SECRET)
        self.fails("environment: A C", "set", "A", "B", "C", A="", B=SECRET)

    def test_the_homebrew_token(self):
        self.tool("git", "init", "-q")
        self.tool("git", "commit", "-q", "--allow-empty", "-m", "one")
        self.tool("git", "init", "-q", "--bare", "tap.git")
        self.passes("homebrew", HOMEBREW_TAP_TOKEN=SECRET, TAP_URL="tap.git")
        self.assertEqual(self.tool("git", "-C", "tap.git", "for-each-ref"), b"")
        self.fails("cannot write", "homebrew", HOMEBREW_TAP_TOKEN=SECRET, TAP_URL="none.git")
        self.fails("HOMEBREW_TAP_TOKEN", "homebrew")

    def certificate(self, days, name="Developer ID Application: T (TEAM123456)"):
        self.tool("openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "k", "-out", "c", "-days", days, "-subj", f"/CN={name}")
        return b64(self.tool("openssl", "pkcs12", "-export", "-inkey", "k", "-in", "c", "-passout", f"pass:{SECRET}"))

    def test_the_mac_certificate(self):
        env = {"MACOS_CERT_P12_BASE64": self.certificate("30"), "MACOS_CERT_PASSWORD": SECRET, "APPLE_TEAM_ID": "TEAM123456"}
        self.passes("mac-cert", **env)
        self.fails("does not open", "mac-cert", **{**env, "MACOS_CERT_PASSWORD": "wrong"})
        self.fails("not the team's", "mac-cert", **{**env, "APPLE_TEAM_ID": "OTHER"})
        self.fails("expires within a day", "mac-cert", **{**env, "MACOS_CERT_P12_BASE64": self.certificate("1")})

    def test_the_notary_key_signs_a_valid_token(self):
        self.tool("openssl", "ecparam", "-name", "prime256v1", "-genkey", "-noout", "-out", "key")
        self.tool("openssl", "ec", "-in", "key", "-pubout", "-out", "pub")
        env = {"ASC_KEY_ID": "KEY1", "ASC_ISSUER_ID": "issuer", "ASC_KEY_P8_BASE64": b64((self.root / "key").read_bytes()),
               "FAKE_HEADER": str(self.root / "header"), "FAKE_ARGS": str(self.root / "args"), "FAKE_CODE": "200"}
        for _ in range(8):
            self.passes("notary", **env)
            token = (self.root / "header").read_text().removeprefix("Authorization: Bearer ").strip()
            self.assertNotIn(token, (self.root / "args").read_text())
            head, claims, signature = (base64.urlsafe_b64decode(p + "=" * (-len(p) % 4)) for p in token.split("."))
            self.assertEqual(json.loads(head), {"alg": "ES256", "kid": "KEY1", "typ": "JWT"})
            self.assertEqual(json.loads(claims)["aud"], "appstoreconnect-v1")
            self.assertEqual(len(signature), 64)
            r, s = (int.from_bytes(n, "big") for n in (signature[:32], signature[32:]))
            conf = f"asn1=SEQUENCE:s\n[s]\nr=INTEGER:0x{r:X}\ns=INTEGER:0x{s:X}\n"
            (self.root / "conf").write_text(conf)
            self.tool("openssl", "asn1parse", "-genconf", "conf", "-noout", "-out", "der")
            self.tool("openssl", "dgst", "-sha256", "-verify", "pub", "-signature", "der", input=token.rpartition(".")[0].encode())
        self.fails("answered 401", "notary", **{**env, "FAKE_CODE": "401"})

    def test_a_keystore(self):
        env = {"X_KEYSTORE_BASE64": b64(b"good"), "X_KEYSTORE_PASSWORD": SECRET, "X_CERT": CERT.lower().replace(":", ""), "FAKE_CERT": CERT}
        self.passes("keystore", "X", "X_CERT", **env)
        self.fails("does not open", "keystore", "X", "X_CERT", **{**env, "X_KEYSTORE_PASSWORD": "wrong"})
        self.fails("is not X_CERT", "keystore", "X", "X_CERT", **{**env, "FAKE_CERT": CERT.replace("AB", "CD")})


if __name__ == "__main__":
    unittest.main()
