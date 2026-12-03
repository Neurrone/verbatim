"""The gate between NVDA and Windows: every function NVDA takes from a DLL through `ctypes` comes from here.

A function is one of three things: real, where its answer depends only on its arguments or on this process;
a stand-in, where it reads the world; or refused, which raises a miss when it is called. So NVDA's own
wrappers (`winUser`, `winKernel`, `winBindings`) run unchanged, whichever module calls them and whenever they
took the function. `install` must run before anything imports NVDA or comtypes.
"""

import ctypes
import os
import threading
from collections.abc import Callable

from misses import miss

#: Real functions, by DLL. "*" is the whole DLL. The first are COM's own plumbing in this process.
real: dict[str, set[str]] = {
	"ole32": set("CoInitializeEx CoUninitialize CoTaskMemFree CoTaskMemAlloc CLSIDFromString StringFromCLSID".split()),
	"oleaut32": {"*"},
}
#: Stand-ins, by DLL and name.
standins: dict[tuple[str, str], Callable] = {}
#: The real functions NVDA called.
passed: set[tuple[str, str]] = set()
_originals: dict[tuple[str, str], Callable] = {}

_raised = threading.local()
_keep = []
_CFuncPtr = ctypes._CFuncPtr
_WINFUNCTYPE, _CFUNCTYPE = ctypes.WINFUNCTYPE, ctypes.CFUNCTYPE


def standin(dll: str, name: str | None = None):
	"""Registers a stand-in. Its arguments arrive as unsigned integers, as a native function sees them."""

	def register(function):
		standins[dll, name or function.__name__] = function
		return function

	return register


def allow(dll: str, names: str) -> None:
	"""Lets NVDA call the real functions `names`."""
	real.setdefault(dll, set()).update(names.split())


def genuine(dll: str, name: str):
	"""A DLL's own function, for a stand-in that adds to it."""
	return _originals[dll, name]()


def _address(function: Callable) -> int:
	"""A native address that calls `function`, and carries its exception past the native call."""

	def call(*args):
		try:
			return int(function(*args) or 0) & 0xFFFFFFFFFFFFFFFF
		except BaseException as error:
			_raised.error = error
			return 0

	thunk = _WINFUNCTYPE(ctypes.c_size_t, *[ctypes.c_size_t] * function.__code__.co_argcount)(call)
	_keep.append(thunk)
	return ctypes.cast(thunk, ctypes.c_void_p).value


class _Gated:
	"""What the gate adds to a function pointer's class."""

	source = None
	refused = False

	def __call__(self, *args, **kwargs):
		if self.refused:
			if self.source not in standins:
				raise miss(f"{'.'.join(self.source)}: not in the world, and not on the pass-through list")
			# comtypes takes its functions before a stand-in that needs comtypes can be registered.
			function = type(self)(_address(standins[self.source]))
			function.argtypes, function.restype, function.source = self.argtypes, self.restype, self.source
			return function(*args, **kwargs)
		if self.source is not None and self.source not in standins:
			passed.add(self.source)
		answer = super().__call__(*args, **kwargs)
		error, _raised.error = getattr(_raised, "error", None), None
		if error is not None:
			raise error
		return answer


def _take(dll, name, at: Callable, named: Callable):
	"""The function pointer for `name` in `dll`: `at` makes one from an address, `named` the real one."""
	library = os.path.basename(str(dll._name)).lower().removesuffix(".dll")
	source = (library, name if isinstance(name, str) else f"#{name}")
	if source in standins:
		_originals[source] = named
		function = at(_address(standins[source]))
	else:
		function = named()
		function.refused = not isinstance(dll, ctypes.PyDLL) and not {"*", source[1]} & real.get(library, set())
	function.source = source
	return function


def _getitem(self, name):
	if not issubclass(self._FuncPtr, _Gated):
		plain = self._FuncPtr
		members = {"_flags_": plain._flags_, "_restype_": plain._restype_}
		self._FuncPtr = type("_FuncPtr", (_Gated, plain), members)
	function = _take(self, name, self._FuncPtr, lambda: self._FuncPtr((name, self)))
	if isinstance(name, str):
		function.__name__ = name
	return function


_prototypes: dict[type, type] = {}


def _prototype(factory):
	"""A `WINFUNCTYPE` whose `(("name", dll), ...)` form takes its function from the gate too."""

	def wrapped(*args, **kwargs):
		plain = factory(*args, **kwargs)
		if plain in _prototypes:
			return _prototypes[plain]

		def new(cls, *args):
			if args and isinstance(args[0], tuple):
				name, dll = args[0]
				return _take(
					dll, name, lambda at: plain.__new__(cls, at), lambda: plain.__new__(cls, *args),
				)
			return plain.__new__(cls, *args)

		members = {"__new__": new, "_argtypes_": plain._argtypes_}
		members |= {"_flags_": plain._flags_, "_restype_": plain._restype_}
		_prototypes[plain] = type(plain.__name__, (_Gated, plain), members)
		return _prototypes[plain]

	return wrapped


def install() -> None:
	ctypes.CDLL.__getitem__ = _getitem
	ctypes.WINFUNCTYPE = _prototype(_WINFUNCTYPE)
	ctypes.CFUNCTYPE = _prototype(_CFUNCTYPE)
