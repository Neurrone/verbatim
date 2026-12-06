"""Windows' functions, answered from the world, and the list of the real ones NVDA may call.

A real function is on the list only where its answer is about this process, or depends on its arguments alone.
"""

import ctypes
import itertools
import sys
import winreg
import zlib

import clock
import gate
import world
from boot import INSTALLED
from comtypes import GUID
from gate import standin
from misses import miss

# Text, sounds' samples and the event limiter, which depend on their arguments alone.
gate.allow("nvdahelperlocal", "calculateCharacterBoundaries calculateCharacterOffsets calculateWordOffsets")
# Braille translation.
gate.allow("liblouis", "*")
# This process.
gate.allow("kernel32", "SetThreadLocale GetModuleHandleW GetLastError SetLastError GetCurrentThreadId")
# NVDA's configuration, in the run's own folder.
gate.allow("kernel32", "MoveFileExW")

ERROR_INVALID_WINDOW_HANDLE = 1400
INFINITE = 0xFFFFFFFF
WAIT_FAILED, ERROR_INVALID_HANDLE = 0xFFFFFFFF, 6
WAIT_TIMEOUT = 0x102


def signed(value: int, bits: int = 32) -> int:
	value &= (1 << bits) - 1
	return value - (1 << bits) if value >> (bits - 1) else value


def write(at: int, value) -> None:
	"""Writes a `ctypes` value to an address NVDA passed."""
	ctypes.memmove(at, ctypes.byref(value), ctypes.sizeof(value))


def write_text(at: int, size: int, text: str) -> int:
	"""Writes a text cut to `size` characters with its null, and gives its length."""
	units = text.encode("utf-16-le")[: max(0, size - 1) * 2]
	ctypes.memmove(at, units + b"\0\0", len(units) + 2)
	return len(units) // 2


def window(hwnd: int) -> dict | None:
	"""A window's facts, or none, with the error Windows sets, when it is gone or is no window's handle."""
	try:
		if hwnd:
			return world.read("window", hwnd=hwnd)
	except world.Gone:
		pass
	ctypes.windll.kernel32.SetLastError(ERROR_INVALID_WINDOW_HANDLE)
	return None


def fact(name: str):
	"""A function that answers one fact of a window."""

	def function(hwnd):
		facts = window(hwnd)
		return facts and facts[name]

	return function


standin("user32", "IsWindowVisible")(fact("visible"))
standin("user32", "IsWindowEnabled")(fact("enabled"))
standin("user32", "IsHungAppWindow")(fact("hung"))
standin("user32", "GhostWindowFromHungWindow")(fact("ghost"))
standin("user32", "GetDlgCtrlID")(fact("control_id"))
standin("uiautomationcore", "UiaHasServerSideProvider")(fact("uia_server_side"))


@standin("user32")
def IsWindow(hwnd):
	return world.read("is_window", hwnd=hwnd)


@standin("user32")
def GetClassNameW(hwnd, text, size):
	facts = window(hwnd)
	return facts and write_text(text, size, facts["class"])


@standin("user32")
def InternalGetWindowText(hwnd, text, size):
	facts = window(hwnd)
	return facts and write_text(text, size, facts["text"])


@standin("user32")
def GetWindowThreadProcessId(hwnd, pid):
	facts = window(hwnd)
	if facts and pid:
		write(pid, ctypes.c_uint32(facts["pid"]))
	return facts and facts["tid"]


@standin("user32")
def GetWindowLongW(hwnd, index):
	names = {-12: "control_id", -16: "style", -20: "exstyle"}
	if signed(index) not in names:
		raise miss(f"GetWindowLong: index {signed(index)}")
	facts = window(hwnd)
	return facts and facts[names[signed(index)]]


@standin("user32")
def GetAncestor(hwnd, which):
	names = {1: "parent", 2: "root", 3: "root_owner"}
	try:
		return world.read("window_ancestor", hwnd=hwnd, which=names[which])
	except world.Gone:
		return 0


@standin("user32")
def EnumWindows(callback, argument):
	# In no order: NVDA looks for any window of one process.
	desktop = world.read("desktop_window")
	call = ctypes.WINFUNCTYPE(ctypes.c_int, ctypes.c_size_t, ctypes.c_size_t)(callback)
	for hwnd in [hwnd for hwnd, t in world.hwnds.items() if t <= clock.now]:
		facts = window(hwnd)
		if facts and facts["parent"] == desktop and not call(hwnd, argument):
			return 0
	return 1


@standin("oleacc")
def GetProcessHandleFromHwnd(hwnd):
	# One that refuses to open refuses here too: the parent of every message-only window did on 2026-12-04.
	facts = window(hwnd)
	return facts and OpenProcess(0, False, facts["pid"])


@standin("user32")
def IsChild(parent, hwnd):
	try:
		return world.read("is_child", parent=parent, hwnd=hwnd)
	except world.Gone:
		return 0


#: The messages that name no memory, and those that write to what their parameters name.
PLAIN_MESSAGES = {
	0x000E: "WM_GETTEXTLENGTH", 0x007F: "WM_GETICON", 0x00BA: "EM_GETLINECOUNT", 0x00BB: "EM_LINEINDEX",
	0x00C1: "EM_LINELENGTH", 0x00C9: "EM_LINEFROMCHAR", 0x1004: "LVM_GETITEMCOUNT", 0x101F: "LVM_GETHEADER",
	0x1032: "LVM_GETSELECTEDCOUNT", 0x105D: "LVM_GETFOCUSEDGROUP", 0x108F: "LVM_GETVIEW", 0x1200: "HDM_GETITEMCOUNT",
}
WM_GETTEXT, EM_GETSEL = 0x0D, 0xB0


@standin("nvdahelperlocal")
def cancellableSendMessageTimeout(hwnd, message, wparam, lparam, flags, timeout, result):
	into = []
	if message == EM_GETSEL:
		into, wparam, lparam = [(wparam, 4), (lparam, 4)], 0, 0
	elif message == WM_GETTEXT:
		into, lparam = [(lparam, wparam * 2)], 0
	elif message not in PLAIN_MESSAGES:
		raise miss(f"SendMessage: {message:#x}")
	try:
		sent = {"hwnd": hwnd, "msg": message, "wparam": wparam, "lparam": signed(lparam, 64), "sent": None}
		answer = world.read("message", **sent)
	except world.Gone:
		return 0
	written = bytes(answer["buffer"] or ())
	for at, size in into:
		ctypes.memmove(at, written[:size], len(written[:size]))
		written = written[size:]
	write(result, ctypes.c_size_t(answer["answer"]))
	return 1


@standin("user32")
def GetForegroundWindow():
	return world.read("foreground_window")


@standin("user32")
def GetDesktopWindow():
	return world.read("desktop_window")


@standin("user32")
def GetGUIThreadInfo(tid, info):
	from winBindings.user32 import GUITHREADINFO

	state = world.read("gui_thread", tid=tid)
	answer = GUITHREADINFO.from_address(info)
	answer.flags = state["flags"]
	answer.hwndActive, answer.hwndFocus = state["active"], state["focus"]
	answer.hwndCapture, answer.hwndCaret = state["capture"], state["caret"]
	answer.hwndMenuOwner = state["menu_owner"]
	return True


@standin("user32")
def PhysicalToLogicalPointForPerMonitorDPI(hwnd, point):
	if world.read("header")["dpi"] != 96:
		raise miss("PhysicalToLogicalPoint: at another DPI than 96 it depends on the window's DPI awareness")
	return True


@standin("user32")
def GetSystemMetrics(index):
	if index != 95:
		raise miss(f"GetSystemMetrics: {index}")
	return 0  # No touch screen: touch is not replayed.


# Windows' own tables describe a locale. Which one is the user's, and the language Windows names them in, are the
# world's, and the changes this machine's user made to a locale are left out.

#: The kinds of locale fact that depend on the locale alone, by their `languageHandler.LOCALE` values.
PLAIN = (0xC, 0xD, 0x1001, 0x1002, 0x1004)
#: A locale's and a language's name in Windows' language, each with the kind that gives it in English.
NAMES = {0x2: 0x72, 0x6F: 0x1001}
NO_USER_OVERRIDE = 0x80000000
#: The identifiers that mean the user's locale or the system's.
DEFAULTS = (0, 0x400, 0x800, 0xC00)
#: The identifier shared by every locale without one of its own.
UNSPECIFIED = 0x1000


def described(function: str, *args) -> int:
	genuine = gate.genuine("kernel32", function)
	genuine.restype = ctypes.c_uint32
	genuine.argtypes = [ctypes.c_wchar_p if isinstance(arg, str) else ctypes.c_size_t for arg in args]
	return genuine(*args)


def named(locale: int) -> int | str:
	"""The address of a locale's name, or the user's where NVDA gave none."""
	return locale or world.read("header")["locale"]


def identified(lcid: int) -> int:
	if lcid == UNSPECIFIED:
		raise miss("locale 0x1000: which one it means depends on the machine")
	return GetUserDefaultUILanguage() if lcid in DEFAULTS else lcid


def kind_of(fact: int) -> int:
	if fact in NAMES:
		locale = world.read("header")["locale"]
		if locale.split("-")[0] != "en":
			raise miss(f"locale: names in the Windows language of {locale}")
		fact = NAMES[fact]
	elif fact not in PLAIN:
		raise miss(f"locale: fact {fact:#x}")
	return fact | NO_USER_OVERRIDE


@standin("kernel32")
def LocaleNameToLCID(locale, flags):
	return described("LocaleNameToLCID", named(locale), flags)


@standin("kernel32")
def LCIDToLocaleName(lcid, text, size, flags):
	return described("LCIDToLocaleName", identified(lcid), text, size, flags)


@standin("kernel32")
def GetLocaleInfoEx(locale, fact, text, size):
	return described("GetLocaleInfoEx", named(locale), kind_of(fact), text, size)


@standin("kernel32")
def GetLocaleInfoW(lcid, fact, text, size):
	return described("GetLocaleInfoW", identified(lcid), kind_of(fact), text, size)


@standin("kernel32")
def GetUserDefaultUILanguage():
	return LocaleNameToLCID(0, 0)


#: The key its hook is seeing, the keys down, and the lock keys' states, off until the world says otherwise.
key: dict | None = None
pressed: dict[int, bool] = {}
toggled: dict[int, bool] = {}


#: Shift, Control and Alt, each down while its left or right key is.
SIDES = {0x10: (0xA0, 0xA1), 0x11: (0xA2, 0xA3), 0x12: (0xA4, 0xA5)}


@standin("user32")
def GetAsyncKeyState(vk):
	return 0x8000 if any(pressed.get(side) for side in SIDES.get(vk, (vk,))) else 0


@standin("user32")
def GetKeyState(vk):
	return GetAsyncKeyState(vk) | int(toggled.get(vk, False))


@standin("user32")
def GetKeyboardLayout(tid):
	return int(world.read("header")["keyboard_layout"], 16)


@standin("user32")
def ToUnicodeEx(vk, scan, states, text, size, flags, layout):
	if key is None or key["vk"] != vk:
		raise miss(f"ToUnicodeEx: key {vk:#x}, which is not being pressed")
	return write_text(text, size, key["chars"])


@standin("user32")
def SystemParametersInfoW(action, size, into, flags):
	if action != 0x3A:
		raise miss(f"SystemParametersInfo: {action:#x}")
	write(into + 4, ctypes.c_uint32(world.read("header")["sticky_keys"]))
	return True


def _registered(table: str):
	"""A custom UI Automation id, by its GUID, as the recording machine had it."""

	def function(guid, name, kind):
		known = world.read("header")[table]
		name = str(GUID.from_address(guid))
		if name not in known:
			raise miss(f"{table}: {name} is not in the world's header")
		return known[name]

	return function


standin("nvdahelperlocal", "registerUIAProperty")(_registered("custom_properties"))
_annotation = _registered("custom_annotations")
standin("nvdahelperlocal", "registerUIAAnnotationType")(lambda guid: _annotation(guid, 0, 0))


#: The range Windows numbers registered messages in.
FIRST_REGISTERED, REGISTERED = 0xC000, 0x4000


@standin("user32")
def RegisterWindowMessageW(name):
	"""A number for a message name, the same in every run (Dickson, 2026-12-06). It cannot change what NVDA says:
	NVDA only sends the number to an application's window, and the world answers only the messages it recorded, so
	a number other than the recording machine's is a miss, never another answer."""
	return FIRST_REGISTERED + zlib.crc32(ctypes.wstring_at(name).encode("utf-16-le")) % REGISTERED


@standin("kernel32")
def SetThreadExecutionState(flags):
	"""Success, as the previous state with no request held (Dickson, 2026-12-06). It cannot change what NVDA says:
	the call only keeps the machine and its display awake, and NVDA ignores its answer (`systemUtils.py`,
	`preventSystemIdle`)."""
	return ES_CONTINUOUS


ES_CONTINUOUS = 0x80000000

#: NVDA's own desktop is the user's, and the input desktop the world's.
OWN_DESKTOP, INPUT_DESKTOP = 1, 2


@standin("user32")
def GetThreadDesktop(tid):
	return OWN_DESKTOP


@standin("user32")
def OpenInputDesktop(flags, inherit, access):
	return INPUT_DESKTOP


@standin("user32")
def CloseDesktop(desktop):
	return True


@standin("user32")
def GetUserObjectInformationW(desktop, what, text, size, needed):
	if what != 2:
		raise miss(f"GetUserObjectInformation: {what}")
	name = "Default" if desktop == OWN_DESKTOP else world.read("input_desktop")["input_desktop"]
	return write_text(text, size // 2, name)


_session = []


@standin("wtsapi32")
def WTSQuerySessionInformationW(server, session, what, into, size):
	from winAPI._wtsApi32 import WTS_INFO_CLASS, WTSINFOEXW, WTS_LockState

	if what != WTS_INFO_CLASS.WTSSessionInfoEx:
		raise miss(f"WTSQuerySessionInformation: {what}")
	answer = WTSINFOEXW(Level=1)
	locked = world.read("input_desktop")["locked"]
	state = WTS_LockState.WTS_SESSIONSTATE_LOCK if locked else WTS_LockState.WTS_SESSIONSTATE_UNLOCK
	answer.Data.WTSInfoExLevel1.SessionFlags = state
	_session[:] = [answer]
	write(into, ctypes.c_void_p(ctypes.addressof(answer)))
	write(size, ctypes.c_uint32(ctypes.sizeof(answer)))
	return True


@standin("wtsapi32")
def WTSFreeMemory(memory):
	return 0


class _Object:
	"""A kernel object NVDA waits for: an event, a timer, or a process, signalled once it has exited."""

	def __init__(self, signalled, manual=True, pid=None):
		self.signalled, self.manual, self.pid = signalled, manual, pid


_handles: dict[int, _Object] = {}
_next_handle = itertools.count(0x10000, 4)


def _open(item: _Object) -> int:
	handle = next(_next_handle)
	_handles[handle] = item
	return handle


@standin("kernel32")
def CloseHandle(handle):
	return _handles.pop(handle, None) is not None


@standin("kernel32")
def CreateEventW(security, manual, initial, name):
	return _open(_Object(lambda: initial, manual))


@standin("kernel32")
def CreateWaitableTimerW(security, manual, name):
	return _open(_Object(lambda: False, manual))


@standin("kernel32")
def SetEvent(handle):
	_handles[handle].signalled = lambda: True
	return True


@standin("kernel32")
def ResetEvent(handle):
	# The watchdog resets its event before it has one.
	if handle:
		_handles[handle].signalled = lambda: False
	return bool(handle)


@standin("kernel32")
def SetWaitableTimer(handle, due, period, routine, argument, resume):
	after = ctypes.c_int64.from_address(due).value
	if after > 0 or period or routine:
		raise miss("SetWaitableTimer: only one relative time is simulated")
	at = clock.now + -after // 10
	_handles[handle].signalled = lambda: clock.now >= at
	return True


@standin("kernel32")
def CancelWaitableTimer(handle):
	held = _handles[handle].signalled()
	_handles[handle].signalled = lambda: held
	return True


@standin("kernel32")
def WaitForSingleObject(handle, milliseconds):
	if not handle:
		ctypes.windll.kernel32.SetLastError(ERROR_INVALID_HANDLE)
		return WAIT_FAILED
	item = _handles[handle]
	if not item.signalled() and milliseconds:
		clock.wait(lambda: item.signalled(), None if milliseconds == INFINITE else clock.now + milliseconds * 1000)
	if not item.signalled():
		return WAIT_TIMEOUT
	if not item.manual:
		item.signalled = lambda: False
	return 0


def _exited(pid: int) -> bool:
	return world.read("process", pid=pid)["event"] == "exit"


@standin("kernel32")
def OpenProcess(access, inherit, pid):
	refused = world.read("process", pid=pid).get("refused")
	if refused:
		# The HRESULT's own part is the error.
		ctypes.windll.kernel32.SetLastError(refused & 0xFFFF)
	if refused or _exited(pid):
		return 0
	return _open(_Object(lambda: _exited(pid), pid=pid))


@standin("kernel32")
def IsWow64Process2(process, machine, native):
	if native:
		raise miss("IsWow64Process2: the machine's own architecture")
	architecture = world.read("process", pid=_handles[process].pid)["architecture"]
	# Only a 32-bit process runs under it.
	write(machine, ctypes.c_uint16({"x64": 0, "arm64": 0, "x86": 0x14C}[architecture]))
	return 1


_snapshots: dict[int, list[int]] = {}


@standin("kernel32")
def CreateToolhelp32Snapshot(flags, pid):
	handle = _open(_Object(lambda: False))
	# Popped from the end: a process the world has yet to name is a miss only when NVDA, which looks for one process,
	# finds it in none before.
	_snapshots[handle] = sorted(world.pids, key=lambda pid: (world.pids[pid] <= clock.now, -pid))
	return handle


def _next_process(snapshot, entry):
	from winBindings.kernel32 import PROCESSENTRY32W

	while _snapshots[snapshot]:
		process = world.read("process", pid=_snapshots[snapshot].pop())
		if process["event"] == "start":
			answer = PROCESSENTRY32W.from_address(entry)
			answer.th32ProcessID = process["pid"]
			answer.szExeFile = process["image"].rpartition("\\")[2]
			return True
	return False


standin("kernel32", "Process32FirstW")(_next_process)
standin("kernel32", "Process32NextW")(_next_process)


# The registry: Windows' version, and NVDA being installed.


class _Key:
	def __init__(self, path: str):
		self.path = path

	def __enter__(self):
		return self

	def __exit__(self, *_):
		pass

	Close = __exit__


def _values(path: str) -> dict | None:
	header = world.read("header")
	return {
		r"SOFTWARE\Microsoft\Windows NT\CurrentVersion": {
			"DisplayVersion": header["display_version"],
			"UBR": header["revision"],
		},
		r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\NVDA": {"UninstallDirectory": str(INSTALLED)},
	}.get(path)


def _open_key(root, path, *_, **__):
	if _values(path) is None:
		raise miss(f"registry: {path}")
	return _Key(path)


def _query(key, name):
	if name not in _values(key.path):
		raise miss(f"registry: {key.path}: {name}")
	return _values(key.path)[name], None


class _WindowsVersion:
	major, minor, service_pack, product_type = 10, 0, "", 1
	build = property(lambda self: world.read("header")["windows_build"])


def install() -> None:
	sys.getwindowsversion = _WindowsVersion
	winreg.OpenKey = _open_key
	winreg.QueryValueEx = _query
