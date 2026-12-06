"""Counts what the recorder heard and read in each body step of each recorded run.

Usage: python -I counts.py <runs folder>

The runs folder is laid out as `../compare.py` reads it, with each recorded
run's whole world (`world.jsonl`), as `cargo xtask scenario nvda` wrote it.
For each step, from its `step` line to its `end` line, it prints the UI
Automation events and their distinct senders, the `WinEvent`s, the MSAA
objects read (`msaa` lines) and the elements read (`element` lines). The
worlds are not kept here; `counts.txt` is this script's output over them.
"""

import json
import sys
from pathlib import Path


def counts(world: Path) -> list[dict]:
	steps, step = [], None
	for text in world.read_text(encoding="utf-8").splitlines():
		line = json.loads(text)
		kind, value = next(iter(line.items()))
		if kind == "step" and value["part"] == "body":
			step = {"name": f"{value['action']} {value['target']}", "uia": 0, "senders": set(), "win": 0, "msaa": 0, "element": 0}
			steps.append(step)
		elif kind == "end":
			step = None
		elif step is None:
			continue
		elif kind == "event" and "uia" in value["kind"]:
			step["uia"] += 1
			step["senders"].add(value["kind"]["uia"].get("sender"))
		elif kind == "event":
			step["win"] += 1
		elif kind in ("msaa", "element"):
			step[kind] += 1
	return steps


def main(folder: Path) -> None:
	for world in sorted(folder.glob("*/*/world.jsonl")):
		steps = counts(world)
		parts = (
			f"{step['name']}: UI Automation events {step['uia']} from {len(step['senders'])} senders, "
			f"WinEvents {step['win']}, MSAA objects {step['msaa']}, elements {step['element']}"
			for step in steps
		)
		print(f"{world.parent.parent.name} {world.parent.name}: " + "; ".join(parts))


if __name__ == "__main__":
	main(Path(sys.argv[1]))
