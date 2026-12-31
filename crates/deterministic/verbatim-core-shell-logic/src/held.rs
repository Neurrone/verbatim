//! What the thread of a piece of held work does, live and in the replay alike.

use verbatim_core::{ClipboardText, Held, HeldDone};
use verbatim_windows_calls::api::{ClipboardApi, Stamped, Turn, Turns};

/// Takes the work `given` and does it: what it gave, or the code of the call that failed.
///
/// # Errors
///
/// Only a replayed one, when the recording lacks a line of it.
pub fn does<S: Turns, A: ClipboardApi<Miss = S::Miss>>(
    turns: &mut S,
    api: &mut A,
    given: Stamped<Held>,
) -> Result<Result<HeldDone, i32>, S::Miss> {
    let (work, _turn) = Turn::start(turns, given)?;
    Ok(match work {
        Held::ReadClipboard(read) => {
            let text = api.text(&read.0)?;
            text.map(|text| read.done(ClipboardText::of(text)))
        }
    })
}
