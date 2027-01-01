//! Work a job waits for, as the tests that need some work and no one kind of it
//! take it.

use crate::machinery::jobs::work::{ForegroundWindow, WorkDone};
use crate::{Cx, GaveUp, WorkFailed};

/// Some work.
pub(super) const SOME: ForegroundWindow = ForegroundWindow;

/// What the rig shows as [`SOME`] is begun.
pub(super) const BEGUN: &str = "work ForegroundWindow";

/// The answer of [`SOME`], which a job shows as `None`.
pub(super) const DONE: Result<WorkDone, WorkFailed> = Ok(WorkDone::ForegroundWindow(None));

/// An answer of another kind of work than [`SOME`].
pub(super) const ANOTHERS: Result<WorkDone, WorkFailed> = Ok(WorkDone::Acceptance(Vec::new()));

/// Waits for [`SOME`], whatever became of it.
pub(super) async fn waits(mut cx: Cx) -> Result<(), GaveUp> {
    let _ = cx.blocking(SOME).await;
    Ok(())
}

/// Waits for [`SOME`], and says what it gave or how it failed, as a command
/// that reports its work does.
pub(super) async fn says(mut cx: Cx) -> Result<(), GaveUp> {
    let done = cx.blocking(SOME).await?;
    cx.say(format!("{done:?}"));
    Ok(())
}
