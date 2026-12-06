"""Compares NVDA's runs alone with its runs beside the event recorder, step by step.

Usage: python -I compare.py <runs folder>

The runs folder holds a folder per scenario, and in it a folder per run, copied
from `target/e2e-artifacts/<scenario>-nvda-<run>` as `cargo xtask scenario nvda`
left it and renamed `<batch>-<run>`, such as `a-alone-1` or `b-2`. In a run
named `alone` the recorder read nothing. Each run's folder keeps the
`timeline.txt` and `log.txt` every run writes, the alone runs and failed runs
included, and a recorded run's `world.jsonl`, which names what each step
waits for.

Per body step and run it prints:

- what NVDA asked to say, from the helper's log, with the run's own token
  written as `{run}`;
- the time to first speech: from the step's first key reaching NVDA's
  keyboard hook to NVDA's first request to speak, both from the helper's log
  (`log.txt`, whose times count 100 ns);
- for a step that waits for the caret, the time from the last key-down NVDA
  sent on to the application to that request.

NVDA's caret watch polls until the caret moves or `caretMoveTimeoutMs` passes,
100 ms by default (`nvda/source/config/configSpec.py`, `caretMoveTimeoutMs`),
counted from just after the key is sent on (`nvda/source/editableText.py`,
`_hasCaretMoved`), and speaks either way. NVDA logs a timeout only at debug
level, which the runs do not use, so a caret step whose speech was asked for
100 ms or more after its key was sent on is counted as a timeout.

The verdict, as `docs/roadmap/skeleton.md` sets it: the speech is equal in
every run, and, per step, the mean time to first speech of the runs beside the
recorder differs from the alone runs' mean by less than the alone runs' spread
(slowest less fastest).
"""

import json
import re
import statistics
import sys
from pathlib import Path

CARET_TIMEOUT_MS = 100
TICKS_PER_MS = 10_000
RELEASED = 0x80
TOKEN = re.compile(r'"verbatim-e2e-[^"]*-([0-9a-z]+)"')
ENTRY = re.compile(r"at: (\d+),\s+did: (\w+)(?:\(\s*([^)]*)\))?")


def body(runs: list[Path]) -> list[dict]:
	"""The body's steps, from the first recorded run's world, or its step
	lines alone (`steps.jsonl`), as the experiment's folder keeps them."""
	for run in runs:
		for world in (run.joinpath("world.jsonl"), run.joinpath("steps.jsonl")):
			if not world.is_file():
				continue
			lines = (json.loads(line) for line in world.read_text(encoding="utf-8").splitlines() if line.strip())
			return [line["step"] for line in lines if "step" in line and line["step"]["part"] == "body"]
	raise SystemExit(f"no recorded run among {runs}")


def log(run: Path) -> list[tuple[int, str, str]]:
	"""The helper's entries: when, what, and its arguments."""
	text = run.joinpath("log.txt").read_text(encoding="utf-8")
	return [(int(at), kind, " ".join((args or "").split())) for at, kind, args in ENTRY.findall(text)]


def timed(run: Path, count: int) -> list[dict]:
	"""The body's first `count` steps' times and speech."""
	entries = log(run)
	timeline = run.joinpath("timeline.txt").read_text(encoding="utf-8")
	token = TOKEN.search(timeline).group(1)
	# The timeline counts milliseconds from the helper's first request to
	# speak.
	origin = next(at for at, kind, _ in entries if kind == "Say")
	actions = []
	for line in timeline.splitlines():
		offset, _, what = line.partition("ms ")
		if not what.startswith("nvda "):
			actions.append((origin + int(offset.lstrip("+")) * TICKS_PER_MS, what))
	# The body's actions are its keys and text; a fixture's actions come
	# before them, and a failed run stops short of the last.
	steps = [action for action in actions if action[1].startswith(("keys ", "text "))][:count]
	measured = []
	for index, (start, what) in enumerate(steps):
		end = steps[index + 1][0] if index + 1 < len(steps) else None
		within = [entry for entry in entries if entry[0] >= start - 2 * TICKS_PER_MS and (end is None or entry[0] < end)]
		keys = [at for at, kind, _ in within if kind == "Key"]
		says = [at for at, kind, _ in within if kind == "Say"]
		# Each text as spoken: unquoted, its run token as `{run}`, and the
		# white space at its ends, which is not spoken, dropped, as
		# `nvda.txt` writes it.
		spoken = [
			json.loads(args.split(", ", 1)[1].rstrip(",")).replace(token, "{run}").strip()
			for _, kind, args in within
			if kind == "Say"
		]
		first = says[0] if says else None
		sent = [
			at
			for at, kind, args in within
			if kind == "Resent" and first is not None and at < first and not int(args.split(",")[1]) & RELEASED
		]
		measured.append({
			"action": what,
			"said": spoken,
			"first": None if first is None or not keys else (first - keys[0]) / TICKS_PER_MS,
			"sent": None if not sent else (first - sent[-1]) / TICKS_PER_MS,
		})
	return measured


def main(folder: Path) -> int:
	passed = True
	for scenario in sorted(path for path in folder.iterdir() if path.is_dir()):
		runs = sorted(path for path in scenario.iterdir() if path.joinpath("log.txt").is_file())
		steps = body(runs)
		times = {run.name: timed(run, len(steps)) for run in runs}
		print(f"# {scenario.name}\n")
		for index, heading in enumerate(steps):
			present = [run for run in runs if index < len(times[run.name])]
			caret = heading["until"].startswith("caret")
			print(f'## step {heading["n"]}: {heading["action"]} {heading["target"]}, until {heading["until"]}\n')
			for run in present:
				step = times[run.name][index]
				first = "none" if step["first"] is None else f'{step["first"]:.1f} ms'
				sent = ""
				if caret and step["sent"] is not None:
					timeout = ", the caret watch timed out" if step["sent"] >= CARET_TIMEOUT_MS else ""
					sent = f'; sent on to speech {step["sent"]:.1f} ms{timeout}'
				print(f'- {run.name} ({step["action"]}): first speech {first}{sent}; said {step["said"]}')
			same = len({tuple(times[run.name][index]["said"]) for run in present}) == 1
			alone = [times[run.name][index]["first"] for run in present if "alone" in run.name]
			beside = [times[run.name][index]["first"] for run in present if "alone" not in run.name]
			if None in alone + beside:
				within = False
				print(f"\nspeech equal: {same}; times compared: no, a run has no time to first speech\n")
			else:
				spread = max(alone) - min(alone)
				difference = abs(statistics.mean(beside) - statistics.mean(alone))
				within = difference < spread
				print(
					f"\nspeech equal: {same}; alone mean {statistics.mean(alone):.1f} ms, spread {spread:.1f} ms; "
					f"beside the recorder mean {statistics.mean(beside):.1f} ms; difference {difference:.1f} ms; "
					f"within the spread: {within}\n"
				)
			passed &= same and within
	print("PASS" if passed else "FAIL")
	return 0 if passed else 1


if __name__ == "__main__":
	sys.exit(main(Path(sys.argv[1])))
