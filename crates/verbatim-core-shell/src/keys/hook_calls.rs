//! What the keyboard hook's thread runs of Core's shell for each key, every key of
//! the system waiting for it: the conversions of its posts into the items of Core's port,
//! as `verbatim-speech-shell` keeps its port's, which take no lock, wait on nothing and allocate nothing. `cargo xtask ci`
//! checks this module as it checks the hook's own (`xtask/src/ownership.rs`, the hook rule).

use verbatim_input::FromHook;
use verbatim_input_windows::RecordsHalfFull;
use verbatim_recording::recorder::Stamped;

use crate::shell::ToCore;

impl From<Stamped<FromHook>> for ToCore {
    fn from(told: Stamped<FromHook>) -> Self {
        Self::Hooked(told)
    }
}

impl From<RecordsHalfFull> for ToCore {
    fn from(RecordsHalfFull: RecordsHalfFull) -> Self {
        Self::KeyRecords
    }
}
