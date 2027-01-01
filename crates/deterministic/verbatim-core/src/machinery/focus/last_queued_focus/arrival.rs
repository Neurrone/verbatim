//! A UI Automation focus judged as it arrives.
//! Only the join calls it, so no answer of it outlives the step that
//! writes the focus.

use verbatim_model::Backend;
use verbatim_protocol::peer::{CoreRef, Token, Told, UiaFocusTell};
use verbatim_rule_matcher::KnownWindow;

use super::{CaretTarget, LastQueuedFocus, QueuedFocus};
use crate::machinery::commands_and_events::acceptance::Background;
use crate::machinery::commands_and_events::event;
use crate::machinery::commands_and_events::event_data::{Unclassed, class_cached};
use crate::machinery::commands_and_events::event_judging::{self, Arrived};
use crate::machinery::focus::FocusView;
use crate::machinery::reducer::{Decision, Defect, Refusal};
use crate::machinery::settings_apps_and_rules::rules::{Generation, ProgramRules};

/// What `tell`, a listener's UI Automation focus, queues, with the token of its
/// element, judged against the last queued focus `last` and the committed focus
/// `focus` in NVDA's order (`UIAHandler/__init__.py` 874 to 958), after the
/// rules of `by`, those its listener judged it by, which judge its window too and
/// may let it repeat (`shouldAllowDuplicateUIAFocusEvent`);
/// `Err` is why nothing is queued. What a rule did to let it in joins `did`, whatever
/// comes of it.
pub(super) fn judge(
    (last, focus): (&LastQueuedFocus, FocusView<'_>),
    tell: &UiaFocusTell,
    by: &Generation,
    background: Background,
    did: &mut Vec<Decision>,
) -> Result<(QueuedFocus, CoreRef<Token>), Decision> {
    let Told::Element { token, .. } = &tell.element else {
        // A follow's focus, which only its watch takes.
        return Err(Decision::Refused(Refusal::Followed));
    };
    let arrived = Arrived::focus(tell);
    let rules = by.on(arrived.program());
    let passed = event_judging::rules(arrived, by)?;
    if !native(tell, rules) {
        return Err(Decision::Refused(Refusal::NotNative));
    }
    if last.uia_repeat(tell, focus) {
        did.push(passed.repeats().ok_or(Decision::Refused(Refusal::Repeat))?);
    }
    did.extend(passed.accept(background)?);
    if event::unfocused(tell.checked.keyboard_focus.as_ref()) {
        return Err(Decision::Refused(Refusal::NoKeyboardFocus));
    }
    let facts = &*tell.window;
    let class = rules.seen(KnownWindow::Read(&facts.window.raw));
    match class_cached(class, &tell.cached) {
        Ok(class) => {
            let queued = QueuedFocus::Element {
                token: token.clone(),
                identity: tell.element.identity(),
                root: facts.root.handle,
                caret: CaretTarget::of_element(&class, token.object().window()),
            };
            Ok((queued, token.clone()))
        }
        // NVDA makes no object of it (`UIAHandler/__init__.py` 931 to 945).
        Err(Unclassed::Failed) => Err(Decision::Refused(Refusal::Unclassed)),
        // Its tell broke the listener's caching rule.
        Err(Unclassed::Uncached) => Err(Decision::Defect(Defect::Uncached)),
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
