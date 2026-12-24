//! Each instruction's exact bytes.
//!
//! Ported from NVDA's `source/UIAHandler/_remoteOps/instructions/` and
//! `builder.py` (copyright NV Access Limited and contributors, GPL version
//! 2 or later, used here under GPL-3.0-or-later). The parameter layouts of
//! the instructions NVDA does not define, and of the two whose NVDA layout
//! Windows rejects, as [`instruction`](super) says, follow Microsoft's
//! `RemoteOperationInstructions.h` and
//! `RemoteOperationInstructionSerialization.cpp` from
//! `microsoft-ui-uiautomation`, which carry this notice:
//!
//! Copyright (c) Microsoft Corporation. Licensed under the MIT License.

use super::{Instruction, OperandId};
use crate::opcode::NavigationDirection;

impl Instruction {
    /// Appends the instruction's bytes, opcode first.
    // One arm per parameter layout, binding the parameters `a` to `e` in
    // the order they are written.
    #[allow(clippy::too_many_lines, clippy::many_single_char_names)]
    pub fn encode(&self, out: &mut Vec<u8>) {
        use Instruction as I;
        let mut w = Writer(out);
        w.int(self.opcode().code());
        match self {
            I::Nop
            | I::Halt
            | I::EndLoopBlock
            | I::BreakLoop
            | I::ContinueLoop
            | I::EndTryBlock => {}
            I::Fork { offset } => w.int(*offset),
            I::NewTryBlock { catch_offset } => w.int(*catch_offset),
            I::NewLoopBlock {
                break_offset,
                continue_offset,
            } => {
                w.int(*break_offset);
                w.int(*continue_offset);
            }
            I::ForkIfTrue { condition, offset } | I::ForkIfFalse { condition, offset } => {
                w.ids(&[*condition]);
                w.int(*offset);
            }
            I::SetOperationStatus { status: a }
            | I::GetOperationStatus { result: a }
            | I::InPlaceBoolNot { target: a }
            | I::NewArray { result: a }
            | I::NewStringMap { result: a }
            | I::NewNull { result: a }
            | I::NewCacheRequest { result: a }
            | I::TextRangeSelect { target: a }
            | I::TextRangeAddToSelection { target: a }
            | I::TextRangeRemoveFromSelection { target: a }
            | I::TextRangeShowContextMenu { target: a } => w.ids(&[*a]),
            I::Set {
                target: a,
                value: b,
            }
            | I::Add {
                target: a,
                value: b,
            }
            | I::Subtract {
                target: a,
                value: b,
            }
            | I::Multiply {
                target: a,
                value: b,
            }
            | I::Divide {
                target: a,
                value: b,
            }
            | I::InPlaceBoolAnd {
                target: a,
                value: b,
            }
            | I::InPlaceBoolOr {
                target: a,
                value: b,
            }
            | I::BoolNot {
                result: a,
                target: b,
            }
            | I::ArrayAppend {
                target: a,
                value: b,
            }
            | I::ArraySize {
                result: a,
                target: b,
            }
            | I::StringMapSize {
                result: a,
                target: b,
            }
            | I::StringSize {
                result: a,
                target: b,
            }
            | I::Is {
                result: a,
                target: b,
                ..
            }
            | I::CacheRequestAddProperty {
                target: a,
                property: b,
            }
            | I::CacheRequestAddPattern {
                target: a,
                pattern: b,
            }
            | I::PopulateCache {
                target: a,
                cache_request: b,
            }
            | I::Stringify {
                result: a,
                target: b,
            }
            | I::TextRangeClone {
                result: a,
                target: b,
            }
            | I::GetTextPattern {
                result: a,
                target: b,
            }
            | I::GetTextPattern2 {
                result: a,
                target: b,
            }
            | I::TextPatternGetSelection {
                result: a,
                target: b,
            }
            | I::TextPatternGetVisibleRanges {
                result: a,
                target: b,
            }
            | I::TextPatternGetDocumentRange {
                result: a,
                target: b,
            }
            | I::TextRangeExpandToEnclosingUnit { target: a, unit: b }
            | I::TextRangeGetBoundingRectangles {
                result: a,
                target: b,
            }
            | I::TextRangeGetEnclosingElement {
                result: a,
                target: b,
            }
            | I::TextRangeScrollIntoView {
                target: a,
                align_to_top: b,
            }
            | I::TextRangeGetChildren {
                result: a,
                target: b,
            } => w.ids(&[*a, *b]),
            I::BinaryAdd {
                result: a,
                left: b,
                right: c,
            }
            | I::BinarySubtract {
                result: a,
                left: b,
                right: c,
            }
            | I::BinaryMultiply {
                result: a,
                left: b,
                right: c,
            }
            | I::BinaryDivide {
                result: a,
                left: b,
                right: c,
            }
            | I::BoolAnd {
                result: a,
                left: b,
                right: c,
            }
            | I::BoolOr {
                result: a,
                left: b,
                right: c,
            }
            | I::ArraySetAt {
                target: a,
                index: b,
                value: c,
            }
            | I::ArrayGetAt {
                result: a,
                target: b,
                index: c,
            }
            | I::ArrayRemoveAt {
                result: a,
                target: b,
                index: c,
            }
            | I::StringMapRemove {
                result: a,
                target: b,
                key: c,
            }
            | I::StringMapInsert {
                target: a,
                key: b,
                value: c,
            }
            | I::StringMapHasKey {
                result: a,
                target: b,
                key: c,
            }
            | I::StringMapLookup {
                result: a,
                target: b,
                key: c,
            }
            | I::StringGetAt {
                result: a,
                target: b,
                index: c,
            }
            | I::StringConcat {
                result: a,
                left: b,
                right: c,
            }
            | I::Navigate {
                result: a,
                target: b,
                direction: c,
            }
            | I::IsExtensionSupported {
                result: a,
                target: b,
                extension: c,
            }
            | I::TextRangeCompare {
                result: a,
                target: b,
                other: c,
            }
            | I::TextRangeGetAttributeValue {
                result: a,
                target: b,
                attribute: c,
            }
            | I::TextRangeGetText {
                result: a,
                target: b,
                max_length: c,
            }
            | I::TextPatternRangeFromChild {
                result: a,
                target: b,
                child: c,
            }
            | I::TextPattern2GetCaretRange {
                result: a,
                target: b,
                is_active: c,
            } => w.ids(&[*a, *b, *c]),
            I::StringSubstr {
                result: a,
                target: b,
                index: c,
                length: d,
            }
            | I::GetPropertyValue {
                result: a,
                target: b,
                property: c,
                ignore_default: d,
            }
            | I::GetMetadataValue {
                result: a,
                target: b,
                property: c,
                metadata: d,
            }
            | I::TextRangeMove {
                result: a,
                target: b,
                unit: c,
                count: d,
            }
            | I::TextRangeMoveEndpointByRange {
                target: a,
                endpoint: b,
                other: c,
                other_endpoint: d,
            } => w.ids(&[*a, *b, *c, *d]),
            I::TextRangeCompareEndpoints {
                result: a,
                target: b,
                endpoint: c,
                other: d,
                other_endpoint: e,
            }
            | I::TextRangeFindAttribute {
                result: a,
                target: b,
                attribute: c,
                value: d,
                backward: e,
            }
            | I::TextRangeFindText {
                result: a,
                target: b,
                text: c,
                backward: d,
                ignore_case: e,
            }
            | I::TextRangeMoveEndpointByUnit {
                result: a,
                target: b,
                endpoint: c,
                unit: d,
                count: e,
            } => w.ids(&[*a, *b, *c, *d, *e]),
            I::Compare {
                result,
                left,
                right,
                comparison,
            } => {
                w.ids(&[*result, *left, *right]);
                w.int(comparison.value());
            }
            I::NewInt { result, value } => {
                w.ids(&[*result]);
                w.int(*value);
            }
            I::NewUint { result, value } => {
                w.ids(&[*result]);
                w.bytes(&value.to_le_bytes());
            }
            I::NewBool { result, value } => {
                w.ids(&[*result]);
                w.bytes(&[u8::from(*value)]);
            }
            I::NewDouble { result, value } => {
                w.ids(&[*result]);
                w.bytes(&value.to_le_bytes());
            }
            I::NewChar { result, value } => {
                w.ids(&[*result]);
                w.bytes(&value.to_le_bytes());
            }
            I::NewString { result, value } => {
                w.ids(&[*result]);
                let units: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
                w.bytes(&u32::try_from(units.len()).unwrap_or(u32::MAX).to_le_bytes());
                for unit in units {
                    w.bytes(&unit.to_le_bytes());
                }
            }
            I::NewPoint { result, x, y } => {
                w.ids(&[*result]);
                w.bytes(&x.to_le_bytes());
                w.bytes(&y.to_le_bytes());
            }
            I::NewRect {
                result,
                left,
                top,
                width,
                height,
            } => {
                w.ids(&[*result]);
                for part in [left, top, width, height] {
                    w.bytes(&part.to_le_bytes());
                }
            }
            I::GetPointProperty {
                result,
                target,
                property,
            } => {
                w.ids(&[*result, *target]);
                w.int(property.value());
            }
            I::GetRectProperty {
                result,
                target,
                property,
            } => {
                w.ids(&[*result, *target]);
                w.int(property.value());
            }
            I::NewGuid { result, value } => {
                w.ids(&[*result]);
                w.bytes(&value.data1.to_le_bytes());
                w.bytes(&value.data2.to_le_bytes());
                w.bytes(&value.data3.to_le_bytes());
                w.bytes(&value.data4);
            }
            I::LookupId {
                result,
                guid: source,
                identifier_type,
            }
            | I::LookupGuid {
                result,
                id: source,
                identifier_type,
            } => {
                w.ids(&[*result, *source]);
                w.int(*identifier_type);
            }
            I::CallExtension {
                target,
                extension,
                arguments,
            } => {
                w.ids(&[*target, *extension]);
                w.bytes(
                    &u32::try_from(arguments.len())
                        .unwrap_or(u32::MAX)
                        .to_le_bytes(),
                );
                w.ids(arguments);
            }
        }
    }
}

/// Appends little-endian values to an instruction's bytes.
struct Writer<'a>(&'a mut Vec<u8>);

impl Writer<'_> {
    fn int(&mut self, value: i32) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    fn ids(&mut self, ids: &[OperandId]) {
        for id in ids {
            self.0.extend_from_slice(&id.0.to_le_bytes());
        }
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

/// Converts a navigation direction to the integer a `Navigate` reads from
/// its direction register.
impl From<NavigationDirection> for i32 {
    fn from(direction: NavigationDirection) -> Self {
        match direction {
            NavigationDirection::Parent => 0,
            NavigationDirection::NextSibling => 1,
            NavigationDirection::PreviousSibling => 2,
            NavigationDirection::FirstChild => 3,
            NavigationDirection::LastChild => 4,
        }
    }
}
