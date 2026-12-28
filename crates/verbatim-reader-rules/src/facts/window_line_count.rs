//! How many lines a control's window says it has, by which NVDA tells an edit field
//! it does not know and drawn text (`NVDAObjects/window/__init__.py` 138 to 148).

use super::role::ROLE;
use super::{ObjectSays, OfElement, OfObject, Reads};
use crate::platform::{Apis, Call, CallError, LineCount, Platform};
use crate::values::{Msaa, Uia, facts, uia};
use verbatim_model::WindowHandle;
use verbatim_model::property::props;

/// The lines at the caret of the window the element is (`Window`'s classes,
/// which NVDA gives such an element alone, 1493 to 1506), none for one that
/// its own text makes one that edits text (1481 to 1491).
impl OfElement for props::WindowLineCount {
    const READS: Reads = Reads {
        ids: &[uia::HAS_TEXT],
        also: ROLE,
    };

    fn read<P: Apis>(from: &mut Uia<'_, P>) -> Call<Option<u32>> {
        let mut cached = from.cached();
        let Some(window) = cached.own_window()? else {
            return Ok(None);
        };
        let navigable = cached.set_or_unset(uia::HAS_TEXT)? && cached.role()?.has_navigable_text();
        if navigable || <props::TextCanBeSelected as OfElement>::read(from)? == Some(true) {
            return Ok(None);
        }
        window_line_count(from.platform, window)
    }
}

/// The lines at the caret of the window whose client object this is, the one
/// object NVDA gives its window's classes
/// (`NVDAObjects/IAccessible/__init__.py` 760 to 768), none for one whose class
/// and role already make it drawn text (680 to 685).
// TODO(port): a windowless rich edit (736 to 750), which NVDA does not ask.
impl OfObject for props::WindowLineCount {
    const SAYS: ObjectSays = ObjectSays {
        calls_the_object: false,
        can_miss: true,
    };

    fn read<P: Apis>(from: &mut Msaa<'_, P>) -> Call<Option<u32>> {
        /// `ROLE_SYSTEM_TEXT`.
        const ROLE_TEXT: i32 = 42;
        if !from.is_client()? {
            return Ok(None);
        }
        if facts(from.platform, from.window)?.class.is("DirectUIHWND")
            && from.role_field()? == Some(ROLE_TEXT)
        {
            return Ok(None);
        }
        window_line_count(from.platform, from.window)
    }
}

/// How many lines `window` says it has, when its caret is in it and blinks and
/// its class does not edit text, else none: the reads NVDA makes to tell an edit
/// field it does not know, and drawn text, whose window has no lines
/// (`nvda/source/NVDAObjects/window/__init__.py` 138 to 148). The caret is
/// Windows' to say; the lines are the application's, by a message with no time
/// limit of its own: Core withdraws the request once Windows calls the window
/// hung or the user has left, or as [`HANDLING_DEADLINE`] passes. NVDA sends the
/// same message at the same point and waits too, but ends it at once for a window
/// already hung and after 10 seconds at most for any other
/// (`nvda/nvdaHelper/local/nvdaHelperLocal.cpp` 61 to 101) (Claude, 2026-12-25).
/// NVDA takes a message that failed as no lines
/// (`watchdog.py` 429 to 445), which here is a failure.
///
/// # Errors
///
/// The message's failure, and [`CallError::Gone`] for a window that is gone.
///
/// [`HANDLING_DEADLINE`]: verbatim_model::HANDLING_DEADLINE
fn window_line_count<P: Apis>(
    platform: &mut Platform<P>,
    window: WindowHandle,
) -> Call<Option<u32>> {
    let facts = facts(platform, window)?;
    if facts
        .class
        .name()
        .is_some_and(verbatim_window_classes::edits_text)
    {
        return Ok(None);
    }
    let caret = crate::answers::windows::blinking_caret(platform.api(), facts.thread)
        .map_err(|miss| CallError::Missed(miss.into()))?;
    if caret != Some(window) {
        return Ok(None);
    }
    Ok(Some(match platform.edit_line_count(window)? {
        LineCount::Lines(lines) => lines.get(),
        LineCount::NoLines => 0,
    }))
}

#[cfg(test)]
mod tests;
