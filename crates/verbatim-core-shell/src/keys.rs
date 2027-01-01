//! The keyboard hook in Core's process: `verbatim-input-windows`' hook
//! thread, deciding every key against the table in force and telling Core
//! each key it takes something from by a post to Core's port, behind the key's
//! effect on speech, which it posts to speech's port itself. Of Core's shell its
//! thread runs, for a key, only the conversions of its posts into the items of Core's port,
//! in `hook_calls`.
//! Core resolves each key as it takes it
//! ([`crate::Steps::key`]).

mod hook_calls;

use std::sync::Arc;

use verbatim_core_live::guardian::StampReader;
use verbatim_core_live::link::Poster;
pub use verbatim_core_shell_logic::start::KeysStart;
use verbatim_input_windows::{ForegroundView, InputHook, KeyPorts, KeyRecords, TableInForce};
use verbatim_recording::recorder::Recorder;
use verbatim_speech_shell::reducing::ForSpeech;

use crate::shell::ToCore;

/// Installs the keyboard hook on its own thread, which runs at `Highest`
/// priority, deciding keys with `table`, whose line is written
/// ([`KeysStart::tell`]), telling Core through `core` and speech through `speech`,
/// reading `view`, the view of the window in front that Core's shell
/// publishes after each step, to decide which keys it holds or defers
/// ([`crate::After::hook`]), and `stamp`, the busy stamp of Core's
/// thread, by which it passes keys around a Core past its activity limit.
/// While Core records, the hook posts Core [`ToCore::KeyRecords`] when its
/// key records' ring is half full, so that Core writes them in time.
/// After a panic on its thread, the thread unhooks and restarts Core
/// ([`crate::core_exit::restart`]).
///
/// # Errors
///
/// The error of a hook that could not be installed.
pub fn start(
    (core, speech): (Poster<ToCore>, Poster<ForSpeech>),
    (table, view, stamp): (Arc<TableInForce>, Arc<ForegroundView>, StampReader),
    recorder: &'static Recorder,
) -> std::io::Result<(InputHook, Option<KeyRecords>)> {
    let ports = KeyPorts::to_core(core, speech);
    InputHook::start_recorded(
        ((ports, table, view, stamp), crate::core_exit::restart),
        recorder,
    )
}
