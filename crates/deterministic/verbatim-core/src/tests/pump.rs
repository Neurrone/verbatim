//! The watch pump of the narrow ordering rule, and the executed focus
//! (ADR 0007, "The rewrite", "How Core asks the readers"). A test has the probe's entry, last in each list, run its
//! script.

use std::any::Any;
use std::cell::Cell;
use std::convert::Infallible;

use verbatim_model::objects::FollowGroup;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::PropertyReads;
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::fixtures::focus_subject;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{EventKind, FollowedEvent, NodeRef};
use verbatim_protocol::peer::{RequestNumber, fixtures, step};

use super::APP;
use super::drain;
use super::focus::{Held, entered, gained, held, live_said};
use super::inputs::{activated, unheld};
use super::inputs::{control, finds, first, focuses, hears, joined, reacted};
use super::rig::Did;
use super::rig::Rig;
use crate::probe::{self, EntryScript, Nothing};
use crate::{Cx, Decision, Ended, GaveUp, Input, On, Outcome as Ran, Verdict};

/// The application tells an item of the focus's watch `watch`, a change of a
/// property or, whose list runs with no read, a change of its text.
#[track_caller]
pub(super) fn item(rig: &mut Rig, watch: RequestNumber, kind: EventKind) -> Did {
    let tell = if kind == EventKind::UiaTextChanged {
        fixtures::followed(FollowedEvent::TextChanged, 7)
    } else if kind == EventKind::UiaTextSelectionChanged {
        fixtures::followed(FollowedEvent::TextSelectionChanged, 7)
    } else {
        super::inputs::follow_change(kind, 7)
    };
    rig.followed(APP, watch, tell)
}

/// The kinds of the focus's watch's items run, in order.
pub(super) fn watched(rig: &mut Rig) -> Vec<EventKind> {
    let core = rig.reducer.core();
    let watched = core.features.probe.watched().iter();
    watched.map(super::inputs::change_named).collect()
}

/// What the entry `entry` of the first event of a job came to.
fn entry(entry: &'static str, outcome: Ran) -> Decision {
    Decision::Entry {
        event: 1,
        entry,
        outcome,
    }
}

/// The entries of a change's list that ran and passed, the default `default`
/// among them.
fn passed(default: &'static str) -> [Decision; 3] {
    let pass = || Ran::Verdict(Verdict::Pass);
    ["hooks", default, "probe::scripted"].map(|name| entry(name, pass()))
}

/// Asks the committed focus to activate, which the application answers when
/// the test says.
async fn asks(cx: &mut Cx, _on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
    let focus = cx.read(|core| core.focus().node()).expect("a focus");
    let mut asked = focus.plan();
    asked
        .about_action(|subject| step::Activate { subject })
        .expect("the focus has an action");
    cx.ask_node(asked).await.map_err(GaveUp::from)?;
    Ok(Verdict::Pass)
}

/// Finds the application's focused node, then executes a focus on it.
async fn refocus(cx: &mut Cx) -> Result<Infallible, Ended> {
    let read = step::Read::<Nothing>::of(focus_subject::<NodeRef>());
    let found = cx.ask(&super::effects::at(APP, 1), read.with_node()).await;
    let found = found.map_err(GaveUp::from)?;
    cx.focus_now(found.node).await
}

async fn refocuses(cx: &mut Cx, _on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
    match refocus(cx).await? {}
}

/// A job finds the application's focused node, 104, and executes a focus on it:
/// what Core asked then.
#[track_caller]
pub(super) fn focuses_at_once(rig: &mut Rig) -> Did {
    let did = rig.probe(|mut cx: Cx| async move {
        match refocus(&mut cx).await {
            Err(Ended::Refocused(_)) => Ok(()),
            Err(Ended::GaveUp(why)) => Err(why),
        }
    });
    assert_eq!(did, ["ask 40 Read"]);
    found_104(rig)
}

#[expect(clippy::unused_async, reason = "a script is a list's handler")]
async fn fails(_cx: &mut Cx, _on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
    Err(GaveUp::TOO_DEEP.into())
}

const ASKS: EntryScript = |cx, on, data| Box::pin(asks(cx, on, data));
pub(super) const REFOCUSES: EntryScript = |cx, on, data| Box::pin(refocuses(cx, on, data));
const PASSES: EntryScript = |_, _, _| Box::pin(async { Ok(Verdict::Pass) });
const FAILS: EntryScript = |cx, on, data| Box::pin(fails(cx, on, data));

/// The application answers an executed focus's read: control `number`, its
/// node numbered 100 more, and the ancestors walked to `end`.
#[track_caller]
pub(super) fn executes(
    rig: &mut Rig,
    number: u64,
    ancestors: &[u64],
    end: ReaderCrossingWalkEnd,
) -> Did {
    let ancestry = super::inputs::walk(
        ancestors.iter().map(|each| control(*each, 1)).collect(),
        end,
    );
    let steps = vec![
        StepOutcome::Done(super::inputs::committed_read(executed(number, 1))),
        StepOutcome::Done(ancestry),
    ];
    rig.answer(APP, super::inputs::answered(steps))
}

/// Control `number` in window `window`, read as the executed focus's node,
/// numbered 100 more.
fn executed(number: u64, window: u64) -> super::inputs::NodeRead {
    let mut read = control(number, window);
    read.node = fixtures::node(number + 100, window);
    read
}

/// The committed focus is control 1, found and watched; the focus on control
/// 4 inside it waits for its read, and the watch is returned.
pub(super) fn inside_the_focus(rig: &mut Rig) -> RequestNumber {
    first(rig);
    let watch = rig.last(APP);
    rig.ran.clear();
    assert_eq!(focuses(rig, 4, 1), ["ask Listener Read Ancestors"]);
    watch
}

#[test]
fn a_focus_inside_the_committed_focus_first_runs_only_that_focuss_waiting_watch_items_in_order() {
    let mut rig = Rig::listening_with(&[APP]);
    let watch = inside_the_focus(&mut rig);
    item(&mut rig, watch, EventKind::ValueChange).nothing();
    rig.tell(EventKind::UiaWindowOpened, 3).nothing();
    item(&mut rig, watch, EventKind::NameChange).nothing();
    assert_eq!(
        hears(&mut rig, 4, 1, &[], ReaderCrossingWalkEnd::Before(0)),
        ["ask 40 Read"]
    );
    // Each of the watch's changes is read and run, in order, and the focus job
    // goes on to its find; the listener's show waits.
    for id in [PropertyId::Value, PropertyId::Name] {
        let same = (id == PropertyId::Name).then(|| PropertyValue::Text("c1".to_owned()));
        let read = super::inputs::change_read(&rig, id, Ok(same));
        assert_eq!(rig.answer(APP, read), ["ask 40 Read"]);
    }
    let pumped = [EventKind::ValueChange, EventKind::NameChange];
    assert_eq!(watched(&mut rig), pumped);
    let ran = [
        passed("default::value_change"),
        passed("default::name_change"),
    ];
    let mut listed = std::mem::take(&mut rig.ran);
    // A change that was read runs its list as an event of its own.
    listed.retain(|decision| !matches!(decision, Decision::Runs { .. }));
    assert_eq!(listed, ran.concat());
    assert_eq!(rig.reducer.core().features.probe.told(), []);
    assert_eq!(finds(&mut rig, 4, 1), joined(&[], "c4")[2..].to_vec());
    assert_eq!(reacted(&mut rig), [gained(4, true)]);
    let listener = rig.generation(crate::Peer::Listener);
    let element = format!("{:?} of {listener:?}", super::inputs::ids(&[3])[0]);
    let show = probe::Happened::new(EventKind::UiaWindowOpened, Some(element));
    assert_eq!(rig.reducer.core().features.probe.told(), [show]);
}

#[test]
fn an_item_arriving_during_the_pump_waits_and_the_pause_counts_as_a_focus_waiting() {
    let mut rig = Rig::listening_with(&[APP]);
    let watch = inside_the_focus(&mut rig);
    probe::script([ASKS]);
    item(&mut rig, watch, EventKind::UiaTextChanged).nothing();
    item(&mut rig, watch, EventKind::UiaTextSelectionChanged).nothing();
    assert!(!rig.reducer.focus_waits());
    assert_eq!(
        hears(&mut rig, 4, 1, &[], ReaderCrossingWalkEnd::Before(0)),
        ["ask 40 Activate"]
    );
    // The text change's probe waits for the application.
    assert!(rig.reducer.focus_waits());
    item(&mut rig, watch, EventKind::StateChange).nothing();
    assert_eq!(rig.answer(APP, activated()), ["ask 40 Read"]);
    assert!(!rig.reducer.focus_waits());
    let pumped = [
        EventKind::UiaTextChanged,
        EventKind::UiaTextSelectionChanged,
    ];
    assert_eq!(watched(&mut rig), pumped);
    // The commit drops the old watch, and the state change with it.
    assert_eq!(finds(&mut rig, 4, 1), joined(&[], "c4")[2..].to_vec());
    assert_eq!(watched(&mut rig), pumped);
    assert!(rig.idle());
}

#[test]
fn a_pumped_item_that_gives_up_is_logged_and_the_next_runs() {
    let mut rig = Rig::listening_with(&[APP]);
    let watch = inside_the_focus(&mut rig);
    probe::script([ASKS]);
    item(&mut rig, watch, EventKind::UiaTextChanged).nothing();
    item(&mut rig, watch, EventKind::UiaTextSelectionChanged).nothing();
    assert_eq!(
        hears(&mut rig, 4, 1, &[], ReaderCrossingWalkEnd::Before(0)),
        ["ask 40 Activate"]
    );
    // The application's reader ends: the text change's probe gives up, the
    // selection's runs, and the focus job goes on to its find, which the
    // ended reader cannot answer, so it commits the focus unfound. Core
    // learns of the end by a job queued behind the pump, which detaches the
    // ancestry, since the old focus, now an ancestor, keeps the ended reader's
    // node.
    rig.ran.clear();
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        ["close gone", "say c4"]
    );
    assert_eq!(
        rig.pass(std::time::Duration::ZERO),
        ["open 40", "launch Outpost"]
    );
    // Then the focus's gain list.
    let ended = verbatim_protocol::peer::Unanswered::ReaderEnded;
    let pass = || Ran::Verdict(Verdict::Pass);
    let gain = ["hooks", "default::gain_focus", "super::probe::gained"];
    let gain = gain.into_iter().chain(["probe::scripted"]);
    let ran = [entry("probe::scripted", Ran::GaveUp(ended.into()))]
        .into_iter()
        .chain([entry("probe::scripted", pass())])
        .chain(gain.map(|name| entry(name, pass())));
    assert_eq!(std::mem::take(&mut rig.ran), ran.collect::<Vec<_>>());
    assert_eq!(
        watched(&mut rig),
        [
            EventKind::UiaTextChanged,
            EventKind::UiaTextSelectionChanged
        ]
    );
    assert!(rig.idle());
    let ancestry = [4, 1, 2, 3];
    let detached = Held {
        detached: true,
        ..live_said(3, None, &ancestry, &[4, 1], Some(4))
    };
    assert_eq!(held(&mut rig), detached);
    assert_eq!(
        rig.decided(),
        [
            "ended 40.1",
            "watch by request 2 of 40.1 ended Unanswered(ReaderEnded)",
            "exited 40.1 Deliberate(PipeClosed)"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

#[test]
fn a_focus_that_meets_an_ancestor_pumps_nothing() {
    let mut rig = Rig::listening_with(&[APP]);
    let watch = inside_the_focus(&mut rig);
    item(&mut rig, watch, EventKind::UiaTextChanged).nothing();
    assert_eq!(
        hears(&mut rig, 4, 1, &[5], ReaderCrossingWalkEnd::Before(1)),
        ["ask 40 Read"]
    );
    assert_eq!(watched(&mut rig), []);
    assert_eq!(finds(&mut rig, 4, 1), joined(&[1], "c4")[2..].to_vec());
    assert_eq!(reacted(&mut rig), [entered(5), gained(4, true)]);
}

#[test]
fn a_pumped_focus_now_starts_the_focus_job_again_without_a_second_pump() {
    let mut rig = Rig::listening_with(&[APP]);
    let watch = inside_the_focus(&mut rig);
    probe::script([REFOCUSES]);
    item(&mut rig, watch, EventKind::UiaTextChanged).nothing();
    item(&mut rig, watch, EventKind::UiaTextSelectionChanged).nothing();
    assert_eq!(
        hears(&mut rig, 4, 1, &[], ReaderCrossingWalkEnd::Before(0)),
        ["ask 40 Read"]
    );
    let read = fixtures::node_read(104, 1, PropertyReads::default());
    let steps = vec![StepOutcome::Done(Done::Read(read))];
    assert_eq!(
        rig.answer(APP, super::inputs::answered(steps)),
        ["ask 40 Read Ancestors"]
    );
    // The executed focus, control 4 inside control 1, commits; the old
    // watch's change of selection goes with it, and the focus job reads again.
    assert_eq!(
        executes(&mut rig, 4, &[], ReaderCrossingWalkEnd::Before(0)),
        [
            "ask 40 Follow",
            "say c4",
            "ask Listener Read Ancestors",
            "cancel 40 Withdrawn"
        ]
    );
    assert_eq!(watched(&mut rig), [EventKind::UiaTextChanged]);
    let new_watch = rig.last(APP);
    item(&mut rig, new_watch, EventKind::UiaTextChanged).nothing();
    // Its walk meets the new focus, and it pumps no second time.
    assert_eq!(
        hears(&mut rig, 4, 1, &[], ReaderCrossingWalkEnd::Before(0)),
        ["ask 40 Read"]
    );
    assert_eq!(watched(&mut rig), [EventKind::UiaTextChanged]);
    assert_eq!(finds(&mut rig, 4, 1), joined(&[], "c4")[2..].to_vec());
    let ancestry = [4, 4, 1, 2, 3];
    assert_eq!(
        held(&mut rig),
        live_said(4, Some(4), &ancestry, &[4, 1], Some(4))
    );
    // The executed focus's list, then the focus job's.
    assert_eq!(reacted(&mut rig), [gained(4, true), gained(4, true)]);
}

#[test]
fn a_pump_inside_a_commands_flush_leaves_its_round_so_a_later_key_runs_after_it() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let watch = rig.last(APP);
    let command = drain::drains(drain::Drains::Pending);
    assert_eq!(unheld(&mut rig, command), ["ask 40 Activate"]);
    focuses(&mut rig, 4, 1).nothing();
    // The command pumps: the focus job, queued before it, reads.
    assert_eq!(
        rig.answer(APP, activated()),
        ["ask Listener Read Ancestors"]
    );
    // A key pressed after the command's pump began is not of its round; the
    // text change that arrives then is of the focus's watch.
    unheld(&mut rig, super::inputs::says("later")).nothing();
    item(&mut rig, watch, EventKind::UiaTextChanged).nothing();
    // The focus job's pump reaches past the key to run the text change, and
    // gives the command its round back as it resumes.
    assert_eq!(
        hears(&mut rig, 4, 1, &[], ReaderCrossingWalkEnd::Before(0)),
        ["ask 40 Read"]
    );
    assert_eq!(watched(&mut rig), [EventKind::UiaTextChanged]);
    let after = [
        "ask 40 Follow",
        "say c4",
        "say drained",
        "say later",
        "cancel 40 Withdrawn",
    ];
    assert_eq!(finds(&mut rig, 4, 1), after);
    // The commit's old watch is withdrawn as the step ends.
}

/// The application answers the find of its focused node: node 104.
#[track_caller]
pub(super) fn found_104(rig: &mut Rig) -> Did {
    let read = fixtures::node_read(104, 1, PropertyReads::default());
    let steps = vec![StepOutcome::Done(Done::Read(read))];
    rig.answer(APP, super::inputs::answered(steps))
}

#[test]
fn an_executed_focus_ends_every_event_that_ran_it_even_when_a_list_after_its_commit_fails() {
    async fn runs_hide(cx: &mut Cx, on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
        cx.run_event::<crate::Hide>(on).await?;
        cx.say("after");
        Ok(Verdict::Pass)
    }
    let runs_hide: EntryScript = |cx, on, data| Box::pin(runs_hide(cx, on, data));
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    rig.ran.clear();
    probe::script([runs_hide, REFOCUSES, PASSES, FAILS]);
    assert_eq!(
        rig.tell_pumped(EventKind::UiaWindowOpened, 3),
        ["ask 40 Read"]
    );
    assert_eq!(found_104(&mut rig), ["ask 40 Read Ancestors"]);
    // Control 4, inside control 5, which is inside control 2 of the ancestry.
    assert_eq!(
        executes(&mut rig, 4, &[5], ReaderCrossingWalkEnd::Before(1)),
        [
            "ask 40 Follow",
            "drop stale 1",
            "say c4",
            "cancel 40 Withdrawn"
        ]
    );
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
        pass(1, "hooks"),
        Decision::Runs {
            event: 2,
            inside: Some(1),
            kind: "hide",
            on: super::events::element(),
            start: crate::Start::Top,
        },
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
    let ancestry = [4, 5, 2, 3];
    assert_eq!(
        held(&mut rig),
        live_said(3, Some(4), &ancestry, &[4], Some(1))
    );
    assert_eq!(reacted(&mut rig), [entered(5), gained(4, true)]);
}

#[test]
fn an_executed_focus_ends_the_replaced_focuss_remaining_lists() {
    let mut rig = Rig::listening_with(&[APP]);
    probe::script([REFOCUSES]);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    assert_eq!(
        hears(&mut rig, 1, 1, &[2, 3], ReaderCrossingWalkEnd::Exhausted),
        ["ask 40 Read"]
    );
    // The commit, then the probe of ancestor 3's list finds node 104.
    assert_eq!(
        finds(&mut rig, 1, 1),
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "ask 40 Read"
        ]
    );
    assert_eq!(found_104(&mut rig), ["ask 40 Read Ancestors"]);
    assert_eq!(
        executes(&mut rig, 4, &[], ReaderCrossingWalkEnd::Before(0)),
        ["ask 40 Follow", "say c4", "cancel 40 Withdrawn"]
    );
    // Control 1's gain list never ran, so nothing was said of it.
    let ancestry = [4, 1, 2, 3];
    let mut expected = live_said(3, Some(4), &ancestry, &[4], Some(1));
    // Control 1 was read as the focus it was, then kept.
    expected.ancestry[1] = super::focus::entry(1, false, true);
    assert_eq!(held(&mut rig), expected);
    // Neither ancestor 2's list nor control 1's ran.
    assert_eq!(reacted(&mut rig), [entered(3), gained(4, true)]);
}

/// No UI Automation focus was accepted before the executed one, yet the next
/// focus's walk stops at the ancestry it committed, as NVDA compares a new
/// focus with whatever ancestors it holds (`api.py` 98 to 147).
#[test]
fn a_focus_after_an_executed_first_focus_stops_at_its_ancestry() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses_at_once(&mut rig), ["ask 40 Read Ancestors"]);
    assert_eq!(
        executes(&mut rig, 4, &[5], ReaderCrossingWalkEnd::Exhausted),
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c4"
        ]
    );
    assert_eq!(held(&mut rig), live_said(2, Some(4), &[4, 5], &[4], None));
    reacted(&mut rig);
    assert_eq!(focuses(&mut rig, 6, 1), ["ask Listener Read Ancestors"]);
    assert_eq!(rig.until, Some(super::focus::stops_at(&[4, 5])));
}

/// A drawn focus whose ancestry meets the committed focus pumps that focus's
/// watch at its turn, as the UI Automation focus job does: a pumped item that
/// executes another focus has its ancestry read again, with no second pump, and
/// the executed focus, NVDA's `executeEvent`, pumps nothing. The
/// watched focuses are UI Automation elements, since only an element's follow
/// is sent and tells its items.
#[test]
fn a_drawn_focus_pumps_the_watch_at_its_turn_and_not_again_after_a_pumped_focus_now() {
    use super::msaa::{client, drawn, msaa_focus, object, uia_tell};
    let mut rig = Rig::listening_with(&[APP]);
    let rail = fixtures::window_of_class(9, "RAIL_WINDOW");
    assert_eq!(
        uia_tell(&mut rig, 7, rail, Some(true)),
        ["ask Listener Read Ancestors"]
    );
    assert_eq!(
        super::inputs::hears(&mut rig, 7, 9, &[], ReaderCrossingWalkEnd::Exhausted),
        ["ask 40 Read"]
    );
    assert_eq!(
        super::inputs::finds(&mut rig, 7, 9),
        super::msaa::committed("c7")
    );
    let watch = rig.last(APP);
    assert_eq!(msaa_focus(&mut rig, client(3), "Edit"), ["ask 40 Read"]);
    drawn(&mut rig, 21, client(3));
    probe::script([REFOCUSES]);
    item(&mut rig, watch, EventKind::UiaTextChanged).nothing();
    let met = || {
        vec![
            crate::tests::inputs::committed_read(object(21, client(3), true)),
            super::inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Before(0)),
        ]
    };
    assert_eq!(super::msaa::answers(&mut rig, met()), ["ask 40 Read"]);
    let read = fixtures::node_read(104, 9, PropertyReads::default());
    let steps = vec![StepOutcome::Done(Done::Read(read))];
    assert_eq!(
        rig.answer(APP, super::inputs::answered(steps)),
        ["ask 40 Read Ancestors"]
    );
    let executed = vec![
        StepOutcome::Done(super::inputs::committed_read(executed(22, 9))),
        StepOutcome::Done(super::inputs::walk(
            Vec::new(),
            ReaderCrossingWalkEnd::Before(0),
        )),
    ];
    // The executed focus meets the ancestry too, and commits with no pump; the
    // drawn focus's commit is stale, and it reads its ancestry again.
    assert_eq!(
        rig.answer(APP, super::inputs::answered(executed)),
        [
            "ask 40 Follow",
            "say c22",
            "ask 40 Read Ancestors",
            "cancel 40 Withdrawn"
        ]
    );
    assert_eq!(watched(&mut rig), [EventKind::UiaTextChanged]);
    // The executed focus's watch: the request before the drawn focus's read.
    let generation = rig.reducer.serving(APP.into());
    let mut asked = rig
        .asked
        .iter()
        .rev()
        .filter(|(to, _)| Some(*to) == generation);
    let watch = asked.nth(1).expect("the watch was asked").1;
    item(&mut rig, watch, EventKind::UiaTextSelectionChanged).nothing();
    // Its ancestry meets the executed focus, and it commits with no second
    // pump, dropping the executed focus's watch and its waiting item; its own
    // watch, of an MSAA object, sends no follow.
    assert_eq!(
        super::msaa::answers(&mut rig, met()),
        ["say c21", "cancel 40 Withdrawn"]
    );
    assert_eq!(watched(&mut rig), [EventKind::UiaTextChanged]);
    assert_eq!(rig.decided(), [""; 0]);
}

/// Another focus is committed once a focus inside the old one has run the old one's waiting
/// changes: read again, it runs those of the new one too, before its own commit.
#[test]
fn a_focus_whose_commit_was_stale_runs_the_waiting_changes_of_the_focus_that_overtook_it() {
    thread_local! {
        static WATCHED: Cell<Option<(NodeRef, crate::Ticket)>> = const { Cell::new(None) };
    }
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let old = rig.last(APP);
    let asked = rig.probe(move |mut cx: Cx| async move {
        let read = step::Read::<Nothing>::of(focus_subject::<NodeRef>());
        let of = cx
            .ask(&super::effects::at(APP, 1), read.with_node())
            .await?;
        cx.watch(&of.node.clone(), FollowGroup::Base, probe::watched)
            .keep(move |_core, watch| WATCHED.set(Some((of.node, watch))));
        Ok(())
    });
    assert_eq!(asked, ["ask 40 Read"]);
    assert_eq!(found_104(&mut rig), ["ask 40 Follow"]);
    let new = rig.last(APP);
    assert_eq!(focuses(&mut rig, 4, 1), ["ask Listener Read Ancestors"]);
    item(&mut rig, old, EventKind::UiaTextChanged).nothing();
    let inside = ReaderCrossingWalkEnd::Before(0);
    assert_eq!(hears(&mut rig, 4, 1, &[], inside), ["ask 40 Read"]);
    assert_eq!(watched(&mut rig), [EventKind::UiaTextChanged]);
    rig.carried = 2;
    let overtaking = WATCHED.take();
    rig.reducer
        .change_ahead(|core| core.commit_focus_fixture(overtaking, fixtures::window(1)));
    let cut = item(&mut rig, new, EventKind::UiaTextSelectionChanged);
    assert_eq!(cut, ["cancel 40 Withdrawn"]);
    assert_eq!(finds(&mut rig, 4, 1), ["ask Listener Read Ancestors"]);
    assert_eq!(rig.decided(), ["not focused Walk"]);
    assert_eq!(hears(&mut rig, 4, 1, &[], inside), ["ask 40 Read"]);
    // What the test's own watch told.
    let element = format!(
        "{:?} of {:?}",
        super::inputs::ids(&[7])[0],
        rig.generation(APP)
    );
    let ran = probe::Happened::new(EventKind::UiaTextSelectionChanged, Some(element));
    assert_eq!(rig.reducer.core().features.probe.told(), [ran]);
}
