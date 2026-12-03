"""Runs NVDA over a world, and prints what it says, one JSON value a line.

Usage: python run.py <world.jsonl>, with NVDA_SOURCE naming the `source` folder of NVDA's pinned submodule.
"""

import json
import os
import sys
from pathlib import Path

import boot


def run(text: str, after: int = 2_000_000) -> dict:
	"""NVDA's speech over a world, up to some time after its last line, with every miss."""
	boot.prepare()
	import world

	world.open_world(text)
	boot.start()
	import clock
	import events
	import mainloop
	import speaker
	from misses import misses

	events.markers.append(lambda kind, what: speaker.said.append({"t": clock.now, "kind": kind, **what}))
	times = [line for entry in map(json.loads, text.splitlines()[1:]) for line in entry.values()]
	mainloop.run(max(line.get("t", line.get("t0")) for line in times) + after)
	world.call(finish=clock.now)
	for missed in world.call("misses"):
		misses.setdefault(json.dumps(missed), "the world")
	return {"said": speaker.said, "misses": misses, "failures": [repr(failure) for failure in clock.failures]}


if __name__ == "__main__":
	answer = run(Path(sys.argv[1]).read_text(encoding="utf-8"))
	for said in answer["said"]:
		print(json.dumps(said))
	for what in ("misses", "failures"):
		print(json.dumps({what: answer[what]}))
	sys.stdout.flush()
	# NVDA's threads wait on the simulated clock, which has stopped.
	os._exit(bool(answer["misses"] or answer["failures"]))
