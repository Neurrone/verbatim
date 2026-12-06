"""NVDA's own logic as a reference for what NVDA says: NVDA as a library, in one thread, given a world's events and
keys one at a time, in the recording's order, with what NVDA's other threads would do run between them.

Usage: python oracle.py <world.jsonl> [nvda.txt], with Python 3.13. With `nvda.txt`, it compares each step's `say`
lines with what live NVDA said in the run the world was recorded in, and exits with 1 when one differs.
"""

import json
import re
import sys
import threading
import time
from pathlib import Path

import boot
import run

#: What NVDA asked to say, what it was heard to the end of, and the world's markers, in order.
said: list[dict] = []
#: How the speech files write a run's token (`crates/verbatim-scenario/src/scenario.rs`, `RUN`).
RUN = "{run}"
#: The real clock, which the simulated one replaces as NVDA starts.
_real_counter = time.perf_counter


# The live capture's own marks (`crates/verbatim-e2e/nvda/verbatimCapture.py`): each sequence with text ends in a
# callback, whose call says it was heard to its end.

_spoken = 0


def _text(sequence) -> str:
	return " ".join(item for item in sequence if isinstance(item, str))


def _mark_end(speechSequence):
	global _spoken
	if not _text(speechSequence).strip():
		return speechSequence
	_spoken += 1
	number = _spoken
	from speech.commands import CallbackCommand

	end = CallbackCommand(lambda: _note("said", n=number), name=f"oracle {number}")
	end.number = number
	return [*speechSequence, end]


def _on_speech(speechSequence, **_):
	for item in speechSequence:
		if getattr(item, "number", None) is not None:
			_note("say", n=item.number, text=_text(speechSequence))


def _note(kind: str, **what) -> None:
	import clock

	said.append({"t": clock.now, "kind": kind, **what})


def _refuse_thread(thread, *_, **__):
	from misses import miss

	raise miss(f"a thread started: {thread.name}")


def start(text: str) -> None:
	"""NVDA, started over a world as `run.start` starts it, with no thread of its own."""
	boot.prepare()
	threading.Thread.start = _refuse_thread
	import world

	world.open_world(text)
	import clock

	ready = [entry["reader"]["t"] for entry in map(json.loads, text.splitlines()) if entry.get("reader", {}).get("event") == "ready"]
	if ready:
		clock.advance(ready[0])
		while world.call(next=clock.now) is not None:
			pass
	boot.start(threaded=False)
	import core
	import events
	import speech.extensions
	import winInputHook

	clock.wait = _wait
	if ready:
		core.postNvdaStartup.register(run._started)
	speech.extensions.filter_speechSequence.register(_mark_end)
	speech.extensions.pre_speech.register(_on_speech)
	# A key NVDA sends reaches its hook while NVDA waits for it there (`keyboardHandler.KeyboardInputGesture.send`).
	events.injected = lambda key: events.hooked(key, winInputHook.keyboardHook)


def settle() -> None:
	"""Runs everything that is due now, one thing at a time: what the UI Automation handler's thread was given, a
	call Windows makes, a posted call or a timer, the core pump NVDA asked for, and a mark the synthesizer reached."""
	import core
	import mainloop
	import speaker
	import UIAHandler
	from logHandler import log

	work = UIAHandler.handler.MTAThreadQueue
	while True:
		if work:
			# As `UIAHandler.UIAHandler.MTAThreadFunc` runs it.
			try:
				work.pop(0)()
			except Exception:
				log.error("Exception in function queued to UIA MTA thread", exc_info=True)
		elif mainloop._step():
			pass
		elif core._pump.pending != core._PumpPending.NONE:
			core._pump.Stop()
			core._pump.Notify()
		elif speaker.synthesizer.reached():
			speaker.synthesizer.report()
		else:
			return


def deliver(item: dict) -> None:
	"""One thing the world released, given to NVDA as Windows gives it."""
	import events
	import uia
	import winInputHook

	((kind, what),) = item["what"].items()
	if kind == "key":
		if not what["flags"] & 0x80:
			events._chars[what["vk"]] = what["chars"]
		events.hooked(what, winInputHook.keyboardHook)
	elif kind != "event":
		_note(kind, **what)
	elif "uia" in what[1]["kind"]:
		from misses import Miss

		try:
			uia.deliver(what[0], what[1]["kind"]["uia"])
		except Miss:
			# Whether the event reaches NVDA's handler is not known, which the miss already says; the run goes on.
			pass
	else:
		events._win(what[1]["kind"]["win"])


def _wait(ready=None, until=None) -> None:
	"""`clock.wait` with no other thread. While NVDA's one thread waits, as `editableText._hasCaretMoved` does between
	its looks at the caret, the world releases what comes meanwhile and it goes where Windows would send it: a key to
	NVDA's hook and a UI Automation event to its handler, whose threads would take them at once, and a WinEvent to
	the calls Windows makes once the thread looks for messages. The synthesizer reaches its marks meanwhile too."""
	import clock
	import speaker
	import world
	from misses import miss

	synthesizer = speaker.synthesizer
	while not (ready is not None and ready()) and not (until is not None and clock.now >= until):
		item = world.call(next=clock.now)
		if item is not None:
			deliver(item)
			continue
		if synthesizer is not None and synthesizer.reached():
			synthesizer.report()
			continue
		dues = (world.call(next_due=clock.now), synthesizer and synthesizer.due(), until)
		later = [due for due in dues if due is not None and due > clock.now]
		if not later:
			raise miss("NVDA's thread waits for something that never comes")
		clock.advance(min(later))


def replay(text: str, after: int = 2_000_000) -> dict:
	"""NVDA's speech over a world, up to some time after its last line, with every miss."""
	start(text)
	import clock
	import mainloop
	import speaker
	import world
	from misses import misses

	times = [line for entry in map(json.loads, text.splitlines()[1:]) for line in entry.values()]
	end = max(line.get("t", line.get("t0")) for line in times) + after
	while True:
		settle()
		item = world.call(next=clock.now)
		if item is not None:
			deliver(item)
			continue
		dues = (world.call(next_due=clock.now), mainloop._due(), speaker.synthesizer.due())
		later = [due for due in dues if due is not None and due > clock.now]
		if not later or min(later) > end:
			break
		clock.advance(min(later))
	world.call(finish=clock.now)
	if speaker.synthesizer is not None:
		speaker.synthesizer.unended()
	for missed in world.call("misses")[run._starting :]:
		misses.setdefault(json.dumps(missed), "the world")
	return {"said": said, "misses": misses, "failures": []}


def token(text: str, scenario: str) -> str:
	"""The token of the run that made a recording, which its windows' titles end in (`verbatim-scenario-replay`,
	`report.rs`, `token`)."""
	names = re.findall(rf"verbatim-e2e-{re.escape(scenario)}-([A-Za-z0-9-]+)", text)
	tokens = {name.rsplit("-", 1)[-1] for name in names}
	if len(tokens) != 1:
		raise ValueError(f"the recording has not one run's token, but {sorted(tokens)}")
	return tokens.pop()


def without_token(text: str, token: str) -> str:
	"""`text` with the run's token written `{run}`, found as written and as spoken, with spaces inside it
	(`crates/verbatim-scenario/src/speech.rs`, `without_token`)."""
	out, at = [], 0
	while at < len(text):
		end, found = at, True
		for index, wanted in enumerate(token):
			while index > 0 and end < len(text) and text[end] == " ":
				end += 1
			if end >= len(text) or text[end] != wanted:
				found = False
				break
			end += 1
		if found:
			out.append(RUN)
			at = end
		else:
			out.append(text[at])
			at += 1
	return "".join(out)


def heard(words: str) -> str:
	"""A line with any run of spaces as one (`verbatim-scenario-replay`, `report.rs`, `heard`)."""
	return re.sub(" +", " ", words)


def steps(said: list[dict], token: str) -> list[list[str]]:
	"""Each step's lines, `say` or `cut` as the live capture writes them (`crates/verbatim-e2e/src/nvda_capture.rs`)."""
	ended = {one["n"] for one in said if one["kind"] == "said"}
	found = []
	for one in said:
		if one["kind"] == "step":
			found.append([])
		elif one["kind"] == "say" and found:
			kind = "say" if one["n"] in ended else "cut"
			found[-1].append(f"{kind} {heard(without_token(one['text'].strip(), token))}")
	return found


def live(text: str, number: int) -> list[list[str]]:
	"""Each step's lines in `nvda.txt`, for run `number`."""
	found, run_number = [], None
	for line in text.splitlines():
		if line.startswith("step "):
			found.append([])
			run_number = None
		elif line in ("run 1", "run 2"):
			run_number = int(line[-1])
		elif found and line.split(" ", 1)[0] in ("say", "cut") and run_number in (None, number):
			kind, words = line.split(" ", 1)
			words = json.loads(words) if words.startswith('"') else words
			found[-1].append(f"{kind} {heard(words)}")
	return found


def compare(ours: list[list[str]], theirs: list[list[str]]) -> list[str]:
	"""Each step whose `say` lines differ, with both sides' lines."""
	differ = []
	for number, (mine, nvda) in enumerate(zip(ours, theirs, strict=True), 1):
		if [line for line in mine if line.startswith("say ")] != [line for line in nvda if line.startswith("say ")]:
			differ.append(f"step {number}: NVDA {nvda}, the reference {mine}")
	return differ


def _print() -> int:
	world_path = Path(sys.argv[1])
	text = world_path.read_text(encoding="utf-8")
	nvda = Path(sys.argv[2]).read_text(encoding="utf-8") if len(sys.argv) > 2 else None
	number = int(world_path.stem.rsplit("-", 1)[-1]) if nvda else None
	began = _real_counter()
	answer = replay(text)
	took = _real_counter() - began
	ours = steps(answer["said"], token(text, world_path.parent.name))
	for number_of, lines in enumerate(ours, 1):
		print(f"step {number_of}")
		for line in lines:
			print(f"  {line}")
	print(json.dumps({"misses": answer["misses"]}))
	failed = bool(answer["misses"])
	if nvda is not None:
		differ = compare(ours, live(nvda, number))
		for line in differ:
			print(f"DIFFERS {line}")
		print("passed" if not differ else "failed")
		failed = failed or bool(differ)
	print(f"took {took:.2f} s")
	return int(failed)


if __name__ == "__main__":
	run.main(_print)
