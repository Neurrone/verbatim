"""The world server, read at the simulated time (`books/dev/src/reference/crates/verbatim-world.md`)."""

import ctypes
import json
from pathlib import Path

import clock
import gate
from comtypes import ReturnHRESULT
from misses import miss

LIBRARY = Path(__file__).parents[2] / "target" / "debug" / "verbatim_world.dll"


class _Text(ctypes.Structure):
	_fields_ = [("start", ctypes.c_void_p), ("length", ctypes.c_size_t)]


gate.allow("verbatim_world", "*")
_library = ctypes.CDLL(str(LIBRARY))
_library.verbatim_world_open.restype = _Text
_library.verbatim_world_open.argtypes = (ctypes.c_char_p, ctypes.c_size_t, ctypes.POINTER(ctypes.c_void_p))
_library.verbatim_world_call.restype = _Text
_library.verbatim_world_call.argtypes = (ctypes.c_void_p, ctypes.c_char_p, ctypes.c_size_t)
_library.verbatim_world_free.restype = None
_library.verbatim_world_free.argtypes = (_Text,)
_server = ctypes.c_void_p()
#: The processes the world names, each with when it first does.
pids: dict[int, int] = {}
#: The windows it names, each with when it first does.
hwnds: dict[int, int] = {}
#: The processes NVDA's in-process helper registered in, at any time, each with its creation time.
helped: set[tuple[int, int]] = set()
#: What the recorded reader's synthesizer was given, by its words: how long each took to be heard to its end, in
#: microseconds from when it was given, or `None` for one cut off first, in order.
lengths: dict[str, list[int | None]] = {}


def words(text: str) -> str:
	"""A text as an utterance is matched by: its words, one space between them."""
	return " ".join(text.split())


class Gone(ReturnHRESULT):
	"""Windows' own "not available", which a COM method gives as `UIA_E_ELEMENTNOTAVAILABLE`."""

	def __init__(self):
		super().__init__(0x80040201 - 2**32, None)


def _take(text: _Text) -> str:
	try:
		return ctypes.string_at(text.start, text.length).decode()
	finally:
		_library.verbatim_world_free(text)


def open_world(lines: str) -> None:
	data = lines.encode()
	error = _take(_library.verbatim_world_open(data, len(data), ctypes.byref(_server)))
	if error:
		raise ValueError(error)
	entries = list(map(json.loads, lines.splitlines()))
	for at in (entry["window"] for entry in entries if "window" in entry):
		hwnds[at["hwnd"]] = min(at["t"], hwnds.get(at["hwnd"], at["t"]))
	processes = [entry["process"] for entry in entries if "process" in entry]
	for process in processes:
		pids[process["pid"]] = min(process["t"], pids.get(process["pid"], process["t"]))
	helped.update((each["pid"], each["created"]) for each in processes if each["helper"] == "registered")
	for speech in sorted((entry["speech"] for entry in entries if "speech" in entry), key=lambda speech: speech["t"]):
		length = None if speech["heard"] is None else speech["heard"] - speech["t"]
		lengths.setdefault(words(speech["text"]), []).append(length)


def call(name: str | None = None, **request):
	"""One call of the C interface, by name where it takes nothing."""
	data = json.dumps(name or request).encode()
	reply = json.loads(_take(_library.verbatim_world_call(_server, data, len(data))))
	if "bad_call" in reply:
		raise ValueError(f"{reply['bad_call']}: {request}")
	return reply["answer"]


def _read(name: str, arguments: dict):
	answer = call(read=[clock.now, {name: arguments}])
	if "Ok" in answer:
		return answer["Ok"]
	if answer["Err"] == "gone":
		raise Gone
	raise miss(f"world: {name} {arguments}: {answer['Err']['miss']}")


def peek(name: str, /, **arguments):
	"""A fact a call rests on without reading it, which takes no time."""
	return _read(name, arguments)


def read(name: str, /, **arguments):
	"""One read, which takes as long as the recorded one had left."""
	answer = _read(name, arguments)
	for subject in ("element", "object"):
		if subject in arguments:
			clock.advance(_read(f"{subject}_read_ends", {subject: arguments[subject]}))
	return answer


def did(deed: dict) -> None:
	"""Tells the world what NVDA did to an application."""
	answer = call(did=[clock.now, deed])
	if "Err" in answer:
		raise miss(f"world: {deed}: {answer['Err']}")
