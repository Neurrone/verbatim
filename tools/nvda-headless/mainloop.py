"""NVDA's main thread: `wx`'s loop on the simulated clock, and the rest of `wx` refused.

The module is the installed NVDA's own `wx`, so its constants and value types are real. Anything that would
reach the desktop, which is every other class and function, raises a miss when it is used. What a class does
without an instance `wx` refuses itself, since no `wx.App` exists.
"""

import heapq
import importlib
import itertools
import types
from collections import deque
from collections.abc import Callable

import clock
from misses import miss

#: Calls Windows makes on the main thread as it looks for messages, before any message.
sent: deque[Callable[[], None]] = deque()
_calls: deque[tuple] = deque()
_timers: list[tuple[int, int, "Timer"]] = []
_order = itertools.count()
_yielding = False


class Timer:
	"""`wx.Timer`, with `wx.CallLater`'s interface in `CallLater`."""

	_at: tuple[int, int] | None = None
	_interval = -1
	_once = False

	def __init__(self, owner=None, id=-1):
		if owner is not None:
			raise miss("wx.Timer: an owner's events are not simulated")

	def Start(self, milliseconds=-1, oneShot=False):
		if milliseconds >= 0:
			self._interval = milliseconds
		self._once = bool(oneShot)
		self._at = (clock.now + self._interval * 1000, next(_order))
		heapq.heappush(_timers, (*self._at, self))
		return True

	def Stop(self):
		self._at = None

	def IsRunning(self):
		return self._at is not None

	def Notify(self):
		raise miss("wx.Timer: no Notify")


class CallLater(Timer):
	def __init__(self, millis, callableObj, *args, **kwargs):
		super().__init__()
		self._call = (callableObj, args, kwargs)
		self.Start(millis, True)

	def Notify(self):
		function, args, kwargs = self._call
		function(*args, **kwargs)


def CallAfter(callableObj, *args, **kw):
	_calls.append((callableObj, args, kw))


def _due() -> int | None:
	while _timers and _timers[0][2]._at != _timers[0][:2]:
		heapq.heappop(_timers)
	return _timers[0][0] if _timers else None


def _ready() -> bool:
	due = _due()
	return bool(sent or _calls) or (due is not None and due <= clock.now)


def _step() -> bool:
	"""Runs the next thing due: a call Windows makes, then a posted call, then a timer."""
	if sent:
		sent.popleft()()
	elif _calls:
		function, args, kwargs = _calls.popleft()
		function(*args, **kwargs)
	elif _ready():
		timer = heapq.heappop(_timers)[2]
		timer._at = None
		if not timer._once:
			timer.Start()
		timer.Notify()
	else:
		return False
	return True


def Yield(onlyIfNeeded=False):
	global _yielding
	if _yielding:
		return False
	_yielding = True
	try:
		while _step():
			pass
	finally:
		_yielding = False
	return True


def run(until: int) -> None:
	"""Runs the main loop until a time."""
	while clock.now < until or _ready():
		if not _step():
			clock.wait(_ready, until)


def _refuse(name: str):
	def refused(*_, **__):
		raise miss(f"{name}: not simulated")

	return refused


#: Values, and what only describes a class.
_PURE = {"Point", "Size", "Rect", "RealPoint", "Colour", "PyEventBinder", "NewEventType", "NewEventTypes", "version"}


def install() -> None:
	# What NVDA imports of it, which must see the module as it is.
	for part in ("adv", "html2", "lib.agw.persist", "lib.expando", "lib.mixins.listctrl", "lib.mixins.treemixin"):
		importlib.import_module(f"wx.{part}")
	import wx

	for module in (wx, wx.adv, wx.html2):
		for name, member in list(vars(module).items()):
			if name in _PURE or name.startswith("_"):
				continue
			if isinstance(member, types.FunctionType | types.BuiltinFunctionType):
				setattr(module, name, _refuse(f"wx.{name}"))
			elif isinstance(member, type) and not issubclass(member, int | BaseException):
				member.__init__ = _refuse(f"wx.{name}")
	app = object()
	wx.GetApp = lambda: app
	for simulated in (Timer, CallLater, CallAfter, Yield):
		setattr(wx, simulated.__name__, simulated)
	clock.dues.append(_due)
