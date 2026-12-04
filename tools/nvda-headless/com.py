"""The base of every COM object the harness gives NVDA."""

import ctypes
import logging

import comtypes._vtbl
from comtypes import GUID, COMObject, IUnknown
from misses import Errors, miss

_objects: dict[int, "Com"] = {}


def _address(pointer) -> int:
	return ctypes.cast(pointer, ctypes.c_void_p).value


class Com(COMObject):
	"""A COM object NVDA may keep for as long as it likes."""

	#: Interfaces its real counterpart does not have, which NVDA asks for and does without.
	without = ()

	def __init__(self):
		super().__init__()
		# The pointer is kept: comtypes takes an object apart once nothing outside holds it.
		self._kept = self.QueryInterface(IUnknown)
		_objects[_address(self._kept)] = self

	def pointer(self):
		return self.QueryInterface(self._com_interfaces_[0])

	def into(self, iid: int, at: int) -> int:
		"""Writes the interface a native caller asked for where it asked, and gives the result's code."""
		return self.IUnknown_QueryInterface(None, ctypes.cast(iid, ctypes.POINTER(GUID)), ctypes.c_void_p(at))

	def IUnknown_QueryInterface(self, this, riid, ppvObj):
		iid = riid[0]
		if iid not in self._com_pointers_ and not any(iid == interface._iid_ for interface in self.without):
			name = comtypes.com_interface_registry.get(str(iid), iid)
			miss(f"COM: {type(self).__name__} asked for {getattr(name, '__name__', name)}")
		return super().IUnknown_QueryInterface(this, riid, ppvObj)


def behind(pointer) -> Com:
	"""The harness's object behind a pointer NVDA passed."""
	return _objects[_address(pointer.QueryInterface(IUnknown))]


def behind_address(address: int) -> Com:
	"""The same for a pointer as a native function sees it, which holds no reference of its own."""
	pointer = ctypes.cast(address, ctypes.POINTER(IUnknown))
	pointer.AddRef()
	return behind(pointer)


def _missing(interface: str, method: str):
	def missing(*_):
		miss(f"COM: {interface}.{method} is not in the harness")
		return comtypes.hresult.E_NOTIMPL

	return missing


comtypes._vtbl._do_implement = _missing
# An exception inside a COM method reaches its caller only as a number, and the log, as does a property that is not
# in the harness, which comtypes only warns of.
logging.getLogger("comtypes").addHandler(Errors(logging.WARNING))
