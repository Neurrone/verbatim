"""SubagentStop hook: a subagent does not finish while its change fails
a repository check it could have run.

A change that adds or changes long-lived state must keep the state ledger
current (`cargo xtask ownership`), and a change to a document must keep its
links and backticked paths resolving (`cargo xtask docs`). Both are part of
`cargo xtask ci`, which a builder does not run, so in a trial every builder of
a change to Core's state finished with the ledger out of date (2026-12-06).

The change is what differs from `origin/main`, or from the first commit where
there is no remote, committed or not. Only the checks the change could break
run, and only documentation violations in files the change touched count, so
a violation already on main never stops an agent. After three refusals in one
session the subagent may stop, and must report the failure.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

MAX_REFUSALS = 3


def git(*args: str, cwd: Path) -> str:
    result = subprocess.run(["git", *args], cwd=cwd, capture_output=True, text=True, encoding="utf-8", errors="replace")
    return result.stdout if result.returncode == 0 else ""


def changed_files(root: Path) -> tuple[set[str], set[str]]:
    """The paths the change touched, and those of them it deleted."""
    base = git("merge-base", "HEAD", "origin/main", cwd=root).strip()
    if not base:
        roots = git("rev-list", "--max-parents=0", "HEAD", cwd=root).split()
        base = roots[0] if roots else ""
    touched: set[str] = set()
    deleted: set[str] = set()
    if base:
        for line in git("diff", "--name-status", base, cwd=root).splitlines():
            status, *paths = line.split("\t")
            touched.update(paths)
            if status.startswith(("D", "R")):
                deleted.add(paths[0])
    for line in git("status", "--porcelain", "--untracked-files=all", cwd=root).splitlines():
        path = line[3:].split(" -> ")[-1].strip('"')
        touched.add(path)
        if line[:2].strip() == "D":
            deleted.add(path)
    return touched, deleted


def cargo(root: Path, *args: str) -> tuple[int, str]:
    result = subprocess.run(["cargo", *args], cwd=root, capture_output=True, text=True, encoding="utf-8", errors="replace")
    return result.returncode, result.stdout + result.stderr


def problems(root: Path) -> list[str]:
    touched, deleted = changed_files(root)
    found: list[str] = []
    if any(p.endswith(".rs") for p in touched) or "xtask/ownership-baseline/state-ledger.txt" in touched:
        code, out = cargo(root, "xtask", "ownership")
        if code != 0:
            start = out.find("xtask ownership")
            lines = out[start:].splitlines() if start >= 0 else out.splitlines()[-30:]
            lines = [l for l in lines if not l.startswith("error: process")]
            found.append("`cargo xtask ownership` fails:\n" + "\n".join(lines[:30]) + "\nRun `cargo xtask ownership --update-baseline` if the state change is intended, and give each new field its category.")
    if any(p.endswith(".md") for p in touched) or deleted:
        code, out = cargo(root, "xtask", "docs")
        if code != 0:
            mine = [l for l in out.splitlines() if ": " in l and l.split(":", 1)[0].replace("\\", "/") in touched]
            gone = [l for l in out.splitlines() if any(d in l for d in deleted)]
            lines = sorted(set(mine + gone))
            if lines:
                found.append("`cargo xtask docs` finds problems in what this change touched:\n" + "\n".join(lines[:30]))
    return found


def main() -> None:
    payload = json.load(sys.stdin)
    root = Path(payload.get("cwd") or os.getcwd())
    top = git("rev-parse", "--show-toplevel", cwd=root).strip()
    if not top:
        return
    root = Path(top)
    found = problems(root)
    if not found:
        return
    marker = Path(tempfile.gettempdir()) / f"verbatim-stop-checks-{payload.get('session_id', 'none')}"
    refusals = int(marker.read_text()) if marker.exists() else 0
    if refusals >= MAX_REFUSALS:
        print("Stop checks still fail after three refusals; report them:\n\n" + "\n\n".join(found), file=sys.stderr)
        return
    marker.write_text(str(refusals + 1))
    print("Not finished: the change fails checks it could break.\n\n" + "\n\n".join(found) + "\n\nFix them, then finish, and give the checks' results in the report.", file=sys.stderr)
    sys.exit(2)


if __name__ == "__main__":
    main()
