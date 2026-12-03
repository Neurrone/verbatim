"""Runs NVDA over a world, and prints what it says, one JSON value a line.

Usage: python run.py <world.jsonl>, with NVDA_SOURCE naming the `source` folder of NVDA's pinned submodule. It exits
with 1 when NVDA asked for anything the run could not answer.
"""

import json
import os
import sys
from pathlib import Path

import boot


def start(text: str) -> None:
	"""NVDA, started over a world, with its main loop still to run."""
	boot.prepare()
	import world

	world.open_world(text)
	boot.start()
	import clock
	import events
	import speaker

	events.markers.append(lambda kind, what: speaker.said.append({"t": clock.now, "kind": kind, **what}))


def run(text: str, after: int = 2_000_000) -> dict:
	"""NVDA's speech over a world, up to some time after its last line, with every miss."""
	start(text)
	import clock
	import mainloop
	import speaker
	import world
	from misses import misses

	times = [line for entry in map(json.loads, text.splitlines()[1:]) for line in entry.values()]
	mainloop.run(max(line.get("t", line.get("t0")) for line in times) + after)
	world.call(finish=clock.now)
	for missed in world.call("misses"):
		misses.setdefault(json.dumps(missed), "the world")
	return {"said": speaker.said, "misses": misses, "failures": [repr(failure) for failure in clock.failures]}


def leave(code: int) -> None:
	"""Ends the process: NVDA's threads wait on the simulated clock, which has stopped."""
	sys.stdout.flush()
	boot.folder.cleanup()
	os._exit(code)


if __name__ == "__main__":
	answer = run(Path(sys.argv[1]).read_text(encoding="utf-8"))
	for said in answer["said"]:
		print(json.dumps(said))
	for what in ("misses", "failures"):
		print(json.dumps({what: answer[what]}))
	leave(bool(answer["misses"] or answer["failures"]))
