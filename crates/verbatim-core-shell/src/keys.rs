//! The keyboard hook in Core's process: `verbatim-input-windows`' hook
//! thread, deciding every key against the gesture table and telling Core
//! each key it takes something from through Core's ring, behind the key's
//! effect on speech, which it posts to the speech queue's port itself
//! (`books/dev/src/reference/crates/verbatim-input-windows.md`, "Core's
//! ports"). Core resolves each key as it takes it
//! ([`crate::Steps::key`]).

use std::sync::Arc;

pub use verbatim_core_shell_logic::start::KeysStart;
use verbatim_input::FromHook;
use verbatim_input_windows::{ForegroundView, InputHook, KeyPorts, KeyRecords, LastKey};
use verbatim_live::core_shell::door::link::Poster;
use verbatim_live::core_shell::door::link::RingPoster;
use verbatim_recording::recorder::{Recorder, Stamped};
use verbatim_speech::QueueItem;

/// How many keys Core's ring holds before the hook keeps the rest on its
/// own thread for the next key: far more than a hand can press while
/// Core's thread is busy.
pub const RING_KEYS: usize = 1024;

/// Installs the keyboard hook on its own thread, which runs at `Highest`
/// priority, telling Core through `core` and speech through `speech`,
/// noting each key in `last_key`, which the latency ledger reads, and
/// reading `view`, the view of the window in front that Core's shell
/// publishes after each step, to decide which keys it holds or defers
/// ([`crate::Steps::hook_view`]).
///
/// # Errors
///
/// The error of a hook that could not be installed.
pub fn start(
    start: KeysStart,
    (core, speech): (RingPoster<Stamped<FromHook>>, Poster<QueueItem>),
    (last_key, view): (Arc<LastKey>, Arc<ForegroundView>),
    recorder: &'static Recorder,
) -> std::io::Result<(InputHook, Option<KeyRecords>)> {
    let (config, tables) = start.into_parts();
    InputHook::start_recorded(
        config,
        tables.gesture_map(),
        (KeyPorts::to_core(core, speech, last_key), view),
        recorder,
    )
}
