//! Core's shell in the rewrite: the
//! loop of Core's thread, which steps Core's reducer and applies its effects
//! in order, the resource table of the children it launches, the launch
//! threads, and the shell I/O thread that reads every child's pipe.
//! Its code is
//! safe: every unsafe call is in the wrapper crates it calls, but for the
//! executable's start.
//!
//! Tier: Windows-specific. Its threads are Core's thread, `verbatim-core`, which runs the loop; the process's main thread, which starts the rest and then runs the GUI (`menu`); the shell I/O thread, `verbatim-core-io`, which reads every child's pipe; the keyboard hook's thread; speech's thread, `verbatim-speech`, and the mixer's three, which `verbatim-speech-shell` starts and describes, with the launch threads of the synthesizer hosts; the control plane's thread; one launch thread per launch of a reader; the settings' saver, `verbatim-settings-saver` (`saver`), the one writer of `settings.toml`, which tells Core what became of a write that a change of the settings dialog or the save command waits for, which Core's clean exit waits for within its bound, and which writes in the recording what each act on the file came to, by which Core decides nothing and which the replay does not compare, since it touches no file; one loader thread per reload, `verbatim-loader` (`loader`), which reads the built-in modules again and which nothing waits for; one thread for each piece of work that another program can hold, `verbatim-held-work` (`held`), which nothing waits for either; one dump thread (`shell::Dumps`), started at the first `DumpRecorder` or child's defect end or `EndedByCore`, which writes every dump, whose dumps Core's exit waits for, and which ends with the process at the latest; and the pool callbacks that post each child's exit. Core's and the I/O thread run at `Highest`. Start reading at `shell`, then `main.rs`; the neutral half of the loop is `verbatim-core-shell-logic`'s `serve`, which the replay runs too.
//!
//! - A panic anywhere ends Core: the process's one panic hook is `verbatim_process_record::panics`' `Policy::Core`, installed first in `main`, and Core's thread runs under `catching` (`core_exit`).
//! - Core runs only under the guardian: without the link it names, it reports that and ends with the start-failure code, and so does every failure before Core's thread runs.
//! - The loop waits until the reducer's next due time, read before each wait, and steps a time input first when it is due, so no wake is timed that the reducer will not act on. The wait writes no line: it gives what came not yet taken, one thing of the inbox or the hook's drained keys, and `serve::turn` takes each just before it steps it. A timer that woke Core early is taken as nothing, and Core waits again.
//! - What an item comes to and what an effect does are decided by `verbatim-core-shell-logic`'s `items` and `effects`, which the replay runs too; `shell/outside.rs` gives them what lies outside Core's thread.
//! - The resource table's entry for a child is one value, launched, closing, then waiting or exited, and it leaves only when both the writer's completion and the exit's post have come, since they arrive by different paths in either order.
//! - Speech is held on Core's thread and tells what it has to tell in its own types; `speech` makes them items of Core's inbox and the control plane's frames.
//! - It reaches Windows only through its list of the door it shares with speech's shell, `verbatim-core-live`, which names each item of `verbatim-process`, `verbatim-process-record`, `verbatim-pipes` and `verbatim-win32` it uses; the executable's start changes the environment before any thread runs.
//! - Limits: an outpost's `Open` runs on Core's thread, a few local kernel calls per outpost started or taken. A child's pipe ends are inheritable from their creation until `CreateProcess` returns, so another inheriting `CreateProcess` in Core's process could take one and hide a child's death until liveness ends it. A reader reads a window's owner id and then opens it, so an id reused between the two reads names the window as the new run. Two unopenable runs of one id share the key `ProcessKey::Unopenable` and one record, which lives until Core's exit if the id is never reused. A `Process` of a run read before its exit and handled after it records the run again, and the watch tells its exit again at once. Each program Core records costs one open and one thread-pool wait.

// Unit tests may panic, index, cast and compute freely, and reach files and
// processes.
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]
#![forbid(unsafe_code)]

pub mod control;
pub mod core_exit;
pub mod first;
pub mod harness;
mod held;
pub mod keys;
pub mod launch;
pub mod loader;
pub mod log;
pub mod menu;
pub mod saver;
pub mod shell;
pub mod speech;
pub mod windows;

pub use verbatim_core_shell_logic::serve::{
    After, Lost, Shell, Steps, Taken, ThreadName, Waits, serve, serve_to_end, steps,
};

/// Why Core's process ends, but for its exit, which ends it itself
/// ([`shell::run_core`]).
pub type Ended = verbatim_core_shell_logic::serve::Ended<std::convert::Infallible>;

#[cfg(test)]
mod tests;
