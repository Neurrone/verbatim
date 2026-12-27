//! Core's one panic path (ADR 0010, "The guardian"): a panic
//! anywhere in Core ends Core, and the guardian restarts it.
//!
//! The process's one panic hook is `verbatim_process::panics`'
//! `Policy::Core`, installed first in `main` with [`release_panicked`]:
//!
//! - On Core's thread, which runs under `catching`, the hook runs the
//!   crash handshake and returns, so the panic unwinds to `serve_to_end`'s
//!   catch or, as Core leaves, to that of `Ended::leaving`. Either gives
//!   [`crate::Ended::Panicked`], which goes with the reducer to Core's end.
//! - On a thread that does not catch, the hook runs the handshake, then
//!   [`release_panicked`]: the thread posts `ReleaseHeldKeys` to Core's
//!   inbox and parks for good ([`release`]); Core's loop takes it between
//!   turns and ends. A Core's thread that never takes it is stuck in a
//!   turn, a hang the guardian judges, so the post has no bound of its
//!   own. A thread whose post Core's port refuses ends Core by this path
//!   too (`Poster::post`), since Core would wait for what is lost. The main
//!   thread takes the same path, with no handshake, when the
//!   GUI's loop it runs ends without being asked.
//! - On the keyboard hook's thread, known by its `KeyHookThread` mark, the
//!   hook runs no handshake and, outside a catch, ends the process at once.
//!   The thread's procedure and loop catch: after a panic the thread
//!   unhooks, then calls [`restart`], the handshake followed by
//!   [`release_panicked`] (`books/dev/src/explanation/design/containment.md`,
//!   "A panic on the hook's thread").

use std::sync::OnceLock;

use verbatim_live::core_shell::door::guardian::{CrashReason, handshake, park_forever};
use verbatim_live::core_shell::door::link::Unposted;
use verbatim_live::core_shell::door::process::end_without_detach;
use verbatim_log::{self as log, Category};
use verbatim_protocol::peer::end::CoreEnd;

use crate::shell::{Item, OutsideInbox};
use crate::{Lost, ThreadName};

/// Core's inbox, set once its shell has started, where another thread's
/// panic posts `ReleaseHeldKeys`, and the GUI's quit posts.
static INBOX: OnceLock<OutsideInbox> = OnceLock::new();

/// Core's inbox, waiting until Core's shell has started and connected it.
/// When Core's thread fails before it connects, it ends the process, and
/// this wait with it.
pub fn inbox() -> OutsideInbox {
    INBOX.wait().clone()
}

/// Connects the panic path to Core's inbox, once its shell has started.
pub fn connect(inbox: OutsideInbox) {
    if INBOX.set(inbox).is_err() {
        log::defect!(Category::Processes, "Core's panic path was connected twice");
    }
}

/// `Policy::Core`'s release, for a panic on a thread that does not catch,
/// after the panic hook's handshake: [`release`] for this thread.
pub fn release_panicked() -> ! {
    let current = std::thread::current();
    let thread = match current.name() {
        Some(name) => ThreadName::Named(name.to_owned()),
        None => ThreadName::Unnamed(format!("{:?}", current.id())),
    };
    release(Lost::Panicked { thread })
}

/// The restart of a thread that caught its own panic and first made
/// itself safe to park, the keyboard hook's once it has unhooked: the
/// guardian's crash handshake, which the panic hook does not run on that
/// thread, then [`release_panicked`].
pub fn restart() -> ! {
    handshake(CrashReason::Panicked);
    release_panicked()
}

/// Asks Core's thread to release its held keys and end, from a thread that
/// is `lost`, then parks this thread for good, with no handshake of its
/// own. Before Core's shell has started there is nothing to release, and
/// the process ends at once. It does too where Core's port refuses the post,
/// with the held keys unsent.
pub fn release(lost: Lost) -> ! {
    match INBOX.get() {
        Some(inbox) => {
            // A post refused, as by a system out of memory, would leave Core's
            // thread asleep; a port gone is the process ending already.
            if let Err(Unposted::Refused(..)) = inbox.try_send(Item::ReleaseHeldKeys(lost)) {
                end_without_detach(CoreEnd::Panicked.code());
            }
            park_forever()
        }
        None => end_without_detach(CoreEnd::Panicked.code()),
    }
}
