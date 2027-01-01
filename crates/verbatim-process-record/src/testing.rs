//! What this crate's unit tests share.

use verbatim_process::testing::Target;
use verbatim_recording::recorder::unrecorded;

use crate::crash::Snapshot;

/// A snapshot of `target`.
pub(crate) fn snapshot_of(target: &Target) -> Snapshot {
    Snapshot::capture(target.process.handle(), target.pid.get(), unrecorded())
        .expect("the snapshot")
}
