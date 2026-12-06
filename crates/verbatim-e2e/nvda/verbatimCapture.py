# Verbatim scenario capture: an NVDA global plugin.
# This file is covered by the GNU General Public License, version 3 or later.
# See the LICENSE file at the root of the Verbatim repository.

"""Tells Verbatim's scenario runner what NVDA says and does in a recording run.

The runner copies this into the scratchpad of NVDA's pinned configuration
folder, with the file `port`, which holds the port it listens on. Each line
sent is `[count, kind, value]`, with `count` the performance counter:

- `ready`: NVDA has started and reported the focus. Its version.
- `say`: speech was requested. Its number and its text, as `pre_speech` sees it.
- `said`: that speech was heard to its end.
- `cancel`: NVDA cancelled its speech.
- `utter`: the synthesizer was given an utterance. Its text, every piece of
  text in it joined as given, its last index, and the request the speech
  manager made it from, as the world's `speech` line names it
  (`crates/verbatim-world/src/format.rs`, `Of`): `{"ends": n}` for the
  utterance that holds the end of `say` n, `{"say": n}` for another of its
  utterances, or `"no_say"` for one made from speech with no text, which has
  no `say`, such as the end of say-all. An utterance interrupted by more
  urgent speech is given again with the same indexes, and is told again.
- `reached`: the synthesizer reached an index, as far as it was heard. The
  index.
- `silenced`: the synthesizer was cancelled, which cuts off every utterance
  it was given and has not finished.
- `sound` and `tone`: one was played. Its name, or its hertz and milliseconds.
- `key`: a key reached NVDA's hook. Its virtual key code, its scan code, the
  hook's flags, the characters it types, its lock's state after it, and the
  counter when it was passed to the application, or null for a key NVDA kept.
- `resent`: NVDA passed on a key it had kept. Its code and its flags.
- `helper`: NVDA's helper registered in a process. The process's id.
- `act`: NVDA is about to do something to an application, as the world's
  `act` line names it: select text, which also moves the caret, or set the
  focus (`crates/verbatim-world/src/format.rs`, `Action`).
- `unrecorded`: NVDA is about to do such a thing, and what it acts on could
  not be named. Why.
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

import appModuleHandler
import buildVersion
import core
import eventHandler
import globalPluginHandler
import keyboardHandler
import nvwave
import queueHandler
import speech.speech
import synthDriverHandler
import tones
import winInputHook
from speech.commands import CallbackCommand, IndexCommand
from speech.extensions import filter_speechSequence, pre_speech, speechCanceled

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
#: The `say` each index the speech manager has given belongs to, its number
#: and whether the index is the one that ends it. An index stays until the
#: manager gives its number anew, since an utterance can be given again.
_sayOfIndex = {}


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
	return " ".join(item for item in speechSequence if isinstance(item, str))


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


def _wrapManager():
	"""Notes which `say` each index the speech manager gives belongs to. The
	manager turns each call of `speech.speak` into utterances at once, with
	indexes of their own (`speech/manager.py`, `_processSpeechSequence`), and
	never puts two calls in one utterance, so an utterance's last index names
	its `say`."""
	manager = speech.speech._manager
	process = manager._processSpeechSequence

	def processed(inSeq):
		outSeqs = process(inSeq)
		ends = [item.number for item in inSeq if isinstance(item, _End)]
		for seq in outSeqs:
			for item in seq:
				if isinstance(item, IndexCommand):
					if ends:
						# The manager keeps the callback each index stands for.
						end = isinstance(manager._indexesToCallbacks.get(item.index), _End)
						_sayOfIndex[item.index] = (ends[0], end)
					else:
						# Speech with no text has no `say`, and a number given
						# anew forgets the one it had before.
						_sayOfIndex.pop(item.index, None)
		return outSeqs

	manager._processSpeechSequence = processed


def _wrapCancel(synth):
	"""Tells each time `synth` is cancelled, which the speech manager does
	directly as well as through `speech.cancelSpeech`."""
	if getattr(synth, "_verbatimCapture", False):
		return
	cancel = synth.cancel

	def cancelled():
		_send("silenced")
		cancel()

	synth.cancel = cancelled
	synth._verbatimCapture = True


def _onSynthSpeak(speechSequence, **kwargs):
	_wrapCancel(synthDriverHandler.getSynth())
	# The speech manager ends each utterance with an index
	# (`speech/manager.py`, `_ensureEndUtterance`), so a `null` here is refused.
	indexes = [item.index for item in speechSequence if isinstance(item, IndexCommand)]
	text = "".join(item for item in speechSequence if isinstance(item, str))
	_send("utter", [text, indexes[-1] if indexes else None, _of(indexes)])


def _of(indexes):
	"""The request an utterance with these indexes was made from. Nothing is
	forgotten here: an utterance more urgent speech interrupted is given again
	with the same indexes (`speech/manager.py`, `_pushNextSpeech`)."""
	said = _sayOfIndex.get(indexes[-1]) if indexes else None
	if said is None:
		return "no_say"
	number = said[0]
	if any(_sayOfIndex.get(index) == (number, True) for index in indexes):
		return {"ends": number}
	return {"say": number}


def _onIndex(synth=None, index=None, **kwargs):
	_send("reached", index)


def _onCancel(**kwargs):
	_send("cancel")


def _onBeep(hz, length, **kwargs):
	_send("tone", [round(hz), round(length)])
	return True


def _onSound(fileName, **kwargs):
	_send("sound", os.path.splitext(os.path.basename(fileName))[0])
	return True


def _onStarted():
	for process, module in list(appModuleHandler.runningTable.items()):
		if module.helperLocalBindingHandle:
			_send("helper", process)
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


def _wrapHelper():
	update = appModuleHandler.update

	def wrapped(processID, helperLocalBindingHandle=None, inprocRegistrationHandle=None):
		update(processID, helperLocalBindingHandle, inprocRegistrationHandle)
		if helperLocalBindingHandle:
			_send("helper", processID)

	appModuleHandler.update = wrapped


def _characters(vkCode, scanCode):
	"""What the key types, as `keyboardHandler.internal_keyDownEvent` asks it."""
	states = (ctypes.c_ubyte * 256)(*(_user32.GetKeyState(key) & 0xFF for key in range(256)))
	buffer = ctypes.create_unicode_buffer(5)
	thread = _user32.GetWindowThreadProcessId(_user32.GetForegroundWindow(), None)
	layout = ctypes.c_void_p(_user32.GetKeyboardLayout(thread))
	count = _user32.ToUnicodeEx(vkCode, scanCode, states, buffer, 5, 0x4, layout)
	return buffer[: max(count, 0)]


def _units(text):
	"""A text's length in UTF-16 units, as the world counts offsets."""
	return len(text.encode("utf-16-le")) // 2


def _element(element):
	"""An element's name in a world: its runtime id's numbers with dots between them."""
	return ".".join(str(number) for number in element.GetRuntimeId())


def _act(name, action):
	"""Tells what NVDA is about to do, which `action` names, or that it could not be named."""
	try:
		_send("act", action())
	except Exception as error:
		_send("unrecorded", f"{name}: {error!r}")


def _wrapActs():
	"""NVDA's own acts on applications, each told before NVDA does it: every
	selection through UI Automation's text, which `UIATextInfo.updateCaret`
	makes too (`NVDAObjects/UIA/__init__.py`), and every focus NVDA sets."""
	from NVDAObjects.IAccessible import IAccessible
	from NVDAObjects.UIA import UIA, UIATextInfo
	from UIAHandler import TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start

	def selected(info):
		before = info.obj.UIATextPattern.DocumentRange.Clone()
		before.MoveEndpointByRange(TextPatternRangeEndpoint_End, info._rangeObj, TextPatternRangeEndpoint_Start)
		start = _units(before.GetText(-1))
		span = [start, start + _units(info._rangeObj.GetText(-1))]
		return {"select_text": {"element": _element(info.obj.UIAElement), "span": span}}

	def wrapped(cls, method, name, action):
		original = getattr(cls, method)

		def act(self, *args, **kwargs):
			_act(name, lambda: action(self))
			return original(self, *args, **kwargs)

		setattr(cls, method, act)

	wrapped(UIATextInfo, "updateSelection", "a text's selection", selected)
	wrapped(UIA, "setFocus", "an element's focus", lambda obj: {"set_focus": {"element": _element(obj.UIAElement)}})

	def focusedObject(obj):
		ids = (obj.event_windowHandle, obj.event_objectID, obj.event_childID)
		if None in ids:
			raise LookupError("the object has no window, object and child ids")
		hwnd, objectID, childID = ids
		return {"set_focus": {"object": {"hwnd": hwnd, "object": objectID, "child": childID}}}

	wrapped(IAccessible, "setFocus", "an object's focus", focusedObject)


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
		_wrapManager()
		filter_speechSequence.register(_markEnd)
		pre_speech.register(_onSpeech)
		speechCanceled.register(_onCancel)
		synthDriverHandler.pre_synthSpeak.register(_onSynthSpeak)
		synthDriverHandler.synthIndexReached.register(_onIndex)
		tones.decide_beep.register(_onBeep)
		nvwave.decide_playWaveFile.register(_onSound)
		core.postNvdaStartup.register(_onStarted)
		_wrapEvents()
		_wrapHelper()
		_wrapActs()
		winInputHook.setCallbacks(
			keyDown=_wrapKeys(winInputHook.keyDownCallback, False),
			keyUp=_wrapKeys(winInputHook.keyUpCallback, True),
		)
		threading.Thread(name="verbatimCapture", target=_serve, daemon=True).start()
