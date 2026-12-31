//! What a text range is asked, and how it is moved.
//!
//! Ported in design from NVDA's
//! `source/UIAHandler/_remoteOps/remoteTypes/textRange.py` (copyright NV
//! Access Limited and contributors, GPL version 2 or later, used here under
//! GPL-3.0-or-later).

use super::kind::{Any, Array, Bool, Element, Int, Str, TextRange};
use super::{Builder, Reg};
use crate::instruction::{Instruction, OperandId};

impl Builder {
    /// Emits an instruction whose answer is a provider's list, and a null one made
    /// an empty one, as the calls read it (`verbatim-uia`'s `found`). Every list
    /// that a provider gives is read by this, and no caller asks whether one is
    /// null; a value of another type still fails where it is used.
    ///
    /// A new read of a provider has cells in the matrix that show a program and the
    /// calls answer alike where the provider gives null, a wrong type and a failure
    /// (`crates/verbatim-api-matrix/src/contract/facts/faults.rs`).
    #[track_caller]
    pub(super) fn list(&mut self, read: impl FnOnce(OperandId) -> Instruction) -> Reg<Array> {
        let list: Reg<Array> = self.produce(read);
        let none = self.is_null(list);
        self.if_(none, |b| {
            let empty = b.new_array();
            b.set(list, empty);
        });
        list
    }

    // Text ranges.

    /// A copy of the range.
    #[track_caller]
    pub fn text_range_clone(&mut self, range: Reg<TextRange>) -> Reg<TextRange> {
        self.produce(|result| Instruction::TextRangeClone {
            result,
            target: range.id,
        })
    }

    /// Whether two ranges span the same text.
    #[track_caller]
    pub fn text_range_compare(
        &mut self,
        range: Reg<TextRange>,
        other: Reg<TextRange>,
    ) -> Reg<Bool> {
        self.produce(|result| Instruction::TextRangeCompare {
            result,
            target: range.id,
            other: other.id,
        })
    }

    /// Compares an endpoint of `range` with an endpoint of `other`.
    #[track_caller]
    pub fn text_range_compare_endpoints(
        &mut self,
        range: Reg<TextRange>,
        endpoint: Reg<Int>,
        other: Reg<TextRange>,
        other_endpoint: Reg<Int>,
    ) -> Reg<Int> {
        self.produce(|result| Instruction::TextRangeCompareEndpoints {
            result,
            target: range.id,
            endpoint: endpoint.id,
            other: other.id,
            other_endpoint: other_endpoint.id,
        })
    }

    /// Expands the range to the enclosing `unit`.
    #[track_caller]
    pub fn text_range_expand_to_enclosing_unit(&mut self, range: Reg<TextRange>, unit: Reg<Int>) {
        self.emit(Instruction::TextRangeExpandToEnclosingUnit {
            target: range.id,
            unit: unit.id,
        });
    }

    /// The first sub-range with `attribute` equal to `value`, or null.
    #[track_caller]
    pub fn text_range_find_attribute(
        &mut self,
        range: Reg<TextRange>,
        attribute: Reg<Int>,
        value: Reg<Any>,
        backward: Reg<Bool>,
    ) -> Reg<TextRange> {
        self.produce(|result| Instruction::TextRangeFindAttribute {
            result,
            target: range.id,
            attribute: attribute.id,
            value: value.id,
            backward: backward.id,
        })
    }

    /// The first sub-range containing `text`, or null.
    #[track_caller]
    pub fn text_range_find_text(
        &mut self,
        range: Reg<TextRange>,
        text: Reg<Str>,
        backward: Reg<Bool>,
        ignore_case: Reg<Bool>,
    ) -> Reg<TextRange> {
        self.produce(|result| Instruction::TextRangeFindText {
            result,
            target: range.id,
            text: text.id,
            backward: backward.id,
            ignore_case: ignore_case.id,
        })
    }

    /// A text attribute's value over the range.
    #[track_caller]
    pub fn text_range_get_attribute_value(
        &mut self,
        range: Reg<TextRange>,
        attribute: Reg<Int>,
    ) -> Reg<Any> {
        self.produce(|result| Instruction::TextRangeGetAttributeValue {
            result,
            target: range.id,
            attribute: attribute.id,
        })
    }

    /// The range's bounding rectangles.
    #[track_caller]
    pub fn text_range_get_bounding_rectangles(&mut self, range: Reg<TextRange>) -> Reg<Array> {
        self.list(|result| Instruction::TextRangeGetBoundingRectangles {
            result,
            target: range.id,
        })
    }

    /// The element enclosing the range.
    #[track_caller]
    pub fn text_range_get_enclosing_element(&mut self, range: Reg<TextRange>) -> Reg<Element> {
        self.produce(|result| Instruction::TextRangeGetEnclosingElement {
            result,
            target: range.id,
        })
    }

    /// The range's text, at most `max_length` characters (-1 for all).
    #[track_caller]
    pub fn text_range_get_text(&mut self, range: Reg<TextRange>, max_length: Reg<Int>) -> Reg<Str> {
        self.produce(|result| Instruction::TextRangeGetText {
            result,
            target: range.id,
            max_length: max_length.id,
        })
    }

    /// Moves the range by `count` units; the number actually moved.
    #[track_caller]
    pub fn text_range_move(
        &mut self,
        range: Reg<TextRange>,
        unit: Reg<Int>,
        count: Reg<Int>,
    ) -> Reg<Int> {
        self.produce(|result| Instruction::TextRangeMove {
            result,
            target: range.id,
            unit: unit.id,
            count: count.id,
        })
    }

    /// Moves one endpoint by `count` units; the number actually moved.
    #[track_caller]
    pub fn text_range_move_endpoint_by_unit(
        &mut self,
        range: Reg<TextRange>,
        endpoint: Reg<Int>,
        unit: Reg<Int>,
        count: Reg<Int>,
    ) -> Reg<Int> {
        self.produce(|result| Instruction::TextRangeMoveEndpointByUnit {
            result,
            target: range.id,
            endpoint: endpoint.id,
            unit: unit.id,
            count: count.id,
        })
    }

    /// Moves one endpoint to an endpoint of `other`.
    #[track_caller]
    pub fn text_range_move_endpoint_by_range(
        &mut self,
        range: Reg<TextRange>,
        endpoint: Reg<Int>,
        other: Reg<TextRange>,
        other_endpoint: Reg<Int>,
    ) {
        self.emit(Instruction::TextRangeMoveEndpointByRange {
            target: range.id,
            endpoint: endpoint.id,
            other: other.id,
            other_endpoint: other_endpoint.id,
        });
    }

    /// Selects the range.
    #[track_caller]
    pub fn text_range_select(&mut self, range: Reg<TextRange>) {
        self.emit(Instruction::TextRangeSelect { target: range.id });
    }

    /// Adds the range to the selection.
    #[track_caller]
    pub fn text_range_add_to_selection(&mut self, range: Reg<TextRange>) {
        self.emit(Instruction::TextRangeAddToSelection { target: range.id });
    }

    /// Removes the range from the selection.
    #[track_caller]
    pub fn text_range_remove_from_selection(&mut self, range: Reg<TextRange>) {
        self.emit(Instruction::TextRangeRemoveFromSelection { target: range.id });
    }

    /// Scrolls the range into view.
    #[track_caller]
    pub fn text_range_scroll_into_view(&mut self, range: Reg<TextRange>, align_to_top: Reg<Bool>) {
        self.emit(Instruction::TextRangeScrollIntoView {
            target: range.id,
            align_to_top: align_to_top.id,
        });
    }

    /// The elements embedded in the range. WPF answers null for none
    /// (dotnet/wpf, `TextRangeAdaptor.cs`, `TextRangeGetChildren`).
    #[track_caller]
    pub fn text_range_get_children(&mut self, range: Reg<TextRange>) -> Reg<Array> {
        self.list(|result| Instruction::TextRangeGetChildren {
            result,
            target: range.id,
        })
    }

    /// Shows the range's context menu.
    #[track_caller]
    pub fn text_range_show_context_menu(&mut self, range: Reg<TextRange>) {
        self.emit(Instruction::TextRangeShowContextMenu { target: range.id });
    }
}
