//! What is not plain data, saved and restored: the shared references, the
//! drop tokens, the idle waiters' replies and a press's command.

use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use verbatim_model::KeySeq;
use verbatim_protocol::peer::fixtures::{self, request};
use verbatim_protocol::peer::{
    HeldObjects, IntoCore, NodeRef, PeerGeneration, RequestNumber, Time,
};

use super::{Restoring, Saved, answer, restored_form, saved_form};
use crate::features::{CommandName, editable_text, gui};
use crate::machinery::commands::{Pressed, SayAllAtPress, Unbound};
use crate::machinery::harness::{Answered, Idleness};
use crate::machinery::keys::HeldKey;
use crate::machinery::links::LaunchTicket;
use crate::machinery::tickets::{Awaited, Notice, Ticket, Timed, Timers};

/// What the restore supplies, with the generations a restored `Open`'s
/// stray was given and the answers given to restored replies.
type Heard = (
    Arc<Mutex<Vec<PeerGeneration>>>,
    Arc<Mutex<Vec<(RequestNumber, Answered<Idleness>)>>>,
);

fn supplied() -> (Restoring, Heard) {
    let strays = Arc::new(Mutex::new(Vec::new()));
    let answers = Arc::new(Mutex::new(Vec::new()));
    let (stray, answered) = (Arc::clone(&strays), Arc::clone(&answers));
    let restoring = Restoring::new(
        Arc::new(move |generation| stray.lock().unwrap().push(generation)),
        Arc::new(move |number, answer| answered.lock().unwrap().push((number, answer))),
    );
    (restoring, (strays, answers))
}

/// `value` saved, then restored with a new channel to the reducer.
fn round_trip<T: Serialize + for<'de> Deserialize<'de>>(
    value: &T,
) -> (T, Receiver<Notice>, Heard, Saved) {
    let saved = saved_form(|serializer| value.serialize(serializer)).expect("saved");
    let (notice, notices) = channel();
    let (restoring, heard) = supplied();
    let restored = restored_form(&saved, notice, restoring, |deserializer| {
        T::deserialize(deserializer)
    })
    .expect("restored");
    (restored, notices, heard, saved)
}

/// References with what Core holds of their run.
#[derive(Serialize, Deserialize)]
struct References {
    #[serde(with = "super::held")]
    nodes: Vec<NodeRef>,
    #[serde(with = "super::held_objects")]
    objects: HeldObjects,
}

#[test]
fn two_references_to_one_record_share_one_after_a_restore_and_two_records_of_one_id_stay_two() {
    let run = PeerGeneration(request(4));
    let mut objects = HeldObjects::of(run);
    let first = fixtures::node(9, 1).into_core(&mut objects.holding(None));
    let again = fixtures::node(9, 1).into_core(&mut objects.holding(None));
    let shared = vec![first.clone(), first, again];
    let references = References {
        nodes: shared,
        objects,
    };
    let (restored, _notices, _heard, saved) = round_trip(&references);
    let [one, same, other] = &restored.nodes[..] else {
        panic!("three references");
    };
    assert!(std::ptr::eq(one.object(), same.object()), "{saved:?}");
    assert!(!std::ptr::eq(one.object(), other.object()), "{saved:?}");
    assert_eq!(one.id(), other.id());
    assert_eq!(restored.objects.run(), run);
    assert_eq!(restored.objects.ids(), references.objects.ids());
    // What Core holds lets go of a record no reference has.
    drop(restored.nodes);
    assert_eq!(
        restored.objects.ids(),
        std::collections::BTreeSet::default()
    );
}

/// What Core holds of two runs, each with its references.
#[derive(Serialize, Deserialize)]
struct TwoRuns {
    first: References,
    second: References,
}

#[test]
fn what_core_holds_of_each_run_is_restored_from_that_runs_records_alone() {
    let of = |run: u64, ids: &[u64]| {
        let mut objects = HeldObjects::of(PeerGeneration(request(run)));
        let nodes = ids.iter().map(|id| fixtures::node(*id, 1));
        let nodes = nodes.map(|node| node.into_core(&mut objects.holding(None)));
        References {
            nodes: nodes.collect(),
            objects,
        }
    };
    let runs = TwoRuns {
        first: of(4, &[9, 10]),
        second: of(5, &[9, 11]),
    };
    let (restored, _notices, _heard, _saved) = round_trip(&runs);
    for (restored, kept) in [
        (&restored.first, &runs.first),
        (&restored.second, &runs.second),
    ] {
        assert_eq!(restored.objects.run(), kept.objects.run());
        assert_eq!(restored.objects.ids(), kept.objects.ids());
    }
    // Each run's id 9 is its own record.
    let (first, second) = (&restored.first.nodes[0], &restored.second.nodes[0]);
    assert_eq!(first.id(), second.id());
    assert!(!std::ptr::eq(first.object(), second.object()));
}

#[test]
fn a_restored_ticket_answers_through_the_reducers_new_channel() {
    let (old, _old_notices) = channel();
    let ticket = Ticket::new(Awaited::Request(request(7)), old);
    let (restored, notices, _heard, _saved) = round_trip(&ticket);
    drop(restored);
    assert_eq!(
        notices.try_iter().collect::<Vec<_>>(),
        [Notice::Ticket(Awaited::Request(request(7)))]
    );
}

#[test]
fn a_restored_due_and_the_timers_send_through_the_reducers_new_channel() {
    let (old, _old_notices) = channel();
    let mut timers = Timers::new(old);
    let due = timers.at(Time(5), Timed::Check);
    let ((timers, due), notices, _heard, _saved) = round_trip(&(timers, due));
    assert_eq!(timers.time_of(&due), Some(Time(5)));
    let timer = due.timer();
    drop(due);
    assert_eq!(notices.try_iter().collect::<Vec<_>>(), [Notice::Due(timer)]);
    let mut timers = timers;
    // A due made after the restore sends through it too.
    let again = timers.at(Time(6), Timed::Check);
    let again_timer = again.timer();
    drop(again);
    assert_eq!(
        notices.try_iter().collect::<Vec<_>>(),
        [Notice::Due(again_timer)]
    );
}

#[test]
fn a_restored_held_key_is_sent_through_the_reducers_new_channel() {
    let (old, _old_notices) = channel();
    let key = HeldKey::new(KeySeq::new(3), old);
    let (restored, notices, _heard, _saved) = round_trip(&key);
    drop(restored);
    assert_eq!(
        notices.try_iter().collect::<Vec<_>>(),
        [Notice::Key(KeySeq::new(3))]
    );
}

#[test]
fn a_restored_open_pipe_dropped_undischarged_goes_to_the_supplied_stray() {
    let generation = PeerGeneration(request(4));
    let open = LaunchTicket::new(generation).launched(|_| {});
    let (restored, _notices, (strays, _answers), _saved) = round_trip(&open);
    assert_eq!(open.close(), generation);
    assert_eq!(*strays.lock().unwrap(), []);
    drop(restored);
    assert_eq!(*strays.lock().unwrap(), [generation]);
}

#[test]
fn a_restored_waiters_reply_answers_into_the_supplied_sink_by_its_number() {
    let saved = saved_form(|serializer| ().serialize(serializer)).expect("saved");
    let (notice, _notices) = channel();
    let (restoring, (_strays, answers)) = supplied();
    let reply = restored_form(&saved, notice, restoring, |deserializer| {
        <()>::deserialize(deserializer)?;
        answer::<serde_json::Error>(request(12))
    })
    .expect("restored");
    drop(reply);
    assert_eq!(
        *answers.lock().unwrap(),
        [(request(12), Answered::Abandoned)]
    );
}

/// A press, as a job holds it.
#[derive(Serialize, Deserialize)]
struct Press(#[serde(with = "super::held")] Pressed);

#[test]
fn a_press_is_restored_with_its_command_by_name() {
    let (restored, _notices, _heard, saved) = round_trip(&Press(Pressed::fixture()));
    assert_eq!(restored.0.command(), CommandName::Probe(0));
    assert!(saved.as_str().contains("Probe"), "{saved:?}");
}

/// The job of a command bound to no control, as Core's queue holds it.
#[derive(Debug, Serialize, Deserialize)]
struct Global(#[serde(with = "super::held")] Unbound);

#[test]
fn a_global_commands_job_is_restored_by_name_and_no_other_command_is() {
    let show = Pressed::stamped(&gui::COMMANDS[0], SayAllAtPress::NotRunning);
    let job = Global(Unbound::of(show).expect("bound to no control"));
    let (_restored, _notices, _heard, saved) = round_trip(&job);
    assert!(saved.as_str().contains("ShowGui"), "{saved:?}");
    let line = Pressed::stamped(&editable_text::COMMANDS[0], SayAllAtPress::NotRunning);
    let saved = saved_form(|serializer| Press(line).serialize(serializer)).expect("saved");
    let (notice, _notices) = channel();
    let refused = restored_form(&saved, notice, supplied().0, |deserializer| {
        Global::deserialize(deserializer)
    });
    let why = refused.expect_err("a caret key's").to_string();
    assert!(why.contains("is bound to a control"), "{why}");
}

#[test]
fn a_press_outside_a_save_or_a_restore_is_neither_saved_nor_made() {
    assert!(serde_json::to_string(&Press(Pressed::fixture())).is_err());
    let saved =
        saved_form(|serializer| Press(Pressed::fixture()).serialize(serializer)).expect("saved");
    let core = saved.as_str().split_once(r#""core":"#).expect("its root").1;
    let text = core.strip_suffix('}').expect("the form's end");
    assert!(serde_json::from_str::<Press>(text).is_err(), "{text}");
}

#[test]
fn a_reference_outside_a_save_has_no_saved_form() {
    let mut objects = HeldObjects::of(PeerGeneration(request(4)));
    let node = fixtures::node(9, 1).into_core(&mut objects.holding(None));
    let references = References {
        nodes: vec![node],
        objects,
    };
    assert!(serde_json::to_string(&references).is_err());
}
