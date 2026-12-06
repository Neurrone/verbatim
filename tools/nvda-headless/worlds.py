"""The hand-written worlds.

`python worlds.py <name>` prints one.
"""

import sys

from build import DESKTOP, ITEM_COUNT, ITEM_INDEX, Other, World

EXPLORER, SHELL, NOTEPAD = 4321, 3332, 8120
PATH = (
	r"C:\Users\Dickson\AppData\Local\Temp\claude\c40fa9024444163f\990789da-d197-48da-b8ce-ec282be48107"
	r"\scratchpad\build5\b5-output\verbatim-e2e-b5"
)
PROGMAN, CABINET, BRIDGE = 0x10150, 0x2A0B12, 0x3B0C20
XAML = {"FrameworkId": "XAML"}
FOREGROUND, FOCUS = 3, 0x8005


def desktop() -> World:
	"""The desktop in front, where each scenario starts."""
	world = World()
	world.process(SHELL, r"C:\Windows\explorer.exe")
	world.window(PROGMAN, "Progman", "Program Manager", DESKTOP, SHELL, 3400)
	world.foreground(PROGMAN, PROGMAN)
	world.object(DESKTOP, 0, 9, "Desktop", None)
	world.object(DESKTOP, -4, 10, "Desktop", (DESKTOP, 0), focus=(PROGMAN, -4))
	world.object(PROGMAN, 0, 9, "Program Manager", (DESKTOP, -4))
	world.object(PROGMAN, -4, 10, "Program Manager", (PROGMAN, 0), focus=(PROGMAN, -4))
	world.element(
		"progman", "root", "Pane", "Program Manager", NativeWindowHandle=PROGMAN, ProcessId=SHELL, ClassName="Progman",
	)
	world.said(("Program Manager  ", 1_020_000))
	return world


def front(world: World, hwnd: int, focus: int) -> None:
	"""A window comes to the front."""
	world.step("front", world.windows[hwnd]["text"])
	world.t += 20_000
	world.foreground(hwnd, focus)
	world.win(FOREGROUND, hwnd)


def tab(world: World) -> None:
	world.step("key", "tab")
	world.press((0x09, 0x0F, 0, "\t"))
	world.t += 30_000


def explorer() -> World:
	"""Tab through a File Explorer window, as `f5-address-tab.jsonl` recorded NVDA doing.

	Names, roles, descriptions, states and positions are the capture's. No recording of the window exists, so its
	handles, class names, unnamed containers and event times are assumed, and so is that the frame has no UI
	Automation provider of its own.
	"""
	world = desktop()
	title = "verbatim-e2e-b5 - File Explorer"
	world.process(EXPLORER, r"C:\Windows\explorer.exe")
	world.window(CABINET, "CabinetWClass", title, DESKTOP, EXPLORER, 4400)
	site = "Microsoft.UI.Content.DesktopChildSiteBridge"
	world.window(BRIDGE, site, "", CABINET, EXPLORER, 4400, style=0x56000000, uia_server_side=True)
	world.object(CABINET, 0, 9, title, (DESKTOP, -4))
	world.object(CABINET, -4, 10, title, (CABINET, 0), children=[(BRIDGE, 0)])
	frame = {"NativeWindowHandle": CABINET, "ProcessId": EXPLORER, "ClassName": "CabinetWClass"}
	world.element("cabinet", "root", "Window", title, **frame)
	world.element("bridge", "cabinet", "Pane", "", NativeWindowHandle=BRIDGE, ClassName=site)
	world.element("bar", "bridge", "Group", "", IsContentElement=False, **XAML)
	world.element(
		"address", "bar", "Edit", "Address Bar", ["Text", "Text2"], AutomationId="TextBox", ClassName="TextBox",
		IsTextPatternAvailable=True, **XAML,
	)
	world.document("address", PATH, len(PATH), 0)
	world.element("suggestions", "bar", "List", "", AutomationId="SuggestionsList", ClassName="ListView", **XAML)
	world.element(
		"this pc", "bar", "SplitButton", "This PC", ExpandCollapseExpandCollapseState=0, PositionInSet=1, SizeOfSet=15,
		**XAML,
	)
	world.element(
		"search", "bar", "Edit", "Search verbatim-e2e-b5", ["Text", "Text2"], ClassName="TextBox",
		IsTextPatternAvailable=True, **XAML,
	)
	world.document("search", "", 0)
	world.element("commands", "bridge", "Group", "", ClassName="CommandBar", IsContentElement=False, **XAML)
	world.element("more", "commands", "Button", "More options", ClassName="AppBarButton", **XAML)
	world.element(
		"details", "commands", "Button", "Details", ClassName="AppBarButton",
		HelpText="Show or hide the details pane.", PositionInSet=1, SizeOfSet=1, **XAML,
	)
	world.element(
		"items", "bridge", "List", "Items View", ClassName="UIItemsView", SelectionCanSelectMultiple=True,
		**{ITEM_COUNT: 3},
	)
	world.element(
		"inbox", "items", "ListItem", "Inbox", ["SelectionItem"], ClassName="UIItem",
		IsSelectionItemPatternAvailable=True, SelectionItemIsSelected=False,
		SelectionItemSelectionContainer=Other("items"), **{ITEM_INDEX: 1},
	)
	world.element(
		"name", "items", "SplitButton", "Name", ClassName="UIColumnHeader", ExpandCollapseExpandCollapseState=0,
		ItemStatus="Sorted (Ascending)",
	)
	world.element("status", "bridge", "StatusBar", "Status bar")
	world.element("modes", "status", "Group", "View Modes")
	world.element(
		"details view", "modes", "RadioButton", "Details", ["SelectionItem"], IsSelectionItemPatternAvailable=True,
		SelectionItemIsSelected=True, HelpText="Displays information about each item in the window.  (Ctrl+Shift+6)",
	)
	world.element("tabs", "bridge", "Tab", "", ClassName="TabView", **XAML)
	world.element("tab list", "tabs", "List", "", ClassName="TabListView", **XAML)
	world.element(
		"tab", "tab list", "TabItem", "verbatim-e2e-b5", ["SelectionItem"], ClassName="ListViewItem",
		IsSelectionItemPatternAvailable=True, SelectionItemIsSelected=True, PositionInSet=1, SizeOfSet=1, **XAML,
	)
	world.element("new tab", "tabs", "Button", "Add New Tab", ClassName="Button", **XAML)
	front(world, CABINET, BRIDGE)
	world.step("key", "alt+d")
	world.press((0xA4, 0x38, 0x20, ""), (0x44, 0x20, 0x20, ""))
	world.t += 30_000
	world.focus("address")
	world.t += 200_000
	for number in range(4):
		world.element(f"suggestion {number}", "suggestions", "ListItem", f"Suggestion {number}", **XAML)
	world.event("LayoutInvalidated", "suggestions")
	# The first Tab closes the suggestions.
	tab(world)
	for target in ("this pc", "search", "more", "details", "inbox", "name", "details view", "tab", "new tab"):
		tab(world)
		world.focus(target)
	world.said(
		("verbatim-e 2e-b 5 - File Explorer  ", 2_100_000),
		("Address Bar  edit  selected C: Users Dickson App Data Local Temp claude c 40fa 9024444163f 990789da-d 197-48da-b 8ce-ec 282be 48107 scratchpad build 5 b 5-output verbatim-e 2e-b 5  ", 10_860_000),
		("4 suggestions  ", 900_000),
		("This PC  split button  collapsed  1 of 15  ", 2_580_000),
		("Search verbatim-e 2e-b 5  edit  blank  ", 2_340_000),
		("More options  button  ", 1_320_000),
		("Details  button  Show or hide the details pane.  1 of 1  ", 3_420_000),
		("Items View  list  ", 1_080_000),
		("Inbox  not selected  1 of 3  ", 1_740_000),
		("Name  split button  collapsed  Sorted (Ascending)  ", 3_060_000),
		("Status bar  status bar  ", 1_440_000),
		("View Modes  grouping  ", 1_320_000),
		("tab control  ", 780_000),
		("list  ", 360_000),
		("verbatim-e 2e-b 5  tab  selected  1 of 1  ", 2_520_000),
		("Add New Tab  button  ", 1_260_000),
	)
	return world


DIALOG, PROMPT, LABEL, COMBO, EDIT, OK = 0x40A00, 0x40A02, 0x40A0A, 0x40A04, 0x40A06, 0x40A08
PROMPT_TEXT = (
	"Type the name of a program, folder, document, or Internet resource, and Windows will open it for you."
)
CHILD, TAB_STOP = 0x50000000, 0x10000


def run_dialog() -> World:
	"""The Run dialog, then Tab to OK, as `run-tab-1.jsonl` recorded NVDA doing.

	Names, roles and states are the capture's. The dialog's texts are those of its template in `shell32.dll`. The
	captured dialog said another, which no recording explains (`test_headless.py`).
	"""
	world = desktop()
	pid, tid = 5100, 5104
	world.process(pid, r"C:\Windows\System32\rundll32.exe")
	world.window(DIALOG, "#32770", "Run", DESKTOP, pid, tid, style=0x94C800C4)
	world.object(DIALOG, 0, 9, "Run", (DESKTOP, -4), states=0x100000)
	controls = (
		(PROMPT, "Static", PROMPT_TEXT, DIALOG, 41, {"states": 0x40}),
		(LABEL, "Static", "Open:", DIALOG, 41, {"states": 0x40}),
		(COMBO, "ComboBox", "Open:", DIALOG, 46, {"states": 0x100400, "value": "notepad"}),
		(EDIT, "Edit", "Open:", COMBO, 42, {"states": 0x100004, "value": "notepad", "shortcut": "Alt+o"}),
		(OK, "Button", "OK", DIALOG, 43, {"states": 0x100000}),
	)
	world.object(
		DIALOG, -4, 18, "Run", (DIALOG, 0), children=[(hwnd, 0) for hwnd in (PROMPT, LABEL, COMBO, OK)], focus=(EDIT, 0),
	)
	for hwnd, name, text, parent, role, facts in controls:
		held = "notepad" if hwnd == EDIT else text
		world.window(hwnd, name, held, parent, pid, tid, style=CHILD | (0 if name == "Static" else TAB_STOP))
		world.object(hwnd, 0, 9, text, (parent, -4), children=[(hwnd, -4)])
		world.object(hwnd, -4, role, text, (hwnd, 0), children=[(EDIT, 0)] if hwnd == COMBO else (), **facts)
	for message, wparam, answer in ((0x0E, 0, 7), (0xBA, 0, 1), (0xBB, 0, 0), (0xC1, 0, 7), (0xC9, 0, 0), (0xC9, 7, 0)):
		world.message(EDIT, message, wparam, 0, answer)
	world.message(EDIT, 0x0D, 8, 0, 7, "notepad\0".encode("utf-16-le"))
	world.message(EDIT, 0xB0, 0, 0, 7 << 16, bytes([0, 0, 0, 0, 7, 0, 0, 0]))
	front(world, DIALOG, EDIT)
	world.win(FOCUS, EDIT, -4)
	tab(world)
	world.object(OK, -4, 43, "OK", (OK, 0), states=0x100004)
	world.foreground(DIALOG, OK)
	world.win(FOCUS, OK, -4)
	world.said(
		("Run  dialog  Type the name of a program, folder, document, or Internet resource, and Windows will open it for you. Open:  ", 7_320_000),
		("OK  button  ", 720_000),
	)
	return world


FRAME, EDITOR = 0x50B00, 0x50B02
#: With the mark that ends every text of Notepad's.
FRUIT = "Fruit   Color   Price\rApple   red 1.20\rFig     purple\rBanana  yellow  0.50\r\r"
#: The keys' virtual key, scan code and hook flags.
KEYS = {
	"numpad1": (0x23, 0x4F, 0), "numpad7": (0x24, 0x47, 0), "numpad9": (0x21, 0x49, 0), "numpad4": (0x25, 0x4B, 0), "numpad5": (0x0C, 0x4C, 0), "numpad6": (0x27, 0x4D, 0),
	"control": (0xA2, 0x1D, 0), "shift": (0xA0, 0x2A, 0), "home": (0x24, 0x47, 1), "end": (0x23, 0x4F, 1),
	"downarrow": (0x28, 0x50, 1),
}


def editor(title: str, text: str, culture: int = 2057) -> World:
	"""Notepad in front with a text, its caret at the start."""
	world = desktop()
	pid, tid = 8120, 8124
	world.process(pid, r"C:\Program Files\WindowsApps\Microsoft.WindowsNotepad\Notepad\Notepad.exe", product="Notepad")
	world.window(FRAME, "Notepad", title, DESKTOP, pid, tid)
	world.window(EDITOR, "RichEditD2DPT", "", FRAME, pid, tid, style=CHILD | TAB_STOP, uia_server_side=True)
	world.object(FRAME, 0, 9, title, (DESKTOP, -4))
	world.object(FRAME, -4, 10, title, (FRAME, 0))
	world.element("notepad", "root", "Window", title, NativeWindowHandle=FRAME, ProcessId=pid, ClassName="Notepad")
	world.element(
		"editor", "notepad", "Document", "Text editor", ["Text", "Text2"], NativeWindowHandle=EDITOR,
		ClassName="RichEditD2DPT", IsTextPatternAvailable=True,
	)
	world.document("editor", text, 0, culture=culture)
	front(world, FRAME, EDITOR)
	world.focus("editor")
	return world


def notepad() -> World:
	"""Caret and review keys in Notepad, as `s10-review-words-notepad.jsonl` recorded NVDA doing.

	The file's text is the capture's, but for its third line, which nothing reads. The caret moves 10 ms after the
	key.
	"""
	world = editor("verbatim-e2e-review-words.txt - Notepad", FRUIT)

	def key(name: str, caret: int | None = None) -> None:
		"""A key the application answers by moving its caret, or one the reader keeps."""
		world.step("key", name)
		world.press(*((*KEYS[part], "") for part in name.split("+")), passed=caret is not None)
		if caret is not None:
			world.t += 10_000
			world.document("editor", FRUIT, caret)
			world.event("Text_TextSelectionChanged", "editor")

	key("control+home", 0)
	for name in ["numpad5", *["numpad6"] * 5, *["numpad4"] * 7]:
		key(name)
	key("control+home", 0)
	key("shift+numpad1")
	key("downarrow", FRUIT.index("Apple"))
	for name in [*["numpad4"] * 3, "shift+numpad9", "numpad7"]:
		key(name)
	key("control+end", len(FRUIT) - 1)
	key("numpad6")
	world.said(
		("verbatim-e 2e-review-words dot txt - Notepad  ", 2_760_000),
		("Fruit   Color   Price  ", 1_380_000),
		("Fruit  ", 420_000),
		("Color  ", 420_000),
		("Price  ", 420_000),
		("carriage return  ", 1_020_000),
		("Apple  ", 420_000),
		("red  ", 300_000),
		("Apple  ", 420_000),
		("carriage return  ", 1_020_000),
		("Price  ", 420_000),
		("Color  ", 420_000),
		("Fruit  ", 420_000),
		("Top  ", 300_000),
		("Fruit  ", 420_000),
		("Top  ", 300_000),
		("Fruit  ", 420_000),
		("Fruit   Color   Price  ", 1_380_000),
		("F", 60_000),
		("", 0),
		("Apple   red 1.20  ", 1_080_000),
		("carriage return  ", 1_020_000),
		("Price  ", 420_000),
		("Color  ", 420_000),
		("blank  ", 420_000),
		("Banana  yellow  0.50  ", 1_320_000),
		("blank  ", 420_000),
		("Bottom  ", 480_000),
		("carriage return  ", 1_020_000),
	)
	return world


def typing() -> World:
	"""A capital letter, a lock key, and a command that NVDA's menu answers."""
	world = editor("typing - Notepad", "\r")
	world.step("key", "shift+a")
	world.press((*KEYS["shift"], ""), (0x41, 0x1E, 0, "A"))
	world.t += 10_000
	world.document("editor", "A\r", 1)
	world.event("Text_TextSelectionChanged", "editor")
	world.step("key", "capslock")
	world.lock(0x14, 0x3A, True)
	world.said(
		("typing - Notepad  ", 1_080_000),
		("Text editor  document  blank  ", 1_800_000),
		("A", 60_000),
		("", 0),
		("caps lock on  ", 840_000),
	)
	return world


def typed_word() -> World:
	"""A letter, the same with Alt, and Enter, which NVDA's script takes and sends on."""
	world = editor("typing - Notepad", "\r")
	world.step("key", "a")
	world.press((0x41, 0x1E, 0, "a"))
	world.step("key", "alt+a")
	world.press((0xA4, 0x38, 0x20, ""), (0x41, 0x1E, 0x20, "a"))
	world.step("key", "enter")
	world.press((0x0D, 0x1C, 0, "\r"))
	world.said(
		("typing - Notepad  ", 1_080_000),
		("Text editor  document  blank  ", 1_800_000),
		("a", 60_000),
		("", 0),
		("a", 60_000),
		("", 0),
		("aa  ", 240_000),
		("a  ", 180_000),
	)
	return world


def childless(name: str) -> World:
	"""A window of a class in front, with nothing in it, so that NVDA looks for the text drawn there."""
	world = desktop()
	world.process(9000, r"C:\app.exe")
	world.window(FRAME, name, "Childless", DESKTOP, 9000, 9004)
	world.object(FRAME, 0, 9, "Childless", (DESKTOP, -4))
	world.object(FRAME, -4, 10, "Childless", (FRAME, 0))
	front(world, FRAME, FRAME)
	return world


def late_caret() -> World:
	"""Two lines down, the caret moving first late, and then too late for NVDA to wait for it."""
	lines = "one\rtwo\rthree\r"
	world = editor("late - Notepad", lines)
	for delay, caret in ((70_000, 4), (900_000, 8)):
		world.step("key", "downarrow")
		world.press((*KEYS["downarrow"], ""))
		world.t += delay
		world.document("editor", lines, caret)
		world.event("Text_TextSelectionChanged", "editor")
	world.said(
		("late - Notepad  ", 960_000),
		("Text editor  document  one  ", 1_680_000),
		("two  ", 300_000),
		("two  ", 300_000),
	)
	return world


def events() -> World:
	"""Live regions and a progress bar changing in Notepad, which keeps the focus."""
	world = editor("events - Notepad", "\r")
	for name in ("first", "second"):
		world.element(name, "editor", "Text", name, LiveSetting=1, IsKeyboardFocusable=False)
	world.element(
		"progress", "editor", "ProgressBar", "", IsKeyboardFocusable=False, RangeValueValue=0.0,
		RangeValueMinimum=0.0, RangeValueMaximum=100.0, ValueValue="0",
	)
	world.step("change", "live regions, the first again at once")
	for name in ("first", "second", "first"):
		world.event("LiveRegionChanged", name)
	for name, value in (("ValueValue", "20"), ("RangeValueValue", 40.0)):
		world.step("change", name)
		world.change("progress", **{name: value})
		held = {"text": value} if isinstance(value, str) else {"r8": value}
		world.uia({"property": {"name": name, "value": held}}, "progress")
	world.said(
		("events - Notepad  ", 1_080_000),
		("Text editor  document  blank  ", 1_800_000),
		("first  ", 420_000),
		("second  ", 480_000),
	)
	return world


def quick_focus() -> World:
	"""The focus passing through a button, and gone from it by the end of NVDA's first read of it."""
	world = editor("focus - Notepad", "\r")
	for name in ("passed", "reached"):
		world.element(name, "editor", "Button", name)
	world.step("change", "focus")
	world.takes = 5_000
	world.focus("passed")
	world.takes = 0
	world.t += 5_000
	world.move("reached")
	world.t += 50_000
	world.event("AutomationFocusChanged", "reached")
	world.said(
		("focus - Notepad  ", 1_020_000),
		("Text editor  document  blank  ", 1_800_000),
		("reached  button  ", 1_020_000),
	)
	return world


def french() -> World:
	"""Notepad in front with a French text."""
	world = editor("french - Notepad", "bonjour\r", culture=1036)
	world.said(("french - Notepad  ", 1_080_000), ("Text editor  document  bonjour  ", 1_920_000))
	return world


if __name__ == "__main__":
	print(globals()[sys.argv[1]]().text(), end="")
