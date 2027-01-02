//! A UI Automation focus judged as it arrives.
//! Only the join calls it, so no answer of it outlives the step that
//! writes the focus.

use verbatim_model::Backend;
use verbatim_protocol::peer::Checked;
use verbatim_rule_matcher::KnownWindow;

use super::{CaretTarget, LastQueuedFocus, QueuedFocus};
use crate::machinery::commands_and_events::acceptance::Background;
use crate::machinery::commands_and_events::event;
use crate::machinery::commands_and_events::event_data::class_told;
use crate::machinery::commands_and_events::event_judging;
use crate::machinery::commands_and_events::event_names::Named;
use crate::machinery::commands_and_events::uia_events::UiaFocus;
use crate::machinery::focus::FocusView;
use crate::machinery::reducer::{Decision, Refusal};
use crate::machinery::settings_apps_and_rules::rules::{Generation, ProgramRules};

/// What `told`, a listener's UI Automation focus with what it found at its delivery, queues, judged against the last queued
/// focus `last` and the committed focus `focus` in NVDA's order
/// (`UIAHandler/__init__.py` 874 to 958), after the
/// rules of `by`, those its listener judged it by, which judge its window too and
/// may let it repeat (`shouldAllowDuplicateUIAFocusEvent`);
/// `Err` is why nothing is queued. What a rule did to let it in joins `did`, whatever
/// comes of it.
pub(super) fn judge(
    (last, focus): (&LastQueuedFocus, FocusView<'_>),
    told: (&UiaFocus, &Checked),
    by: &Generation,
    background: Background,
    did: &mut Vec<Decision>,
) -> Result<QueuedFocus, Decision> {
    let (told_focus, checked) = told;
    let rules = by.on(told_focus.program());
    let passed = event_judging::rules(Some(told_focus.for_rules(by)), did)?;
    if !native(told, rules) {
        return Err(Decision::Refused(Refusal::NotNative));
    }
    if last.uia_repeat(told, focus) {
        did.push(passed.repeats().ok_or(Decision::Refused(Refusal::Repeat))?);
    }
    let facts = told_focus.window();
    passed.accept(Some(Named::GainFocus), Some(facts), background, did)?;
    if event::unfocused(checked.keyboard_focus.as_ref()) {
        return Err(Decision::Refused(Refusal::NoKeyboardFocus));
    }
    let class = rules.seen(KnownWindow::Read(&facts.window.raw));
    // NVDA makes no object of it (`UIAHandler/__init__.py` 931 to 945).
    let Ok(class) = class_told(class, told_focus.facts()) else {
        return Err(Decision::Refused(Refusal::Unclassed));
    };
    let token = told_focus.element().token();
    Ok(QueuedFocus::Element {
        token: token.clone(),
        identity: told_focus.element().identity().clone(),
        root: facts.root.handle,
        caret: CaretTarget::of_element(&class, token.object().window()),
    })
}

/// Whether the element of a UI Automation focus `focus` is native,
/// judged as it arrives from what came with it alone, as NVDA judges it on its UI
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
fn native((focus, checked): (&UiaFocus, &Checked), rules: ProgramRules<'_>) -> bool {
    let facts = focus.window();
    let api = rules.backend(facts).or_else(|| {
        let probe = checked.probe?;
        let probe = Some(probe).filter(|probe| probe.window == facts.window.handle)?;
        Some(probe.answer.backend())
    });
    api == Some(Backend::Uia)
}
