"""The hand-written worlds.

`python worlds.py <name>` prints one.
"""

import sys

from build import DESKTOP, ITEM_COUNT, ITEM_INDEX, Other, World

EXPLORER, SHELL, NOTEPAD = 4321, 3332, 8120
PROGMAN, CABINET, BRIDGE = 0x10150, 0x2A0B12, 0x3B0C20
XAML = {"FrameworkId": "XAML"}
FOREGROUND = 3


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
	return world


def front(world: World, hwnd: int, focus: int) -> None:
	"""A window comes to the front."""
	world.step("front", world.windows[hwnd]["text"])
	world.t += 20_000
	world.foreground(hwnd, focus)
	world.win(FOREGROUND, hwnd)


def tab(world: World) -> None:
	world.step("key", "tab")
	world.key(0x09, 0x0F, chars="\t")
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
	world.object(CABINET, -4, 10, title, (CABINET, 0))
	frame = {"NativeWindowHandle": CABINET, "ProcessId": EXPLORER, "ClassName": "CabinetWClass"}
	world.element("cabinet", "root", "Window", title, **frame)
	world.element("bridge", "cabinet", "Pane", "", NativeWindowHandle=BRIDGE, ClassName=site)
	world.element("bar", "bridge", "Group", "", IsContentElement=False, **XAML)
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
	world.element("tabs", "bridge", "Tab", "", ClassName="TabView", **XAML)
	world.element("tab list", "tabs", "List", "", ClassName="TabListView", **XAML)
	world.element(
		"tab", "tab list", "TabItem", "verbatim-e2e-b5", ["SelectionItem"], ClassName="ListViewItem",
		IsSelectionItemPatternAvailable=True, SelectionItemIsSelected=True, PositionInSet=1, SizeOfSet=1, **XAML,
	)
	world.element("new tab", "tabs", "Button", "Add New Tab", ClassName="Button", **XAML)
	front(world, CABINET, BRIDGE)
	for target in ("this pc", "search", "more", "details", "inbox", "tab", "new tab"):
		tab(world)
		world.focus(target)
	return world


if __name__ == "__main__":
	print(globals()[sys.argv[1]]().text(), end="")
