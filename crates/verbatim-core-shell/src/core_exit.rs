//! Core's one panic path (`books/dev/src/reference/adr/0010-the-guardian.md`, "Decisions"): a panic
//! anywhere in Core ends Core, and the guardian restarts it.
//!
//! - On Core's thread, the panic hook runs the crash handshake and returns,
//!   so the panic unwinds to `serve_to_end`'s `catch_unwind`, which hands
//!   [`crate::Ended::Panicked`] with the reducer to Core's end.
//! - On any other thread, the panic hook runs the handshake, then the thread
//!   posts `ReleaseHeldKeys` to Core's inbox ([`restart`]) and parks for
//!   good; Core's loop takes it between turns and ends. A Core's thread
//!   that never takes it is stuck in a turn, a hang the guardian judges, so
//!   the post has no bound of its own. The main thread takes the same path
//!   when the GUI's loop it runs ends without being asked.
//! - On the keyboard hook's thread, inside a hook procedure that must not
//!   wait, the panic hook ends the process at once, as before: the hook's
//!   own path to a restart is containment's (`docs/design/containment.md`,
//!   section 3.3).

use std::sync::OnceLock;

use verbatim_live::core_shell::door::guardian::CrashReason;
use verbatim_live::core_shell::door::guardian::{self as crash, Claim, Snapshot};
use verbatim_live::core_shell::door::process::end_without_detach;
use verbatim_live::core_shell::door::run::report_error;
use verbatim_log::{self as log, Category};
use verbatim_protocol::peer::end::CoreEnd;

use crate::shell::{CoreInbox, Item};
use crate::{Lost, ThreadName};

/// The name of Core's thread, the one that runs the reducer.
pub const CORE_THREAD: &str = "verbatim-core";

/// The name of the keyboard hook's thread (`verbatim-input-windows`).
pub const HOOK_THREAD: &str = "verbatim-input-hook";

/// Core's inbox, set once its shell has started, where another thread's
/// panic posts `ReleaseHeldKeys`, and the GUI's quit posts.
static INBOX: OnceLock<CoreInbox> = OnceLock::new();

/// Core's inbox, waiting until Core's shell has started and connected it.
/// When Core's thread fails before it connects, it ends the process, and
/// this wait with it.
pub fn inbox() -> CoreInbox {
    INBOX.wait().clone()
}

/// Connects the panic path to Core's inbox, once its shell has started.
pub fn connect(inbox: CoreInbox) {
    if INBOX.set(inbox).is_err() {
        log::defect!(Category::Processes, "Core's panic path was connected twice");
    }
}

/// Installs the panic hook of Core's process.
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        // The panic line, written straight to standard error, so a
        // panic on the log's writer is still told
        // (`books/dev/src/reference/adr/0011-logging-and-latency.md`, "Decisions").
        verbatim_live::core_shell::door::run::write_panic_line(info);
        let current = std::thread::current();
        let thread = match current.name() {
            Some(name) => ThreadName::Named(name.to_owned()),
            None => ThreadName::Unnamed(current.id()),
        };
        if thread.is(HOOK_THREAD) {
            end_without_detach(CoreEnd::Panicked.code());
        }
        handshake(CrashReason::Panicked);
        if !thread.is(CORE_THREAD) {
            restart(Lost::Panicked { thread });
        }
    }));
}

/// Runs the crash handshake (`books/dev/src/reference/adr/0010-the-guardian.md`): the
/// first crashing thread writes the crash record and waits up to 2 seconds
/// for the guardian's snapshot; a second parks for good.
pub fn handshake(reason: CrashReason) {
    match crash::claim() {
        Claim::Claimed(claimed) => match claimed.ask(reason) {
            Ok(asked) => match asked.wait() {
                Snapshot::Taken => {}
                Snapshot::NotTaken(miss) => {
                    report_error!("the guardian's snapshot did not come: {miss:?}");
                }
            },
            Err(miss) => report_error!("the guardian could not be asked for a snapshot: {miss:?}"),
        },
        Claim::Second => crash::park_forever(),
        Claim::Unlinked => {}
    }
}

/// Asks Core's thread to release its held keys and end, from a thread that
/// is `lost`, then parks this thread for good. Before Core's shell has
/// started there is nothing to release, and the process ends at once.
pub fn restart(lost: Lost) -> ! {
    match INBOX.get() {
        Some(inbox) => {
            // Refused only as the process ends.
            let _ = inbox.send(Item::ReleaseHeldKeys(lost));
            crash::park_forever()
        }
        None => end_without_detach(CoreEnd::Panicked.code()),
    }
}
