"""Builds a hand-written world, in the format of `crates/verbatim-world/src/format.rs`.

The builder keeps each element's state, so a change names only what changes.
"""

import json
import re
from pathlib import Path

CONTROLS = (
	"Button Calendar CheckBox ComboBox Edit Hyperlink Image ListItem List Menu MenuBar MenuItem ProgressBar "
	"RadioButton ScrollBar Slider Spinner StatusBar Tab TabItem Text ToolBar ToolTip Tree TreeItem Custom Group "
	"Thumb DataGrid DataItem Document SplitButton Window Pane Header HeaderItem Table TitleBar Separator"
).split()


class Unsupported:
	"""A property the element does not support, with the default UI Automation gives an ordinary read."""

	def __init__(self, default):
		self.default = default


#: Custom properties File Explorer's items have, by GUID.
ITEM_INDEX, ITEM_COUNT = "{92A053DA-2969-4021-BF27-514CFC2E4A69}", "{ABBF5C45-5CCC-47B7-BB4E-87CB87BBD162}"
class Other:
	"""A property that is another element."""

	def __init__(self, id: str):
		self.id = id


#: What UI Automation answers for an element that sets none of these.
DEFAULTS = {
	"AutomationId": "",
	"LocalizedControlType": "",
	"ProviderDescription": "",
	"IsTextPatternAvailable": False,
	"IsKeyboardFocusable": True,
	"HasKeyboardFocus": False,
	"IsPassword": False,
	"IsSelectionPatternAvailable": False,
	"IsSelectionItemPatternAvailable": False,
	"IsValuePatternAvailable": False,
	"IsEnabled": True,
	"IsOffscreen": False,
	"IsDataValidForForm": True,
	"IsRequiredForForm": False,
	"IsDialog": False,
	"FullDescription": "",
	"HelpText": "",
	"AccessKey": "",
	"AcceleratorKey": "",
	"ItemStatus": "",
	"PositionInSet": 0,
	"SizeOfSet": 0,
	"Level": 0,
	"LiveSetting": 0,
	"LandmarkType": 0,
	"AriaRole": "",
	"AriaProperties": "",
	"BoundingRectangle": (100.0, 100.0, 40.0, 30.0),
	"SelectionCanSelectMultiple": Unsupported(False),
	"SelectionItemIsSelected": Unsupported(False),
	"SelectionItemSelectionContainer": Unsupported(None),
	"ValueIsReadOnly": Unsupported(True),
	"ValueValue": Unsupported(""),
	"ExpandCollapseExpandCollapseState": Unsupported(3),
	"ToggleToggleState": Unsupported(0),
	"AnnotationTypes": Unsupported(()),
	"DragIsGrabbed": Unsupported(False),
	"RangeValueValue": Unsupported(0.0),
	"RangeValueMinimum": Unsupported(0.0),
	"RangeValueMaximum": Unsupported(0.0),
	"GridItemRow": Unsupported(0),
	"GridItemColumn": Unsupported(0),
	"GridItemRowSpan": Unsupported(1),
	"GridItemColumnSpan": Unsupported(1),
	"GridItemContainingGrid": Unsupported(None),
	"GridRowCount": Unsupported(0),
	"GridColumnCount": Unsupported(0),
	"TableItemRowHeaderItems": Unsupported(None),
	"TableItemColumnHeaderItems": Unsupported(None),
	ITEM_INDEX: Unsupported(0),
	ITEM_COUNT: Unsupported(0),
}


def value(held) -> dict | str:
	"""A value of the world format."""
	if held is None:
		return "empty"
	if isinstance(held, Other):
		return {"element": held.id}
	kinds = {bool: "bool", int: "i4", float: "r8", str: "text"}
	if type(held) in kinds:
		return {kinds[type(held)]: held}
	return {"r8s" if held and isinstance(held[0], float) else "i4s": list(held)}


def prop(held) -> dict:
	if isinstance(held, Unsupported):
		return {"plain": value(held.default), "ex": "not_supported"}
	return {"plain": value(held), "ex": value(held)}


HEADER = {
	"format": 1,
	"windows_build": 26300,
	"display_version": "26H2",
	"revision": 0,
	"uia_core": "",
	"recorder": "hand-written",
	"clock_frequency": 10_000_000,
	"dpi": 96,
	"monitors": [[0, 0, 1920, 1080]],
	"keyboard_layout": "00000809",
	"sticky_keys": False,
	"locale": "en-GB",
	"time_format": "HH:mm",
	"date_format": "dd/MM/yyyy",
	"custom_properties": {ITEM_INDEX: 30300, ITEM_COUNT: 30301},
	"custom_annotations": {
		"{A015030C-5B44-4EAC-B0CC-21BA35DE6D07}": 60100,
		"{26BAEBC6-591E-4116-BBCF-E9A7996CD169}": 60101,
		"{25330951-A372-4DB9-A88A-85137AD008D2}": 60102,
	},
}
#: What a text has throughout.
ATTRIBUTES = {
	"AnnotationTypes": {"i4s": []}, "IsReadOnly": {"bool": False},
	"StyleId": {"i4": 0}, "StyleName": {"text": ""}, "FontName": {"text": "Consolas"}, "FontSize": {"r8": 11.0},
	"FontWeight": {"i4": 400}, "IsItalic": {"bool": False}, "Link": "not_supported",
	"StrikethroughStyle": {"i4": 0}, "UnderlineStyle": {"i4": 0},
}
DESKTOP = 0x10010
IDLE = {"active": None, "focus": None, "capture": None, "caret": None, "menu_owner": None, "flags": 0}


#: How long a character of a hand-written world's utterance takes to say, in microseconds: the rate a replay gives
#: Verbatim's speech, read from where it is written (Claude, 2026-12-04).
CHARACTER = int(
	re.search(
		r"^const CHARACTER: u64 = ([\d_]+);$",
		(Path(__file__).parents[2] / "crates/verbatim-scenario-replay/src/speaker.rs").read_text(encoding="utf-8"),
		re.MULTILINE,
	)[1]
)


class World:
	"""The lines so far, and the time the next one has, in microseconds."""

	def __init__(self, **header):
		self.lines: list[dict] = [{"header": HEADER | header}]
		self.t = 0
		#: How long reading an element takes.
		self.takes = 0
		self.elements: dict[str, dict] = {}
		self.steps = 0
		self.focused = None
		self.windows: dict[int, dict] = {}
		self.add("desktop", input_desktop="Default", locked=False)
		# Windows does not open it for NVDA.
		self.process(600, "csrss.exe", refused=0x80070005 - 2**32, created=None, architecture=None)
		self.window(DESKTOP, "#32769", "", None, 600, 604)
		self.add("thread", tid=604, gui_thread=IDLE)
		self.element("root", None, "Pane", "Desktop 1", NativeWindowHandle=DESKTOP, ProcessId=600, ClassName="#32769")

	def add(self, line: str, **fields) -> None:
		self.lines.append({line: {"t": self.t, **fields}})

	def said(self, *texts: str) -> None:
		"""What NVDA's synthesizer is given in this world, in order, each text as it is given and lasting as long as
		its characters take at `CHARACTER`, where a recording tells how long each took."""
		for text in texts:
			self.lines.append({"speech": {"t": 0, "text": text, "heard": len(text) * CHARACTER}})

	def text(self) -> str:
		return "\n".join(map(json.dumps, self.lines)) + "\n"

	def process(self, pid: int, image: str, **facts) -> None:
		defaults = {
			"event": "start", "helper": "absent", "product": None, "version": None, "created": pid, "architecture": "x64",
		}
		self.add("process", pid=pid, image=image, identity="", **defaults | facts)

	def window(self, hwnd: int, name: str, text: str, parent: int | None, pid: int, tid: int, **facts) -> None:
		defaults = {
			"class": name, "text": text, "style": 0x16CF0000, "exstyle": 0, "control_id": 0, "owner": None,
			"visible": True, "enabled": True, "rect": [0, 0, 800, 600], "hung": False, "uia_server_side": False,
			"ghost": None,
		}
		self.windows[hwnd] = {"hwnd": hwnd, "parent": parent, "pid": pid, "tid": tid} | defaults | facts
		self.add("window", **self.windows[hwnd])

	def foreground(self, hwnd: int, focus: int) -> None:
		self.add("foreground", hwnd=hwnd, tid=self.windows[hwnd]["tid"], gui_thread=IDLE | {"active": hwnd, "focus": focus})

	def element(self, id: str, parent: str | None, control: str, name: str, patterns=(), **props) -> None:
		facts = DEFAULTS | {
			"ControlType": 50000 + CONTROLS.index(control), "Name": name, "ClassName": "", "FrameworkId": "Win32",
			"NativeWindowHandle": 0, "IsControlElement": True, "IsContentElement": True,
		}
		if parent:
			facts["ProcessId"] = self.elements[parent]["props"]["ProcessId"]
			self.elements[parent]["children"].append(id)
		unknown = set(props) - set(facts) - {"ProcessId"}
		if unknown:
			raise ValueError(f"not a property the builder knows: {unknown}")
		number = len(self.elements) + 1
		self.elements[id] = {
			"parent": parent, "children": [], "props": facts | props, "patterns": set(patterns), "number": number,
		}
		self.write(id)
		if parent:
			self.write(parent)

	def write(self, id: str) -> None:
		self.lines.append({"element": self.reading(id)})

	def reading(self, id: str) -> dict:
		"""A read of an element, as it is now."""
		held = self.elements[id]
		props = held["props"]
		patterns = ("Text", "Text2", "TextEdit", "Value", "SelectionItem", "Selection2", "Toggle", "Invoke", "Window")
		return {
			"t0": self.t, "t1": self.t + self.takes, "id": id, "runtime_id": [42, held["number"]],
			"view": {"control": props["IsControlElement"], "content": props["IsContentElement"]},
			"raw_parent": {"is": held["parent"]} if held["parent"] else "none",
			"raw_children": {"complete": True, "items": list(held["children"])},
			"props": {name: prop(value) for name, value in props.items()},
			"patterns": {name: name in held["patterns"] for name in patterns},
		}

	def document(
		self, id: str, content: str, caret: int, selected: int | None = None, culture: int = 2057,
	) -> None:
		"""An element's text, with the caret, or a selection that ends at it."""
		lines = [at for at in range(len(content)) if not at or content[at - 1] == "\r"]
		words = [
			at for at in range(len(content))
			if not at or content[at - 1] == "\r" or content[at] == "\r"
			or (content[at - 1].isspace() and not content[at].isspace())
		]
		self.lines.append({
			"text": {
				"t0": self.t, "t1": self.t, "element": id, "model": "uia", "selects": 1, "content": content,
				"runs": [{"span": [0, len(content)], "attributes": ATTRIBUTES | {"Culture": {"i4": culture}}}],
				"selection": {"complete": True, "items": [[caret if selected is None else selected, caret]]},
				"caret": {"is": {"at": caret, "active": True}},
				"visible": {"complete": True, "items": [[0, len(content)]]},
				"boundaries": {
					"character": "code_points", "word": {"starts": words}, "line": {"starts": lines},
					"paragraph": {"starts": lines}, "document": "whole",
				},
				"end": "final_mark" if content.endswith("\r") else "reachable",
				"embedded": {"complete": True, "items": []},
			},
		})

	def change(self, id: str, **props) -> None:
		self.elements[id]["props"].update(props)
		self.write(id)

	def focus(self, id: str) -> None:
		"""The application moves the focus, and UI Automation says so."""
		self.move(id)
		self.event("AutomationFocusChanged", id)

	def move(self, id: str) -> None:
		"""The application moves the focus."""
		if self.focused:
			self.change(self.focused, HasKeyboardFocus=False)
		self.focused = id
		self.change(id, HasKeyboardFocus=True)
		self.add("focus", id=id)

	def event(self, name: str, sender: str) -> None:
		self.uia({"event": name}, sender)

	def uia(self, signal: dict, sender: str) -> None:
		held = self.reading(sender)
		what = {"signal": signal, "sender": sender, "cached": held["props"], "patterns": held["patterns"]}
		self.add("event", kind={"uia": what})

	def win(self, event: int, hwnd: int, object: int = 0, child: int = 0) -> None:
		id = {"hwnd": hwnd, "object": object, "child": child}
		thread = self.windows[hwnd]["tid"]
		self.add("event", kind={"win": {"event": event, "object": id, "thread": thread, "time": self.t // 1000}})

	def object(self, hwnd: int, object: int, role: int, name: str, parent: tuple | None, children=(), focus=None, **facts) -> None:
		"""An MSAA object of a window, its parent and children given as window and object id."""
		ids = [{"hwnd": at[0], "object": at[1], "child": 0} for at in children]
		props = {
			"role": role, "states": 0x100000, "name": name, "value": None, "description": None, "help": None,
			"shortcut": None, "default_action": None, "location": (0, 0, 800, 600),
		}
		self.lines.append({
			"msaa": {
				"t0": self.t, "t1": self.t, "id": {"hwnd": hwnd, "object": object, "child": 0},
				"props": {name: value(held) for name, held in (props | facts).items()},
				"parent": {"is": {"hwnd": parent[0], "object": parent[1], "child": 0}} if parent else "none",
				"children": {"complete": True, "items": ids},
				"focus": {"is": {"hwnd": focus[0], "object": focus[1], "child": 0}} if focus else "none",
			},
		})

	def message(self, hwnd: int, message: int, wparam: int, lparam: int, answer: int, buffer: bytes | None = None) -> None:
		written = None if buffer is None else list(buffer)
		self.add("message", hwnd=hwnd, msg=message, wparam=wparam, lparam=lparam, sent=None, answer=answer, buffer=written)

	def step(self, action: str, target: str) -> None:
		"""A step two seconds after the last."""
		self.t += 2_000_000
		self.steps += 1
		self.add("step", n=self.steps, part="body", action=action, target=target, until="")

	def press(self, *keys: tuple, passed: bool = True) -> None:
		"""Keys held down in order and released in reverse, the last of which the recorded reader passed or kept.

		Each is its virtual key, its scan code, its hook flags and its character.
		"""
		for key in keys:
			self._key(*key, passed or key != keys[-1])
			self.t += 10_000
		for key in reversed(keys):
			vk, scan, flags, _ = key
			self._key(vk, scan, flags | 0x80, "", passed or key != keys[-1])

	def lock(self, vk: int, scan: int, on: bool) -> None:
		"""A lock key pressed and released."""
		self._key(vk, scan, 0, "", True, on)
		self.t += 10_000
		self._key(vk, scan, 0x80, "", True)

	def _key(self, vk: int, scan: int, flags: int, chars: str, passed: bool, toggled: bool | None = None) -> None:
		self.add(
			"key", vk=vk, scan=scan, flags=flags | 0x10, injected=True, chars=chars, toggled=toggled,
			passed=self.t if passed else None,
		)
