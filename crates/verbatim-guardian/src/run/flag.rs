//! The system's screen-reader flag, raised and cleared once each.

use std::sync::Mutex;

use verbatim_guardian_live::window::set_screen_reader_flag;
use verbatim_log::{self as log, Category};
use verbatim_recording::recorder::Recorder;

/// The screen reader flag as the guardian left it, so that its every way
/// out clears it once, a second clearer waiting for the first.
static FLAG: Mutex<FlagState> = Mutex::new(FlagState::Untouched);

/// What the guardian did to the screen reader flag.
#[derive(Clone, Copy, Debug)]
enum FlagState {
    /// Neither raised nor cleared.
    Untouched,
    /// Raised, and to be cleared, by a call that this writes too: whichever
    /// thread clears it has nothing else to write it by.
    Raised(&'static Recorder),
    /// Cleared after it was raised.
    Cleared,
}

/// The flag's state, whose lock no holder can poison, since nothing under
/// it panics; a poisoned lock still holds a valid state.
fn flag_state() -> std::sync::MutexGuard<'static, FlagState> {
    FLAG.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Whether the guardian raises Windows' screen reader flag: a test's
/// guardian leaves it, since the user may be running another screen
/// reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flag {
    /// Raised at the start and cleared at the exit.
    Raise,
    /// Left as it is.
    Leave,
}

/// Raises the screen reader flag, if the options say to, holding the
/// flag's lock across the raise, so that a clear on another thread, as at
/// a console close, waits for it and then clears the flag. `recorder` writes
/// both.
pub fn raise_flag(flag: Flag, recorder: &'static Recorder) {
    if flag == Flag::Raise {
        let mut state = flag_state();
        match set_screen_reader_flag(true, recorder) {
            Ok(()) => *state = FlagState::Raised(recorder),
            Err(error) => log::warning!(
                Category::Processes,
                %error, "the screen reader flag could not be raised"
            ),
        }
    }
}

/// Clears the screen reader flag if the guardian raised it; any thread
/// may call it, the first call clearing it. The guardian's thread does once no Core
/// runs and before its recorder quits, so that the call has its line, and `main` for a
/// thread that ended or panicked before it got there. A session's end or a console's close may
/// clear it at any other time, and its line is lost where the recorder has quit.
pub fn clear_flag() {
    let mut state = flag_state();
    match *state {
        FlagState::Raised(recorder) => {
            *state = FlagState::Cleared;
            if let Err(error) = set_screen_reader_flag(false, recorder) {
                log::warning!(
                    Category::Processes,
                    %error, "the screen reader flag could not be cleared"
                );
            }
        }
        FlagState::Untouched | FlagState::Cleared => {}
    }
}
