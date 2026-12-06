"""Prints what NVDA does in each step of a world: what it says, the functions of its own that it runs, and what it
reads, each in the order it first happens. Read it before porting or recording a behaviour.

Usage: python trace.py <world> [step number], with Python 3.13, the world a file's path or a name in `worlds.py`.
It shows the code that ran for this world only: read the functions it names for what they do in others.
"""

import json
import sys
import threading
from pathlib import Path

import run
import worlds

SOURCE = "/nvda/source/"
#: How NVDA runs, rather than what it decides.
PLUMBING = (
	"baseObject.py", "comInterfaces/", "config/", "extensionPoints/", "garbageHandler.py", "logHandler.py",
	"monkeyPatches/", "utils/", "winBindings/",
)


def trace(text: str) -> list[dict]:
	"""Each step, with what NVDA ran, read and said until the next."""
	run.start(text)
	import clock
	import events
	import mainloop
	import speaker

	steps = []

	def called(frame, event, _):
		if event != "call" or not steps:
			return
		before, _, name = frame.f_code.co_filename.replace("\\", "/").rpartition(SOURCE)
		if before and not name.startswith(PLUMBING):
			steps[-1]["ran"][f"{name} {frame.f_code.co_qualname}"] = None
		elif frame.f_code.co_name == "_read" and frame.f_code.co_filename.endswith("world.py"):
			given = frame.f_locals["arguments"]
			what = " ".join(str(given[key]) for key in given if key not in ("access", "cached"))
			steps[-1]["read"][f"{frame.f_locals['name']} {what}"] = None

	def marked(kind, what):
		if kind == "step":
			steps.append({"step": what, "ran": {}, "read": {}, "from": len(speaker.said)})

	events.markers.append(marked)
	threading.setprofile_all_threads(called)
	sys.setprofile(called)
	times = [line for entry in map(json.loads, text.splitlines()[1:]) for line in entry.values()]
	mainloop.run(max(line.get("t", line.get("t0")) for line in times) + 2_000_000)
	sys.setprofile(None)
	threading.setprofile_all_threads(None)
	for step, after in zip(steps, steps[1:] + [{"from": len(speaker.said)}]):
		step["said"] = [one["text"] for one in speaker.said[step["from"] : after["from"]] if one["kind"] == "queued"]
	return steps


def _print() -> None:
	wanted = sys.argv[2:3]
	made = getattr(worlds, sys.argv[1], None)
	for step in trace(made().text() if made else Path(sys.argv[1]).read_text(encoding="utf-8")):
		if wanted and str(step["step"]["n"]) != wanted[0]:
			continue
		print(f"Step {step['step']['n']}: {step['step']['action']} {step['step']['target']}")
		for title in ("said", "ran", "read"):
			print(f"  {title}:")
			for line in step[title]:
				print(f"    {line}")


if __name__ == "__main__":
	run.main(_print)
