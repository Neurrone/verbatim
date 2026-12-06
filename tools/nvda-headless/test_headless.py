"""The harness's rules (`docs/design/rewrite/design.md`, "Harness rules"), and NVDA's speech against its live captures.

Run with Python 3.13: `python -m unittest` in this folder. Each world and each probe has a process of its own.
"""

import functools
import json
import subprocess
import sys
import unittest
from pathlib import Path

import run
import worlds

HERE = Path(__file__).parent
CAPTURES = HERE.parents[1] / "crates" / "verbatim-core" / "tests" / "fixtures"


def _ran(code: str, stdin: str = "", limit: int = run.LIMIT) -> subprocess.CompletedProcess:
	"""Runs code as the tools run theirs."""
	whole = (
		f"import json, sys, run\nrun.LIMIT = {limit}\ntext = sys.stdin.read()\n"
		"run.main(lambda: exec(sys.argv[1], globals()))"
	)
	return subprocess.run(
		[sys.executable, "-X", "utf8", "-c", whole, code], cwd=HERE, input=stdin, capture_output=True, encoding="utf-8",
	)


def _lines(code: str, stdin: str) -> list[dict]:
	ran = _ran(code, stdin)
	if ran.returncode:
		raise AssertionError(ran.stderr)
	return json.loads(ran.stdout)


def helped(world: worlds.World, helper: str) -> str:
	"""A world with NVDA's in-process helper registered in every process, or absent from each."""
	for line in world.lines:
		if "process" in line:
			line["process"]["helper"] = helper
	return world.text()


@functools.cache
def heard(name: str, before: str = "", helper: str = "absent") -> list[dict]:
	"""What NVDA said over a world, which answered everything it asked."""
	code = f"import boot\n{before}\nprint(json.dumps(run.run(text)))"
	answer = _lines(code, helped(getattr(worlds, name)(), helper))
	if answer["misses"] or answer["failures"]:
		raise AssertionError(json.dumps([answer["misses"], answer["failures"]], indent=1))
	return answer["said"]


def probe(code: str, **header) -> tuple:
	"""What code run inside a started NVDA put in `answer`, with the misses it caused."""
	world = worlds.desktop()
	world.lines[0]["header"].update(header)
	# What the probes have the synthesizer say.
	world.said(("ten", 180_000), ("ten", 180_000), ("twelve", 360_000))
	whole = (
		"run.start(text)\nimport clock, mainloop, speaker\nfrom misses import Miss, misses\nmainloop.run(1_500_000)\n"
		f"answer = []\n{code}\nprint(json.dumps([answer, list(misses)]))"
	)
	return tuple(_lines(whole, world.text()))


def steps(said: list[dict]) -> list[list[dict]]:
	"""What came in each step, after what came before the first."""
	found = [[]]
	for one in said:
		if one["kind"] == "step":
			found.append([])
		else:
			found[-1].append(one)
	return found


def spoken(step: list[dict]) -> list[str]:
	return [one["text"] for one in step if one["kind"] == "queued"]


def captured(name: str) -> list[list[str]]:
	"""A live capture's speech and its cuts, by step, without the step that opened the application."""
	found = []
	for line in (CAPTURES / name).read_text(encoding="utf-8").splitlines()[1:]:
		entry = json.loads(line)
		if "label" in entry:
			found.append([])
		else:
			found[-1].append(entry["text"])
	return found[1:]


class Captures(unittest.TestCase):
	"""NVDA headless says what the live NVDA was recorded saying."""

	maxDiff = None

	def check(self, world: str, capture: str, unsettled: str | None = None):
		"""Compares every utterance but the unsettled one, in whose place NVDA headless may say anything."""
		# The live NVDA had its in-process helper, without which these say the same.
		self.assertEqual(heard(world, helper="registered"), heard(world))
		said = [
			[one.get("text", one["kind"]) for one in step if one["kind"] in ("queued", "cancel")]
			for step in steps(heard(world))[1:]
		]
		live = captured(capture)
		if unsettled is not None:
			[step] = [number for number, texts in enumerate(live) if unsettled in texts]
			place = live[step].index(unsettled)
			del live[step][place], said[step][place]
		self.assertEqual(said, live)

	def test_file_explorer_by_ui_automation(self):
		self.check("explorer", "f5-address-tab.jsonl")

	def test_the_run_dialog_by_msaa(self):
		# No match is claimed for the utterance with the dialog's text. The captured dialog, which `rundll32` opened, said "Run DLL", where
		# its template in `shell32.dll` has the prompt. "Run DLL" is how NVDA says a text "RunDLL" (`builtin.dic` line 2),
		# a string `rundll32` holds, but only a recording of the dialog can tell which of its controls has it.
		self.check("run_dialog", "run_dialog_tab/run-tab-1.jsonl", unsettled="Run  dialog  Run DLL")

	def test_caret_and_review_keys_in_notepad(self):
		self.check("notepad", "s10-review-words-notepad.jsonl")


class Endings(unittest.TestCase):
	"""However a run ends, its process does too."""

	def test_a_run_that_fails_leaves_nothing(self):
		ran = _ran(
			"import threading, boot\n"
			"print(boot.folder.name)\n"
			"threading.Thread(target=threading.Event().wait).start()\n"
			"raise ValueError('lost')",
		)
		self.assertEqual(ran.returncode, 1)
		self.assertIn("ValueError: lost", ran.stderr)
		self.assertFalse(Path(ran.stdout.strip()).exists())

	def test_a_deadlock_ends_at_the_limit(self):
		ran = _ran(
			"import threading, boot\n"
			"print(boot.folder.name, flush=True)\n"
			"lock = threading.Lock()\n"
			"lock.acquire()\n"
			"lock.acquire()",
			limit=1,
		)
		self.assertEqual(ran.returncode, 1)
		self.assertIn("Timeout (0:00:01)!", ran.stderr)
		self.assertFalse(Path(ran.stdout.strip()).exists())


class Recordings(unittest.TestCase):
	"""A recording of a reader that started while it was made."""

	def test_nvda_starts_when_the_recorded_reader_was_ready(self):
		world = worlds.explorer()
		first = next(at for at, line in enumerate(world.lines) if "step" in line)
		world.lines.insert(first, {"reader": {"t": 1_000_000, "reader": "nvda", "event": "ready"}})
		answer = _lines(
			"import boot\n"
			"began, real = [], boot.start\n"
			"def ask(pid):\n"
			"	import world\n"
			"	from misses import Miss\n"
			"	try: world.read('process', pid=pid)\n"
			"	except Miss: pass\n"
			"def start():\n"
			"	real()\n"
			"	import clock, wx\n"
			"	began.append(clock.now)\n"
			"	ask(1)\n"
			"	wx.CallLater(500, ask, 2)\n"
			"boot.start = start\n"
			"answer = run.run(text)\n"
			"print(json.dumps([began, list(answer['misses']), answer['failures']]))",
			world.text(),
		)
		# What it missed as it started is left out.
		missed = [
			"world: process {'pid': 2}: never_recorded",
			'{"now": 1500000, "step": null, "what": {"read": {"process": {"pid": 2}}}, "why": "never_recorded"}',
		]
		self.assertEqual(answer, [[1_000_000], missed, []])


class Rules(unittest.TestCase):
	"""Each rule by its number in the design."""

	maxDiff = None

	def test_01_a_delayed_call_and_a_guarded_command_run(self):
		lock = steps(heard("typing"))[3]
		self.assertEqual([(one["t"], one["text"]) for one in lock if one["kind"] == "queued"], [(6_090_000, "caps lock on")])
		answer, misses = probe(
			"from gui.blockAction import Context, when\n"
			"answer = when(Context.SECURE_MODE, Context.MODAL_DIALOG_OPEN)(lambda: 'ran')()",
		)
		self.assertEqual((answer, misses), ("ran", []))

	def test_02_what_is_not_simulated_is_a_miss(self):
		answer, misses = probe(
			"import comtypes, ctypes, wx, logHandler, UIAHandler, winBindings.user32\n"
			"for call in (wx.Frame, lambda: ctypes.windll.user32.GetCursorPos(None), lambda: getattr(wx, 'GetMousePosition')()):\n"
			"	try: call()\n"
			"	except Miss as miss: answer.append(str(miss))\n"
			"try: UIAHandler.handler.clientObject.GetRootElement().FindFirst(1, None)\n"
			"except comtypes.COMError as error: answer.append(error.hresult)\n"
			"logHandler.log.error('lost')",
		)
		refused = [
			"wx.Frame: not simulated",
			"user32.GetCursorPos: not in the world, and not on the pass-through list",
			"wx.GetMousePosition: not simulated",
		]
		self.assertEqual(answer, [*refused, 0x80004001 - 2**32])
		self.assertEqual(misses, [*refused, "COM: IUIAutomationElement.FindFirst is not in the harness", "logged: lost"])

	def test_03_a_function_of_its_arguments_alone_is_real(self):
		answer, misses = probe(
			"import ctypes, NVDAHelper.localLib as lib\n"
			"start, end = ctypes.c_int(), ctypes.c_int()\n"
			"lib.calculateWordOffsets('one two', 7, 5, ctypes.byref(start), ctypes.byref(end))\n"
			"answer = [start.value, end.value]",
		)
		self.assertEqual((answer, misses), ([4, 7], []))

	def test_04_nothing_reaches_this_machine(self):
		answer, misses = probe(
			"import socket, subprocess, winreg\n"
			"for call in (lambda: open(r'C:\\Windows\\win.ini'), lambda: subprocess.run(['no such program']), socket.gethostname,\n"
			"	lambda: winreg.OpenKey(winreg.HKEY_CURRENT_USER, 'Software')):\n"
			"	try: call()\n"
			"	except Exception as error: answer.append(str(error))\n"
			"import winVersion\n"
			"version = winVersion.getWinVer()\n"
			"answer.append([version.build, version.processorArchitecture])",
			windows_build=22631, display_version="23H2",
		)
		refused = [
			r"the live machine: open C:\Windows\win.ini",
			"the live machine: subprocess.Popen None",
			"the live machine: socket.gethostname ",
			"registry: Software",
		]
		self.assertEqual((answer, misses), ([*refused, [22631, "AMD64"]], refused))

	def test_04_the_locale_is_the_worlds(self):
		code = (
			"import languageHandler as l\n"
			"for ask in (l.useImperialMeasurements, lambda: l.windowsLCIDToLocaleName(0x400), l.getWindowsLanguage,\n"
			"	lambda: l.getLanguageDescription('fr')):\n"
			"	try: answer.append(ask())\n"
			"	except Miss as miss: answer.append(str(miss))"
		)
		self.assertEqual(probe(code), ([False, "en_GB", "en_GB", "French"], []))
		self.assertEqual(probe(code, locale="en-US"), ([True, "en_US", "en_US", "French"], []))
		missed = "locale: names in the Windows language of de-DE"
		self.assertEqual(probe(code, locale="de-DE"), ([False, "de_DE", "de_DE", missed], [missed]))

	def test_05_the_pump_is_nvdas(self):
		answer, misses = probe(
			"import core, IAccessibleHandler, JABHandler, braille, mouseHandler, queueHandler, vision\n"
			"from winAPI import sessionTracking\n"
			"def note(module):\n"
			"	real = module.pumpAll\n"
			"	def pumpAll():\n"
			"		answer.append([clock.now - start, module.__name__])\n"
			"		real()\n"
			"	module.pumpAll = pumpAll\n"
			"start = clock.now\n"
			"for module in (JABHandler, IAccessibleHandler, queueHandler, mouseHandler, braille, vision, sessionTracking):\n"
			"	note(module)\n"
			"core.requestPump()\n"
			"mainloop.run(start + 100_000)\n"
			"start = clock.now\n"
			"core.requestPump()\n"
			"core.requestPump(immediate=True)\n"
			"mainloop.run(start + 100_000)",
		)
		order = [
			"JABHandler", "IAccessibleHandler", "queueHandler", "mouseHandler", "braille", "vision",
			"winAPI.sessionTracking",
		]
		self.assertEqual((answer, misses), ([[at, name] for at in (10_000, 0) for name in order], []))

	def test_06_every_timer_is_on_the_one_clock(self):
		answer, misses = probe(
			"import threading, time, wx, core\n"
			"start, began = clock.now, time.time()\n"
			"note = lambda name: answer.append([name, clock.now - start, round(time.time() - began, 6)])\n"
			"wx.CallLater(20, note, 'wx.CallLater')\n"
			"core.callLater(25, note, 'core.callLater')\n"
			"threading.Timer(0.03, note, ['threading.Timer']).start()\n"
			"mainloop.run(start + 100_000)\n"
			"time.sleep(3600)\n"
			"note('time.sleep')",
		)
		# NVDA gives a later call to its pump, which comes 10 ms after.
		times = [
			["wx.CallLater", 20_000, 0.02], ["threading.Timer", 30_000, 0.03], ["core.callLater", 35_000, 0.035],
			["time.sleep", 3_600_100_000, 3600.1],
		]
		self.assertEqual((answer, misses), (times, []))

	def test_07_threads_run_in_a_declared_order(self):
		code = (
			"import threading, time\n"
			"def work(name):\n"
			"	for _ in range(3):\n"
			"		time.sleep(0.01)\n"
			"		answer.append(name)\n"
			"for name in 'abcd':\n"
			"	threading.Thread(target=work, args=name).start()\n"
			"mainloop.run(clock.now + 100_000)"
		)
		self.assertEqual(probe(code), (list("abcdabcdabcd"), []))
		seeded = probe(f"clock.seed(7)\n{code}")
		self.assertNotEqual(seeded, (list("abcdabcdabcd"), []))
		self.assertEqual(seeded, probe(f"clock.seed(7)\n{code}"))

	def test_07_logging_changes_nothing(self):
		logged = "real = boot.start\ndef start():\n	real()\n	import logHandler\n	logHandler.log.setLevel(10)\nboot.start = start"
		self.assertEqual(heard("explorer", logged), heard("explorer"))

	def test_08_speech_and_sounds_are_captured_whole(self):
		capital = [(one["kind"], one.get("speech")) for one in steps(heard("typing"))[2] if one["kind"] != "queued"]
		self.assertEqual(capital, [
			("cancel", None),
			("requested", [
				"SuppressUnicodeNormalizationCommand(True)", "LangChangeCommand ('en_GB')", "PitchCommand(offset=30)",
				"CharacterModeCommand(True)", "A", "PitchCommand()", "EndUtteranceCommand()",
				"CharacterModeCommand(False)", "SuppressUnicodeNormalizationCommand(False)",
			]),
			("delivered", [
				"PitchCommand(offset=30)", "CharacterModeCommand(True)", "LangChangeCommand ('en_GB')", "A",
				"PitchCommand()", "IndexCommand(4)",
			]),
			("index", None),
			("delivered", [
				"CharacterModeCommand(True)", "LangChangeCommand ('en_GB')", "CharacterModeCommand(False)",
				"IndexCommand(5)",
			]),
			("index", None),
		])
		answer, misses = probe(
			"import nvwave, tones\n"
			"from pathlib import Path\n"
			"import boot\n"
			"speaker.said.clear()\n"
			"tones.beep(440, 50)\n"
			"nvwave.playWaveFile(str(boot.INSTALLED / 'waves' / 'start.wav'))\n"
			"answer = [one | ({'file': Path(one['file']).name} if 'file' in one else {}) for one in speaker.said]",
		)
		sounds = [{"kind": "beep", "hz": 440, "length": 50}, {"kind": "wave", "file": "start.wav"}]
		self.assertEqual((answer, misses), ([{"t": 1_500_000, **one} for one in sounds], []))

	def test_09_an_utterance_waits_for_the_one_before(self):
		said = [(one["t"], one["kind"]) for one in steps(heard("explorer"))[8] if one["kind"] in ("delivered", "index")]
		# "Items View  list  " lasts 1.08 s in the world, then NVDA's delayed pump.
		self.assertEqual(said, [(16_510_000, "delivered"), (17_590_000, "index"), (17_600_000, "delivered")])

	def test_09_the_languages_are_espeaks(self):
		self.assertEqual(spoken(steps(heard("french"))[1])[1:], ["Text editor  document  bonjour"])
		answer, misses = probe(
			"import synthDriverHandler\n"
			"synth = synthDriverHandler.getSynth()\n"
			"answer = [synth.voice, synth.language, synth.languageIsSupported('fr_FR'), synth.languageIsSupported('tlh')]",
		)
		self.assertEqual((answer, misses), (["en", "en-gb", True, False], []))

	def test_09_a_pause_holds_the_speech(self):
		answer, misses = probe(
			"import synthDriverHandler\n"
			"from speech.commands import IndexCommand\n"
			"synth = synthDriverHandler.getSynth()\n"
			"synth.cancel()\n"
			"speaker.said.clear()\n"
			"start = clock.now\n"
			"synth.speak(['ten', IndexCommand(1)])\n"
			"mainloop.run(start + 100_000)\n"
			"synth.pause(True)\n"
			"mainloop.run(start + 600_000)\n"
			"synth.pause(False)\n"
			"mainloop.run(start + 1_000_000)\n"
			"answer = [[one['t'] - start, one['kind']] for one in speaker.said]",
		)
		# "ten" lasts 180 ms in the world, and 500 ms of pause.
		self.assertEqual((answer, misses), ([[680_000, "index"]], []))

	def test_09_what_nvda_does_as_an_index_is_due_comes_first(self):
		"""NVDA's main thread acts at the time the first utterance's index is due, before the synthesizer's thread runs."""
		for name, act, expected in (
			("cancel and speak", "synth.cancel(), synth.speak(['twelve', IndexCommand(2)])", [[540_000, 2]]),
			("cancel", "synth.cancel(), wx.CallLater(120, synth.speak, ['ten', IndexCommand(2)])", [[480_000, 2]]),
			("pause", "synth.pause(True), wx.CallLater(500, synth.pause, False)", [[680_000, 1]]),
		):
			with self.subTest(name):
				answer, misses = probe(
					"import synthDriverHandler, wx\n"
					"from speech.commands import IndexCommand\n"
					"synth = synthDriverHandler.getSynth()\n"
					"synth.cancel()\n"
					"speaker.said.clear()\n"
					"start = clock.now\n"
					"synth.speak(['ten', IndexCommand(1)])\n"
					f"wx.CallLater(180, lambda: ({act}))\n"
					"mainloop.run(start + 1_000_000)\n"
					"answer = [[one['t'] - start, one['index']] for one in speaker.said if one['kind'] == 'index']",
				)
				self.assertEqual((answer, misses), (expected, []))

	def test_09_nvda_can_switch_synthesizer(self):
		answer, misses = probe(
			"import synthDriverHandler\n"
			"from speech.commands import IndexCommand\n"
			"for name in ('silence', 'espeak'):\n"
			"	answer.append([synthDriverHandler.setSynth(name), synthDriverHandler.getSynth().name])\n"
			"	mainloop.run(clock.now + 100_000)\n"
			"speaker.said.clear()\n"
			"start = clock.now\n"
			"synthDriverHandler.getSynth().speak(['ten', IndexCommand(1)])\n"
			"mainloop.run(start + 1_000_000)\n"
			"answer += [[one['t'] - start, one['kind']] for one in speaker.said]",
		)
		self.assertEqual((answer, misses), ([[True, "silence"], [True, "espeak"], [180_000, "index"]], []))

	def test_10_nvdas_data_is_the_installed(self):
		answer, misses = probe(
			"import characterProcessing as c\n"
			"answer = c.processSpeechSymbols('en', '\\U0001F600', c.SymbolLevel.SOME).strip()",
		)
		self.assertEqual((answer, misses), ("grinning face", []))

	def test_11_the_native_limiter_merges_what_comes_together(self):
		self.assertEqual(spoken(steps(heard("events"))[2]), ["first", "second"])
		# However long this machine takes to add a batch's events, the limiter's thread starts after the last.
		slow = (
			"import time\n"
			"start, pause = boot.start, time.sleep\n"
			"def slowly():\n"
			"	start()\n"
			"	import uia\n"
			"	deliver = uia.deliver\n"
			"	uia.deliver = lambda *event: (deliver(*event), pause(0.05))\n"
			"boot.start = slowly"
		)
		self.assertEqual(heard("events", slow), heard("events"))

	def test_12_a_live_read_is_of_its_own_time(self):
		self.assertEqual(spoken(steps(heard("quick_focus"))[2]), ["reached  button"])

	def test_13_an_event_nvda_did_not_register_for_does_not_reach_it(self):
		_, _, _, value, range_value = steps(heard("events"))
		self.assertEqual(value, [])
		self.assertEqual([(one["kind"], round(one["hz"])) for one in range_value], [("beep", 333)])

	def test_14_a_key_reaches_the_application_inside_nvdas_poll(self):
		_, _, late, too_late = steps(heard("late_caret"))
		self.assertEqual([[one["t"], one["text"]] for one in late + too_late if one["kind"] == "queued"], [
			[4_100_000, "two"], [6_200_000, "two"],
		])

	def test_15_typed_characters_come_from_where_nvda_takes_them(self):
		words = (
			"real = boot.start\ndef start():\n	real()\n	import config\n"
			"	config.conf['keyboard']['speakTypedWords'] = 2\nboot.start = start"
		)
		# A letter typed with Alt comes from the keyboard hook, but not from the helper, which watches `WM_CHAR`.
		for helper, with_alt, word in (("absent", ["a"], "aa"), ("registered", [], "a")):
			with self.subTest(helper):
				said = steps(heard("typed_word", words, helper))[2:]
				self.assertEqual([spoken(step) for step in said], [["a"], with_alt, [word]])
				self.assertEqual([one["t"] for one in said[0] if one["kind"] == "queued"], [4_020_000])

	def test_15_what_else_nvda_asks_of_its_helper_is_a_miss(self):
		drawn = "nvdahelperlocal.displayModel_getWindowTextInRect: not in the world, and not on the pass-through list"
		browser = "IAccessible2: MozillaWindowClass has it through NVDA's in-process helper, and the world does not"
		for name, missed in (("Plain", drawn), ("MozillaWindowClass", browser)):
			with self.subTest(name):
				answer = _lines("print(json.dumps(run.run(text)))", helped(worlds.childless(name), "registered"))
				self.assertIn(missed, answer["misses"])

	def test_16_a_registered_message_and_staying_awake_read_no_application(self):
		answer, misses = probe(
			"import winUser, systemUtils, winBindings.kernel32\n"
			"answer.append(winUser.registerWindowMessage('wm_winword_expandToLine'))\n"
			"answer.append(winUser.registerWindowMessage('wm_winword_expandToLine'))\n"
			"answer.append(winUser.registerWindowMessage('Handy_Tech_Server'))\n"
			"systemUtils.preventSystemIdle(persistent=True)\n"
			"answer.append(winBindings.kernel32.SetThreadExecutionState(0x80000000))",
		)
		self.assertEqual((answer, misses), ([0xC476, 0xC476, 0xE44A, 0x80000000], []))


class Oracle(unittest.TestCase):
	"""NVDA in one thread (`oracle.py`), with each event and key fed by the caller."""

	maxDiff = None
	SCENARIOS = HERE.parents[1] / "crates" / "verbatim-core-rewrite" / "src" / "features"

	def test_the_review_keys_say_what_live_nvda_said_on_both_worlds(self):
		folder = self.SCENARIOS / "review" / "scenarios" / "review_word"
		for world in ("world-1.jsonl", "world-2.jsonl"):
			with self.subTest(world):
				ran = subprocess.run(
					[sys.executable, "-X", "utf8", "oracle.py", str(folder / world), str(folder / "nvda.txt")],
					cwd=HERE, capture_output=True, encoding="utf-8",
				)
				self.assertEqual(ran.returncode, 0, ran.stdout + ran.stderr)
				said = ran.stdout.split('{"misses"')[0]
				self.assertEqual(said, "step 1\n  say alpha\nstep 2\n  say beta\nstep 3\n  cut beta\n  say b e t a\n")

	def test_nvda_starts_no_thread(self):
		answer = _lines(
			"import oracle\noracle.start(text)\nimport threading\nfrom misses import Miss\n"
			"try: threading.Thread(target=print, name='late').start()\n"
			"except Miss as miss: print(json.dumps(str(miss)))",
			worlds.desktop().text(),
		)
		self.assertEqual(answer, "a thread started: late")

	def test_the_token_is_found_as_written_and_as_spoken(self):
		import oracle

		self.assertEqual(oracle.without_token("a-mx9djacm.txt, a-mx 9djacm.txt", "mx9djacm"), "a-{run}.txt, a-{run}.txt")
		self.assertEqual(oracle.token("verbatim-e2e-s-folder-ab1 verbatim-e2e-s-ab1.txt", "s"), "ab1")


if __name__ == "__main__":
	unittest.main()
