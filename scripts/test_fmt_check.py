#!/usr/bin/env python3
"""Integration tests for the changed-lines formatter gate, without Rust."""

import os
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("fmt-check.py").resolve()


class FmtCheckTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        root = Path(self.temp.name)
        self.repo = root / "repo"
        self.repo.mkdir()
        bin_dir = root / "bin"
        bin_dir.mkdir()
        formatter = bin_dir / "rustfmt"
        formatter.write_text(
            "#!/usr/bin/env python3\n"
            "import os, sys\n"
            "if os.environ.get('FAKE_FMT_FAIL'):\n"
            "    print('formatter failed', file=sys.stderr); sys.exit(7)\n"
            "sys.stdout.write(sys.stdin.read().replace('let x=1;', 'let x = 1;'))\n"
        )
        formatter.chmod(0o755)
        self.env = os.environ.copy()
        self.env.pop("FMT_BASE_SHA", None)
        self.env.pop("FMT_HEAD_SHA", None)
        self.env["PATH"] = f"{bin_dir}{os.pathsep}{self.env['PATH']}"
        self.git("init", "-q")
        self.git("config", "user.name", "Test")
        self.git("config", "user.email", "test@example.invalid")
        self.write("Cargo.toml", '[workspace.package]\nedition = "2024"\n')
        self.write("main.rs", "fn main() {\n    let x = 1;\n}\n")
        self.base = self.commit("base")

    def git(self, *args):
        result = subprocess.run(["git", *args], cwd=self.repo, env=self.env,
                                capture_output=True, check=True, text=True)
        return result.stdout.strip()

    def write(self, name, content):
        (self.repo / name).write_text(content)

    def commit(self, message):
        self.git("add", ".")
        self.git("commit", "-qm", message)
        return self.git("rev-parse", "HEAD")

    def check_gate(self, *args, env=None):
        result = subprocess.run(["python3", str(SCRIPT), *args], cwd=self.repo,
                                env={**self.env, **(env or {})}, capture_output=True, text=True)
        return result.returncode, result.stdout + result.stderr

    def add_bad_change(self):
        self.write("main.rs", "fn main() {\n    let x=1;\n}\n")
        self.commit("bad formatting")

    def test_multicommit_explicit_base_catches_earlier_change(self):
        self.add_bad_change()
        self.write("notes.txt", "later documentation\n")
        self.commit("docs")
        code, out = self.check_gate(self.base, "HEAD")
        self.assertEqual(code, 1, out)
        self.assertIn("main.rs: formatting range", out)

    def test_unresolvable_explicit_base_fails(self):
        self.add_bad_change()
        self.write("notes.txt", "docs\n")
        self.commit("docs")
        for args, env in [(('missing-base', 'HEAD'), {}), ((), {'FMT_BASE_SHA': 'missing-base'})]:
            with self.subTest(args=args, env=env):
                code, out = self.check_gate(*args, env=env)
                self.assertEqual(code, 1, out)
                self.assertIn("unresolvable explicit base", out)

    def test_zero_explicit_base_fails(self):
        code, out = self.check_gate("0" * 40, "HEAD")
        self.assertEqual(code, 1, out)
        self.assertIn("initial-push baseline unavailable", out)

    def test_empty_explicit_base_fails(self):
        code, out = self.check_gate("", "HEAD")
        self.assertEqual(code, 1, out)
        self.assertIn("unresolvable explicit base", out)

    def test_empty_environment_base_is_omitted(self):
        self.write("notes.txt", "docs\n")
        self.commit("docs")
        code, out = self.check_gate(env={"FMT_BASE_SHA": ""})
        self.assertEqual(code, 0, out)
        self.assertIn("0 Rust files", out)

    def test_unresolvable_explicit_head_fails(self):
        code, out = self.check_gate(self.base, "missing-head")
        self.assertEqual(code, 1, out)
        self.assertIn("unresolvable head", out)

    def test_omitted_base_uses_parent(self):
        self.add_bad_change()
        self.write("notes.txt", "docs\n")
        self.commit("docs")
        code, out = self.check_gate()
        self.assertEqual(code, 0, out)
        self.assertIn("0 Rust files", out)

    def test_omitted_base_root_checks_empty_tree(self):
        self.write("main.rs", "fn main() { let x=1; }\n")
        self.git("add", ".")
        self.git("commit", "--amend", "-qm", "root")
        code, out = self.check_gate()
        self.assertEqual(code, 1, out)
        self.assertIn("main.rs: formatting range", out)

    def test_formatter_failure_fails(self):
        self.add_bad_change()
        code, out = self.check_gate(self.base, "HEAD", env={"FAKE_FMT_FAIL": "1"})
        self.assertEqual(code, 1, out)
        self.assertIn("formatter failed", out)
        self.assertIn("main.rs", out)

    def test_legacy_only_is_ignored(self):
        self.write("main.rs", "let x=1;\n// a\n// b\n// c\n// d\nold\n")
        base = self.commit("legacy")
        self.write("main.rs", "let x=1;\n// a\n// b\n// c\n// d\nnew\n")
        self.commit("clean change")
        code, out = self.check_gate(base, "HEAD")
        self.assertEqual(code, 0, out)
        self.assertIn("1 legacy hunks ignored", out)

    def test_changed_line_unformatted_fails(self):
        self.add_bad_change()
        code, out = self.check_gate(self.base, "HEAD")
        self.assertEqual(code, 1, out)
        self.assertIn("main.rs: formatting range", out)

    def test_new_unformatted_file_fails(self):
        self.write("new.rs", "fn main() { let x=1; }\n")
        self.commit("new file")
        code, out = self.check_gate(self.base, "HEAD")
        self.assertEqual(code, 1, out)
        self.assertIn("new.rs: formatting range", out)

    def test_no_rust_changes_passes(self):
        self.write("notes.txt", "docs\n")
        self.commit("docs")
        code, out = self.check_gate(self.base, "HEAD")
        self.assertEqual(code, 0, out)
        self.assertIn("0 Rust files", out)


if __name__ == "__main__":
    unittest.main()
