"""Opens a folder in File Explorer, goes into its subfolder and back 20 times,
and counts the items that have the runtime id of a destroyed one. `hold`
keeps a reference to every item; `free` keeps none. It takes the desktop."""

import collections
import ctypes
import os
import shutil
import subprocess
import sys
import tempfile
import time
import uuid
from ctypes import wintypes as w

sys.coinit_flags = 0
import comtypes.client

comtypes.client.GetModule("UIAutomationCore.dll")
from comtypes.gen import UIAutomationClient as U

HOLD = {"hold": True, "free": False}[sys.argv[1]]
TRIPS = 20
TOKEN = "vbreuse-" + uuid.uuid4().hex[:6]
OUTER, INNER = ["Inner", "alpha", "beta", "gamma"], ["delta"]
ENTER, BACKSPACE = 0x0D, 0x08

user = ctypes.windll.user32
user.GetForegroundWindow.restype = w.HWND
user.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
user.ShowWindowAsync.argtypes = [w.HWND, ctypes.c_int]


def title(window):
	text = ctypes.create_unicode_buffer(512)
	user.GetWindowTextW(w.HWND(window), text, 512)
	return text.value


def wait(what, test):
	end = time.time() + 60
	while not (answer := test()):
		if time.time() > end:
			raise TimeoutError(f"{what}; {title(user.GetForegroundWindow())!r} is in front")
		time.sleep(0.02)
	return answer


def find():
	found = []

	@ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
	def each(window, _):
		if user.IsWindowVisible(w.HWND(window)) and TOKEN in title(window):
			found.append(window)
		return True

	user.EnumWindows(each, 0)
	return found and found[0]


def press(window, key):
	front = user.GetForegroundWindow()
	if front != window or not (TOKEN in title(front) or title(front).startswith("Inner")):
		raise RuntimeError(f"{title(front)!r} is in front")
	user.keybd_event(key, 0, 0, 0)
	user.keybd_event(key, 0, 2, 0)


uia = comtypes.client.CreateObject("{e22ad333-b25f-460c-83d0-0581107395c9}", interface=U.IUIAutomation)
request = uia.CreateCacheRequest()
for cached in (U.UIA_NamePropertyId, U.UIA_ClassNamePropertyId):
	request.AddProperty(cached)
request.TreeFilter, request.TreeScope = uia.RawViewCondition, U.TreeScope_Element | U.TreeScope_Children
is_list = uia.CreatePropertyCondition(U.UIA_ClassNamePropertyId, "UIItemsView")


def shown(window, names):
	"""The folder's items by runtime id, once they have these names."""

	def look():
		try:
			items = uia.ElementFromHandle(window).FindFirstBuildCache(U.TreeScope_Subtree, is_list, request)
			items = items.GetCachedChildren()
			items = [items.GetElement(i) for i in range(items.Length)]
		except (comtypes.COMError, ValueError, AttributeError):
			return None
		items = {tuple(i.GetRuntimeId()): i for i in items if i.CachedClassName == "UIItem"}
		return items if sorted(i.CachedName for i in items.values()) == names else None

	return wait(names, look)


def selection(item):
	pattern = item.GetCurrentPattern(U.UIA_SelectionItemPatternId)
	return pattern.QueryInterface(U.IUIAutomationSelectionItemPattern)


def select(item):
	selection(item).Select()
	item.SetFocus()


def container(item):
	return selection(item).CurrentSelectionContainer.GetRuntimeId()


def read(item):
	try:
		return item.BuildUpdatedCache(request).CachedName
	except comtypes.COMError as error:
		return hex(error.hresult & 0xFFFFFFFF)


folder = os.path.join(tempfile.gettempdir(), TOKEN)
os.makedirs(os.path.join(folder, "Inner"))
for name in ("alpha", "beta", "gamma", r"Inner\delta"):
	open(os.path.join(folder, name), "w").close()
subprocess.Popen(["explorer.exe", folder])
window = wait("the folder's window", find)
counts = collections.Counter()
past, held = {}, []
try:
	# A folder moves the focus and the foreground itself while it opens.
	time.sleep(1)
	if user.GetForegroundWindow() != window:
		user.ShowWindowAsync(window, 7)
		wait("minimized", lambda: user.IsIconic(w.HWND(window)))
		user.ShowWindowAsync(window, 9)
	wait("in front", lambda: user.GetForegroundWindow() == window)
	items = shown(window, OUTER)
	for _ in range(TRIPS):
		for key, names in ((ENTER, INNER), (BACKSPACE, OUTER)):
			for runtime_id, item in items.items():
				past[runtime_id] = (item.CachedName, container(item))
				if HOLD:
					held.append((runtime_id, item))
				if key == ENTER and item.CachedName == "Inner":
					select(item)
			item = items = None
			press(window, key)
			items = shown(window, names)
			for runtime_id, item in items.items():
				counts["items shown"] += 1
				if runtime_id not in past:
					continue
				name, inside = past[runtime_id]
				counts["with a destroyed item's runtime id"] += 1
				counts["  of these, with its name"] += name == item.CachedName
				counts["  of these, in its list"] += inside == container(item)
				for old_id, old in held:
					if old_id == runtime_id:
						counts["the destroyed item read: " + read(old)] += 1
						same = uia.CompareElements(old, item)
						counts[f"CompareElements of it and the new one: {bool(same)}"] += 1
finally:
	for what, count in counts.items():
		print(f"{count:4} {what}")
	held.clear()
	user.PostMessageW(window, 0x10, 0, 0)
	wait("closed", lambda: not user.IsWindow(w.HWND(window)))
	shutil.rmtree(folder)
