//! The watch pump of the narrow ordering rule, and the executed focus
//! (`docs/design/rewrite/design.md`, "The narrow ordering rule" and "The
//! executed focus"). A test has the probe's entry, last in each list, run its
//! script.

use crate::commands::Pressed;
use std::any::Any;

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{Ancestry, Done, Results, StepOutcome, WalkEnd};
use verbatim_model::peer::batch::{Sealed, Subject};
use verbatim_model::peer::{Item, Outcome, RequestNumber, fixtures, step};
use verbatim_model::property::PropertyValues;

use super::focus::{
    Held, JOINED, control, entered, finds, first, focuses, gained, hears, held, live_said, reacted,
    rig,
};
use super::{APP, Rig, activated, unheld};
use crate::probe::{self, EntryScript, Job, Nothing};
use crate::{Cx, Decision, Ended, GaveUp, Input, On, Outcome as Ran, Verdict};

/// The application tells an item of the focus's watch `watch`.
pub(super) fn item(rig: &mut Rig, watch: RequestNumber, kind: EventKind) {
    let tell = fixtures::tell(kind, 7);
    rig.item(APP, watch, Item::Event(Box::new(tell)));
}

/// The kinds of the focus's watch's items run, in order.
pub(super) fn watched(rig: &mut Rig) -> Vec<EventKind> {
    let core = rig.driver.core();
    let watched = core.features.probe.watched().iter();
    watched.map(crate::probe::Watched::kind).collect()
}

/// What the entry `entry` of the first event of a job came to.
fn entry(entry: &'static str, outcome: Ran) -> Decision {
    Decision::Entry {
        event: 1,
        entry,
        outcome,
    }
}

/// The entries of a watch item's list that ran and passed, the default
/// `default` among them.
fn passed(default: &'static str) -> [Decision; 4] {
    let pass = || Ran::Verdict(Verdict::Pass);
    ["rules", "hooks", default, "probe::scripted"].map(|name| entry(name, pass()))
}

/// Asks the committed focus to activate, which the application answers when
/// the test says.
async fn asks(cx: &mut Cx, _on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
    let focus = cx.read(|core| core.focus().node()).expect("a focus");
    let mut asked = focus.plan();
    asked.about(|subject| step::Activate { subject });
    cx.ask_focus(asked).await.map_err(GaveUp::from)?;
    Ok(Verdict::Pass)
}

/// Finds the application's focused node, then executes a focus on it.
async fn refocuses(cx: &mut Cx, _on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
    let read = step::Read::<Nothing>::of(Subject::Focus(Sealed::fixture()));
    let found = cx.ask(&super::at(APP, 1), read.with_node()).await;
    let found = found.map_err(GaveUp::from)?;
    match cx.focus_now(found.node).await? {}
}

#[expect(clippy::unused_async, reason = "a script is a list's handler")]
async fn fails(_cx: &mut Cx, _on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
    Err(GaveUp::TOO_DEEP.into())
}

const ASKS: EntryScript = |cx, on, data| Box::pin(asks(cx, on, data));
const REFOCUSES: EntryScript = |cx, on, data| Box::pin(refocuses(cx, on, data));
const PASSES: EntryScript = |_, _, _| Box::pin(async { Ok(Verdict::Pass) });
const FAILS: EntryScript = |cx, on, data| Box::pin(fails(cx, on, data));

/// The application answers an executed focus's read: control `number`, its
/// node numbered 100 more, and the ancestors walked to `end`.
fn executes(rig: &mut Rig, number: u64, ancestors: &[u64], end: WalkEnd) {
    let mut read = control(number, 1);
    read.node = fixtures::sent(number + 100, 1);
    let ancestry = Ancestry {
        ancestors: ancestors.iter().map(|each| control(*each, 1)).collect(),
        end,
        probes: Vec::new(),
    };
    let steps = vec![
        StepOutcome::Done(Done::Read(read)),
        StepOutcome::Done(Done::Ancestors(ancestry)),
    ];
    rig.answer(APP, Outcome::Result(Results { steps }));
}

/// The committed focus is control 1, found and watched; the focus on control
/// 4 inside it waits for its read, and the watch is returned.
pub(super) fn inside_the_focus(rig: &mut Rig, follow: RequestNumber) -> RequestNumber {
    first(rig, follow);
    let watch = rig.last(APP);
    rig.ran.clear();
    focuses(rig, follow, 4, 1);
    assert_eq!(rig.took(), ["ask Listener Read Ancestors"]);
    watch
}

#[test]
fn a_focus_inside_the_committed_focus_first_runs_only_that_focuss_waiting_watch_items_in_order() {
    let (mut rig, follow) = rig();
    let watch = inside_the_focus(&mut rig, follow);
    item(&mut rig, watch, EventKind::ValueChange);
    rig.tell(follow, EventKind::Show, 3);
    item(&mut rig, watch, EventKind::NameChange);
    hears(&mut rig, 4, 1, &[], WalkEnd::Met(0));
    // The watch's items ran, in order, and the focus job went on to its
    // find; the listener's show waits.
    assert_eq!(rig.took(), ["ask 40 Read"]);
    let pumped = [EventKind::ValueChange, EventKind::NameChange];
    assert_eq!(watched(&mut rig), pumped);
    let ran = [
        passed("default::value_change"),
        passed("default::name_change"),
    ];
    assert_eq!(std::mem::take(&mut rig.ran), ran.concat());
    assert_eq!(rig.driver.core().features.probe.told(), []);
    finds(&mut rig, 4, 1);
    assert_eq!(rig.took(), JOINED[2..]);
    assert_eq!(reacted(&mut rig), [gained(4, true)]);
    let listener = rig.generation(crate::Peer::Listener);
    let element = format!("{:?} of {listener:?}", super::ids(&[3])[0]);
    let show = probe::Happened::new(EventKind::Show, Some(element));
    assert_eq!(rig.driver.core().features.probe.told(), [show]);
}

#[test]
fn an_item_arriving_during_the_pump_waits_and_the_pause_counts_as_a_focus_waiting() {
    let (mut rig, follow) = rig();
    let watch = inside_the_focus(&mut rig, follow);
    probe::script([ASKS]);
    item(&mut rig, watch, EventKind::ValueChange);
    item(&mut rig, watch, EventKind::NameChange);
    assert!(!rig.driver.core().focus_waits());
    hears(&mut rig, 4, 1, &[], WalkEnd::Met(0));
    // The value change's probe waits for the application.
    assert_eq!(rig.took(), ["ask 40 Activate"]);
    assert!(rig.driver.core().focus_waits());
    item(&mut rig, watch, EventKind::StateChange);
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["ask 40 Read"]);
    assert!(!rig.driver.core().focus_waits());
    let pumped = [EventKind::ValueChange, EventKind::NameChange];
    assert_eq!(watched(&mut rig), pumped);
    // The commit drops the old watch, and the state change with it.
    finds(&mut rig, 4, 1);
    assert_eq!(rig.took(), JOINED[2..]);
    assert_eq!(watched(&mut rig), pumped);
    assert!(rig.idle());
}

#[test]
fn a_pumped_item_that_gives_up_is_logged_and_the_next_runs() {
    let (mut rig, follow) = rig();
    let watch = inside_the_focus(&mut rig, follow);
    probe::script([ASKS]);
    item(&mut rig, watch, EventKind::ValueChange);
    item(&mut rig, watch, EventKind::NameChange);
    hears(&mut rig, 4, 1, &[], WalkEnd::Met(0));
    assert_eq!(rig.took(), ["ask 40 Activate"]);
    // The application's reader ends: the value change's probe gives up, the
    // name change runs, and the focus job goes on to its find, which the
    // ended reader cannot answer, so it commits the focus unfound. Core
    // learns of the end by a job queued behind the pump, which detaches the
    // line, since the old focus, now an ancestor, keeps the ended reader's
    // node.
    rig.ran.clear();
    rig.step(Input::PipeEnded(rig.generation(APP)));
    // Then the focus's gain list, which has no `rules` entry.
    let ended = verbatim_model::peer::Unanswered::ReaderEnded;
    let pass = || Ran::Verdict(Verdict::Pass);
    let gain = ["hooks", "default::gain_focus", "super::probe::gained"];
    let gain = gain.into_iter().chain(["probe::scripted"]);
    let ran = [entry("probe::scripted", Ran::GaveUp(ended.into()))]
        .into_iter()
        .chain(passed("default::name_change"))
        .chain(gain.map(|name| entry(name, pass())));
    assert_eq!(std::mem::take(&mut rig.ran), ran.collect::<Vec<_>>());
    assert_eq!(
        watched(&mut rig),
        [EventKind::ValueChange, EventKind::NameChange]
    );
    assert!(rig.idle());
    let line = [4, 1, 2, 3];
    let detached = Held {
        detached: true,
        ..live_said(2, None, &line, &[4, 1], Some(4))
    };
    assert_eq!(held(&mut rig), detached);
}

#[test]
fn a_focus_that_meets_an_ancestor_pumps_nothing() {
    let (mut rig, follow) = rig();
    let watch = inside_the_focus(&mut rig, follow);
    item(&mut rig, watch, EventKind::ValueChange);
    hears(&mut rig, 4, 1, &[5], WalkEnd::Met(1));
    assert_eq!(rig.took(), ["ask 40 Read"]);
    assert_eq!(watched(&mut rig), []);
    finds(&mut rig, 4, 1);
    assert_eq!(rig.took(), JOINED[2..]);
    assert_eq!(reacted(&mut rig), [entered(5), gained(4, true)]);
}

#[test]
fn a_pumped_focus_now_starts_the_focus_job_again_without_a_second_pump() {
    let (mut rig, follow) = rig();
    let watch = inside_the_focus(&mut rig, follow);
    probe::script([REFOCUSES]);
    item(&mut rig, watch, EventKind::ValueChange);
    item(&mut rig, watch, EventKind::NameChange);
    hears(&mut rig, 4, 1, &[], WalkEnd::Met(0));
    assert_eq!(rig.took(), ["ask 40 Read"]);
    let read = fixtures::node_read(104, 1, PropertyValues::default());
    let steps = vec![StepOutcome::Done(Done::Read(read))];
    rig.answer(APP, Outcome::Result(Results { steps }));
    assert_eq!(rig.took(), ["ask 40 Read Ancestors"]);
    // The executed focus, control 4 inside control 1, commits; the old
    // watch's name change goes with it, and the focus job reads again.
    executes(&mut rig, 4, &[], WalkEnd::Met(0));
    assert_eq!(
        rig.took(),
        [
            "ask 40 Follow",
            "ask Listener Read Ancestors",
            "cancel 40 Withdrawn"
        ]
    );
    assert_eq!(watched(&mut rig), [EventKind::ValueChange]);
    let new_watch = rig.last(APP);
    item(&mut rig, new_watch, EventKind::ValueChange);
    // Its walk meets the new focus, and it pumps no second time.
    hears(&mut rig, 4, 1, &[], WalkEnd::Met(0));
    assert_eq!(rig.took(), ["ask 40 Read"]);
    assert_eq!(watched(&mut rig), [EventKind::ValueChange]);
    finds(&mut rig, 4, 1);
    assert_eq!(rig.took(), JOINED[2..]);
    let line = [4, 4, 1, 2, 3];
    assert_eq!(
        held(&mut rig),
        live_said(3, Some(4), &line, &[4, 1], Some(4))
    );
    // The executed focus's list, then the focus job's.
    assert_eq!(reacted(&mut rig), [gained(4, true), gained(4, true)]);
}

#[test]
fn a_pump_inside_a_commands_run_pending_leaves_its_round_so_a_later_key_runs_after_it() {
    let (mut rig, follow) = rig();
    first(&mut rig, follow);
    let watch = rig.last(APP);
    let command = Job::new("command", |mut cx: Cx| async move {
        let (plan, _) = super::plan();
        let _ = cx.ask(&super::at(APP, 1), plan).await;
        cx.run_pending(&Pressed::fixture()).await;
        cx.say("command");
        Ok(())
    });
    unheld(&mut rig, command);
    focuses(&mut rig, follow, 4, 1);
    rig.took();
    // The command pumps: the focus job, queued before it, reads.
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["ask Listener Read Ancestors"]);
    // A key pressed after the command's pump began is not of its round; the
    // value change that arrives then is of the focus's watch.
    unheld(&mut rig, super::says("later"));
    item(&mut rig, watch, EventKind::ValueChange);
    rig.took();
    // The focus job's pump reaches past the key to run the value change, and
    // gives the command its round back as it resumes.
    hears(&mut rig, 4, 1, &[], WalkEnd::Met(0));
    assert_eq!(rig.took(), ["ask 40 Read"]);
    assert_eq!(watched(&mut rig), [EventKind::ValueChange]);
    finds(&mut rig, 4, 1);
    // The commit's old watch is withdrawn as the step ends.
    let after = [
        "ask 40 Follow",
        "say command",
        "say later",
        "cancel 40 Withdrawn",
    ];
    assert_eq!(rig.took(), after);
}

/// The application answers the find of its focused node: node 104.
fn found_104(rig: &mut Rig) {
    let read = fixtures::node_read(104, 1, PropertyValues::default());
    let steps = vec![StepOutcome::Done(Done::Read(read))];
    rig.answer(APP, Outcome::Result(Results { steps }));
}

#[test]
fn an_executed_focus_ends_every_event_that_ran_it_even_when_a_list_after_its_commit_fails() {
    async fn runs_hide(cx: &mut Cx, on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
        cx.run_event::<crate::Hide>(on).await?;
        cx.say("after");
        Ok(Verdict::Pass)
    }
    let runs_hide: EntryScript = |cx, on, data| Box::pin(runs_hide(cx, on, data));
    let (mut rig, follow) = rig();
    first(&mut rig, follow);
    rig.ran.clear();
    probe::script([runs_hide, REFOCUSES, PASSES, FAILS]);
    rig.tell(follow, EventKind::Show, 3);
    assert_eq!(rig.took(), ["ask 40 Read"]);
    found_104(&mut rig);
    assert_eq!(rig.took(), ["ask 40 Read Ancestors"]);
    // Control 4, inside control 5, which is inside control 2 of the line.
    executes(&mut rig, 4, &[5], WalkEnd::Met(1));
    assert_eq!(rig.took(), ["ask 40 Follow", "cancel 40 Withdrawn"]);
    let pass = |event, entry| Decision::Entry {
        event,
        entry,
        outcome: Ran::Verdict(Verdict::Pass),
    };
    let refocused = |event| Decision::Entry {
        event,
        entry: "probe::scripted",
        outcome: Ran::Refocused,
    };
    let expected = [
        pass(1, "rules"),
        pass(1, "hooks"),
        Decision::Runs {
            event: 2,
            inside: Some(1),
            kind: "hide",
            on: super::events::element(),
            start: crate::Start::Top,
        },
        pass(2, "rules"),
        pass(2, "hooks"),
        pass(3, "hooks"),
        pass(3, "default::focus_entered"),
        pass(3, "super::probe::entered"),
        pass(3, "probe::scripted"),
        pass(4, "hooks"),
        pass(4, "default::gain_focus"),
        pass(4, "super::probe::gained"),
        Decision::Entry {
            event: 4,
            entry: "probe::scripted",
            outcome: Ran::GaveUp(GaveUp::TOO_DEEP),
        },
        Decision::Refocused(Some(2)),
        refocused(2),
        refocused(1),
    ];
    assert_eq!(std::mem::take(&mut rig.ran), expected);
    // An executed focus leaves the last focus accepted as it was.
    let line = [4, 5, 2, 3];
    assert_eq!(held(&mut rig), live_said(2, Some(4), &line, &[4], Some(1)));
    assert_eq!(reacted(&mut rig), [entered(5), gained(4, true)]);
}

#[test]
fn an_executed_focus_ends_the_replaced_focuss_remaining_lists() {
    let (mut rig, follow) = rig();
    probe::script([REFOCUSES]);
    focuses(&mut rig, follow, 1, 1);
    hears(&mut rig, 1, 1, &[2, 3], WalkEnd::Top);
    finds(&mut rig, 1, 1);
    // The commit, then the probe of ancestor 3's list finds node 104.
    let committed = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
        "cut",
        "ask 40 Read",
    ];
    assert_eq!(rig.took(), committed);
    found_104(&mut rig);
    assert_eq!(rig.took(), ["ask 40 Read Ancestors"]);
    executes(&mut rig, 4, &[], WalkEnd::Met(0));
    assert_eq!(rig.took(), ["ask 40 Follow", "cancel 40 Withdrawn"]);
    // Control 1's gain list never ran, so nothing was said of it.
    let line = [4, 1, 2, 3];
    assert_eq!(held(&mut rig), live_said(2, Some(4), &line, &[4], Some(1)));
    // Neither ancestor 2's list nor control 1's ran.
    assert_eq!(reacted(&mut rig), [entered(3), gained(4, true)]);
}

/// No UI Automation focus was accepted before the executed one, yet the next
/// focus's walk stops at the line it committed, as NVDA compares a new focus
/// with whatever ancestors it holds (`api.py` 98 to 147).
#[test]
fn a_focus_after_an_executed_first_focus_stops_at_its_line() {
    let (mut rig, follow) = rig();
    rig.probe(|mut cx: Cx| async move {
        let read = step::Read::<Nothing>::of(Subject::Focus(Sealed::fixture()));
        let found = cx.ask(&super::at(APP, 1), read.with_node()).await?;
        match cx.focus_now(found.node).await {
            Err(Ended::Refocused(_)) => Ok(()),
            Err(Ended::GaveUp(why)) => Err(why),
        }
    });
    assert_eq!(rig.took(), ["ask 40 Read"]);
    found_104(&mut rig);
    assert_eq!(rig.took(), ["ask 40 Read Ancestors"]);
    executes(&mut rig, 4, &[5], WalkEnd::Top);
    assert_eq!(rig.took(), ["ask 40 Follow", "cut"]);
    assert_eq!(held(&mut rig), live_said(1, Some(4), &[4, 5], &[4], None));
    reacted(&mut rig);
    focuses(&mut rig, follow, 6, 1);
    assert_eq!(rig.took(), ["ask Listener Read Ancestors"]);
    assert_eq!(rig.until, Some(super::focus::stops_at(&[4, 5])));
}
