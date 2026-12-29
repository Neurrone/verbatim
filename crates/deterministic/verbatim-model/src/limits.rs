//! The time limits a slow application is waited for by, shared by the
//! outposts, their logic crate, the focus listener and Core: each limit is
//! longer than everything inside it, plus a margin, and each nesting is
//! stated by a compile-time assertion, so a later change cannot break one
//! silently. A slow application is waited for up to these limits rather
//! than cut off at once. NVDA's watchdog waits up to 10 seconds for one
//! item of its core's queue, and half a second when the foreground has
//! moved on, before it cancels the core's calls
//! (`nvda/source/watchdog.py` 47 to 50, 151 to 203 and 206 to 232,
//! `_watcher`, `waitForFreezeRecovery`, `_shouldRecoverAfterMinTimeout`);
//! Verbatim cancels no call (`docs/parity/focus-events.md`, "A slow
//! application's calls are not cancelled").

use std::time::Duration;

/// How long one call of a reader's into an application may take: UI
/// Automation's transaction timeout, which `verbatim-uia` sets from it in
/// every reader as a setting of the whole process, so it bounds the
/// listener's reads and every outpost call alike. One UIA method can make
/// several requests, each bounded by it.
pub const READER_CALL_LIMIT: Duration = Duration::from_secs(10);

/// The margin above the slowest call a limit holds, for the work around
/// it and the answer's way back.
const MARGIN: Duration = Duration::from_secs(1);

/// The deadline of one task of an outpost's, a program, and of Core's wait
/// for most of their answers: one UIA request, [`READER_CALL_LIMIT`],
/// and a margin of a second. It bounds MSAA calls and window messages too,
/// which have no time limit of their own: the deadline is their only
/// bound, since a window found hung while one waits on it is told of and
/// waited for, never abandoned for its hang. A task of several slow
/// calls can still pass it; only one
/// request is promised to end by its own timeout. NVDA's watchdog, by
/// contrast, restarts its timer as each item of its core's queue starts,
/// not at each call (`nvda/source/queueHandler.py` 60 to 68,
/// `flushQueue`), so one item's slow calls are cancelled once together
/// they pass its wait.
pub const HANDLING_DEADLINE: Duration = READER_CALL_LIMIT.saturating_add(MARGIN);

// A task holds one request and the margin.
const _: () = assert!(HANDLING_DEADLINE.as_micros() > READER_CALL_LIMIT.as_micros());
