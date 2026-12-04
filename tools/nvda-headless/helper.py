"""NVDA's in-process helper: what it tells NVDA from inside an application.

It reaches NVDA through NVDA's own callbacks, as its calls from the application do. Nothing of it runs here, so
whatever else NVDA asks of it is a miss that names it.
"""

import ctypes
import itertools

import windows
import world
from gate import standin
from misses import Miss, miss

#: The processes that have it, as `world.helped` names them.
_loaded: set[tuple[int, int]] = set()
#: The process registering.
_caller = 0


def _process(hwnd: int) -> tuple[int, int]:
	process = world.peek("process", pid=world.peek("window", hwnd=hwnd)["pid"])
	return process["pid"], process["created"]


def focused(hwnd: int) -> None:
	"""A focus or foreground WinEvent, the first of which loads it into an application (`injection.cpp`)."""
	global _caller
	try:
		process = _process(hwnd) if world.peek("is_window", hwnd=hwnd) else None
	except Miss:
		return  # Already recorded, which fails the run.
	if process in world.helped - _loaded:
		_loaded.add(process)
		_caller = process[0]
		import NVDAHelper

		NVDAHelper.nvdaControllerInternal_requestRegistration("")


def typed(chars: str) -> None:
	"""A key's characters reaching the application, where it watches for `WM_CHAR` (`typedCharacter.cpp`)."""
	# With Alt alone they come as `WM_SYSCHAR`.
	if not chars or not _loaded or (windows.GetAsyncKeyState(0x12) and not windows.GetAsyncKeyState(0x11)):
		return
	front = world.peek("foreground_window")
	focus = front and world.peek("gui_thread", tid=world.peek("window", hwnd=front)["tid"])["focus"]
	# A Windows.UI.Core window is never sent `WM_CHAR` (`keyboardHandler.shouldUseToUnicodeEx`).
	if not focus or world.peek("window", hwnd=focus)["class"].startswith("Windows.UI.Core"):
		return
	if _process(focus) in _loaded:
		import NVDAHelper

		# It reports once a character that one key repeats.
		for char, _ in itertools.groupby(chars):
			NVDAHelper.nvdaControllerInternal_typedCharacterNotify(char)


#: How the window classes of browsers, and of applications built on them, start.
BROWSERS = ("Chrome_", "Mozilla")


def refuse_browser(hwnd: int) -> None:
	"""Makes a miss of a browser's object, whose IAccessible2 NVDA reaches through it and no world holds."""
	if _loaded and world.peek("is_window", hwnd=hwnd) and _process(hwnd) in _loaded:
		name = world.peek("window", hwnd=hwnd)["class"]
		if name.startswith(BROWSERS):
			miss(f"IAccessible2: {name} has it through NVDA's in-process helper, and the world does not")


# The calls NVDA's registration makes. Its handles go only to functions that are refused, and to the last two.


@standin("rpcrt4")
def I_RpcBindingInqLocalClientPID(binding, pid):
	windows.write(pid, ctypes.c_long(_caller))
	return 0


@standin("nvdahelperlocal")
def createRemoteBindingHandle(uuid):
	return _caller


@standin("nvdahelperlocal")
def nvdaInProcUtils_registerNVDAProcess(binding, registration):
	windows.write(registration, ctypes.c_void_p(_caller))
	return 0


@standin("rpcrt4")
def RpcSsDestroyClientContext(context):
	return 0


@standin("rpcrt4")
def RpcBindingFree(binding):
	return 0
