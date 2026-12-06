"""UI Automation's text, answered from the world."""

import world
from com import Com, behind
from comInterfaces import UIAutomationClient as UIA
from uia import ATTRIBUTES, Elements, found, name_of, native, patterns

#: In the order of `TextUnit` and `TextPatternRangeEndpoint`.
UNITS = ("character", "format", "word", "line", "paragraph", "page", "document")
ENDS = ("start", "end")


class Range(Com):
	_com_interfaces_ = [UIA.IUIAutomationTextRange3]

	def __init__(self, range: dict):
		super().__init__()
		self.range = range

	def Clone(self):
		return Range(self.range).pointer()

	def Compare(self, range):
		other = behind(range)
		return self.range["element"] == other.range["element"] and not any(
			self.CompareEndpoints(end, range, end) for end in (0, 1)
		)

	def CompareEndpoints(self, srcEndPoint, range, targetEndPoint):
		ends = {"end": ENDS[srcEndPoint], "other": behind(range).range, "other_end": ENDS[targetEndPoint]}
		return world.read("compare_endpoints", range=self.range, **ends)

	def ExpandToEnclosingUnit(self, textUnit):
		self.range = world.read("expand", range=self.range, unit=UNITS[textUnit])

	def GetText(self, maxLength):
		return world.read("text", range=self.range, most=None if maxLength < 0 else maxLength)

	def Move(self, unit, count):
		moved = world.read("move_range", range=self.range, unit=UNITS[unit], count=count)
		self.range = moved["range"]
		return moved["moved"]

	def MoveEndpointByUnit(self, endpoint, unit, count):
		moved = world.read("move_endpoint", range=self.range, end=ENDS[endpoint], unit=UNITS[unit], count=count)
		self.range = moved["range"]
		return moved["moved"]

	def MoveEndpointByRange(self, srcEndPoint, range, targetEndPoint):
		ends = {"end": ENDS[srcEndPoint], "other": behind(range).range, "other_end": ENDS[targetEndPoint]}
		self.range = world.read("set_endpoint", range=self.range, **ends)

	def GetAttributeValue(self, attr):
		return native(world.read("attribute", range=self.range, name=name_of(ATTRIBUTES, attr)))

	def GetAttributeValues(self, attributeIds, attributeIdCount):
		return [self.GetAttributeValue(attributeIds[i]) for i in range(attributeIdCount)]

	def GetEnclosingElement(self):
		return self.GetEnclosingElementBuildCache(None)

	def GetEnclosingElementBuildCache(self, cacheRequest):
		return found(world.read("enclosing_element", range=self.range), cacheRequest)

	def GetChildren(self):
		return self.GetChildrenBuildCache(None)

	def GetChildrenBuildCache(self, cacheRequest):
		children = world.read("range_children", range=self.range)
		return Elements([found(id, cacheRequest) for id in children]).pointer()

	def Select(self):
		start, end = self.range["span"]
		world.did({"act": {"select_text": {"element": self.range["element"], "span": [start, end]}}})


class Ranges(Com):
	_com_interfaces_ = [UIA.IUIAutomationTextRangeArray]

	def __init__(self, ranges: list[dict]):
		super().__init__()
		self.ranges = ranges
		self.Length = len(ranges)

	def GetElement(self, index):
		return Range(self.ranges[index]).pointer()


class TextPattern(Com):
	_com_interfaces_ = [UIA.IUIAutomationTextPattern]
	DocumentRange = property(lambda self: Range(world.read("document_range", element=self.element.id)).pointer())

	SupportedTextSelection = property(lambda self: world.read("supported_text_selection", element=self.element.id))

	def GetSelection(self):
		return Ranges(world.read("selection", element=self.element.id)).pointer()

	def GetVisibleRanges(self):
		return Ranges(world.read("visible_ranges", element=self.element.id)).pointer()


class TextPattern2(TextPattern):
	_com_interfaces_ = [UIA.IUIAutomationTextPattern2]

	def GetCaretRange(self):
		caret = world.read("caret", element=self.element.id)
		if caret is None:
			return False, None
		whole = world.read("document_range", element=self.element.id)
		return caret["active"], Range(whole | {"span": [caret["at"], caret["at"]]}).pointer()


patterns["Text"], patterns["Text2"] = TextPattern, TextPattern2
