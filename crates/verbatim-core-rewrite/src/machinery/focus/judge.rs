//! Whether a UI Automation event other than a focus is queued as it arrives,
//! and the API its window's class decides. A focus is judged where it joins
//! ([`LastQueuedFocus`](crate::machinery::queue::last_focus::LastQueuedFocus)).

use verbatim_model::Backend;
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{NoAnswer, UiaTell};
use verbatim_window_classes::{UiaLists, by_classes};

use crate::machinery::acceptance::{Acceptance, Background, Requested, should_accept};
use crate::machinery::named::Named;
use crate::machinery::reducer::{Decision, Dropped, Refusal};

/// Judges a listener's UI Automation event other than a focus as it
/// arrives, by acceptance (`UIAHandler/__init__.py` 819 to 832). The
/// listener's callback drops were made before it told. `Err` is why nothing is
/// queued for it.
pub(in crate::machinery) fn judge_event(
    tell: &UiaTell,
    background: Background,
    requested: &Requested,
) -> Result<(), Decision> {
    // A UI Automation window's facts, as the listener read them: a walk
    // with no answer gives no window.
    let facts = match &tell.window {
        Ok(Some(facts)) => Some(facts.as_ref()),
        // The reader broke its own rule reading the window: nothing of it
        // is judged.
        Err(NoAnswer::Defect) => return Err(Decision::Dropped(Dropped::ReaderBroke)),
        Ok(None) | Err(NoAnswer::Gone | NoAnswer::Failed(_)) => None,
    };
    let named = Named::tested(tell.event.kind(), tell.event.property());
    match should_accept(named, facts, background, requested) {
        Acceptance::Accepted(_) => Ok(()),
        Acceptance::Refused(why) => Err(Decision::Refused(Refusal::Acceptance(why))),
    }
}

/// The API a told window's class decides, `None` when it decides none or
/// the tell has no window.
pub(in crate::machinery) fn class_backend(window: Option<&WindowFacts>) -> Option<Backend> {
    window.and_then(|facts| by_classes(&facts.window.class, &facts.root.class, &UiaLists::DEFAULT))
}
