//! A UI Automation focus judged as it arrives.
//! Only the join calls it, so no answer of it outlives the step that
//! writes the focus.

use verbatim_model::Backend;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{
    CoreRef, PropertyRead, PropertyReads, PropertySet, SetMismatch, Token, UiaFocusTell,
};
use verbatim_window_classes::{UiaLists, by_classes};

use super::{CaretTarget, LastQueuedFocus, QueuedFocus};
use crate::features::CaretRead;
use crate::machinery::acceptance::{Acceptance, Background, Requested, should_accept};
use crate::machinery::event;
use crate::machinery::focus::Focus;
use crate::machinery::named::Named;
use crate::machinery::reducer::{Decision, Defect, Refusal};

/// What `tell`, a listener's UI Automation focus on the element of `token`,
/// queues, judged against the last queued focus `last` and the committed focus
/// `focus` in NVDA's order (`UIAHandler/__init__.py` 874 to 958); `Err` is why
/// nothing is queued.
pub(super) fn judge(
    (last, focus): (&LastQueuedFocus, &Focus),
    (tell, token): (&UiaFocusTell, &CoreRef<Token>),
    background: Background,
    requested: &Requested,
) -> Result<QueuedFocus, Decision> {
    if !native(tell) {
        return Err(Decision::Refused(Refusal::NotNative));
    }
    if last.uia_repeat(tell, focus) {
        return Err(Decision::Refused(Refusal::Repeat));
    }
    let facts = &*tell.window;
    if let Acceptance::Refused(why) =
        should_accept(Some(Named::GainFocus), Some(facts), background, requested)
    {
        return Err(Decision::Refused(Refusal::Acceptance(why)));
    }
    if event::unfocused(tell.checked.keyboard_focus.as_ref()) {
        return Err(Decision::Refused(Refusal::NoKeyboardFocus));
    }
    match caret_target(tell, facts) {
        Ok(caret) => Ok(QueuedFocus::Element {
            token: token.clone(),
            identity: tell.element.identity(),
            root: facts.root.handle,
            caret,
        }),
        // Its tell broke the listener's caching rule.
        Err(
            SetMismatch::Missing(_)
            | SetMismatch::Repeated(_)
            | SetMismatch::Unasked(_)
            | SetMismatch::WrongKind { .. },
        ) => Err(Decision::Defect(Defect::Uncached)),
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
