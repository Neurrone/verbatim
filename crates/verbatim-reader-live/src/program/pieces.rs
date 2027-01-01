//! The codes by which the read of a range with its controls and formatting
//! ([`fields`](super::fields)) says what it read and how it ended.

use verbatim_windows_calls::api::program::{FieldPiece, FieldsEnd};

/// What a piece is: a run of text, whose text and format are the next of their
/// lists.
pub(super) const RUN: i32 = 0;
/// The innermost control ends. Those around the range are not ended.
pub(super) const END: i32 = 1;
/// A control starts, its element the next of the elements; [`EARLIER`],
/// [`LEAF`], [`EMPTY`] and [`LATER`] are added to it.
pub(super) const START: i32 = 16;
/// It had started before the range.
pub(super) const EARLIER: i32 = 1;
/// It has no child but itself.
pub(super) const LEAF: i32 = 2;
/// Its range is empty.
pub(super) const EMPTY: i32 = 4;
/// It goes on past the range.
pub(super) const LATER: i32 = 8;

/// The range was read to its end.
pub(super) const WHOLE: i32 = 0;
/// There was no room for more: another run can go on.
pub(super) const NO_ROOM: i32 = 1;
/// A control gives no runtime id, by which the program knows one.
pub(super) const NO_RUNTIME_ID: i32 = 2;
/// There was no room for the controls around the range.
pub(super) const TOO_DEEP: i32 = 3;

/// What the code of an end says, none for one the program does not write.
#[must_use]
pub const fn end(code: i32) -> Option<FieldsEnd> {
    Some(match code {
        WHOLE => FieldsEnd::Whole,
        NO_ROOM => FieldsEnd::NoRoom,
        NO_RUNTIME_ID => FieldsEnd::NoRuntimeId,
        TOO_DEEP => FieldsEnd::TooDeep,
        _ => return None,
    })
}

/// What the code of a piece says, none for one the program does not write.
#[must_use]
pub fn piece(code: i32) -> Option<FieldPiece> {
    Some(match code {
        RUN => FieldPiece::Run,
        END => FieldPiece::End,
        _ => {
            let flags = code.checked_sub(START)?;
            if !(0..=EARLIER | LEAF | EMPTY | LATER).contains(&flags) {
                return None;
            }
            FieldPiece::Start {
                earlier: flags & EARLIER != 0,
                leaf: flags & LEAF != 0,
                empty: flags & EMPTY != 0,
                later: flags & LATER != 0,
            }
        }
    })
}
