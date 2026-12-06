"""MSAA's objects and Windows' functions for them, answered from the world."""

import ctypes

import helper
import world
from com import Com, behind_address
from comInterfaces import IAccessible2Lib as IA2
from comInterfaces.Accessibility import CAccPropServices, IAccessible, IAccIdentity, IAccPropServices
from comtypes import IServiceProvider, IUnknown
from comtypes.automation import VARIANT
from comtypes.typeinfo import IProvideClassInfo, IProvideClassInfo2
from gate import allow, standin
from misses import miss
from uia import CLASSES, native
from windows import signed, write

# Names of roles and states.
allow("oleacc", "GetRoleTextW GetStateTextW")


class Accessible(Com):
	_com_interfaces_ = [IAccessible]
	# The world's objects have no IAccessible2, no identity string and no type information.
	without = (
		IServiceProvider, IAccIdentity, IProvideClassInfo, IProvideClassInfo2,
		*(each for each in vars(IA2).values() if isinstance(each, type) and issubclass(each, IUnknown)),
	)

	def __init__(self, hwnd: int, object: int):
		super().__init__()
		self.hwnd, self.object = hwnd, object

	def IUnknown_QueryInterface(self, this, riid, ppvObj):
		if riid[0] == IServiceProvider._iid_:
			helper.refuse_browser(self.hwnd)
		return super().IUnknown_QueryInterface(this, riid, ppvObj)

	def id(self, child: int = 0) -> dict:
		return {"hwnd": self.hwnd, "object": self.object, "child": child}

	def give(self, found: dict | None, itself: int | None = 0):
		"""A related object: this one's child id, or another object."""
		if found is None:
			return None
		if (found["hwnd"], found["object"]) == (self.hwnd, self.object):
			return found["child"] or itself
		if found["child"]:
			raise miss(f"MSAA: a child of another object: {found}")
		return Accessible(found["hwnd"], found["object"]).pointer()

	def _get_accParent(self):
		found = world.read("object_parent", object=self.id())
		return found and Accessible(found["hwnd"], found["object"]).pointer()

	def _get_accChild(self, varChild):
		child = _child(varChild)
		if child:
			# A part of this object, which has none of its own.
			world.read("object", object=self.id(child))
			return None
		return self.pointer()

	def _get_accChildCount(self):
		return len(world.read("object_children", object=self.id()))

	def _get_accFocus(self):
		return self.give(world.read("object_focus", object=self.id()))

	def accLocation(self, varChild):
		return tuple(native(world.read("object", object=self.id(_child(varChild)))["location"]))


def _child(value) -> int:
	return getattr(value, "value", value) or 0


def _field(member: str, name: str) -> None:
	def read(self, varChild):
		return native(world.read("object", object=self.id(_child(varChild)))[name])

	setattr(Accessible, f"_get_{member}", read)


_field("accName", "name")
_field("accValue", "value")
_field("accDescription", "description")
_field("accRole", "role")
_field("accState", "states")
_field("accHelp", "help")
_field("accKeyboardShortcut", "shortcut")
_field("accDefaultAction", "default_action")


class PropServices(Com):
	"""Annotates NVDA's own windows, which are not simulated."""

	_com_interfaces_ = [IAccPropServices]


CLASSES[str(CAccPropServices._reg_clsid_)] = PropServices

E_FAIL = 0x80004005


@standin("oleacc")
def AccessibleObjectFromEvent(hwnd, object, child, into, into_child):
	found = Accessible(hwnd, signed(object))
	try:
		world.read("object", object=found.id(signed(child)))
	except world.Gone:
		return E_FAIL
	VARIANT.from_address(into_child).value = signed(child)
	return found.into(ctypes.addressof(IAccessible._iid_), into)


@standin("oleacc")
def AccessibleObjectFromWindow(hwnd, object, iid, into):
	found = Accessible(hwnd, signed(object))
	try:
		world.read("object", object=found.id())
	except world.Gone:
		return E_FAIL
	return found.into(iid, into)


@standin("oleacc")
def AccessibleChildren(accessible, start, count, into, obtained):
	parent = behind_address(accessible)
	children = world.read("object_children", object=parent.id())[start : start + count]
	for at, child in zip((VARIANT * count).from_address(into), children, strict=False):
		at.value = parent.give(child)
	write(obtained, ctypes.c_int(len(children)))
	return 0


@standin("oleacc")
def WindowFromAccessibleObject(accessible, into):
	write(into, ctypes.c_void_p(behind_address(accessible).hwnd))
	return 0
