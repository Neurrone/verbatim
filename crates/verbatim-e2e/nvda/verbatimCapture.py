# Verbatim scenario capture: an NVDA global plugin.
# This file is covered by the GNU General Public License, version 3 or later.
# See the LICENSE file at the root of the Verbatim repository.

"""Tells Verbatim's scenario runner what NVDA says and does in a reference run.

The runner copies this into the scratchpad of NVDA's pinned configuration
folder, with the file `port`, which holds the port it listens on. Each line
sent is `[count, kind, value]`, with `count` the performance counter:

- `ready`: NVDA has started and reported the focus. Its version.
- `say`: speech was requested. Its number and its text, as `pre_speech` sees it.
- `said`: that speech was heard to its end.
- `cancel`: NVDA cancelled its speech.
- `paused`: NVDA paused its speech, or resumed it. Which.
- `sound` and `tone`: one was played. Its name, or its hertz and milliseconds.
- `key`: a key reached NVDA's hook. Its virtual key code, its scan code, the
  hook's flags, the characters it types, its lock's state after it, and the
  counter when it was passed to the application, or null for a key NVDA kept.
- `resent`: NVDA passed on a key it had kept. Its code and its flags.
- `event`: NVDA has executed an event. Its name, and its object's for a focus.
- `answer`: the answer to a number the runner sent, once NVDA has done
  everything that was queued when it came. The number, and whether NVDA has
  speech still to be heard.

A line the runner sends is a number to answer. NVDA exits when the connection
ends, however the runner did, or when it cannot be made.
"""

import ctypes
import json
import os
import socket
import threading

import buildVersion
import core
import eventHandler
import globalPluginHandler
import keyboardHandler
import nvwave
import queueHandler
import speech.speech
import tones
import winInputHook
from speech.commands import CallbackCommand
from speech.extensions import filter_speechSequence, post_speechPaused, pre_speech, speechCanceled

#: The events whose object a step's evidence names.
_NAMED = ("gainFocus", "foreground")
#: The lock keys' virtual key codes.
_LOCKS = (0x14, 0x90, 0x91)

# Libraries of this plugin's own, so that its prototypes are not NVDA's.
_user32 = ctypes.WinDLL("user32")
_user32.GetForegroundWindow.restype = ctypes.c_void_p
_user32.GetWindowThreadProcessId.argtypes = (ctypes.c_void_p, ctypes.c_void_p)
_user32.GetKeyboardLayout.restype = ctypes.c_void_p
_kernel32 = ctypes.WinDLL("kernel32")

_connection = None
_sending = threading.Lock()
_spoken = 0


def _now():
	count = ctypes.c_longlong()
	_kernel32.QueryPerformanceCounter(ctypes.byref(count))
	return count.value


def _send(kind, value=None, at=None):
	line = json.dumps([at or _now(), kind, value], ensure_ascii=False) + "\n"
	with _sending:
		_connection.sendall(line.encode("utf-8"))


class _End(CallbackCommand):
	"""Reports that speech was heard to where it stands."""

	def __init__(self, number):
		super().__init__(lambda: _send("said", number), name=f"verbatimCapture {number}")
		self.number = number


def _text(speechSequence):
	"""The sequence's text, its strings joined by one space where neither side
	of the join already has white space, as Verbatim reports its own
	(`verbatim-speech`'s `SpeechSequence::text`), so the two speech files differ
	only where the readers do: a shortcut's "Alt, " before its key is one space
	in both, not two (Claude, 2026-12-20). Only white space between strings
	changes, which nothing heard depends on: NVDA's `speak` ends every string
	outside character mode with two spaces before the synthesizer has it
	(`nvda/source/speech/speech.py`, `CHUNK_SEPARATOR`)."""
	joined = ""
	for item in speechSequence:
		if not isinstance(item, str):
			continue
		if joined and not joined[-1].isspace() and item and not item[0].isspace():
			joined += " "
		joined += item
	return joined


def _markEnd(speechSequence):
	global _spoken
	if not _text(speechSequence).strip():
		return speechSequence
	_spoken += 1
	return [*speechSequence, _End(_spoken)]


def _onSpeech(speechSequence, **kwargs):
	for item in speechSequence:
		if isinstance(item, _End):
			_send("say", [item.number, _text(speechSequence)])


def _onCancel(**kwargs):
	_send("cancel")


def _onPause(switch, **kwargs):
	_send("paused", switch)


def _onBeep(hz, length, **kwargs):
	_send("tone", [round(hz), round(length)])
	return True


def _onSound(fileName, **kwargs):
	_send("sound", os.path.splitext(os.path.basename(fileName))[0])
	return True


def _onStarted():
	_send("ready", buildVersion.version)


def _name(obj):
	try:
		return obj.name
	except Exception:
		# The object has gone, so no evidence names it.
		return None


def _wrapEvents():
	execute = eventHandler.executeEvent

	def executeEvent(eventName, obj, **kwargs):
		try:
			return execute(eventName, obj, **kwargs)
		finally:
			_send("event", [eventName, _name(obj) if eventName in _NAMED else None])

	eventHandler.executeEvent = executeEvent


def _characters(vkCode, scanCode):
	"""What the key types, as `keyboardHandler.internal_keyDownEvent` asks it."""
	states = (ctypes.c_ubyte * 256)(*(_user32.GetKeyState(key) & 0xFF for key in range(256)))
	buffer = ctypes.create_unicode_buffer(5)
	thread = _user32.GetWindowThreadProcessId(_user32.GetForegroundWindow(), None)
	layout = ctypes.c_void_p(_user32.GetKeyboardLayout(thread))
	count = _user32.ToUnicodeEx(vkCode, scanCode, states, buffer, 5, 0x4, layout)
	return buffer[: max(count, 0)]


def _wrapKeys(decide, released):
	def decided(vkCode, scanCode, extended, injected):
		at = _now()
		flags = extended | injected << 4 | released << 7
		resent = injected and keyboardHandler.ignoreInjected
		characters = "" if released else _characters(vkCode, scanCode)
		toggled = bool(_user32.GetKeyState(vkCode) & 1) if vkCode in _LOCKS else None
		passed = decide(vkCode, scanCode, extended, injected)
		if resent:
			_send("resent", [vkCode, flags])
			return passed
		if toggled is not None and passed and not released:
			toggled = not toggled
		_send("key", [vkCode, scanCode, flags, characters, toggled, _now() if passed else None], at)
		return passed

	return decided


def _answer(number):
	# NVDA's speech manager takes a sequence out of its queues when it was
	# heard, cancelled or dropped as expired.
	queues = speech.speech._manager._priQueues.values()
	sequences = (sequence for queue in queues for sequence in queue.pendingSequences)
	speaking = any(isinstance(item, str) for sequence in sequences for item in sequence)
	_send("answer", [number, speaking])


def _serve():
	try:
		for line in _connection.makefile("r", encoding="utf-8"):
			queueHandler.queueFunction(queueHandler.eventQueue, _answer, int(line))
	finally:
		core.triggerNVDAExit()


class GlobalPlugin(globalPluginHandler.GlobalPlugin):
	def __init__(self):
		super().__init__()
		try:
			self._start()
		except Exception:
			# The runner has gone, as when it was stopped while NVDA loaded, and
			# nothing else would end NVDA.
			core.triggerNVDAExit()
			raise

	def _start(self):
		global _connection
		with open(os.path.join(os.path.dirname(__file__), "port")) as port:
			_connection = socket.create_connection(("127.0.0.1", int(port.read())))
		# NVDA gives every socket a timeout at startup, which would end an idle read.
		_connection.settimeout(None)
		filter_speechSequence.register(_markEnd)
		pre_speech.register(_onSpeech)
		speechCanceled.register(_onCancel)
		post_speechPaused.register(_onPause)
		tones.decide_beep.register(_onBeep)
		nvwave.decide_playWaveFile.register(_onSound)
		core.postNvdaStartup.register(_onStarted)
		_wrapEvents()
		winInputHook.setCallbacks(
			keyDown=_wrapKeys(winInputHook.keyDownCallback, False),
			keyUp=_wrapKeys(winInputHook.keyUpCallback, True),
		)
		threading.Thread(name="verbatimCapture", target=_serve, daemon=True).start()
