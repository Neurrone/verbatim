//! A UI Automation focus judged as it arrives.
//! Only the join calls it, so no answer of it outlives the step that
//! writes the focus.

use verbatim_extension_rules::{EventWord, OnEvent};
use verbatim_model::Backend;
use verbatim_protocol::peer::{CoreRef, Token, UiaFocusTell};
use verbatim_rule_matcher::KnownWindow;

use super::{CaretTarget, LastQueuedFocus, QueuedFocus};
use crate::machinery::acceptance::Background;
use crate::machinery::event;
use crate::machinery::focus::Focus;
use crate::machinery::gate::{self, Arrived, Stopped};
use crate::machinery::reducer::{Decision, Defect, Refusal};
use crate::machinery::rules::{Generation, ProgramRules};
use crate::machinery::what::{Unclassed, class_cached};

/// What `tell`, a listener's UI Automation focus on the element of `token`,
/// queues, judged against the last queued focus `last` and the committed focus
/// `focus` in NVDA's order (`UIAHandler/__init__.py` 874 to 958), after the
/// rules of `by`, those its listener judged it by, which judge its window too and
/// may let it repeat (`shouldAllowDuplicateUIAFocusEvent`);
/// `Err` is why nothing is queued.
pub(super) fn judge(
    (last, focus): (&LastQueuedFocus, &Focus),
    (tell, token): (&UiaFocusTell, &CoreRef<Token>),
    by: &Generation,
    background: Background,
) -> Result<QueuedFocus, Stopped> {
    // The listener placed the element, and so read the program its window is of.
    let window = token.object().window();
    let passed = gate::rules(Arrived::focus(tell, window), by)?;
    let rules = by.on(window.and_then(|window| window.program.name()));
    if !native(tell, rules) {
        return Err(Decision::Refused(Refusal::NotNative).into());
    }
    if !passed.does(OnEvent::Word(EventWord::AllowRepeat)) && last.uia_repeat(tell, focus) {
        return Err(Decision::Refused(Refusal::Repeat).into());
    }
    passed.accept(background)?;
    if event::unfocused(tell.checked.keyboard_focus.as_ref()) {
        return Err(Decision::Refused(Refusal::NoKeyboardFocus).into());
    }
    let facts = &*tell.window;
    let class = rules.seen(KnownWindow::Read(&facts.window.raw));
    match class_cached(class, &tell.cached) {
        Ok(class) => Ok(QueuedFocus::Element {
            token: token.clone(),
            identity: tell.element.identity(),
            root: facts.root.handle,
            caret: CaretTarget::of_element(&class, window),
        }),
        // NVDA makes no object of it (`UIAHandler/__init__.py` 931 to 945).
        Err(Unclassed::Failed) => Err(Decision::Refused(Refusal::Unclassed).into()),
        // Its tell broke the listener's caching rule.
        Err(Unclassed::Uncached) => Err(Decision::Defect(Defect::Uncached).into()),
    }
}

/// Whether the element of a UI Automation focus told as `tell` is native,
/// judged as it arrives from the tell alone, as NVDA judges it on its UI
/// Automation thread as it receives the event (`isNativeUIAElement`,
/// `UIAHandler/__init__.py` 1534 to 1541 and 1573 to 1575): the rules on
/// its window, else the listener's probe of that window, standing or fresh, which
/// it attached at receipt, as NVDA's check consults its cache or probes
/// (`isUIAWindow`, 1368 to 1381). One no rule decides and which
/// carries no probe of it is not native, as NVDA's check answers "no
/// provider" when its call fails.
// TODO(port): the Office and Internet Explorer exceptions (1550 to 1572),
// which need a read of the element at receipt that the listener's check is
// to gather into `Checked`.
fn native(tell: &UiaFocusTell, rules: ProgramRules<'_>) -> bool {
    let facts = &tell.window;
    let api = rules.backend(facts).or_else(|| {
        let probe = tell.checked.probe?;
        let probe = Some(probe).filter(|probe| probe.window == facts.window.handle)?;
        Some(probe.answer.backend())
    });
    api == Some(Backend::Uia)
}
