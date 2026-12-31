//! An event's list: its order, its hooks and what each hands on, and
//! what a failure ends.

use std::any::Any;

use verbatim_model::property::PropertyId;
use verbatim_model::{State, StateSet};
use verbatim_protocol::peer::{EventKind, NoPlace, step};

use super::{element, entry, gone, passed, probe_passed, ran, rig, runs, scripted, top};
use crate::machinery::events::{Entry, EventControl, HookAnswer, Hooked, Then, run_list};
use crate::probe::{self, EntryScript};
use crate::tests::APP;
use crate::tests::effects::plan;
use crate::tests::inputs::{first, hears_element};
use crate::tests::rig::Rig;
use crate::{
    Because, Cause, Change, ChangedProperty, Cx, Decision, Defect, Ended, GaveUp, HandedOn,
    HandedTo, Hide, HookId, On, OnCancel, Outcome, PlanFault, Rewrite, Runnable, Show, Start,
    StateChange, Verdict,
};

#[expect(clippy::unused_async, reason = "a script is a list's handler")]
async fn stops(_cx: &mut Cx, _on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
    Ok(Verdict::stop(scripted()))
}

#[expect(clippy::unused_async, reason = "a script is a list's handler")]
async fn fails(_cx: &mut Cx, _on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
    Err(gone().into())
}

/// A handler whose plan names another plan's step gives up before it asks,
/// and its entry logs the plan's fault as a defect once.
#[test]
fn a_handler_naming_another_plans_step_gives_up_as_a_defect() {
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn misnames(_cx: &mut Cx, _on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
        let mut other = verbatim_protocol::peer::Plan::new();
        let read = other.add(step::Read::<crate::probe::Nothing>::of(
            verbatim_protocol::peer::fixtures::focus_subject::<verbatim_protocol::peer::NodeRef>(),
        ));
        let (mut plan, _) = plan();
        plan.add(step::Read::<crate::probe::Nothing>::of(
            verbatim_protocol::peer::Subject::earlier(plan.earlier(&read)?),
        ));
        Ok(Verdict::Pass)
    }
    let mut rig = rig(&[|cx, on, data| Box::pin(misnames(cx, on, data))]);
    rig.defects = vec![Defect::Plan(PlanFault::no_place(NoPlace::OtherPlan))];
    rig.tell_pumped(EventKind::UiaWindowOpened, 1).nothing();
    let [hooks, _] = top(1);
    let gave_up = Outcome::GaveUp(NoPlace::OtherPlan.into());
    let expected = [hooks, entry(1, "probe::scripted", gave_up)];
    assert_eq!(ran(&mut rig), expected);
    assert_eq!(rig.defects, []);
}

#[test]
fn a_direct_call_skips_the_programs_entries_and_an_executed_event_runs_them() {
    async fn both(cx: &mut Cx, on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
        cx.run_control_handlers::<Hide>(on).await?;
        cx.run_event::<Hide>(on).await?;
        Ok(Verdict::Pass)
    }
    let mut rig = rig(&[|cx, on, data| Box::pin(both(cx, on, data))]);
    rig.tell_pumped(EventKind::UiaWindowOpened, 1).nothing();
    let [hooks, _] = top(1);
    let [nested_hooks, nested_probe] = top(3);
    let expected = [
        hooks,
        runs(2, 1, "hide", Start::Control),
        probe_passed(2),
        runs(3, 1, "hide", Start::Top),
        nested_hooks,
        nested_probe,
        probe_passed(1),
    ];
    assert_eq!(ran(&mut rig), expected);
}

#[test]
fn a_stop_or_a_failure_inside_an_executed_event_ends_only_that_event_logged_once() {
    async fn runs_hide(cx: &mut Cx, on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
        cx.run_event::<Hide>(on).await?;
        Ok(Verdict::Pass)
    }
    let nested: [(EntryScript, Outcome); 2] = [
        (
            |cx, on, data| Box::pin(stops(cx, on, data)),
            Outcome::Verdict(Verdict::stop(scripted())),
        ),
        (
            |cx, on, data| Box::pin(fails(cx, on, data)),
            Outcome::GaveUp(gone()),
        ),
    ];
    for (ends, ended) in nested {
        let mut rig = rig(&[|cx, on, data| Box::pin(runs_hide(cx, on, data)), ends]);
        rig.tell_pumped(EventKind::UiaWindowOpened, 1).nothing();
        let [hooks, _] = top(1);
        let [nested_hooks, _] = top(2);
        let label = format!("{ended:?}");
        let expected = [
            hooks,
            runs(2, 1, "hide", Start::Top),
            nested_hooks,
            entry(2, "probe::scripted", ended),
            probe_passed(1),
        ];
        assert_eq!(ran(&mut rig), expected, "{label}");
    }
}

#[test]
fn a_failure_inside_a_direct_call_reaches_its_caller_and_ends_the_job() {
    async fn calls_hide(cx: &mut Cx, on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
        cx.run_control_handlers::<Hide>(on).await?;
        Ok(Verdict::Pass)
    }
    let mut rig = rig(&[
        |cx, on, data| Box::pin(calls_hide(cx, on, data)),
        |cx, on, data| Box::pin(fails(cx, on, data)),
    ]);
    rig.tell_pumped(EventKind::UiaWindowOpened, 1).nothing();
    let [hooks, _] = top(1);
    let expected = [
        hooks,
        runs(2, 1, "hide", Start::Control),
        entry(2, "probe::scripted", Outcome::GaveUp(gone())),
        entry(1, "probe::scripted", Outcome::GaveUp(gone())),
    ];
    assert_eq!(ran(&mut rig), expected);
    assert!(rig.idle());
}

#[test]
fn an_event_nested_past_the_deepest_is_refused_to_its_caller_and_ends_only_the_innermost() {
    async fn again(cx: &mut Cx, on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
        cx.run_event::<Show>(on).await?;
        Ok(Verdict::Pass)
    }
    let again: EntryScript = |cx, on, data| Box::pin(again(cx, on, data));
    let mut rig = rig(&[again; 5]);
    rig.defects.push(Defect::TooDeep);
    rig.tell_pumped(EventKind::UiaWindowOpened, 1).nothing();
    // Events 2 to 5 nest four deep; event 5's call is refused with the
    // failure, which ends event 5 only, so each outer event's probe passes.
    let mut expected = Vec::new();
    for event in 1..=5 {
        if event > 1 {
            expected.push(runs(event, event - 1, "show", Start::Top));
        }
        expected.push(passed(event, "hooks"));
    }
    expected.push(entry(
        5,
        "probe::scripted",
        Outcome::GaveUp(GaveUp::TOO_DEEP),
    ));
    expected.extend((1..=4).rev().map(probe_passed));
    assert_eq!(ran(&mut rig), expected);
    assert_eq!(rig.defects, []);
}

/// Runs `list` on the event's control as a fresh show, from the top.
pub(super) async fn runs_list<E: Runnable>(
    cx: &mut Cx,
    on: &On,
    list: &'static [Entry<E>],
) -> Result<Verdict, Ended> {
    let (behaviours, data) = E::make(cx, on).await?;
    run_list(
        cx,
        list,
        &EventControl::new(on, behaviours),
        data,
        Start::Top,
        10,
    )
    .await?;
    Ok(Verdict::Pass)
}

/// A hook that passes, one cancelled that passes, then one that drops.
const DROPPED_BY_A_HOOK: &[Entry<Show>] = &[
    Entry::hooks_from(|_, _, _| {
        let cancelled = Hooked::Cancelled {
            cause: Cause::LaterKey,
            on_cancel: OnCancel::Pass,
        };
        vec![
            (HookId::new(1), Hooked::Answered(HookAnswer::Pass)),
            (HookId::new(2), cancelled),
            (
                HookId::new(3),
                Hooked::Answered(HookAnswer::Drop("busy".to_owned())),
            ),
            (HookId::new(4), Hooked::Answered(HookAnswer::Pass)),
        ]
    }),
    crate::machinery::events::entry!(probe::scripted),
];

/// A hook cancelled by a waiting focus, which drops its event.
const DROPPED_BY_A_CANCEL: &[Entry<Show>] = &[
    Entry::hooks_from(|_, _, _| {
        let cancelled = Hooked::Cancelled {
            cause: Cause::PendingFocus,
            on_cancel: OnCancel::Drop,
        };
        vec![(HookId::new(5), cancelled)]
    }),
    crate::machinery::events::entry!(probe::scripted),
];

#[test]
fn a_hook_that_drops_ends_the_list_with_its_words_and_a_cancelled_one_answers_its_on_cancel() {
    let mut rig = rig(&[
        |cx, on, _| Box::pin(runs_list(cx, on, DROPPED_BY_A_HOOK)),
        |cx, on, _| Box::pin(runs_list(cx, on, DROPPED_BY_A_CANCEL)),
    ]);
    rig.tell_pumped(EventKind::UiaWindowOpened, 1).nothing();
    rig.tell_pumped(EventKind::UiaWindowOpened, 1).nothing();
    let dropped = Because::Hook {
        hook: HookId::new(3),
        words: "busy".to_owned(),
    };
    let cancelled = Because::HookCancelled {
        hook: HookId::new(5),
        cause: Cause::PendingFocus,
    };
    let [hooks, _] = top(1);
    let [hide_hooks, _] = top(1);
    let expected = [
        hooks,
        entry(10, "hooks", Outcome::Verdict(Verdict::Stop(dropped))),
        probe_passed(1),
        hide_hooks,
        entry(10, "hooks", Outcome::Verdict(Verdict::Stop(cancelled))),
        probe_passed(1),
    ];
    assert_eq!(ran(&mut rig), expected);
}

/// A hook that presents the control as checked, then the probe's entry,
/// which says the states the change gained.
const REWRITTEN: &[Entry<StateChange>] = &[
    Entry::hooks_from(|_, _, _| {
        let checked = Change::To(StateSet::from_iter([State::Checked]));
        let rewrite = Rewrite::new(Change::Keep, Change::Keep, checked, Change::Keep);
        vec![(
            HookId::new(6),
            Hooked::Answered(HookAnswer::Rewrite(rewrite)),
        )]
    }),
    crate::machinery::events::entry!(probe::scripted),
];

#[test]
fn a_rewrite_makes_the_diff_again() {
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_gained(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let change = data.downcast_ref::<StateChange>().expect("a state change");
        cx.say(format!(
            "gained {:?} lost {:?}",
            change.gained(),
            change.lost()
        ));
        Ok(Verdict::Pass)
    }
    let mut rig = rig(&[
        |cx, on, _| Box::pin(runs_list(cx, on, REWRITTEN)),
        |cx, on, data| Box::pin(says_gained(cx, on, data)),
    ]);
    assert_eq!(
        rig.tell_pumped(EventKind::UiaWindowOpened, 1),
        ["ask Listener Read PathFrom"]
    );
    // The control reports no states; the hook presents it as checked, and a
    // control never reported gains every state it is presented with.
    let checked = StateSet::from_iter([State::Checked]);
    let said = format!("say gained {checked:?} lost {:?}", StateSet::new());
    assert_eq!(hears_element(&mut rig, 1, 1), [said]);
    let [hooks, _] = top(1);
    let expected = [
        hooks,
        passed(10, "hooks"),
        probe_passed(10),
        probe_passed(1),
    ];
    assert_eq!(ran(&mut rig), expected);
}

/// A hook that hands on nothing then passes, and one that hands on a state
/// change of its event's control, run as a direct call, then drops.
const HANDS_ON: &[Entry<Show>] = &[
    Entry::hooks_from(|_, _, _| {
        let nothing = HookAnswer::HandOn {
            events: Vec::new(),
            start: Start::Top,
            then: Then::Pass,
        };
        let handed = HandedOn::new(ChangedProperty::States, HandedTo::This);
        let answer = HookAnswer::HandOn {
            events: vec![handed],
            start: Start::Control,
            then: Then::Drop("handed".to_owned()),
        };
        vec![
            (HookId::new(8), Hooked::Answered(nothing)),
            (HookId::new(9), Hooked::Answered(answer)),
        ]
    }),
    crate::machinery::events::entry!(probe::scripted),
];

#[test]
fn a_hook_that_hands_on_runs_each_event_as_its_call_then_answers_its_then() {
    let mut rig = rig(&[
        |cx, on, _| Box::pin(runs_list(cx, on, HANDS_ON)),
        |_, _, _| Box::pin(async { Ok(Verdict::Pass) }),
    ]);
    assert_eq!(
        rig.tell_pumped(EventKind::UiaWindowOpened, 1),
        ["ask Listener Read PathFrom"]
    );
    hears_element(&mut rig, 1, 1).nothing();
    let dropped = Because::Hook {
        hook: HookId::new(9),
        words: "handed".to_owned(),
    };
    let [hooks, _] = top(1);
    // The handed-on state change runs only the control's entries, skipping hooks,
    // inside the hook's event.
    let expected = [
        hooks,
        Decision::Runs {
            event: 2,
            inside: Some(10),
            kind: "stateChange",
            on: element(),
            start: Start::Control,
        },
        passed(2, "default::state_change"),
        probe_passed(2),
        entry(10, "hooks", Outcome::Verdict(Verdict::Stop(dropped))),
        probe_passed(1),
    ];
    assert_eq!(ran(&mut rig), expected);
}

/// A hook that hands on a name, a value and a description change of its
/// event's control, each run as a direct call.
const HANDS_ON_EACH: &[Entry<Show>] = &[
    Entry::hooks_from(|_, _, _| {
        let handed = [
            ChangedProperty::Name,
            ChangedProperty::Value,
            ChangedProperty::Description,
        ];
        let answer = HookAnswer::HandOn {
            events: handed
                .into_iter()
                .map(|kind| HandedOn::new(kind, HandedTo::This))
                .collect(),
            start: Start::Control,
            then: Then::Pass,
        };
        vec![(HookId::new(9), Hooked::Answered(answer))]
    }),
    crate::machinery::events::entry!(probe::scripted),
];

/// Each kind a hook hands on runs its own list's control entries, reading
/// the control once for its values.
#[test]
fn a_hook_hands_on_a_name_a_value_and_a_description_change() {
    let mut rig = rig(&[|cx, on, _| Box::pin(runs_list(cx, on, HANDS_ON_EACH))]);
    let read = "ask Listener Read PathFrom";
    assert_eq!(rig.tell_pumped(EventKind::UiaWindowOpened, 1), [read]);
    for turn in 0..2 {
        assert_eq!(hears_element(&mut rig, 1, 1), [read], "turn {turn}");
    }
    hears_element(&mut rig, 1, 1).nothing();
    let [hooks, _] = top(1);
    let mut expected = vec![hooks];
    for (event, kind, default) in [
        (2, "nameChange", "default::name_change"),
        (3, "valueChange", "default::value_change"),
        (4, "descriptionChange", "default::description_change"),
    ] {
        expected.push(Decision::Runs {
            event,
            inside: Some(10),
            kind,
            on: element(),
            start: Start::Control,
        });
        expected.extend([passed(event, default), probe_passed(event)]);
    }
    expected.extend([passed(10, "hooks"), probe_passed(10), probe_passed(1)]);
    assert_eq!(ran(&mut rig), expected);
}

/// A hook that hands the event's state change on to the focus.
const HANDS_TO_FOCUS: &[Entry<Show>] = &[
    Entry::hooks_from(|_, _, _| {
        let answer = HookAnswer::HandOn {
            events: vec![HandedOn::new(ChangedProperty::States, HandedTo::Focus)],
            start: Start::Control,
            then: Then::Pass,
        };
        vec![(HookId::new(9), Hooked::Answered(answer))]
    }),
    crate::machinery::events::entry!(probe::scripted),
];

/// What a hook hands to the focus runs on the committed focus, not on the
/// event's control, and before any focus on nothing.
#[test]
fn a_hook_hands_a_change_to_the_focus_and_to_nothing_without_one() {
    for focused in [false, true] {
        let mut rig = Rig::listening_with(&[APP]);
        if focused {
            first(&mut rig);
        }
        probe::script([(|cx, on, _| Box::pin(runs_list(cx, on, HANDS_TO_FOCUS))) as EntryScript]);
        ran(&mut rig);
        let mut did = rig.tell_pumped(EventKind::UiaWindowOpened, 2);
        if focused {
            assert_eq!(did, ["ask 40 Read"]);
            did = super::values::reads(&mut rig, PropertyId::States, Ok(None));
        }
        did.nothing();
        let handed = ran(&mut rig).into_iter().find_map(|did| match did {
            Decision::Runs { on, .. } => Some(on),
            _ => None,
        });
        let focus = focused.then(|| std::mem::discriminant(&super::raised::entry(&mut rig, 0)));
        assert_eq!(handed, focus);
    }
}
