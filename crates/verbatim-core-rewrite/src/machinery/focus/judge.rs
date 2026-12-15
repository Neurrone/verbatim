//! Whether an event's object may have the focus as it arrives, by its window's
//! verdict and class.

use verbatim_model::Backend;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{
    NoAnswer, PropertyRead, PropertyReads, PropertySet, SetMismatch, Told, UiaFocusTell, UiaTell,
};
use verbatim_window_classes::{UiaLists, by_classes};

use crate::features::CaretRead;
use crate::machinery::acceptance::{Acceptance, Background, Named, Requested, should_accept};
use crate::machinery::event;
use crate::machinery::queue::last_focus::{CaretTarget, LastQueuedFocus, QueuedFocus};
use crate::machinery::reducer::Refusal;

/// What becomes of a listener's UI Automation tell as it arrives
/// (`docs/design/live-focus.md`, section 6.2).
#[derive(Debug)]
pub(in crate::machinery) enum Arrival {
    /// Refused, so: logged on the tell's trace, and no entry is made.
    Dropped(Refusal),
    /// Its window read broke the reader's rule: logged
    /// `Dropped(ReaderBroke)`, and no entry is made.
    Broken,
    /// A UI Automation focus whose tell broke the listener's caching rule:
    /// logged as a defect, and no entry is made.
    Uncached,
    /// Queued as an event.
    Event,
    /// Queued as a focus, which becomes the last queued focus as it joins.
    Focus(QueuedFocus),
}

/// Judges a listener's UI Automation event other than a focus as it
/// arrives, by acceptance (`UIAHandler/__init__.py` 819 to 832). The
/// listener's callback drops were made before it told.
pub(in crate::machinery) fn judge_event(
    tell: &UiaTell,
    background: Background,
    requested: &Requested,
) -> Arrival {
    // A UI Automation window's facts, as the listener read them: a walk
    // with no answer gives no window (section 6.1's table).
    let facts = match &tell.window {
        Ok(Some(facts)) => Some(facts.as_ref()),
        // The reader broke its own rule reading the window: nothing of it
        // is judged.
        Err(NoAnswer::Defect) => return Arrival::Broken,
        Ok(None) | Err(NoAnswer::Gone | NoAnswer::Failed(_)) => None,
    };
    let named = Named::of(tell.event.kind(), tell.event.property());
    match should_accept(named, facts, background, requested) {
        Acceptance::Accepted(_) => Arrival::Event,
        Acceptance::Refused(why) => Arrival::Dropped(Refusal::Acceptance(why)),
    }
}

/// Judges a listener's UI Automation focus `tell` as it arrives, against
/// the last queued focus `last`, in NVDA's order (`UIAHandler/__init__.py`
/// 874 to 958).
pub(in crate::machinery) fn judge_focus(
    tell: &UiaFocusTell,
    last: &LastQueuedFocus,
    background: Background,
    requested: &Requested,
) -> Arrival {
    let Told::Element { token, .. } = &tell.element else {
        // A follow's focus, which only its watch takes.
        return Arrival::Dropped(Refusal::Followed);
    };
    if !native(tell) {
        return Arrival::Dropped(Refusal::NotNative);
    }
    if last.uia_repeat(&tell.checked.kept) {
        return Arrival::Dropped(Refusal::Repeat);
    }
    let facts = &*tell.window;
    if let Acceptance::Refused(why) =
        should_accept(Named::GainFocus, Some(facts), background, requested)
    {
        return Arrival::Dropped(Refusal::Acceptance(why));
    }
    if event::unfocused(tell.checked.keyboard_focus.as_ref()) {
        return Arrival::Dropped(Refusal::NoKeyboardFocus);
    }
    let root = facts.root.handle;
    match caret_target(tell, facts) {
        Ok(caret) => Arrival::Focus(QueuedFocus::Element {
            token: token.clone(),
            root,
            caret,
        }),
        Err(
            SetMismatch::Missing(_)
            | SetMismatch::Repeated(_)
            | SetMismatch::Unasked(_)
            | SetMismatch::WrongKind { .. },
        ) => Arrival::Uncached,
    }
}

/// The caret target of a UI Automation focus, judged from what its tell
/// cached and its window's class; a tell that lacks a value its kind
/// caches broke the listener's rule.
fn caret_target(tell: &UiaFocusTell, facts: &WindowFacts) -> Result<CaretTarget, SetMismatch> {
    // All but the window's class, the last, which the window's facts give.
    let cached = <CaretRead as PropertySet>::PROPERTIES
        .iter()
        .filter(|id| **id != PropertyId::WindowClass)
        .map(|id| {
            let answer = tell.cached.answer(*id);
            answer.cloned().ok_or(SetMismatch::Missing(*id))
        });
    let mut reads = cached.collect::<Result<Vec<_>, _>>()?;
    let class = facts.window.class.name();
    reads.push(PropertyRead {
        id: PropertyId::WindowClass,
        value: Ok(class.map(|class| PropertyValue::Text(class.to_owned()))),
    });
    let read = CaretRead::parse(PropertyReads(reads))?;
    Ok(CaretTarget::of_element(&read))
}

/// Whether the element of a UI Automation focus told as `tell` is native,
/// judged as it arrives from the tell alone, as NVDA judges it on its UI
/// Automation thread as it receives the event (`isNativeUIAElement`,
/// `UIAHandler/__init__.py` 1534 to 1541 and 1573 to 1575): its window's
/// class, else the listener's probe of that window, standing or fresh, which
/// it attached at receipt, as NVDA's check consults its cache or probes
/// (`isUIAWindow`, 1368 to 1381). One whose class decides nothing and which
/// carries no probe of it is not native, as NVDA's check answers "no
/// provider" when its call fails.
// TODO(port): the Office and Internet Explorer exceptions (1550 to 1572),
// which need a read of the element at receipt that the listener's check is
// to gather into `Checked`.
fn native(tell: &UiaFocusTell) -> bool {
    let facts = &tell.window;
    let api =
        by_classes(&facts.window.class, &facts.root.class, &UiaLists::DEFAULT).or_else(|| {
            let probe = tell.checked.probe?;
            let probe = Some(probe).filter(|probe| probe.window == facts.window.handle)?;
            Some(probe.answer.backend())
        });
    api == Some(Backend::Uia)
}

/// The API a told window's class decides, `None` when it decides none or
/// the tell has no window.
pub(in crate::machinery) fn class_backend(window: Option<&WindowFacts>) -> Option<Backend> {
    window.and_then(|facts| by_classes(&facts.window.class, &facts.root.class, &UiaLists::DEFAULT))
}
