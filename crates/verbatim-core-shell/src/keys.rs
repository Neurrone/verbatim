//! The keyboard hook in Core's process: `verbatim-input-windows`' hook
//! thread, deciding every key against the table in force and telling Core
//! each key it takes something from by a post to Core's port, behind the key's
//! effect on speech, which it posts to speech's port itself.
//! Core resolves each key as it takes it
//! ([`crate::Steps::key`]).

use std::sync::Arc;

pub use verbatim_core_shell_logic::start::KeysStart;
use verbatim_input::DecisionConfig;
use verbatim_input_windows::{ForegroundView, InputHook, KeyPorts, KeyRecords, TableInForce};
use verbatim_live::core_shell::door::guardian::StampReader;
use verbatim_live::core_shell::door::link::Poster;
use verbatim_recording::recorder::Recorder;

use crate::shell::ToCore;
use crate::speech::reducing::ForSpeech;

/// Installs the keyboard hook on its own thread, which runs at `Highest`
/// priority, deciding keys with `table`, whose line is written
/// ([`KeysStart::tell`]), telling Core through `core` and speech through `speech`,
/// reading `view`, the view of the window in front that Core's shell
/// publishes after each step, to decide which keys it holds or defers
/// ([`crate::Steps::hook_view`]), and `stamp`, the busy stamp of Core's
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
    config: DecisionConfig,
    (core, speech): (Poster<ToCore>, Poster<ForSpeech>),
    (table, view, stamp): (Arc<TableInForce>, Arc<ForegroundView>, StampReader),
    recorder: &'static Recorder,
) -> std::io::Result<(InputHook, Option<KeyRecords>)> {
    InputHook::start_recorded(
        config,
        (
            (KeyPorts::to_core(core, speech), table, view, stamp),
            crate::core_exit::restart,
        ),
        recorder,
    )
}
