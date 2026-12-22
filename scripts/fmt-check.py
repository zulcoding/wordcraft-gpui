#!/usr/bin/env python3
"""Check changed Rust lines; explicit baselines must resolve, never silently fallback."""

import os
import re
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

# rustfmt --check's diff emitter OOMs quadratically on 43k/84k-line files,
# and cargo fmt reported success despite that crash. This changed-lines gate
# formats to stdout and uses git's diff instead, failing closed on errors.
HUNK = re.compile(rb"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@")
MAX_OUTPUT_LINES = 400


class CheckError(Exception):
    pass


def command(args, *, allowed=(0,), **kwargs):
    try:
        result = subprocess.run(args, stderr=subprocess.PIPE, **kwargs)
    except OSError as exc:
        raise CheckError(f"{' '.join(map(str, args))}: {exc}") from exc
    if result.returncode not in allowed:
        stderr = result.stderr.decode("utf-8", "replace").strip()
        raise CheckError(f"{' '.join(map(str, args))}: exit {result.returncode}\n{stderr}")
    return result


def git(*args, allowed=(0,)):
    return command(["git", *args], allowed=allowed, stdout=subprocess.PIPE).stdout


def resolve_commit(ref):
    if not ref or not ref.strip("0"):
        return None
    result = command(["git", "rev-parse", "--verify", "--quiet", f"{ref}^{{commit}}"],
                     allowed=(0, 1, 128), stdout=subprocess.PIPE)
    return result.stdout.decode().strip() if result.returncode == 0 else None


def hunks(data):
    """Return (old start/count, new start/count, complete hunk text)."""
    result = []
    current = None
    for line in data.splitlines(keepends=True):
        match = HUNK.match(line)
        if match:
            if current is not None:
                result.append(current)
            old_start, old_count, new_start, new_count = match.groups()
            current = (int(old_start), int(old_count or b"1"), int(new_start),
                       int(new_count or b"1"), [line])
        elif current is not None:
            current[4].append(line)
    if current is not None:
        result.append(current)
    return result


def overlaps(a_start, a_count, b_start, b_count):
    # A zero-count range is an insertion/deletion point between start and
    # start+1. Treat both adjacent lines as affected, conservatively.
    def bounds(start, count):
        return (max(1, start), start + 1) if count == 0 else (start, start + count - 1)
    a0, a1 = bounds(a_start, a_count)
    b0, b1 = bounds(b_start, b_count)
    return a0 <= b1 and b0 <= a1


def workspace_edition(head):
    try:
        manifest = git("show", f"{head}:Cargo.toml").decode("utf-8")
        edition = tomllib.loads(manifest).get("workspace", {}).get("package", {}).get("edition")
    except (UnicodeDecodeError, tomllib.TOMLDecodeError) as exc:
        raise CheckError(f"Cargo.toml: {exc}") from exc
    # Default to the workspace's intended edition when no simple value is set.
    return str(edition) if edition in ("2015", "2018", "2021", "2024") else "2024"


def main():
    if len(sys.argv) > 3:
        raise CheckError("usage: fmt-check.py [base [head]]")
    root = git("rev-parse", "--show-toplevel").decode().strip()
    os.chdir(root)
    head_arg = sys.argv[2] if len(sys.argv) > 2 else os.environ.get("FMT_HEAD_SHA", "HEAD")
    head = resolve_commit(head_arg)
    if not head:
        raise CheckError(f"unresolvable head: {head_arg}")
    base_arg = sys.argv[1] if len(sys.argv) > 1 else os.environ.get("FMT_BASE_SHA", "")
    explicit_base = len(sys.argv) > 1 or bool(base_arg)
    if explicit_base:
        if base_arg and not base_arg.strip("0"):
            raise CheckError("all-zero explicit base: initial-push baseline unavailable")
        base = resolve_commit(base_arg)
        if not base:
            raise CheckError(f"unresolvable explicit base: {base_arg!r}")
    else:
        # Local convenience only: compare HEAD's parent, or an empty tree for
        # a root commit. Never replace an invalid explicitly supplied base.
        base = resolve_commit(f"{head}^")
    # CI may check out a synthetic PR merge commit. Read the exact head tree,
    # not the synthetic merge or local modifications.
    merge = (git("merge-base", base, head).decode().strip() if base else
             command(["git", "mktree"], input=b"", stdout=subprocess.PIPE).stdout.decode().strip())
    changed = git("diff", "--name-only", "-z", "--diff-filter=AMRT", f"{merge}..{head}")
    files = [os.fsdecode(name) for name in changed.split(b"\0") if name.endswith(b".rs")]
    if not files:
        print("Changed-lines rustfmt gate: 0 Rust files; nothing to check.")
        return 0
    edition = workspace_edition(head)
    legacy = 0
    failures = []
    with tempfile.TemporaryDirectory(prefix="fmt-check-") as temp:
        for index, path in enumerate(files):
            # Preserve the source suffix and use stdin/stdout rather than
            # rustfmt's quadratic diff emitter or its filename headers.
            original = Path(temp) / f"{index}.rs"
            formatted = Path(temp) / f"{index}.formatted.rs"
            original.write_bytes(git("show", f"{head}:{path}"))
            with original.open("rb") as source, formatted.open("wb") as output:
                # stdin avoids rustfmt's filename header and child-module output.
                try:
                    result = command(["rustfmt", "--edition", edition, "--emit", "stdout"],
                                     stdin=source, stdout=output)
                except CheckError as exc:
                    raise CheckError(f"{path}: {exc}") from exc
                if result.stderr:
                    print(f"{path}: {result.stderr.decode('utf-8', 'replace')}", file=sys.stderr)
            fmt_diff = git("diff", "--no-index", "--no-ext-diff", "--no-color", "--text", "--unified=0",
                           "--", str(original), str(formatted), allowed=(0, 1))
            source_diff = git("diff", "--no-renames", "--no-ext-diff", "--no-color", "--text", "--unified=0",
                              f"{merge}..{head}", "--", path)
            changed_ranges = [(h[2], h[3]) for h in hunks(source_diff)]
            if not changed_ranges:
                exists = command(["git", "cat-file", "-e", f"{merge}:{path}"],
                                 allowed=(0, 1, 128), stdout=subprocess.PIPE)
                if exists.returncode == 0:
                    raise CheckError(f"{path}: no changed-line hunks for changed file")
                # An added empty file has no textual diff hunk, but still
                # needs its insertion point checked against rustfmt output.
                changed_ranges = [(0, 0)]
            for old_start, old_count, _, _, text in hunks(fmt_diff):
                intersections = [(start, count) for start, count in changed_ranges
                                 if overlaps(old_start, old_count, start, count)]
                if intersections:
                    failures.append((path, old_start, old_count, intersections, text))
                else:
                    legacy += 1
    print(f"Changed-lines rustfmt gate: {len(files)} Rust files, {legacy} legacy hunks ignored.")
    remaining = MAX_OUTPUT_LINES
    for path, start, count, ranges, text in failures:
        if remaining <= 0:
            break
        heading = f"{path}: formatting range {start},{count} intersects changed ranges {ranges}"
        print(heading)
        remaining -= 1
        lines = b"".join(text).decode("utf-8", "replace").splitlines()
        for line in lines[:remaining]:
            print(line)
        remaining -= min(len(lines), remaining)
    if failures:
        if remaining <= 0:
            print("Further formatting output truncated.")
        print(f"Changed-lines rustfmt gate FAILED: {len(failures)} intersecting hunks.")
        return 1
    print("Changed-lines rustfmt gate passed (not a full-repository formatting check).")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except CheckError as exc:
        print(f"Changed-lines rustfmt gate ERROR: {exc}", file=sys.stderr)
        sys.exit(1)
