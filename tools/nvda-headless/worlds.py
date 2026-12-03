"""The hand-written worlds.

`python worlds.py <name>` prints one.
"""

import sys

from build import DESKTOP, World

EXPLORER = 4321
CABINET, BRIDGE = 0x2A0B12, 0x3B0C20
TITLE = "verbatim-e2e-b5 - File Explorer"


def explorer() -> World:
	"""Tab through a File Explorer window, as `f5-address-tab.jsonl` recorded NVDA doing.

	Names, roles, descriptions and positions are the capture's. No recording of the window exists, so its
	handles, class names, unnamed containers and event times are assumed.
	"""
	world = World()
	world.process(EXPLORER, r"C:\Windows\explorer.exe")
	world.window(CABINET, "CabinetWClass", TITLE, DESKTOP, EXPLORER, 4400, uia_server_side=True)
	world.window(
		BRIDGE, "Microsoft.UI.Content.DesktopChildSiteBridge", "", CABINET, EXPLORER, 4400, style=0x56000000,
		uia_server_side=True,
	)
	world.foreground(CABINET, BRIDGE)
	world.object(DESKTOP, -4, 10, "Desktop", None)
	world.object(CABINET, 0, 9, TITLE, (DESKTOP, -4))
	world.object(CABINET, -4, 10, TITLE, (CABINET, 0))
	world.element(
		"cabinet", "root", "Window", TITLE, NativeWindowHandle=CABINET, ProcessId=EXPLORER, ClassName="CabinetWClass",
	)
	world.element("bridge", "cabinet", "Pane", "", NativeWindowHandle=BRIDGE)
	xaml = {"FrameworkId": "XAML"}
	world.element("commands", "bridge", "Group", "", ClassName="CommandBar", IsContentElement=False, **xaml)
	world.element("more", "commands", "Button", "More options", ClassName="AppBarButton", **xaml)
	world.element(
		"details", "commands", "Button", "Details", ClassName="AppBarButton",
		HelpText="Show or hide the details pane.", PositionInSet=1, SizeOfSet=1, **xaml,
	)
	world.element("new tab", "bridge", "Button", "Add New Tab", ClassName="Button", **xaml)
	world.focus("new tab")
	for target in ("more", "details"):
		world.step("key", "tab")
		world.key(0x09, 0x0F, chars="\t")
		world.t += 30_000
		world.focus(target)
	return world


if __name__ == "__main__":
	print(globals()[sys.argv[1]]().text(), end="")
