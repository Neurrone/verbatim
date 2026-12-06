"""Delivers what the world releases: UI Automation's events, WinEvents and keys, each on its own thread.

A producer runs only between two things the main thread does, since a thread keeps the baton until it waits.
"""

import ctypes
import threading
from collections import deque

import clock
import helper
import mainloop
import uia
import windows
import world
from com import Com
from comInterfaces import UIAutomationClient as UIA
from gate import genuine, standin
from misses import miss

#: Called with each of the scenario's markers.
markers = []
_uia: deque[tuple[int, dict]] = deque()
_keys: deque[dict] = deque()


def due() -> int | None:
	return world.call(next_due=clock.now)


def _ready() -> bool:
	at = due()
	return at is not None and at <= clock.now


def _release() -> None:
	"""Runs as the recording does, handing on each thing as it comes."""
	while True:
		clock.wait(_ready)
		while (item := world.call(next=clock.now)) is not None:
			((kind, what),) = item["what"].items()
			if kind == "key":
				_keys.append(what)
				if not what["flags"] & 0x80:
					_chars[what["vk"]] = what["chars"]
			elif kind != "event":
				for marker in markers:
					marker(kind, what)
			elif "uia" in what[1]["kind"]:
				_uia.append((what[0], what[1]["kind"]["uia"]))
			else:
				_win(what[1]["kind"]["win"])


# WinEvents: Windows calls the hook as the thread that set it looks for messages.

_WinEventProc = ctypes.WINFUNCTYPE(
	None, *[ctypes.c_void_p, ctypes.c_uint32, ctypes.c_void_p, ctypes.c_long, ctypes.c_long], *[ctypes.c_uint32] * 2
)
_hooks: dict[int, tuple] = {}
FOREGROUND, FOCUS = 3, 0x8005


@standin("user32")
def SetWinEventHook(first, last, module, callback, pid, tid, flags):
	if pid or tid or flags:
		raise miss("SetWinEventHook: only a hook on every process is simulated")
	_hooks[len(_hooks) + 1] = (first, last, _WinEventProc(callback))
	return len(_hooks)


def _win(event: dict) -> None:
	id = event["object"]
	if event["event"] in (FOREGROUND, FOCUS):
		helper.focused(id["hwnd"])
	for hook, (first, last, callback) in _hooks.items():
		if first <= event["event"] <= last:
			where = (id["hwnd"], id["object"], id["child"], event["thread"], event["time"])
			mainloop.sent.append(lambda hook=hook, callback=callback: callback(hook, event["event"], *where))


# UI Automation: NVDA's native limiter is real, and its own thread runs only while this one waits for it.

PRIMER, END = 0, 1


class _Marker(Com):
	"""The sender of what opens and ends a batch."""

	_com_interfaces_ = [UIA.IUIAutomationElement]

	def GetRuntimeId(self):
		return [0]


class _Inner(Com):
	"""Between the limiter and NVDA: holds the limiter's thread at a batch's first event until all are in."""

	_com_interfaces_ = [
		UIA.IUIAutomationEventHandler,
		UIA.IUIAutomationFocusChangedEventHandler,
		UIA.IUIAutomationPropertyChangedEventHandler,
		UIA.IUIAutomationNotificationEventHandler,
		UIA.IUIAutomationActiveTextPositionChangedEventHandler,
	]

	def __init__(self):
		super().__init__()
		self.held, self.go, self.done = (threading.Semaphore(0) for _ in range(3))
		self.turn = None

	def _pass(self, method: str, *args):
		import UIAHandler

		with clock.borrowed(self.turn):
			getattr(UIAHandler.handler, method)(*args)

	def IUIAutomationEventHandler_HandleAutomationEvent(self, sender, eventId):
		if eventId == PRIMER:
			self.held.release()
			self.go.acquire()
		elif eventId == END:
			self.done.release()
		else:
			self._pass("IUIAutomationEventHandler_HandleAutomationEvent", sender, eventId)

	def IUIAutomationFocusChangedEventHandler_HandleFocusChangedEvent(self, sender):
		self._pass("IUIAutomationFocusChangedEventHandler_HandleFocusChangedEvent", sender)

	def IUIAutomationPropertyChangedEventHandler_HandlePropertyChangedEvent(self, sender, propertyId, newValue):
		method = "IUIAutomationPropertyChangedEventHandler_HandlePropertyChangedEvent"
		self._pass(method, sender, propertyId, newValue)

	def IUIAutomationNotificationEventHandler_HandleNotificationEvent(
		self, sender, notificationKind, notificationProcessing, displayString, activityId,
	):
		method = "IUIAutomationNotificationEventHandler_HandleNotificationEvent"
		self._pass(method, sender, notificationKind, notificationProcessing, displayString, activityId)


_limiter: list[tuple] = []


@standin("nvdahelperlocal")
def rateLimitedUIAEventHandler_create(handler, into):
	inner, marker = _Inner(), _Marker()
	create = genuine("nvdahelperlocal", "rateLimitedUIAEventHandler_create")
	answer = create(inner._kept, ctypes.c_void_p(into))
	made = ctypes.cast(into, ctypes.POINTER(ctypes.POINTER(UIA.IUnknown)))[0]
	_limiter.append((inner, marker, made.QueryInterface(UIA.IUIAutomationEventHandler)))
	return answer


def _batch(events: list[tuple[int, dict]]) -> None:
	"""Gives the limiter what had come by one wake, and waits while its thread calls NVDA."""
	if not _limiter:
		for event in events:
			uia.deliver(*event)
		return
	((inner, marker, handler),) = _limiter
	inner.turn = clock.mine()
	handler.HandleAutomationEvent(marker.pointer(), PRIMER)
	inner.held.acquire()
	for event in events:
		uia.deliver(*event)
	handler.HandleAutomationEvent(marker.pointer(), END)
	inner.go.release()
	inner.done.acquire()


def _deliver() -> None:
	while True:
		clock.wait(lambda: bool(_uia))
		events = list(_uia)
		_uia.clear()
		_batch(events)


# Keys: NVDA's own hook thread waits here for a message, and Windows calls its hook as it waits.

_HookProc = ctypes.WINFUNCTYPE(ctypes.c_ssize_t, ctypes.c_int, ctypes.c_size_t, ctypes.c_size_t)
_keyboard: dict[int, object] = {}
#: What each key typed when it was last pressed, which it types again when NVDA sends it on.
_chars: dict[int, str] = {}


@standin("user32")
def SetWindowsHookExW(which, procedure, module, tid):
	if which == 13:
		_keyboard[threading.get_ident()] = _HookProc(procedure)
	return which


@standin("user32")
def CallNextHookEx(hook, code, first, second):
	return 0


@standin("user32")
def GetMessageW(message, hwnd, first, last):
	if threading.get_ident() not in _keyboard:
		raise miss("GetMessage: only the keyboard hook's thread waits for messages")
	hook = _keyboard[threading.get_ident()]
	while True:
		clock.wait(lambda: bool(_keys))
		hooked(_keys.popleft(), hook)


def hooked(key: dict, hook) -> None:
	"""Gives a key to NVDA's keyboard hook, and passes it on to the application where the hook lets it."""
	# A key NVDA sends comes inside the hook's call for the key it took.
	before, windows.key = windows.key, key
	import winInputHook

	event = winInputHook.KBDLLHOOKSTRUCT(key["vk"], key["scan"], key["flags"], clock.now // 1000, 0)
	released = bool(key["flags"] & 0x80)
	if hook(0, 0x101 if released else 0x100, ctypes.addressof(event)) == 0:
		windows.pressed[key["vk"]] = not released
		passed = {"vk": key["vk"], "extended": bool(key["flags"] & 1), "released": released}
		if key["vk"] != VK_NONE:
			world.did({"pass": passed})
		if not released:
			helper.typed(key["chars"])
	if key["toggled"] is not None:
		windows.toggled[key["vk"]] = key["toggled"]
	windows.key = before


#: The key NVDA sends to change only the state of the keys held, which no application acts on.
VK_NONE = 0xFF


@standin("user32")
def keybd_event(vk, scan, flags, extra):
	"""A key NVDA sends, such as one its script took first, which passes its own hook on its way."""
	hook_flags = flags & 1 | (0x80 if flags & 2 else 0) | 0x10
	injected({"vk": vk, "scan": scan, "flags": hook_flags, "chars": _chars.get(vk, ""), "toggled": None})


#: Where a key NVDA sends goes: to the hook thread's queue, or to a caller that runs the hook itself.
injected = _keys.append


def start() -> None:
	clock.dues.append(due)
	threading.Thread(target=_release, name="world", daemon=True).start()
	threading.Thread(target=_deliver, name="uia-events", daemon=True).start()
