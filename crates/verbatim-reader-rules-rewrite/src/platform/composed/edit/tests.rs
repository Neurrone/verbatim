//! Each edit control answer parsed at the boundary, over the scripted
//! world: every miss a variant or an error, never a 0.

use std::num::NonZeroU32;
use std::sync::Arc;

use verbatim_model::EditSelection;
use verbatim_model::WindowHandle;
use verbatim_protocol::peer::AppFailure;
use verbatim_windows_calls::api::msaa::IntegerMessage::{
    LineCount as Count, LineFromChar, LineIndex, LineLength, TextLength,
};
use verbatim_windows_calls::api::{Call, Replayed, ReplayedSink, Source, WinEventSink};
use verbatim_windows_calls::json::Json;
use verbatim_windows_calls::object::ObjectId;
use verbatim_windows_calls::utf16::Utf16;

use super::{LineCount, LineStart};
use crate::platform::{CallError, GoneBy};
use crate::scripted::{Edit, el, scripted};

const EDIT: WindowHandle = WindowHandle::of::<512>();

/// Common Controls version 6's -1, zero-extended into the result.
const ZERO_EXTENDED: i64 = 0xFFFF_FFFF;

const UNREADABLE: CallError = CallError::Failed(AppFailure::Unreadable);

/// `EM_LINEINDEX`'s -1 past the last line is no such line, sign-extended
/// by the classic control and zero-extended by version 6's; any other
/// negative is unreadable.
#[test]
fn a_line_start_of_minus_one_is_no_such_line() {
    let mut platform = scripted();
    platform
        .world()
        .message(EDIT, LineIndex, 2, 0, Ok(-1))
        .message(EDIT, LineIndex, 2, 0, Ok(ZERO_EXTENDED))
        .message(EDIT, LineIndex, 2, 0, Ok(-2))
        .message(EDIT, LineIndex, 2, 0, Ok(12));
    let mut start = || platform.edit_line_start(EDIT, 2);
    assert_eq!(start(), Ok(LineStart::NoSuchLine));
    assert_eq!(start(), Ok(LineStart::NoSuchLine));
    assert_eq!(start(), Err(UNREADABLE));
    assert_eq!(start(), Ok(LineStart::At(12)));
}

/// A negative `EM_LINEFROMCHAR`, which the message documents none of, as
/// its low 32 bits read, sign-extended or zero-extended, is unreadable.
#[test]
fn a_negative_line_is_unreadable() {
    let mut platform = scripted();
    platform
        .world()
        .message(EDIT, LineFromChar, 7, 0, Ok(-1))
        .message(EDIT, LineFromChar, 7, 0, Ok(ZERO_EXTENDED))
        .message(EDIT, LineFromChar, 7, 0, Ok(1));
    let mut line = || platform.edit_line_of(EDIT, 7);
    assert_eq!(line(), Err(UNREADABLE));
    assert_eq!(line(), Err(UNREADABLE));
    assert_eq!(line(), Ok(1));
}

/// A line's or a text's length that does not fit a `u32` is unreadable.
#[test]
fn a_length_past_u32_is_unreadable() {
    let mut platform = scripted();
    platform
        .world()
        .message(EDIT, LineLength, 3, 0, Ok(1 << 32))
        .message(EDIT, LineLength, 3, 0, Ok(-1))
        .message(EDIT, LineLength, 3, 0, Ok(9))
        .message(EDIT, TextLength, 0, 0, Ok(1 << 32))
        .message(EDIT, TextLength, 0, 0, Ok(-1))
        .message(EDIT, TextLength, 0, 0, Ok(20));
    assert_eq!(platform.edit_line_length(EDIT, 3), Err(UNREADABLE));
    assert_eq!(platform.edit_line_length(EDIT, 3), Err(UNREADABLE));
    assert_eq!(platform.edit_line_length(EDIT, 3), Ok(9));
    assert_eq!(platform.text_length(EDIT), Err(UNREADABLE));
    assert_eq!(platform.text_length(EDIT), Err(UNREADABLE));
    assert_eq!(platform.text_length(EDIT), Ok(20));
}

/// A line count of 0 or below is no lines, the case NVDA's line rule
/// tests for.
#[test]
fn a_line_count_of_zero_is_no_lines() {
    let mut platform = scripted();
    platform
        .world()
        .message(EDIT, Count, 0, 0, Ok(0))
        .message(EDIT, Count, 0, 0, Ok(-1))
        .message(EDIT, Count, 0, 0, Ok(2));
    let mut count = || platform.edit_line_count(EDIT);
    assert_eq!(count(), Ok(LineCount::NoLines));
    assert_eq!(count(), Ok(LineCount::NoLines));
    assert_eq!(count(), Ok(LineCount::Lines(NonZeroU32::new(2).unwrap())));
}

/// A window's text is cut at its first NUL, as NVDA's buffer's `value`
/// cuts it.
#[test]
fn a_windows_text_ends_at_its_first_nul() {
    let mut platform = scripted();
    platform
        .world()
        .window_text(EDIT, 9, Ok("abc\0def"))
        .window_text(EDIT, 9, Ok("abc"));
    assert_eq!(platform.window_text(EDIT, 9), Ok(Utf16::from("abc")));
    assert_eq!(platform.window_text(EDIT, 9), Ok(Utf16::from("abc")));
}

/// `EM_GETLINE` into no buffer sends nothing; a copy short of its buffer
/// is the units copied; a count past the buffer, an answer the message
/// cannot give, is unreadable.
#[test]
fn a_lines_copy_is_held_to_its_buffer() {
    let mut platform = scripted();
    platform
        .world()
        .edit_line(EDIT, (0, 4), Ok("ab"))
        .edit_line(EDIT, (0, 4), Ok("abcde"));
    assert_eq!(platform.edit_line_text(EDIT, 0, 0), Ok(Utf16::from("")));
    assert_eq!(platform.edit_line_text(EDIT, 0, 4), Ok(Utf16::from("ab")));
    assert_eq!(platform.edit_line_text(EDIT, 0, 4), Err(UNREADABLE));
    assert_eq!(platform.take_counts().window_messages, 2);
    assert!(platform.world().done());
}

/// A send with a buffer fails as every window message does: gone only
/// when `IsWindow` then says the window is, the application's failure
/// otherwise; each a window message the gate counts.
#[test]
fn a_failed_buffer_send_is_gone_only_when_its_window_is() {
    let failure = AppFailure::of_code(0x8000_4005_u32.cast_signed());
    let mut platform = scripted();
    platform
        .world()
        .edit_selection(EDIT, Err(CallError::Gone(GoneBy::Check)))
        .edit_selection(EDIT, Err(CallError::Failed(failure)))
        .edit_selection(EDIT, Ok((70_000, 70_004)))
        .window_text(EDIT, 4, Err(CallError::Gone(GoneBy::Check)))
        .window_text(EDIT, 4, Err(CallError::Failed(failure)));
    assert_eq!(
        platform.edit_selection(EDIT),
        Err(CallError::Gone(GoneBy::Check))
    );
    assert_eq!(
        platform.edit_selection(EDIT),
        Err(CallError::Failed(failure))
    );
    assert_eq!(
        platform.edit_selection(EDIT),
        Ok(EditSelection {
            start: 70_000,
            end: 70_004
        })
    );
    assert_eq!(
        platform.window_text(EDIT, 4),
        Err(CallError::Gone(GoneBy::Check))
    );
    assert_eq!(
        platform.window_text(EDIT, 4),
        Err(CallError::Failed(failure))
    );
    assert_eq!(platform.take_counts().window_messages, 5);
}

/// A replay with no answer for a line's send misses the call:
/// the read is that miss, never an
/// application's failure.
#[test]
fn a_replays_missing_line_is_a_miss() {
    use crate::platform::{Platform, ReadsBy, Runs};
    let mut platform = Platform::new(Replayed::new(Silent), Runs::Outpost(ReadsBy::Calls));
    let read = platform.edit_line_text(EDIT, 0, 4);
    assert!(matches!(read, Err(CallError::Missed(_))), "{read:?}");
}

/// A recording with no answers: every call is a miss.
struct Silent;

impl Source for Silent {
    fn answer(&mut self, _: &Call) -> Option<Json> {
        None
    }

    fn unparsed(&mut self, call: &Call, error: &serde_json::Error) {
        panic!("{call:?}: {error}");
    }

    fn now(&mut self) -> Option<u64> {
        panic!("no clock read");
    }

    fn began(&mut self) -> Option<u64> {
        panic!("no turn");
    }

    fn timer(&mut self, due: u64) -> bool {
        panic!("no timer, due at {due}");
    }

    fn due(&mut self, _: Option<u64>) -> bool {
        false
    }

    fn dropped(&mut self) -> Option<verbatim_windows_calls::api::Refusal> {
        None
    }

    fn hooked(&mut self, _: ObjectId, _: WinEventSink) {
        panic!("no hook");
    }

    fn handled(&mut self, _: ObjectId, _: ReplayedSink) {
        panic!("no handler");
    }

    fn registering(&mut self, asked: &verbatim_windows_calls::api::Asked) -> Option<ObjectId> {
        panic!("no registration is asked for: {asked:?}");
    }

    fn handed(
        &self,
        _: verbatim_windows_calls::api::route::Route,
        _: &serde_json::Value,
    ) -> Option<std::num::NonZeroU64> {
        None
    }

    fn refused(&mut self) -> bool {
        false
    }

    fn unwritten(&mut self, _: std::num::NonZeroU32) -> Option<std::io::Error> {
        panic!("no write to Core");
    }

    fn blob(&mut self, call: &Call, _: verbatim_windows_calls::blob::Hash) -> Option<Arc<[u8]>> {
        panic!("{call:?}: no blob");
    }
}

/// An edit's facts answer each send the edit source makes of it.
#[test]
fn an_edits_facts_answer_its_sends() {
    let mut platform = scripted();
    platform.world().edit(
        EDIT,
        &Edit {
            text: "alpha\r\nbeta",
            lines: &[0, 7],
            selection: (8, 8),
            object: el("edit"),
            protected: false,
        },
    );
    assert_eq!(platform.text_length(EDIT), Ok(11));
    assert_eq!(platform.edit_line_of(EDIT, 5), Ok(0));
    assert_eq!(platform.edit_line_of(EDIT, 7), Ok(1));
    assert_eq!(platform.edit_line_start(EDIT, 1), Ok(LineStart::At(7)));
    assert_eq!(platform.edit_line_start(EDIT, 2), Ok(LineStart::NoSuchLine));
    assert_eq!(platform.edit_line_length(EDIT, 2), Ok(5));
    assert_eq!(platform.edit_line_length(EDIT, 9), Ok(4));
    assert_eq!(
        platform.edit_line_count(EDIT),
        Ok(LineCount::Lines(NonZeroU32::new(2).unwrap()))
    );
    assert_eq!(
        platform.edit_selection(EDIT),
        Ok(EditSelection { start: 8, end: 8 })
    );
    assert_eq!(
        platform.window_text(EDIT, 11),
        Ok(Utf16::from("alpha\r\nbeta"))
    );
}
