//! A crashed process's call stacks, saved by its parent (ADR 0010, "The
//! guardian"): the one implementation for every parent and child. Only the
//! guardian, Core's parent, uses it today; Core, its readers' parent, joins it
//! as `docs/design/crash-dumps.md` says.
//!
//! - `record`: what the crashing thread writes in the link's page.
//! - `link`: the parent's side, [`CrashLink`], and the [`CRASH`] argument
//!   that hands it over.
//! - `child`: the child's side: the exception filter, the claim, and the wait
//!   for the snapshot.
//! - `snapshot`: a snapshot of a child and the minidump written from it.

mod child;
mod link;
mod record;
mod snapshot;

pub use child::{handshake, install_exception_filter, park_forever, raise_access_violation, take};
pub use link::{Answered, CRASH, CrashLink};
pub use record::{CrashReason, CrashRecord, UnwrittenRecord};
pub use snapshot::Snapshot;
