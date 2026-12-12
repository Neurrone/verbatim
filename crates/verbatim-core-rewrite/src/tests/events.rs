//! The lists of an event and the three calls that run one inside another
//! (`books/dev/src/reference/crates/verbatim-core-rewrite.md`, "Handling an
//! event"). A test has the probe's entry, last in each list, run its script.

use std::any::Any;

use verbatim_model::property::{Number, PropertyId, PropertyValue};
use verbatim_model::{State, StateSet};
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::batch::WalkEnd;
use verbatim_protocol::peer::{AppFailure, OutpostTell, PropertyRead, PropertyReads, UiaTell};
use verbatim_protocol::peer::{NoPlace, RequestNumber, Unanswered, fixtures, step};

use super::Did;
use super::hears;
use super::plan;
use super::{APP, Rig};
use crate::machinery::events::{Control, Entry, HookAnswer, Hooked, Then, run_list};
use crate::probe::{self, EntryScript, Why};
use crate::{
    Because, Cause, Change, Cx, Decision, Defect, Ended, GaveUp, HandedKind, HandedOn, HandedTo,
    Hide, HookId, On, OnCancel, Outcome, PlanFault, Rewrite, RuleId, Runnable, Show, Start,
    StateChange, ValueChange, Verdict,
};

/// A rig with the listener up, and the scripts the probe's entries run.
fn rig(scripts: &[EntryScript]) -> Rig {
    let rig = Rig::listening_with(&[]);
    probe::script(scripts.iter().copied());
    rig
}

/// What the lists ran since this was last asked.
fn ran(rig: &mut Rig) -> Vec<Decision> {
    std::mem::take(&mut rig.ran)
}

fn entry(event: u32, entry: &'static str, outcome: Outcome) -> Decision {
    Decision::Entry {
        event,
        entry,
        outcome,
    }
}

fn passed(event: u32, name: &'static str) -> Decision {
    entry(event, name, Outcome::Verdict(Verdict::Pass))
}

/// The probe's entry of event `event` passed.
fn probe_passed(event: u32) -> Decision {
    passed(event, "probe::scripted")
}

/// A told event's list from the top, with no rule or hook loaded.
fn top(event: u32) -> [Decision; 3] {
    [
        passed(event, "rules"),
        passed(event, "hooks"),
        probe_passed(event),
    ]
}

/// The log's kind of control of an event about an event's object.
pub(super) fn element() -> std::mem::Discriminant<On> {
    std::mem::discriminant(&On::Element(crate::EventObject::Followed(None)))
}

fn runs(event: u32, inside: u32, kind: &'static str, start: Start) -> Decision {
    Decision::Runs {
        event,
        inside: Some(inside),
        kind,
        on: element(),
        start,
    }
}

fn scripted() -> Because {
    Because::Probe(Why::Scripted)
}

fn gone() -> GaveUp {
    Unanswered::NotThere.into()
}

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
    let [rules, hooks, _] = top(1);
    let gave_up = Outcome::GaveUp(NoPlace::OtherPlan.into());
    let expected = [rules, hooks, entry(1, "probe::scripted", gave_up)];
    assert_eq!(ran(&mut rig), expected);
    assert_eq!(rig.defects, []);
}

#[test]
fn a_told_event_runs_its_list_from_the_top() {
    let mut rig = rig(&[]);
    rig.tell_pumped(EventKind::UiaWindowOpened, 1).nothing();
    assert_eq!(ran(&mut rig), top(1));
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
    let [rules, hooks, _] = top(1);
    let [nested_rules, nested_hooks, nested_probe] = top(3);
    let expected = [
        rules,
        hooks,
        runs(2, 1, "hide", Start::Control),
        probe_passed(2),
        runs(3, 1, "hide", Start::Top),
        nested_rules,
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
        let [rules, hooks, _] = top(1);
        let [nested_rules, nested_hooks, _] = top(2);
        let label = format!("{ended:?}");
        let expected = [
            rules,
            hooks,
            runs(2, 1, "hide", Start::Top),
            nested_rules,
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
    let [rules, hooks, _] = top(1);
    let expected = [
        rules,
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
        expected.extend([passed(event, "rules"), passed(event, "hooks")]);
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
async fn runs_list<E: Runnable>(
    cx: &mut Cx,
    on: &On,
    list: &'static [Entry<E>],
) -> Result<Verdict, Ended> {
    let (behaviours, data) = E::make(cx, on).await?;
    run_list(
        cx,
        list,
        &Control::new(on, behaviours),
        data,
        Start::Top,
        10,
    )
    .await?;
    Ok(Verdict::Pass)
}

/// The rule numbered 7 drops every show.
const DROPPED_BY_A_RULE: &[Entry<Show>] = &[
    Entry::rules_from(|_, _, _| Some(RuleId::new(7))),
    Entry::HOOKS,
    crate::machinery::events::entry!(probe::scripted),
];

#[test]
fn a_rule_that_matches_ends_the_list() {
    let mut rig = rig(&[|cx, on, _| Box::pin(runs_list(cx, on, DROPPED_BY_A_RULE))]);
    rig.tell_pumped(EventKind::UiaWindowOpened, 1).nothing();
    let [rules, hooks, _] = top(1);
    let stopped = Verdict::Stop(Because::Rule(RuleId::new(7)));
    let expected = [
        rules,
        hooks,
        entry(10, "rules", Outcome::Verdict(stopped)),
        probe_passed(1),
    ];
    assert_eq!(ran(&mut rig), expected);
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
    let [rules, hooks, _] = top(1);
    let [hide_rules, hide_hooks, _] = top(1);
    let expected = [
        rules,
        hooks,
        entry(10, "hooks", Outcome::Verdict(Verdict::Stop(dropped))),
        probe_passed(1),
        hide_rules,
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
        ["ask Listener Read Ancestors"]
    );
    // The control reports no states; the hook presents it as checked, and a
    // control never reported gains every state it is presented with.
    let checked = StateSet::from_iter([State::Checked]);
    let said = format!("say gained {checked:?} lost {:?}", StateSet::new());
    assert_eq!(hears(&mut rig, 1, 1, &[], WalkEnd::Top), [said]);
    let [rules, hooks, _] = top(1);
    let expected = [
        rules,
        hooks,
        passed(10, "hooks"),
        probe_passed(10),
        probe_passed(1),
    ];
    assert_eq!(ran(&mut rig), expected);
}

/// The application tells, on the focus's watch `watch`, a change of states
/// to `states`.
#[track_caller]
pub(super) fn states_now(rig: &mut Rig, watch: RequestNumber, states: &[State]) -> Did {
    let states = PropertyValue::States(states.iter().copied().collect());
    let changed = fixtures::changed(PropertyId::States, Ok(Some(states)));
    let tell = UiaTell {
        cached: PropertyReads::default(),
        ..fixtures::uia(changed, 7)
    };
    rig.followed_pumped(super::APP, watch, OutpostTell::Uia(tell))
}

#[expect(clippy::unused_async, reason = "a script is a list's handler")]
async fn says_diff(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
    let change = data.downcast_ref::<StateChange>().expect("a state change");
    cx.say(format!(
        "gained {:?} lost {:?}",
        change.gained(),
        change.lost()
    ));
    Ok(Verdict::Pass)
}

#[test]
fn a_change_of_the_focus_is_diffed_against_what_was_said_of_it_before_the_default_runs() {
    let mut rig = Rig::listening_with(&[APP]);
    super::first(&mut rig);
    let watch = rig.last(super::APP);
    let says: EntryScript = |cx, on, data| Box::pin(says_diff(cx, on, data));
    probe::script([says; 3]);
    let none = StateSet::new();
    let checked = StateSet::from_iter([State::Checked]);
    // The commit said the focus with no states. Each probe runs after the
    // default, which said the states, yet sees the diff made before it.
    let said = [
        "say Checked".to_owned(),
        format!("say gained {checked:?} lost {none:?}"),
        format!("say gained {none:?} lost {none:?}"),
        format!("say gained {none:?} lost {checked:?}"),
    ];
    let mut did = states_now(&mut rig, watch, &[State::Checked]);
    did.push(states_now(&mut rig, watch, &[State::Checked]));
    did.push(states_now(&mut rig, watch, &[]));
    assert_eq!(did, said);
}

/// The application tells, on the focus's watch `watch`, that `property`
/// became `value`, of a control that the tell says has a Value pattern or
/// not, by `has_value`.
#[track_caller]
fn told_now(
    rig: &mut Rig,
    watch: RequestNumber,
    has_value: Option<bool>,
    (property, value): (PropertyId, PropertyValue),
) -> Did {
    let tell = UiaTell {
        cached: PropertyReads(vec![PropertyRead {
            id: PropertyId::HasValuePattern,
            value: Ok(has_value.map(PropertyValue::Flag)),
        }]),
        ..fixtures::uia(fixtures::changed(property, Ok(Some(value))), 7)
    };
    rig.followed_pumped(super::APP, watch, OutpostTell::Uia(tell))
}

/// The application tells, on the focus's watch `watch`, that `property`
/// became `value`, of a control with no Value pattern.
#[track_caller]
pub(super) fn property_now(
    rig: &mut Rig,
    watch: RequestNumber,
    property: PropertyId,
    value: PropertyValue,
) -> Did {
    told_now(rig, watch, Some(false), (property, value))
}

#[expect(clippy::unused_async, reason = "a script is a list's handler")]
async fn says_value(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
    let change = data.downcast_ref::<ValueChange>().expect("a value change");
    cx.say(format!("value {:?}", change.now()));
    Ok(Verdict::Pass)
}

#[test]
fn a_range_value_told_is_the_value_now_rounded_half_to_even() {
    let mut rig = Rig::listening_with(&[APP]);
    super::first(&mut rig);
    let watch = rig.last(super::APP);
    let says: EntryScript = |cx, on, data| Box::pin(says_value(cx, on, data));
    probe::script([says; 3]);
    // NVDA's UIA `_get_value` writes `f"{round(x)}"`: Python rounds half to
    // even, and writes a negative zero as "0".
    // The default says each new value first.
    for (range, value) in [(42.6, "43"), (2.5, "2"), (-0.4, "0")] {
        let told = property_now(
            &mut rig,
            watch,
            PropertyId::RangeValue,
            PropertyValue::Number(Number(range)),
        );
        let said = [format!("say {value}"), format!("say value Some({value:?})")];
        assert_eq!(told, said);
    }
}

/// NVDA's UIA `_get_value` gives the Value pattern's value whenever the
/// control has one, and a range value only when it does not
/// (`NVDAObjects/UIA/__init__.py` 2370 to 2375); its `valueChange` for either
/// property reads that value (`UIAHandler/__init__.py` 227 to 239). So a
/// slider whose Value says "medium" stays "medium" when its range moves, and
/// so does a control not told to lack the pattern.
#[test]
fn a_range_value_told_of_a_control_with_a_value_keeps_its_value() {
    let mut rig = Rig::listening_with(&[APP]);
    super::first(&mut rig);
    let watch = rig.last(super::APP);
    let says: EntryScript = |cx, on, data| Box::pin(says_value(cx, on, data));
    probe::script([says; 3]);
    let medium = PropertyValue::Text("medium".to_owned());
    let mut did = told_now(&mut rig, watch, Some(true), (PropertyId::Value, medium));
    let range = || (PropertyId::RangeValue, PropertyValue::Number(Number(51.0)));
    did.push(told_now(&mut rig, watch, Some(true), range()));
    did.push(told_now(&mut rig, watch, None, range()));
    // The default says the value once, as it changed only then.
    let probed = r#"say value Some("medium")"#;
    assert_eq!(did, ["say medium", probed, probed, probed]);
}

/// A change whose new value the listener could not read is said as a value
/// of none, as an empty one is: Core empties the failure, which the
/// listener logged as it took it.
#[test]
fn a_value_told_as_failed_is_said_as_none() {
    let mut rig = Rig::listening_with(&[APP]);
    super::first(&mut rig);
    let watch = rig.last(super::APP);
    let says: EntryScript = |cx, on, data| Box::pin(says_value(cx, on, data));
    probe::script([says; 4]);
    let mut told = |value| {
        let tell = fixtures::followed(fixtures::changed(PropertyId::Value, value), 7);
        rig.followed_pumped(super::APP, watch, tell)
    };
    let on = || Ok(Some(PropertyValue::Text("on".to_owned())));
    let mut did = told(on());
    did.push(told(Ok(None)));
    did.push(told(on()));
    did.push(told(Err(AppFailure::TimedOut)));
    // The default says "on" each time it comes back, and nothing for none.
    let said = ["say on", r#"say value Some("on")"#, "say value None"];
    assert_eq!(did, [said, said].concat());
    assert_eq!(rig.decided(), [""; 0]);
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
        let handed = HandedOn::new(HandedKind::StateChange, HandedTo::This);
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
        ["ask Listener Read Ancestors"]
    );
    hears(&mut rig, 1, 1, &[], WalkEnd::Top).nothing();
    let dropped = Because::Hook {
        hook: HookId::new(9),
        words: "handed".to_owned(),
    };
    let [rules, hooks, _] = top(1);
    // The handed-on state change runs only the control's entries, skipping
    // rules and hooks, inside the hook's event.
    let expected = [
        rules,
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

/// A hung window and a terminal's change an outpost tells on the focus's
/// watch are items of that watch, and a hung window the listener tells is
/// an event of no element; each runs its list and says nothing, as neither
/// kind becomes anything yet (the terminal's intake is a `TODO(port)`).
#[test]
fn hung_windows_and_terminal_changes_run_their_lists_saying_nothing() {
    use crate::machinery::event::Said;
    use verbatim_protocol::peer::{HungTell, ListenerTell, ProcessKey, TerminalTell, Time};
    let mut rig = Rig::listening_with(&[APP]);
    super::first(&mut rig);
    let watch = rig.last(super::APP);
    let hung = || HungTell {
        window: fixtures::window_of_class(1, "Window"),
        process: ProcessKey::Run(fixtures::RUN),
        at: Time(0),
    };
    let terminal = TerminalTell {
        node: fixtures::sent(9, 1),
        cached: PropertyReads::default(),
        window: Ok(None),
        process: ProcessKey::Run(fixtures::RUN),
        at: Time(0),
    };
    let mut did = rig.followed_pumped(super::APP, watch, OutpostTell::Hung(hung()));
    did.push(rig.followed_pumped(super::APP, watch, OutpostTell::Terminal(terminal)));
    did.push(rig.heard_pumped(ListenerTell::Hung(hung())));
    did.nothing();
    assert_eq!(rig.decided(), [""; 0]);
    let probe = &rig.reducer.core().features.probe;
    let watched: Vec<&Said> = probe
        .watched()
        .iter()
        .map(crate::probe::Watched::said)
        .collect();
    assert!(
        matches!(watched[..], [Said::Hung, Said::Terminal]),
        "{watched:?}"
    );
    assert_eq!(
        probe.told(),
        [crate::probe::Happened::new(EventKind::HungWindow, None)]
    );
}

/// Each kind that carries nothing, run as an executed event on the told
/// event's control, runs its own list under NVDA's name for it, with no
/// read.
#[test]
fn each_kind_that_carries_nothing_runs_its_own_list_by_its_name() {
    use crate::{
        Alert, Caret, ElementSelected, Selection, SelectionAdd, SelectionRemove, SelectionWithin,
        TextChange, WindowOpened,
    };
    async fn runs_each(cx: &mut Cx, on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
        cx.run_event::<Alert>(on).await?;
        cx.run_event::<Selection>(on).await?;
        cx.run_event::<SelectionAdd>(on).await?;
        cx.run_event::<SelectionRemove>(on).await?;
        cx.run_event::<SelectionWithin>(on).await?;
        cx.run_event::<Caret>(on).await?;
        cx.run_event::<TextChange>(on).await?;
        cx.run_event::<ElementSelected>(on).await?;
        cx.run_event::<WindowOpened>(on).await?;
        Ok(Verdict::Pass)
    }
    let mut rig = rig(&[|cx, on, data| Box::pin(runs_each(cx, on, data))]);
    rig.tell_pumped(EventKind::UiaWindowOpened, 1).nothing();
    let [rules, hooks, _] = top(1);
    let mut expected = vec![rules, hooks];
    let kinds = [
        "alert",
        "selection",
        "selectionAdd",
        "selectionRemove",
        "selectionWithIn",
        "caret",
        "textChange",
        "UIA_elementSelected",
        "UIA_window_windowOpen",
    ];
    for (event, kind) in (2..).zip(kinds) {
        expected.push(runs(event, 1, kind, Start::Top));
        // The caret's list has no hooks (`features/events.rs`).
        expected.push(passed(event, "rules"));
        if kind != "caret" {
            expected.push(passed(event, "hooks"));
        }
        expected.push(probe_passed(event));
    }
    expected.push(probe_passed(1));
    assert_eq!(ran(&mut rig), expected);
}

/// A UI Automation notification told of an element runs the notification's
/// list with its text, kind, processing and activity as told.
#[test]
fn a_told_notification_carries_what_it_said() {
    use crate::Notification;
    use verbatim_model::{NotificationKind, NotificationProcessing};
    use verbatim_protocol::peer::{ListenerTell, UiaEvent};
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_it(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let told = data.downcast_ref::<Notification>().expect("a notification");
        cx.say(format!(
            "{} {:?} {:?} {}",
            told.text(),
            told.kind(),
            told.processing(),
            told.activity()
        ));
        Ok(Verdict::Pass)
    }
    let mut rig = rig(&[|cx, on, data| Box::pin(says_it(cx, on, data))]);
    let event = UiaEvent::Notification {
        text: "Saved".to_owned(),
        kind: NotificationKind::ActionCompleted,
        processing: NotificationProcessing::ImportantMostRecent,
        activity: "save".to_owned(),
    };
    let tell = ListenerTell::Uia {
        tell: fixtures::uia(event, 1),
        checked: fixtures::checked(),
    };
    assert_eq!(
        rig.heard_pumped(tell),
        ["say Saved ActionCompleted ImportantMostRecent save"]
    );
    assert_eq!(ran(&mut rig), top(1));
}

/// A name and a description told of the focus are its new values, each
/// said by the default first, and heard as new once and as said after.
#[test]
fn a_name_and_a_description_told_of_the_focus_are_new_then_heard() {
    use crate::{DescriptionChange, NameChange};
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_name(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let change = data.downcast_ref::<NameChange>().expect("a name change");
        let now = change
            .now()
            .and_then(crate::features::announcement::Name::text);
        cx.say(format!("name {now:?} {:?}", change.heard()));
        Ok(Verdict::Pass)
    }
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_description(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let change = data
            .downcast_ref::<DescriptionChange>()
            .expect("a description change");
        cx.say(format!(
            "description {:?} {:?}",
            change.now(),
            change.heard()
        ));
        Ok(Verdict::Pass)
    }
    let mut rig = Rig::listening_with(&[APP]);
    super::first(&mut rig);
    let watch = rig.last(super::APP);
    let name: EntryScript = |cx, on, data| Box::pin(says_name(cx, on, data));
    let description: EntryScript = |cx, on, data| Box::pin(says_description(cx, on, data));
    probe::script([name, name, description, description]);
    let text = |text: &str| PropertyValue::Text(text.to_owned());
    let mut did = property_now(&mut rig, watch, PropertyId::Name, text("renamed"));
    did.push(property_now(
        &mut rig,
        watch,
        PropertyId::Name,
        text("renamed"),
    ));
    did.push(property_now(
        &mut rig,
        watch,
        PropertyId::Description,
        text("tip"),
    ));
    did.push(property_now(
        &mut rig,
        watch,
        PropertyId::Description,
        text("tip"),
    ));
    assert_eq!(
        did,
        [
            "say renamed",
            r#"say name Some("renamed") New"#,
            r#"say name Some("renamed") Already"#,
            "say tip",
            r#"say description Some("tip") New"#,
            r#"say description Some("tip") Already"#,
        ]
    );
}

/// Each kind with values, run as an executed event on a control outside
/// the focus line, reads the control once and presents what it read, never
/// said before; the default says nothing of a control that is not the
/// focus.
#[test]
fn each_kind_with_values_reads_the_control_it_runs_on() {
    use crate::{DescriptionChange, Entered, NameChange};
    async fn runs_each(cx: &mut Cx, on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
        cx.run_event::<NameChange>(on).await?;
        cx.run_event::<ValueChange>(on).await?;
        cx.run_event::<DescriptionChange>(on).await?;
        cx.run_event::<StateChange>(on).await?;
        cx.run_event::<Entered>(on).await?;
        Ok(Verdict::Pass)
    }
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_name(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let change = data.downcast_ref::<NameChange>().expect("a name change");
        let now = change
            .now()
            .and_then(crate::features::announcement::Name::text);
        cx.say(format!("name {now:?} {:?}", change.heard()));
        Ok(Verdict::Pass)
    }
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_value(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let change = data.downcast_ref::<ValueChange>().expect("a value change");
        let states = change.states();
        cx.say(format!(
            "value {:?} {:?} {states:?}",
            change.now(),
            change.heard()
        ));
        Ok(Verdict::Pass)
    }
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_description(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let change = data
            .downcast_ref::<crate::DescriptionChange>()
            .expect("a description change");
        cx.say(format!(
            "description {:?} {:?}",
            change.now(),
            change.heard()
        ));
        Ok(Verdict::Pass)
    }
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_states(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let change = data.downcast_ref::<StateChange>().expect("a state change");
        let presented = change.presented().states();
        cx.say(format!("states {:?} {presented:?}", change.now()));
        Ok(Verdict::Pass)
    }
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_entered(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let entered = data.downcast_ref::<crate::Entered>().expect("an entered");
        let name = entered
            .presented()
            .name()
            .and_then(crate::features::announcement::Name::text);
        cx.say(format!("entered {name:?}"));
        Ok(Verdict::Pass)
    }
    let mut rig = rig(&[
        |cx, on, data| Box::pin(runs_each(cx, on, data)),
        |cx, on, data| Box::pin(says_name(cx, on, data)),
        |cx, on, data| Box::pin(says_value(cx, on, data)),
        |cx, on, data| Box::pin(says_description(cx, on, data)),
        |cx, on, data| Box::pin(says_states(cx, on, data)),
        |cx, on, data| Box::pin(says_entered(cx, on, data)),
    ]);
    let read = "ask Listener Read Ancestors";
    assert_eq!(rig.tell_pumped(EventKind::UiaWindowOpened, 1), [read]);
    let none = StateSet::new();
    let said = [
        r#"say name Some("c1") New"#.to_owned(),
        format!("say value None New {none:?}"),
        "say description None New".to_owned(),
        format!("say states {none:?} {none:?}"),
        r#"say entered Some("c1")"#.to_owned(),
    ];
    let last = said.len() - 1;
    for (turn, says) in said.iter().enumerate() {
        let did = hears(&mut rig, 1, 1, &[], WalkEnd::Top);
        if turn < last {
            assert_eq!(did, [says.as_str(), read], "turn {turn}");
        } else {
            assert_eq!(did, [says.as_str()], "turn {turn}");
        }
    }
    assert!(rig.idle());
}

/// A hook that presents its control's name as "renamed", its value as
/// "50" and its description as "tip".
const fn renames<E: crate::Carried>() -> Entry<E> {
    Entry::hooks_from(|_, _, _| {
        let rewrite = Rewrite::new(
            Change::To(Some("renamed".to_owned())),
            Change::To(Some("50".to_owned())),
            Change::Keep,
            Change::To(Some("tip".to_owned())),
        );
        vec![(
            HookId::new(4),
            Hooked::Answered(HookAnswer::Rewrite(rewrite)),
        )]
    })
}

const RENAMED: &[Entry<crate::NameChange>] =
    &[renames(), crate::machinery::events::entry!(probe::scripted)];
const REVALUED: &[Entry<ValueChange>] =
    &[renames(), crate::machinery::events::entry!(probe::scripted)];
const REDESCRIBED: &[Entry<crate::DescriptionChange>] =
    &[renames(), crate::machinery::events::entry!(probe::scripted)];
const REENTERED: &[Entry<crate::Entered>] =
    &[renames(), crate::machinery::events::entry!(probe::scripted)];

/// A hook's rewrite of a name, a value or a description makes that
/// change's diff again: each is presented as rewritten and, never said of
/// a control outside the focus line, heard as new; an entered control is
/// presented as rewritten.
#[test]
fn a_rewrite_of_a_name_value_or_description_makes_its_diff_again() {
    use crate::{DescriptionChange, Entered, NameChange};
    async fn runs_each(cx: &mut Cx, on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
        assert_eq!(runs_list(cx, on, RENAMED).await?, Verdict::Pass);
        assert_eq!(runs_list(cx, on, REVALUED).await?, Verdict::Pass);
        assert_eq!(runs_list(cx, on, REDESCRIBED).await?, Verdict::Pass);
        runs_list(cx, on, REENTERED).await
    }
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_name(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let change = data.downcast_ref::<NameChange>().expect("a name change");
        let now = change
            .now()
            .and_then(crate::features::announcement::Name::text);
        cx.say(format!("name {now:?} {:?}", change.heard()));
        Ok(Verdict::Pass)
    }
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_value(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let change = data.downcast_ref::<ValueChange>().expect("a value change");
        cx.say(format!("value {:?} {:?}", change.now(), change.heard()));
        Ok(Verdict::Pass)
    }
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_description(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let change = data
            .downcast_ref::<DescriptionChange>()
            .expect("a description change");
        cx.say(format!(
            "description {:?} {:?}",
            change.now(),
            change.heard()
        ));
        Ok(Verdict::Pass)
    }
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_entered(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let entered = data.downcast_ref::<Entered>().expect("an entered");
        let presented = entered.presented();
        let name = presented
            .name()
            .and_then(crate::features::announcement::Name::text);
        cx.say(format!("entered {name:?} {:?}", presented.value()));
        Ok(Verdict::Pass)
    }
    let mut rig = rig(&[
        |cx, on, data| Box::pin(runs_each(cx, on, data)),
        |cx, on, data| Box::pin(says_name(cx, on, data)),
        |cx, on, data| Box::pin(says_value(cx, on, data)),
        |cx, on, data| Box::pin(says_description(cx, on, data)),
        |cx, on, data| Box::pin(says_entered(cx, on, data)),
    ]);
    let read = "ask Listener Read Ancestors";
    assert_eq!(rig.tell_pumped(EventKind::UiaWindowOpened, 1), [read]);
    let said = [
        r#"say name Some("renamed") New"#,
        r#"say value Some("50") New"#,
        r#"say description Some("tip") New"#,
        r#"say entered Some("renamed") Some("50")"#,
    ];
    let last = said.len() - 1;
    for (turn, says) in said.into_iter().enumerate() {
        let did = hears(&mut rig, 1, 1, &[], WalkEnd::Top);
        if turn < last {
            assert_eq!(did, [says, read], "turn {turn}");
        } else {
            assert_eq!(did, [says], "turn {turn}");
        }
    }
    assert!(rig.idle());
}

/// A hook that hands on a name, a value and a description change of its
/// event's control, each run as a direct call.
const HANDS_ON_EACH: &[Entry<Show>] = &[
    Entry::hooks_from(|_, _, _| {
        let handed = [
            HandedKind::NameChange,
            HandedKind::ValueChange,
            HandedKind::DescriptionChange,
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
    let read = "ask Listener Read Ancestors";
    assert_eq!(rig.tell_pumped(EventKind::UiaWindowOpened, 1), [read]);
    for turn in 0..2 {
        assert_eq!(
            hears(&mut rig, 1, 1, &[], WalkEnd::Top),
            [read],
            "turn {turn}"
        );
    }
    hears(&mut rig, 1, 1, &[], WalkEnd::Top).nothing();
    let [rules, hooks, _] = top(1);
    let mut expected = vec![rules, hooks];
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
