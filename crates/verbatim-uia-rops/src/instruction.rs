//! Instructions and their exact encoding.
//!
//! Ported from NVDA's `source/UIAHandler/_remoteOps/instructions/` and
//! `builder.py` (copyright NV Access Limited and contributors, GPL version
//! 2 or later, used here under GPL-3.0-or-later). The parameter layouts of
//! the instructions NVDA does not define (such as the string map, string,
//! point, and rectangle methods), and of the two whose NVDA layout Windows
//! rejects (`RemoteArrayRemoveAt` and `RemoteStringMapRemove` both write a
//! result, which NVDA's definitions omit), follow Microsoft's
//! `RemoteOperationInstructions.h` and `RemoteOperationInstructionSerialization.cpp`
//! from `microsoft-ui-uiautomation`, which carry this notice:
//!
//! Copyright (c) Microsoft Corporation. Licensed under the MIT License.
//!
//! The encoding, verified against Windows 11 26200: a program is the `u32`
//! version 0 followed by its instructions, with no padding. An instruction
//! is its `i32` opcode followed by its parameters in order, little-endian:
//! an operand (a register) is a `u32` id, an offset or enumeration an
//! `i32`, a boolean one byte, a character two bytes, a double eight bytes,
//! and a string a `u32` length counting a terminating null followed by
//! that many UTF-16 code units, the null included. A jump offset counts
//! instructions, relative to the instruction that jumps.

mod encode;

use windows::core::GUID;

use crate::opcode::{Comparison, Opcode, PointProperty, RectProperty};

/// A register in the remote program's machine: the id an instruction names
/// it by, which is also the id a result is read back by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OperandId(pub u32);

/// A type test: an instruction that sets a boolean saying whether a
/// register holds a value of one type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(missing_docs)] // Each name is the type it tests for.
pub enum TypeTest {
    Null,
    NotSupported,
    MixedAttribute,
    Bool,
    Int,
    Uint,
    Double,
    Char,
    String,
    Point,
    Rect,
    Array,
    StringMap,
    Element,
    Guid,
    CacheRequest,
}

impl TypeTest {
    /// The opcode of this test's instruction.
    #[must_use]
    pub const fn opcode(self) -> Opcode {
        match self {
            Self::Null => Opcode::IsNull,
            Self::NotSupported => Opcode::IsNotSupported,
            Self::MixedAttribute => Opcode::IsMixedAttribute,
            Self::Bool => Opcode::IsBool,
            Self::Int => Opcode::IsInt,
            Self::Uint => Opcode::IsUint,
            Self::Double => Opcode::IsDouble,
            Self::Char => Opcode::IsChar,
            Self::String => Opcode::IsString,
            Self::Point => Opcode::IsPoint,
            Self::Rect => Opcode::IsRect,
            Self::Array => Opcode::IsArray,
            Self::StringMap => Opcode::IsStringMap,
            Self::Element => Opcode::IsElement,
            Self::Guid => Opcode::IsGuid,
            Self::CacheRequest => Opcode::IsCacheRequest,
        }
    }
}

/// One instruction with its parameters, in the order they are encoded.
///
/// `result` names the register an instruction writes; `target` the object
/// a method runs on (and, for the in-place operations, the register they
/// change). Offsets count instructions from this one.
#[derive(Clone, Debug, PartialEq)]
#[allow(missing_docs)] // Fields are named for the parameters they encode.
pub enum Instruction {
    Nop,
    Set {
        target: OperandId,
        value: OperandId,
    },
    ForkIfTrue {
        condition: OperandId,
        offset: i32,
    },
    ForkIfFalse {
        condition: OperandId,
        offset: i32,
    },
    Fork {
        offset: i32,
    },
    Halt,
    NewLoopBlock {
        break_offset: i32,
        continue_offset: i32,
    },
    EndLoopBlock,
    BreakLoop,
    ContinueLoop,
    NewTryBlock {
        catch_offset: i32,
    },
    EndTryBlock,
    SetOperationStatus {
        status: OperandId,
    },
    GetOperationStatus {
        result: OperandId,
    },
    Add {
        target: OperandId,
        value: OperandId,
    },
    Subtract {
        target: OperandId,
        value: OperandId,
    },
    Multiply {
        target: OperandId,
        value: OperandId,
    },
    Divide {
        target: OperandId,
        value: OperandId,
    },
    BinaryAdd {
        result: OperandId,
        left: OperandId,
        right: OperandId,
    },
    BinarySubtract {
        result: OperandId,
        left: OperandId,
        right: OperandId,
    },
    BinaryMultiply {
        result: OperandId,
        left: OperandId,
        right: OperandId,
    },
    BinaryDivide {
        result: OperandId,
        left: OperandId,
        right: OperandId,
    },
    InPlaceBoolNot {
        target: OperandId,
    },
    InPlaceBoolAnd {
        target: OperandId,
        value: OperandId,
    },
    InPlaceBoolOr {
        target: OperandId,
        value: OperandId,
    },
    BoolNot {
        result: OperandId,
        target: OperandId,
    },
    BoolAnd {
        result: OperandId,
        left: OperandId,
        right: OperandId,
    },
    BoolOr {
        result: OperandId,
        left: OperandId,
        right: OperandId,
    },
    Compare {
        result: OperandId,
        left: OperandId,
        right: OperandId,
        comparison: Comparison,
    },
    NewInt {
        result: OperandId,
        value: i32,
    },
    NewUint {
        result: OperandId,
        value: u32,
    },
    NewBool {
        result: OperandId,
        value: bool,
    },
    NewDouble {
        result: OperandId,
        value: f64,
    },
    NewChar {
        result: OperandId,
        value: u16,
    },
    NewString {
        result: OperandId,
        value: String,
    },
    NewPoint {
        result: OperandId,
        x: f64,
        y: f64,
    },
    NewRect {
        result: OperandId,
        left: f64,
        top: f64,
        width: f64,
        height: f64,
    },
    NewArray {
        result: OperandId,
    },
    NewStringMap {
        result: OperandId,
    },
    NewNull {
        result: OperandId,
    },
    GetPointProperty {
        result: OperandId,
        target: OperandId,
        property: PointProperty,
    },
    GetRectProperty {
        result: OperandId,
        target: OperandId,
        property: RectProperty,
    },
    ArrayAppend {
        target: OperandId,
        value: OperandId,
    },
    ArraySetAt {
        target: OperandId,
        index: OperandId,
        value: OperandId,
    },
    ArrayRemoveAt {
        result: OperandId,
        target: OperandId,
        index: OperandId,
    },
    ArrayGetAt {
        result: OperandId,
        target: OperandId,
        index: OperandId,
    },
    ArraySize {
        result: OperandId,
        target: OperandId,
    },
    StringMapInsert {
        target: OperandId,
        key: OperandId,
        value: OperandId,
    },
    StringMapRemove {
        result: OperandId,
        target: OperandId,
        key: OperandId,
    },
    StringMapHasKey {
        result: OperandId,
        target: OperandId,
        key: OperandId,
    },
    StringMapLookup {
        result: OperandId,
        target: OperandId,
        key: OperandId,
    },
    StringMapSize {
        result: OperandId,
        target: OperandId,
    },
    StringGetAt {
        result: OperandId,
        target: OperandId,
        index: OperandId,
    },
    StringSubstr {
        result: OperandId,
        target: OperandId,
        index: OperandId,
        length: OperandId,
    },
    StringConcat {
        result: OperandId,
        left: OperandId,
        right: OperandId,
    },
    StringSize {
        result: OperandId,
        target: OperandId,
    },
    GetPropertyValue {
        result: OperandId,
        target: OperandId,
        property: OperandId,
        ignore_default: OperandId,
    },
    Navigate {
        result: OperandId,
        target: OperandId,
        direction: OperandId,
    },
    Is {
        test: TypeTest,
        result: OperandId,
        target: OperandId,
    },
    NewGuid {
        result: OperandId,
        value: GUID,
    },
    LookupId {
        result: OperandId,
        guid: OperandId,
        identifier_type: i32,
    },
    LookupGuid {
        result: OperandId,
        id: OperandId,
        identifier_type: i32,
    },
    NewCacheRequest {
        result: OperandId,
    },
    CacheRequestAddProperty {
        target: OperandId,
        property: OperandId,
    },
    CacheRequestAddPattern {
        target: OperandId,
        pattern: OperandId,
    },
    PopulateCache {
        target: OperandId,
        cache_request: OperandId,
    },
    Stringify {
        result: OperandId,
        target: OperandId,
    },
    GetMetadataValue {
        result: OperandId,
        target: OperandId,
        property: OperandId,
        metadata: OperandId,
    },
    CallExtension {
        target: OperandId,
        extension: OperandId,
        arguments: Vec<OperandId>,
    },
    IsExtensionSupported {
        result: OperandId,
        target: OperandId,
        extension: OperandId,
    },
    TextRangeClone {
        result: OperandId,
        target: OperandId,
    },
    GetTextPattern {
        result: OperandId,
        target: OperandId,
    },
    GetTextPattern2 {
        result: OperandId,
        target: OperandId,
    },
    TextPatternRangeFromChild {
        result: OperandId,
        target: OperandId,
        child: OperandId,
    },
    TextPatternGetSelection {
        result: OperandId,
        target: OperandId,
    },
    TextPatternGetVisibleRanges {
        result: OperandId,
        target: OperandId,
    },
    TextPatternGetDocumentRange {
        result: OperandId,
        target: OperandId,
    },
    TextPattern2GetCaretRange {
        result: OperandId,
        target: OperandId,
        is_active: OperandId,
    },
    TextRangeCompare {
        result: OperandId,
        target: OperandId,
        other: OperandId,
    },
    TextRangeCompareEndpoints {
        result: OperandId,
        target: OperandId,
        endpoint: OperandId,
        other: OperandId,
        other_endpoint: OperandId,
    },
    TextRangeExpandToEnclosingUnit {
        target: OperandId,
        unit: OperandId,
    },
    TextRangeFindAttribute {
        result: OperandId,
        target: OperandId,
        attribute: OperandId,
        value: OperandId,
        backward: OperandId,
    },
    TextRangeFindText {
        result: OperandId,
        target: OperandId,
        text: OperandId,
        backward: OperandId,
        ignore_case: OperandId,
    },
    TextRangeGetAttributeValue {
        result: OperandId,
        target: OperandId,
        attribute: OperandId,
    },
    TextRangeGetBoundingRectangles {
        result: OperandId,
        target: OperandId,
    },
    TextRangeGetEnclosingElement {
        result: OperandId,
        target: OperandId,
    },
    TextRangeGetText {
        result: OperandId,
        target: OperandId,
        max_length: OperandId,
    },
    TextRangeMove {
        result: OperandId,
        target: OperandId,
        unit: OperandId,
        count: OperandId,
    },
    TextRangeMoveEndpointByUnit {
        result: OperandId,
        target: OperandId,
        endpoint: OperandId,
        unit: OperandId,
        count: OperandId,
    },
    TextRangeMoveEndpointByRange {
        target: OperandId,
        endpoint: OperandId,
        other: OperandId,
        other_endpoint: OperandId,
    },
    TextRangeSelect {
        target: OperandId,
    },
    TextRangeAddToSelection {
        target: OperandId,
    },
    TextRangeRemoveFromSelection {
        target: OperandId,
    },
    TextRangeScrollIntoView {
        target: OperandId,
        align_to_top: OperandId,
    },
    TextRangeGetChildren {
        result: OperandId,
        target: OperandId,
    },
    TextRangeShowContextMenu {
        target: OperandId,
    },
}

impl Instruction {
    /// Where the instruction may jump, each counted in instructions from it; none
    /// for one that only goes on.
    pub(crate) fn jumps(&mut self) -> Vec<&mut i32> {
        match self {
            Self::ForkIfFalse { offset, .. }
            | Self::ForkIfTrue { offset, .. }
            | Self::Fork { offset }
            | Self::NewTryBlock {
                catch_offset: offset,
            } => vec![offset],
            Self::NewLoopBlock {
                break_offset,
                continue_offset,
            } => vec![break_offset, continue_offset],
            Self::Nop
            | Self::Set { .. }
            | Self::Halt
            | Self::EndLoopBlock
            | Self::BreakLoop
            | Self::ContinueLoop
            | Self::EndTryBlock
            | Self::SetOperationStatus { .. }
            | Self::GetOperationStatus { .. }
            | Self::Add { .. }
            | Self::Subtract { .. }
            | Self::Multiply { .. }
            | Self::Divide { .. }
            | Self::BinaryAdd { .. }
            | Self::BinarySubtract { .. }
            | Self::BinaryMultiply { .. }
            | Self::BinaryDivide { .. }
            | Self::InPlaceBoolNot { .. }
            | Self::InPlaceBoolAnd { .. }
            | Self::InPlaceBoolOr { .. }
            | Self::BoolNot { .. }
            | Self::BoolAnd { .. }
            | Self::BoolOr { .. }
            | Self::Compare { .. }
            | Self::NewInt { .. }
            | Self::NewUint { .. }
            | Self::NewBool { .. }
            | Self::NewDouble { .. }
            | Self::NewChar { .. }
            | Self::NewString { .. }
            | Self::NewPoint { .. }
            | Self::NewRect { .. }
            | Self::NewArray { .. }
            | Self::NewStringMap { .. }
            | Self::NewNull { .. }
            | Self::GetPointProperty { .. }
            | Self::GetRectProperty { .. }
            | Self::ArrayAppend { .. }
            | Self::ArraySetAt { .. }
            | Self::ArrayRemoveAt { .. }
            | Self::ArrayGetAt { .. }
            | Self::ArraySize { .. }
            | Self::StringMapInsert { .. }
            | Self::StringMapRemove { .. }
            | Self::StringMapHasKey { .. }
            | Self::StringMapLookup { .. }
            | Self::StringMapSize { .. }
            | Self::StringGetAt { .. }
            | Self::StringSubstr { .. }
            | Self::StringConcat { .. }
            | Self::StringSize { .. }
            | Self::GetPropertyValue { .. }
            | Self::Navigate { .. }
            | Self::Is { .. }
            | Self::NewGuid { .. }
            | Self::LookupId { .. }
            | Self::LookupGuid { .. }
            | Self::NewCacheRequest { .. }
            | Self::CacheRequestAddProperty { .. }
            | Self::CacheRequestAddPattern { .. }
            | Self::PopulateCache { .. }
            | Self::Stringify { .. }
            | Self::GetMetadataValue { .. }
            | Self::CallExtension { .. }
            | Self::IsExtensionSupported { .. }
            | Self::TextRangeClone { .. }
            | Self::GetTextPattern { .. }
            | Self::GetTextPattern2 { .. }
            | Self::TextPatternRangeFromChild { .. }
            | Self::TextPatternGetSelection { .. }
            | Self::TextPatternGetVisibleRanges { .. }
            | Self::TextPatternGetDocumentRange { .. }
            | Self::TextPattern2GetCaretRange { .. }
            | Self::TextRangeCompare { .. }
            | Self::TextRangeCompareEndpoints { .. }
            | Self::TextRangeExpandToEnclosingUnit { .. }
            | Self::TextRangeFindAttribute { .. }
            | Self::TextRangeFindText { .. }
            | Self::TextRangeGetAttributeValue { .. }
            | Self::TextRangeGetBoundingRectangles { .. }
            | Self::TextRangeGetEnclosingElement { .. }
            | Self::TextRangeGetText { .. }
            | Self::TextRangeMove { .. }
            | Self::TextRangeMoveEndpointByUnit { .. }
            | Self::TextRangeMoveEndpointByRange { .. }
            | Self::TextRangeSelect { .. }
            | Self::TextRangeAddToSelection { .. }
            | Self::TextRangeRemoveFromSelection { .. }
            | Self::TextRangeScrollIntoView { .. }
            | Self::TextRangeGetChildren { .. }
            | Self::TextRangeShowContextMenu { .. } => Vec::new(),
        }
    }

    /// The instruction's opcode.
    #[must_use]
    pub fn opcode(&self) -> Opcode {
        match self {
            Self::Nop => Opcode::Nop,
            Self::Set { .. } => Opcode::Set,
            Self::ForkIfTrue { .. } => Opcode::ForkIfTrue,
            Self::ForkIfFalse { .. } => Opcode::ForkIfFalse,
            Self::Fork { .. } => Opcode::Fork,
            Self::Halt => Opcode::Halt,
            Self::NewLoopBlock { .. } => Opcode::NewLoopBlock,
            Self::EndLoopBlock => Opcode::EndLoopBlock,
            Self::BreakLoop => Opcode::BreakLoop,
            Self::ContinueLoop => Opcode::ContinueLoop,
            Self::NewTryBlock { .. } => Opcode::NewTryBlock,
            Self::EndTryBlock => Opcode::EndTryBlock,
            Self::SetOperationStatus { .. } => Opcode::SetOperationStatus,
            Self::GetOperationStatus { .. } => Opcode::GetOperationStatus,
            Self::Add { .. } => Opcode::Add,
            Self::Subtract { .. } => Opcode::Subtract,
            Self::Multiply { .. } => Opcode::Multiply,
            Self::Divide { .. } => Opcode::Divide,
            Self::BinaryAdd { .. } => Opcode::BinaryAdd,
            Self::BinarySubtract { .. } => Opcode::BinarySubtract,
            Self::BinaryMultiply { .. } => Opcode::BinaryMultiply,
            Self::BinaryDivide { .. } => Opcode::BinaryDivide,
            Self::InPlaceBoolNot { .. } => Opcode::InPlaceBoolNot,
            Self::InPlaceBoolAnd { .. } => Opcode::InPlaceBoolAnd,
            Self::InPlaceBoolOr { .. } => Opcode::InPlaceBoolOr,
            Self::BoolNot { .. } => Opcode::BoolNot,
            Self::BoolAnd { .. } => Opcode::BoolAnd,
            Self::BoolOr { .. } => Opcode::BoolOr,
            Self::Compare { .. } => Opcode::Compare,
            Self::NewInt { .. } => Opcode::NewInt,
            Self::NewUint { .. } => Opcode::NewUint,
            Self::NewBool { .. } => Opcode::NewBool,
            Self::NewDouble { .. } => Opcode::NewDouble,
            Self::NewChar { .. } => Opcode::NewChar,
            Self::NewString { .. } => Opcode::NewString,
            Self::NewPoint { .. } => Opcode::NewPoint,
            Self::NewRect { .. } => Opcode::NewRect,
            Self::NewArray { .. } => Opcode::NewArray,
            Self::NewStringMap { .. } => Opcode::NewStringMap,
            Self::NewNull { .. } => Opcode::NewNull,
            Self::GetPointProperty { .. } => Opcode::GetPointProperty,
            Self::GetRectProperty { .. } => Opcode::GetRectProperty,
            Self::ArrayAppend { .. } => Opcode::RemoteArrayAppend,
            Self::ArraySetAt { .. } => Opcode::RemoteArraySetAt,
            Self::ArrayRemoveAt { .. } => Opcode::RemoteArrayRemoveAt,
            Self::ArrayGetAt { .. } => Opcode::RemoteArrayGetAt,
            Self::ArraySize { .. } => Opcode::RemoteArraySize,
            Self::StringMapInsert { .. } => Opcode::RemoteStringMapInsert,
            Self::StringMapRemove { .. } => Opcode::RemoteStringMapRemove,
            Self::StringMapHasKey { .. } => Opcode::RemoteStringMapHasKey,
            Self::StringMapLookup { .. } => Opcode::RemoteStringMapLookup,
            Self::StringMapSize { .. } => Opcode::RemoteStringMapSize,
            Self::StringGetAt { .. } => Opcode::RemoteStringGetAt,
            Self::StringSubstr { .. } => Opcode::RemoteStringSubstr,
            Self::StringConcat { .. } => Opcode::RemoteStringConcat,
            Self::StringSize { .. } => Opcode::RemoteStringSize,
            Self::GetPropertyValue { .. } => Opcode::GetPropertyValue,
            Self::Navigate { .. } => Opcode::Navigate,
            Self::Is { test, .. } => test.opcode(),
            Self::NewGuid { .. } => Opcode::NewGuid,
            Self::LookupId { .. } => Opcode::LookupId,
            Self::LookupGuid { .. } => Opcode::LookupGuid,
            Self::NewCacheRequest { .. } => Opcode::NewCacheRequest,
            Self::CacheRequestAddProperty { .. } => Opcode::CacheRequestAddProperty,
            Self::CacheRequestAddPattern { .. } => Opcode::CacheRequestAddPattern,
            Self::PopulateCache { .. } => Opcode::PopulateCache,
            Self::Stringify { .. } => Opcode::Stringify,
            Self::GetMetadataValue { .. } => Opcode::GetMetadataValue,
            Self::CallExtension { .. } => Opcode::CallExtension,
            Self::IsExtensionSupported { .. } => Opcode::IsExtensionSupported,
            Self::TextRangeClone { .. } => Opcode::TextRangeClone,
            Self::GetTextPattern { .. } => Opcode::GetTextPattern,
            Self::GetTextPattern2 { .. } => Opcode::GetTextPattern2,
            Self::TextPatternRangeFromChild { .. } => Opcode::TextPatternRangeFromChild,
            Self::TextPatternGetSelection { .. } => Opcode::TextPatternGetSelection,
            Self::TextPatternGetVisibleRanges { .. } => Opcode::TextPatternGetVisibleRanges,
            Self::TextPatternGetDocumentRange { .. } => Opcode::TextPatternGetDocumentRange,
            Self::TextPattern2GetCaretRange { .. } => Opcode::TextPattern2GetCaretRange,
            Self::TextRangeCompare { .. } => Opcode::TextRangeCompare,
            Self::TextRangeCompareEndpoints { .. } => Opcode::TextRangeCompareEndpoints,
            Self::TextRangeExpandToEnclosingUnit { .. } => Opcode::TextRangeExpandToEnclosingUnit,
            Self::TextRangeFindAttribute { .. } => Opcode::TextRangeFindAttribute,
            Self::TextRangeFindText { .. } => Opcode::TextRangeFindText,
            Self::TextRangeGetAttributeValue { .. } => Opcode::TextRangeGetAttributeValue,
            Self::TextRangeGetBoundingRectangles { .. } => Opcode::TextRangeGetBoundingRectangles,
            Self::TextRangeGetEnclosingElement { .. } => Opcode::TextRangeGetEnclosingElement,
            Self::TextRangeGetText { .. } => Opcode::TextRangeGetText,
            Self::TextRangeMove { .. } => Opcode::TextRangeMove,
            Self::TextRangeMoveEndpointByUnit { .. } => Opcode::TextRangeMoveEndpointByUnit,
            Self::TextRangeMoveEndpointByRange { .. } => Opcode::TextRangeMoveEndpointByRange,
            Self::TextRangeSelect { .. } => Opcode::TextRangeSelect,
            Self::TextRangeAddToSelection { .. } => Opcode::TextRangeAddToSelection,
            Self::TextRangeRemoveFromSelection { .. } => Opcode::TextRangeRemoveFromSelection,
            Self::TextRangeScrollIntoView { .. } => Opcode::TextRangeScrollIntoView,
            Self::TextRangeGetChildren { .. } => Opcode::TextRangeGetChildren,
            Self::TextRangeShowContextMenu { .. } => Opcode::TextRangeShowContextMenu,
        }
    }
}

#[cfg(test)]
mod tests;
