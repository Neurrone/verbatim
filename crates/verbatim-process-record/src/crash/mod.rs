//! A crashed process's call stacks, saved by its parent (ADR 0010, "The
//! guardian"): the one implementation for every parent and child. The guardian
//! answers Core from its own loop; Core, its readers' parent, answers each
//! by `verbatim_process::watch` (`books/dev/src/explanation/design/dumps.md`).
//!
//! - `record`: what the crashing thread writes in the link's page.
//! - `link`: the parent's side, [`CrashLink`], and the [`CRASH`] argument
//!   that hands it over.
//! - `child`: the child's side: the exception filter, the claim, and the wait
//!   for the snapshot.
//! - `coming`: a child's snapshot on its way to the dump thread.
//! - `snapshot`: a snapshot of a child and the minidump written from it.
//! - `writer`: the one thread that writes every dump of its process, a
//!   minidump and a trace alike ([`crate::recording::dump`] writes each).

mod child;
mod coming;
mod link;
mod record;
mod snapshot;
mod writer;

pub use child::{handshake, install_exception_filter, park_forever, raise_access_violation, take};
pub use coming::{Asked, Coming, HandOn, handing_on};
pub use link::{Answered, CRASH, CrashLink};
#[cfg(any(test, feature = "test-support"))]
pub use record::CrashPage;
pub use record::{CrashReason, CrashRecord, ExceptionAt, UnwrittenRecord};
pub(crate) use snapshot::{Captured, Freed};
pub use snapshot::{Minidump, MinidumpError, Snapshot, Stacks};
pub use writer::{DumpWriter, WriterEnd};
