"""Refuses what reaches the live machine without a DLL's function, which `gate.py` covers.

Python reports each such thing it does to an audit hook. Reading an environment variable is not among them.
"""

import sys
from pathlib import Path

from misses import miss

REFUSED = (
	"_winapi.", "_wmi.", "os.startfile", "os.system", "socket.", "subprocess.", "urllib.", "webbrowser.", "winreg.",
	"winsound.",
)
FILES = ("open", "os.listdir", "os.scandir")


def install(folders: list[Path]) -> None:
	"""Refuses files outside `folders` too. It cannot be undone, as an audit hook cannot."""
	allowed = tuple(str(folder).lower() for folder in (*folders, sys.base_prefix, Path(__file__).parent))

	def hook(event: str, args: tuple) -> None:
		outside = event in FILES and isinstance(args[0], str) and not args[0].lower().startswith(allowed)
		if outside or event.startswith(REFUSED):
			raise miss(f"the live machine: {event} {args[0] if args else ''}")

	sys.addaudithook(hook)
