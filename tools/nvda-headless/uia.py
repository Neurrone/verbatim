"""The UI Automation client, answered from the world.

Each stand-in is a real COM object, so NVDA and its native code reach it as they reach Windows' own.
"""

import array
import ctypes

import comtypes
import world
from comInterfaces import UIAutomationClient as UIA
from com import Com, behind
from gate import standin
from misses import miss


def _names(ending: str) -> dict[int, str]:
	"""UI Automation's names by id, such as "Name" for `UIA_NamePropertyId`."""
	found = {name: value for name, value in vars(UIA).items() if name.startswith("UIA_") and name.endswith(ending)}
	return {value: name[4 : -len(ending)] for name, value in found.items()}


PROPERTIES = _names("PropertyId")
PATTERNS = _names("PatternId") | {id: f"{name}2" for id, name in _names("Pattern2Id").items()}
ATTRIBUTES = _names("AttributeId")
EVENTS = {name: value for value, name in _names("EventId").items()}


class Reserved(Com):
	_com_interfaces_ = [comtypes.IUnknown]


NOT_SUPPORTED, MIXED = Reserved(), Reserved()


def native(value):
	"""A world's value as `comtypes` writes it."""
	if value == "empty":
		return None
	if value in ("not_supported", "mixed"):
		return (NOT_SUPPORTED if value == "not_supported" else MIXED).pointer()
	((kind, held),) = value.items()
	if kind == "failed":
		raise comtypes.ReturnHRESULT(held, None)
	if kind == "element":
		return Element(held).pointer()
	if kind == "elements":
		return Elements([found(id) for id in held]).pointer()
	if kind == "r8s":
		return array.array("d", map(float, held))
	if kind == "i4s":
		return array.array("i", held)
	return float(held) if kind == "r8" else held


def name_of(names: dict[int, str], id: int) -> str:
	"""What a world calls an id. A custom property is called by its GUID (Claude, 2026-12-04)."""
	custom = world.peek("header")["custom_properties"] if names is PROPERTIES else {}
	for guid, known in custom.items():
		if known == id:
			return guid
	if id not in names:
		raise miss(f"UI Automation: no name for id {id}")
	return names[id]


class Element(Com):
	_com_interfaces_ = [UIA.IUIAutomationElement9]

	def __init__(self, id: str, cached: dict | None = None):
		super().__init__()
		self.id, self.cached = id, cached
		#: Its children, where a cache asked for them.
		self.children: list | None = None

	def read(self, name: str, cached: bool, access: str = "plain"):
		if not cached:
			return native(world.read("property", element=self.id, name=name, access=access))
		if self.cached is None:
			raise miss(f"UI Automation: {name} read from an element with no cache")
		return native(world.read("cached_property", cached=self.cached, name=name, access=access))

	def __getattr__(self, name):
		kind = name[:7]
		if kind not in ("Current", "Cached") and name[:6] != "Cached":
			raise AttributeError(name)
		kind, name = ("Current", name[7:]) if kind == "Current" else ("Cached", name[6:])
		if name not in PROPERTIES.values():
			raise AttributeError(name)
		value = self.read(name, kind == "Cached")
		if name == "BoundingRectangle":
			left, top, width, height = map(int, value)
			return UIA.tagRECT(left, top, left + width, top + height)
		return value

	def GetCurrentPropertyValue(self, propertyId):
		return self.read(name_of(PROPERTIES, propertyId), False)

	def GetCurrentPropertyValueEx(self, propertyId, ignoreDefaultValue):
		return self.read(name_of(PROPERTIES, propertyId), False, "ignore_default" if ignoreDefaultValue else "plain")

	def GetCachedPropertyValue(self, propertyId):
		return self.read(name_of(PROPERTIES, propertyId), True)

	def GetCachedPropertyValueEx(self, propertyId, ignoreDefaultValue):
		return self.read(name_of(PROPERTIES, propertyId), True, "ignore_default" if ignoreDefaultValue else "plain")

	def GetRuntimeId(self):
		return world.read("runtime_id", element=self.id)

	def BuildUpdatedCache(self, cacheRequest):
		return found(self.id, cacheRequest)

	def GetCachedChildren(self):
		if self.children is None:
			raise miss("UI Automation: cached children read from an element with none cached")
		return Elements(self.children).pointer() if self.children else None

	def _pattern(self, id: int, cached: bool):
		name = name_of(PATTERNS, id)
		if cached and self.cached is None:
			raise miss(f"UI Automation: {name} pattern read from an element with no cache")
		has = (
			world.read("cached_pattern", cached=self.cached, name=name)
			if cached
			else world.read("pattern", element=self.id, name=name)
		)
		return pattern(self, name).pointer() if has else None

	def GetCurrentPattern(self, patternId):
		return self._pattern(patternId, False)

	def GetCachedPattern(self, patternId):
		return self._pattern(patternId, True)


class Elements(Com):
	_com_interfaces_ = [UIA.IUIAutomationElementArray]

	def __init__(self, elements: list):
		super().__init__()
		self.elements = elements
		self.Length = len(elements)

	def GetElement(self, index):
		return self.elements[index]


patterns: dict[str, type] = {}


def pattern(element: Element, name: str) -> Com:
	"""A pattern, whose properties are its element's, such as `ToggleToggleState`."""
	if name not in patterns:

		def read(self, member):
			for how in ("Current", "Cached"):
				if member.startswith(how):
					return self.element.read(name + member.removeprefix(how), how == "Cached")
			raise AttributeError(member)

		first = name.removesuffix("2")
		interface = getattr(UIA, f"IUIAutomation{first}Pattern{name.removeprefix(first)}")
		patterns[name] = type(f"{name}Pattern", (Com,), {"_com_interfaces_": [interface], "__getattr__": read})
	answer = patterns[name]()
	answer.element = element
	return answer


def found(id: str | None, request=None):
	"""An element as a call gives it, with a cache where it was asked for."""
	if id is None:
		return None
	if not request:
		return Element(id).pointer()
	request = behind(request)
	if request.TreeScope not in (UIA.TreeScope_Element, UIA.TreeScope_Children):
		raise miss(f"UI Automation: a cache of scope {request.TreeScope}")

	def cached(id: str) -> Element:
		return Element(id, world.read("build_cache", element=id, request=request.json()))

	if request.TreeScope == UIA.TreeScope_Element:
		return cached(id).pointer()
	element = Element(id)
	element.children = []
	# A cache request's own filter is the control view unless it is given another.
	child = world.read("walk", element=id, to="first_child", view="control")
	while child is not None:
		element.children.append(cached(child).pointer())
		child = world.read("walk", element=child, to="next", view="control")
	return element.pointer()


class CacheRequest(Com):
	_com_interfaces_ = [UIA.IUIAutomationCacheRequest]
	TreeScope = UIA.TreeScope_Element
	AutomationElementMode = UIA.AutomationElementMode_Full

	def __init__(self, properties=(), patterns=()):
		super().__init__()
		self.properties, self.patterns = set(properties), set(patterns)

	def json(self) -> dict:
		return {"properties": sorted(self.properties), "patterns": sorted(self.patterns)}

	def AddProperty(self, propertyId):
		self.properties.add(name_of(PROPERTIES, propertyId))

	def AddPattern(self, patternId):
		self.patterns.add(name_of(PATTERNS, patternId))

	def Clone(self):
		return CacheRequest(self.properties, self.patterns).pointer()


class Condition(Com):
	_com_interfaces_ = [UIA.IUIAutomationCondition]

	def __init__(self, view):
		super().__init__()
		self.view = view


class Walker(Com):
	_com_interfaces_ = [UIA.IUIAutomationTreeWalker]

	def __init__(self, view):
		super().__init__()
		self.view = view


def _step(member: str, to: str) -> None:
	def plain(self, element):
		return found(world.read("walk", element=behind(element).id, to=to, view=self.view))

	def cached(self, element, cacheRequest):
		return found(world.read("walk", element=behind(element).id, to=to, view=self.view), cacheRequest)

	setattr(Walker, member, plain)
	setattr(Walker, f"{member}BuildCache", cached)


_step("GetParentElement", "parent")
_step("GetFirstChildElement", "first_child")
_step("GetLastChildElement", "last_child")
_step("GetNextSiblingElement", "next")
_step("GetPreviousSiblingElement", "previous")
_step("NormalizeElement", "normalize")


class Proxies(Com):
	"""What UI Automation makes of MSAA's events, which a recording already holds."""

	_com_interfaces_ = [UIA.IUIAutomationProxyFactoryMapping]
	count = 0


class HandlerGroup(Com):
	_com_interfaces_ = [UIA.IUIAutomationEventHandlerGroup]

	def __init__(self):
		super().__init__()
		#: Each handler with its cache request and what it takes.
		self.handlers: list[tuple] = []

	def _add(self, scope, request, handler, interface, takes: set):
		# A reference of its own, as UI Automation keeps one.
		self.handlers.append((handler.QueryInterface(interface), behind(request), scope, takes))

	def AddPropertyChangedEventHandler(self, scope, cacheRequest, handler, propertyArray, propertyCount):
		names = {name_of(PROPERTIES, propertyArray[i]) for i in range(propertyCount) if propertyArray[i] in PROPERTIES}
		self._add(scope, cacheRequest, handler, UIA.IUIAutomationPropertyChangedEventHandler, names)

	def AddAutomationEventHandler(self, eventId, scope, cacheRequest, handler):
		self._add(scope, cacheRequest, handler, UIA.IUIAutomationEventHandler, {eventId})

	def AddNotificationEventHandler(self, scope, cacheRequest, handler):
		self._add(scope, cacheRequest, handler, UIA.IUIAutomationNotificationEventHandler, {"notification"})

	def AddActiveTextPositionChangedEventHandler(self, scope, cacheRequest, handler):
		self._add(scope, cacheRequest, handler, UIA.IUIAutomationActiveTextPositionChangedEventHandler, {"active text position"})


#: The elements NVDA registered each group on.
registered: list[tuple[str, HandlerGroup]] = []
#: The focus handler, with its cache request.
focus: list[tuple] = []


class Automation(Com):
	_com_interfaces_ = [UIA.IUIAutomation6]
	ReservedNotSupportedValue = property(lambda self: NOT_SUPPORTED.pointer())
	ReservedMixedAttributeValue = property(lambda self: MIXED.pointer())
	RawViewWalker = property(lambda self: Walker("all").pointer())
	ControlViewWalker = property(lambda self: Walker("control").pointer())
	ContentViewWalker = property(lambda self: Walker("content").pointer())
	ProxyFactoryMapping = property(lambda self: Proxies().pointer())
	# What UI Automation does with them is in the recording.
	CoalesceEvents = ConnectionRecoveryBehavior = 0

	def CreateTreeWalker(self, pCondition):
		return Walker(behind(pCondition).view).pointer()

	def CreateTrueCondition(self):
		return Condition("all").pointer()

	def CreateNotCondition(self, condition):
		return Condition({"not": behind(condition).view}).pointer()

	def CreatePropertyCondition(self, propertyId, value):
		value = getattr(value, "value", value)
		kinds = {bool: "bool", int: "i4", str: "text"}
		value = {kinds[type(value)]: value}
		return Condition({"property": {"name": name_of(PROPERTIES, propertyId), "value": value}}).pointer()

	def CreateCacheRequest(self):
		return CacheRequest().pointer()

	def GetRootElement(self):
		return found(world.read("root"))

	def GetRootElementBuildCache(self, cacheRequest):
		return found(world.read("root"), cacheRequest)

	def GetFocusedElement(self):
		return found(world.read("focused"))

	def GetFocusedElementBuildCache(self, cacheRequest):
		return found(world.read("focused"), cacheRequest)

	def ElementFromHandle(self, hwnd):
		return found(world.read("element_from_window", hwnd=hwnd))

	def ElementFromHandleBuildCache(self, hwnd, cacheRequest):
		return found(world.read("element_from_window", hwnd=hwnd), cacheRequest)

	def CheckNotSupported(self, value):
		value = getattr(value, "value", value)
		return isinstance(value, comtypes.IUnknown) and behind(value) is NOT_SUPPORTED

	def CompareElements(self, el1, el2):
		return world.read("same_element", one=behind(el1).id, other=behind(el2).id)

	def IntSafeArrayToNativeArray(self, intArray):
		numbers = intArray.unpack()
		held = (ctypes.c_int * len(numbers))(*numbers)
		self.kept = [*getattr(self, "kept", []), held]
		return ctypes.cast(held, ctypes.POINTER(ctypes.c_int)), len(numbers)

	def AddFocusChangedEventHandler(self, cacheRequest, handler):
		focus.append((handler.QueryInterface(UIA.IUIAutomationFocusChangedEventHandler), behind(cacheRequest)))

	def CreateEventHandlerGroup(self):
		return HandlerGroup().pointer()

	def AddEventHandlerGroup(self, element, handlerGroup):
		registered.append((behind(element).id, behind(handlerGroup)))

	def RemoveEventHandlerGroup(self, element, handlerGroup):
		registered.remove((behind(element).id, behind(handlerGroup)))


def _in_scope(sender: str, element: str, scope: int) -> bool:
	"""Whether a handler registered on an element takes events from a sender."""
	if sender == element:
		return bool(scope & UIA.TreeScope_Element)
	inner, outer = (element, sender) if scope & UIA.TreeScope_Ancestors else (sender, element)
	if not scope & (UIA.TreeScope_Ancestors | UIA.TreeScope_Descendants):
		return False
	try:
		while inner is not None and inner != outer:
			inner = world.peek("walk", element=inner, to="parent", view="all")
	except world.Gone:
		return False
	return inner == outer


def deliver(number: int, event: dict) -> None:
	"""Gives an event to each handler NVDA registered for it."""
	signal, sender = event["signal"], event["sender"]
	((kind, what),) = signal.items()
	if kind == "structure":
		# NVDA asks for none: a group here has no method that would.
		return

	def element(request: CacheRequest):
		return Element(sender, world.read("event_sender", event=number, request=request.json())).pointer()

	if what == "AutomationFocusChanged":
		for handler, request in focus:
			handler.HandleFocusChangedEvent(element(request))
		return
	if kind == "event" and what not in EVENTS:
		raise miss(f"UI Automation: an event named {what}")
	takes = {"event": lambda: EVENTS[what], "property": lambda: what["name"], "notification": lambda: kind}[kind]()
	for on, group in list(registered):
		for handler, request, scope, taken in group.handlers:
			if takes not in taken or not _in_scope(sender, on, scope):
				continue
			if kind == "event":
				handler.HandleAutomationEvent(element(request), takes)
			elif kind == "property":
				id = next(id for id, name in PROPERTIES.items() if name == takes)
				handler.HandlePropertyChangedEvent(element(request), id, native(what["value"]))
			else:
				handler.HandleNotificationEvent(
					element(request), what["kind"], what["processing"], what["text"], what["activity"],
				)


CLASSES = {str(UIA.CUIAutomation8._reg_clsid_): Automation}


@standin("ole32")
def CoCreateInstance(clsid, outer, context, iid, into):
	name = str(comtypes.GUID.from_address(clsid))
	if name not in CLASSES:
		raise miss(f"COM class {name}")
	return CLASSES[name]().into(iid, into)
