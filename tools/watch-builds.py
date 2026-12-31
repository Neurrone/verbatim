"""Wakes the main session when a build or a subagent looks stuck.

Run in the background while subagents work. It ends, which wakes the session, at the
first thing worth a look, or after an hour, and prints why:

- a build (a `cargo` with all it started) older than 15 minutes, or 5 minutes without
  using a processor or starting or ending a process;
- a subagent whose last step, a tool's call or its answer, is 15 minutes old, or that
  waits for work of its own while no build runs;
- more builds than two for three looks in a row;
- drive F under 5 GB or C under 9.

Time alone proves nothing: look before ending anything. What was looked at and is well is
passed over with `--ignore <process or agent id>` as the watch is started again.

Usage: python -I tools/watch-builds.py <session folder> [--ignore <id>]...

The session folder is `~/.claude/projects/<project>/<session>`, whose `subagents` holds
their transcripts. `.claude/hooks/remind_watch.py` gives the whole command.
"""

import argparse
import json
import shutil
import subprocess
import tempfile
import time
from datetime import datetime, timezone
from pathlib import Path

# Written at each look, so that the hook can tell that a watch runs.
HEARTBEAT = Path(tempfile.gettempdir()) / "verbatim-watch-builds"

PROCESSES = (
    "Get-CimInstance Win32_Process | ForEach-Object { '{0}|{1}|{2}|{3}|{4}' -f "
    "$_.ProcessId, $_.ParentProcessId, $_.Name, "
    "[long]($_.KernelModeTime + $_.UserModeTime), "
    "$(if ($_.CreationDate) { [long]([DateTimeOffset]$_.CreationDate).ToUnixTimeSeconds() } else { 0 }) }"
)


def processes():
    """Each process by its id: its parent, name, processor seconds and start."""
    out = subprocess.run(
        ["powershell", "-NoProfile", "-NonInteractive", "-Command", PROCESSES],
        capture_output=True, text=True, timeout=60, check=True,
    ).stdout
    found = {}
    for line in out.splitlines():
        pid, parent, name, ticks, started = line.split("|")
        found[int(pid)] = (int(parent), name.lower(), int(ticks) / 1e7, int(started))
    return found


def builds(found):
    """Each `cargo` that no other started, with every process under it."""
    children = {}
    for pid, (parent, _, _, started) in found.items():
        # An id is used again, so a parent younger than its child is another process.
        if parent in found and found[parent][3] <= started:
            children.setdefault(parent, []).append(pid)
    trees = {}

    def tree(pid):
        return {pid}.union(*(tree(child) for child in children.get(pid, [])))

    for pid, (_, name, _, _) in found.items():
        if name == "cargo.exe":
            trees[pid] = tree(pid)
    inner = set().union(*(members - {pid} for pid, members in trees.items()))
    return {pid: members for pid, members in trees.items() if pid not in inner}


def agents(folder):
    """Each subagent's id, its state and the minutes since its last step."""
    for path in Path(folder, "subagents").glob("agent-*.jsonl"):
        if time.time() - path.stat().st_mtime > 3 * 3600:
            continue
        with path.open("rb") as file:
            file.seek(max(0, path.stat().st_size - 1_000_000))
            lines = file.read().splitlines()
        steps = []
        for line in lines:
            try:
                step = json.loads(line)
            except ValueError:
                continue  # The first is cut, the last may be under way.
            if step.get("type") in ("assistant", "user"):
                steps.append(step)
        if not steps:
            continue
        tools = [
            part.get("name")
            for step in steps[-2:]
            for part in step["message"]["content"]
            if isinstance(part, dict) and part.get("type") == "tool_use"
        ]
        if "SubagentHandback" in tools:
            continue
        last = steps[-1]
        at = datetime.fromisoformat(last["timestamp"].replace("Z", "+00:00"))
        minutes = (datetime.now(timezone.utc) - at).total_seconds() / 60
        waits = last["type"] == "assistant" and last["message"].get("stop_reason") == "end_turn"
        yield path.stem.removeprefix("agent-"), "waits" if waits else "works", minutes


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("session")
    parser.add_argument("--ignore", action="append", default=[])
    parser.add_argument("--every", type=float, default=60, help="seconds between looks")
    parser.add_argument("--old", type=float, default=15, help="minutes for a build or a step")
    parser.add_argument("--idle", type=float, default=5, help="minutes with no processor time")
    parser.add_argument("--most", type=int, default=2, help="builds at once")
    parser.add_argument("--hour", type=float, default=60, help="minutes until it ends by itself")
    args = parser.parse_args()
    if not Path(args.session, "subagents").is_dir():
        parser.error(f"no subagents' transcripts in {args.session}")

    began, moved, crowded = time.time(), {}, 0
    while time.time() - began < args.hour * 60:
        HEARTBEAT.touch()
        now, why, found = time.time(), [], processes()
        trees = builds(found)
        for pid, members in trees.items():
            used = sum(found[member][2] for member in members)
            before = moved.get(pid)
            if before is None or before[0] != members or used - before[1] > 0.5:
                moved[pid] = (members, used, now)
            if str(pid) in args.ignore:
                continue
            names = ", ".join(sorted({found[member][1] for member in members}))
            age, still = (now - found[pid][3]) / 60, (now - moved[pid][2]) / 60
            if age > args.old:
                why.append(f"build {pid} is {age:.0f} minutes old: {names}")
            elif still > args.idle:
                why.append(f"build {pid} has used no processor for {still:.0f} minutes: {names}")
        crowded = crowded + 1 if len(trees) > args.most else 0
        if crowded == 3:
            why.append(f"{len(trees)} builds run at once: {', '.join(map(str, trees))}")
        for agent, state, minutes in agents(args.session):
            # One silent for over an hour was stopped, or was looked at before.
            if agent in args.ignore or not args.old < minutes < 60:
                continue
            if state == "works":
                why.append(f"agent {agent} has made no step for {minutes:.0f} minutes")
            elif not trees:
                why.append(f"agent {agent} has waited {minutes:.0f} minutes and no build runs")
        for drive, least in (("F:/", 5), ("C:/", 9)):
            free = shutil.disk_usage(drive).free / 2**30
            if free < least:
                why.append(f"drive {drive[0]} has {free:.1f} GB free")
        if why:
            print("LOOK: " + "\nLOOK: ".join(why))
            return
        time.sleep(args.every)
    print("nothing looked stuck; start the watch again while subagents work")


if __name__ == "__main__":
    main()
