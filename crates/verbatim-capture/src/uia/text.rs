//! An element's text by UI Automation's text pattern.

use crate::called::NoObject;
use std::collections::BTreeMap;

use verbatim_world::format::{Unit, Value, WorldTime};
use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, IUIAutomationTextPattern, IUIAutomationTextPattern2,
    IUIAutomationTextRange, IUIAutomationTextRange3, IUIAutomationTextRangeArray,
    TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start, TextUnit, TextUnit_Character,
    TextUnit_Document, TextUnit_Format, TextUnit_Line, TextUnit_Page, TextUnit_Paragraph,
    TextUnit_Word, UIA_TEXTATTRIBUTE_ID, UIA_TextPattern2Id, UIA_TextPatternId,
};
use windows::core::{BOOL, Interface};

use crate::clock::Clock;
use crate::names;
use crate::text::{Inside, Provider};
use crate::variant::{named, runtime_id, value, variants};

/// The text of one element.
pub struct UiaText {
    pattern: IUIAutomationTextPattern,
    /// The pattern that gives the caret, where there is one.
    caret: Option<IUIAutomationTextPattern2>,
    clock: Clock,
}

/// The most embedded elements that are asked about, with several calls each.
const MOST_EMBEDDED: i32 = 100;

impl UiaText {
    /// The text of `element`, none when it has none.
    #[must_use]
    pub fn of(element: &IUIAutomationElement, clock: Clock) -> Option<Self> {
        // SAFETY: a call on a live element, with the pattern's own interface.
        let pattern = unsafe { element.GetCurrentPatternAs(UIA_TextPatternId) }.ok()?;
        Some(Self {
            pattern,
            // SAFETY: as above.
            caret: unsafe { element.GetCurrentPatternAs(UIA_TextPattern2Id) }.ok(),
            clock,
        })
    }
}

fn unit(unit: Unit) -> TextUnit {
    match unit {
        Unit::Character => TextUnit_Character,
        Unit::Format => TextUnit_Format,
        Unit::Word => TextUnit_Word,
        Unit::Line => TextUnit_Line,
        Unit::Paragraph => TextUnit_Paragraph,
        Unit::Page => TextUnit_Page,
        Unit::Document => TextUnit_Document,
    }
}

fn ranges(
    read: windows::core::Result<IUIAutomationTextRangeArray>,
) -> Option<Vec<IUIAutomationTextRange>> {
    let array = match crate::called::object(read) {
        Ok(array) => array,
        // No error and no array: there are none.
        Err(NoObject::Absent) => return Some(Vec::new()),
        Err(NoObject::Failed) => return None,
    };
    // SAFETY: a local read of a live array.
    let length = unsafe { array.Length() }.ok()?;
    // SAFETY: as above, with an index inside it.
    let ranges = (0..length).map(|index| unsafe { array.GetElement(index) }.ok());
    ranges.collect()
}

/// `range` with its end moved to its start.
fn collapsed(range: &IUIAutomationTextRange) -> Option<IUIAutomationTextRange> {
    // SAFETY: a call on a live range.
    let copy = unsafe { range.Clone() }.ok()?;
    let (start, end) = (TextPatternRangeEndpoint_Start, TextPatternRangeEndpoint_End);
    // SAFETY: a call on two live ranges of one text.
    unsafe { copy.MoveEndpointByRange(end, range, start) }.ok()?;
    Some(copy)
}

impl Provider for UiaText {
    type Range = IUIAutomationTextRange;
    type Node = IUIAutomationElement;

    fn document(&mut self) -> Option<IUIAutomationTextRange> {
        // SAFETY: a call on a live pattern.
        unsafe { self.pattern.DocumentRange() }.ok()
    }

    fn selects(&mut self) -> Option<i32> {
        // SAFETY: as above.
        let selects = unsafe { self.pattern.SupportedTextSelection() }.ok()?;
        Some(selects.0)
    }

    fn selection(&mut self) -> Option<Vec<IUIAutomationTextRange>> {
        // SAFETY: as above.
        ranges(unsafe { self.pattern.GetSelection() })
    }

    fn visible(&mut self) -> Option<Vec<IUIAutomationTextRange>> {
        // SAFETY: as above.
        ranges(unsafe { self.pattern.GetVisibleRanges() })
    }

    fn caret(&mut self) -> Option<Option<(IUIAutomationTextRange, bool)>> {
        let Some(pattern) = &self.caret else {
            return Some(None);
        };
        let mut active = BOOL::default();
        // SAFETY: as above, with a local out-parameter.
        match crate::called::object(unsafe { pattern.GetCaretRange(&raw mut active) }) {
            Ok(range) => Some(Some((range, active.as_bool()))),
            Err(NoObject::Absent) => Some(None),
            Err(NoObject::Failed) => None,
        }
    }

    fn text(&mut self, range: &IUIAutomationTextRange) -> Option<String> {
        // SAFETY: a call on a live range; -1 asks for the whole text.
        let text = unsafe { range.GetText(-1) }.ok()?;
        Some(String::from_utf16_lossy(&text))
    }

    fn same(&mut self, one: &IUIAutomationTextRange, other: &IUIAutomationTextRange) -> bool {
        // SAFETY: a call on two live ranges of one text.
        unsafe { one.Compare(other) }.is_ok_and(BOOL::as_bool)
    }

    fn before(
        &mut self,
        document: &IUIAutomationTextRange,
        range: &IUIAutomationTextRange,
    ) -> Option<IUIAutomationTextRange> {
        // SAFETY: a call on a live range.
        let before = unsafe { document.Clone() }.ok()?;
        let (start, end) = (TextPatternRangeEndpoint_Start, TextPatternRangeEndpoint_End);
        // SAFETY: a call on two live ranges of one text.
        unsafe { before.MoveEndpointByRange(end, range, start) }.ok()?;
        Some(before)
    }

    fn start(&mut self, range: &IUIAutomationTextRange) -> Option<IUIAutomationTextRange> {
        collapsed(range)
    }

    fn enclosing(
        &mut self,
        range: &IUIAutomationTextRange,
        of: Unit,
    ) -> Option<IUIAutomationTextRange> {
        let one = collapsed(range)?;
        // SAFETY: a call on a live range.
        unsafe { one.ExpandToEnclosingUnit(unit(of)) }.ok()?;
        Some(one)
    }

    fn next(
        &mut self,
        range: &IUIAutomationTextRange,
        by: Unit,
        count: i32,
    ) -> Option<(IUIAutomationTextRange, i32)> {
        // SAFETY: a call on a live range.
        let next = unsafe { range.Clone() }.ok()?;
        let (start, end) = (TextPatternRangeEndpoint_Start, TextPatternRangeEndpoint_End);
        // SAFETY: a call on two live ranges of one text.
        unsafe { next.MoveEndpointByRange(start, range, end) }.ok()?;
        // SAFETY: a call on a live range.
        let moved = unsafe { next.MoveEndpointByUnit(end, unit(by), count) }.ok()?;
        Some((next, moved))
    }

    fn last(&mut self, document: &IUIAutomationTextRange) -> Option<IUIAutomationTextRange> {
        let last = collapsed(document)?;
        // SAFETY: a call on a live range, which stops at the text's end.
        unsafe { last.Move(TextUnit_Character, i32::MAX) }.ok()?;
        Some(last)
    }

    fn attributes(&mut self, range: &IUIAutomationTextRange) -> Option<BTreeMap<String, Value>> {
        let ids: Vec<_> = (names::FIRST_ATTRIBUTE..)
            .take(names::ATTRIBUTES.len())
            .collect();
        let ids: Vec<_> = ids.into_iter().map(UIA_TEXTATTRIBUTE_ID).collect();
        let range: IUIAutomationTextRange3 = range.cast().ok()?;
        // SAFETY: a call on a live range, whose answer this function owns.
        let values = variants(unsafe { range.GetAttributeValues(&ids) }.ok()?)?;
        let values = values.iter().map(|one| value(one, &mut Vec::new()));
        let names = names::ATTRIBUTES.iter().map(|name| (*name).to_owned());
        Some(names.zip(values).collect())
    }

    fn embedded(&mut self, range: &IUIAutomationTextRange) -> Option<Vec<Inside<Self>>> {
        // SAFETY: a call on a live range.
        let children = match crate::called::object(unsafe { range.GetChildren() }) {
            Ok(children) => children,
            Err(NoObject::Absent) => return Some(Vec::new()),
            Err(NoObject::Failed) => return None,
        };
        // SAFETY: a local read of a live array.
        let length = unsafe { children.Length() }.ok()?;
        if length > MOST_EMBEDDED {
            return None;
        }
        let embedded = (0..length).map(|index| {
            // SAFETY: as above, with an index inside it.
            let child = unsafe { children.GetElement(index) }.ok()?;
            // SAFETY: a call on a live pattern with a live element.
            let range = unsafe { self.pattern.RangeFromChild(&child) }.ok()?;
            Some((named(&runtime_id(&child)?), child, range))
        });
        embedded.collect()
    }

    fn now(&self) -> WorldTime {
        self.clock.now()
    }
}
