"""Runs NVDA over a world, and prints what it says, one JSON value a line.

Usage: python run.py <world.jsonl>, with Python 3.13. It exits with 1 when NVDA asked for anything the run could not
answer.
"""

import json
import os
import sys
from pathlib import Path

import boot


#: How many of the world's misses came as NVDA started over a recording.
_starting = 0


def _started() -> None:
	"""Forgets what NVDA missed as it started over a recording, which lacks some of what a starting reader asks."""
	import queueHandler
	import world
	from misses import misses

	def forget():
		global _starting
		_starting = len(world.call("misses"))
		misses.clear()

	# After the event that reports the first focus, which NVDA has queued by now.
	queueHandler.queueFunction(queueHandler.eventQueue, forget)


def start(text: str) -> None:
	"""NVDA, started over a world, with its main loop still to run: over a recording, once its live reader was ready."""
	boot.prepare()
	import world

	world.open_world(text)
	import clock

	readers = [entry["reader"] for entry in map(json.loads, text.splitlines()) if "reader" in entry]
	ready = [reader["t"] for reader in readers if reader["event"] == "ready"]
	if ready:
		clock.advance(ready[0])
		while world.call(next=clock.now) is not None:
			pass
	boot.start()
	if ready:
		import core

		core.postNvdaStartup.register(_started)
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
	for missed in world.call("misses")[_starting:]:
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
