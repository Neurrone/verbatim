//! The names of the threads whose turns a replay runs, each the name its
//! thread is spawned with, which its `thread` line holds and by which the
//! replay tells its role.

/// The main thread, as the standard library names it.
pub const MAIN: &str = "main";

/// Core's thread, which runs its reducer.
pub const CORE: &str = "verbatim-core";

/// A piece of held work's, one thread for each.
pub const HELD_WORK: &str = "verbatim-held-work";

/// Speech's thread, which runs the speech reducer.
pub const SPEECH: &str = "verbatim-speech";

/// The listener's event thread, which holds its `WinEvent` hooks.
pub const EVENTS: &str = "verbatim-event";

/// A reader's thread of UI Automation registrations.
pub const REGISTRATIONS: &str = "verbatim-uia-registrations";

/// What a worker's name begins with, before its number.
const WORKER: &str = "verbatim-worker-";

/// The name of a reader's worker `number`.
#[must_use]
pub fn worker(number: u64) -> String {
    format!("{WORKER}{number}")
}

/// The number of the worker named `name`; none for any other thread's name.
#[must_use]
pub fn worker_number(name: &str) -> Option<u64> {
    name.strip_prefix(WORKER)?.parse().ok()
}
