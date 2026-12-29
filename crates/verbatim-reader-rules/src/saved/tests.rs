//! The saved forms' round trips, each with its records filled, and the
//! crew's quiet token: a restored record saves to the same bytes and goes
//! on as the one saved.

use std::collections::BTreeSet;
use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};
use verbatim_model::EditSelection;
use verbatim_model::objects::HeldIds;
use verbatim_protocol::peer::batch::{Batch, BatchStep, Op, Read, ReadSet};
use verbatim_protocol::peer::fixtures::{TRACE, focus_subject, request, text, window};
use verbatim_protocol::peer::{
    CancelReason, FromOutpost, Handled, HeldView, Id, Keeper, Outcome as Ending, Position, Spent,
    WINDOW,
};
use verbatim_windows_calls::object::ObjectId;

use super::{NotQuiet, Saved, restore, restore_part, saving};
use crate::arena::{Arena, Held, HeldObject, Lent, Node, WindowNode};
use crate::crew::WorkerId;
use crate::ids::{Ids, Released};
use crate::platform::{MsaaObject, ReplayMayBlock, UnopenedElement};
use crate::reader::Reader;
use crate::run::Run;
use crate::scripted::Apis;
use crate::values::Object;
use crate::worker::{Job, Outcome};

type Outpost = Reader<String, FromOutpost>;

/// Where a test's elements stray: nowhere, as none holds anything.
fn forget(_: String) {}

fn unopened(name: &str) -> UnopenedElement<String> {
    UnopenedElement::straying(name.to_owned(), forget)
}

fn run(number: u64) -> Run {
    let read = Read {
        subject: focus_subject(),
        set: ReadSet::new(),
    };
    let batch = Batch::new(vec![Op::Read(BatchStep::boxed(read))], Vec::new()).expect("one step");
    Run::new(
        request(number),
        None,
        batch,
        TRACE,
        verbatim_protocol::peer::fixtures::held_rules(),
        crate::node::AnswerPrograms::default(),
    )
}

fn saved_reader(reader: &Outpost) -> Saved {
    reader.crew.quiet().expect("quiet");
    saving(|serializer| reader.serialize(serializer)).expect("saved")
}

fn restored_reader(saved: &Saved) -> Outpost {
    restore(saved, forget, |deserializer| {
        Outpost::deserialize(deserializer)
    })
    .expect("restored")
}

/// A quiet reader with every record its saved form holds: a post, a
/// worker abandoned to a call, an element kept with the root and lent, an
/// object its worker keeps and one lost, and more messages than the window
/// over what Core has stepped, the rest waiting in the outbox.
fn filled() -> Outpost {
    let mut reader = Outpost::default();
    let slot = reader.crew.open();
    reader.crew.give(slot, Job::Steps(run(1)));
    reader.finish();
    reader.cancel(request(1), CancelReason::ForegroundStop);
    reader.finish();
    let kept = reader
        .ids
        .keep(slot, Lent::new(unopened("lent"), window(7)), None);
    let _held = reader.ids.hold(kept);
    let worker = reader.crew.worker(slot).expect("its new worker");
    let at = (slot, Some(worker));
    reader
        .ids
        .bring(at, (Id::mint(Keeper::Worker(worker), 0), Some(window(8))));
    let lost = Id::mint(Keeper::Worker(WorkerId::mint(0)), 0);
    reader.ids.bring((slot, None), (lost, Some(window(9))));
    for number in 2..=WINDOW + 3 {
        reader.end(request(number), Ending::Ended, Spent::NoWorker);
    }
    reader.finish();
    reader
}

/// A quiet reader's saved form restores to a reader that saves to the same
/// bytes, holds the same ids and abandoned worker, and goes on alike: the
/// messages that waited go once Core has stepped those before them, and a
/// new job goes to the same worker.
#[test]
fn a_quiet_readers_saved_form_restores_and_goes_on_alike() {
    let mut reader = filled();
    let saved = saved_reader(&reader);
    let mut restored = restored_reader(&saved);
    assert_eq!(saved_reader(&restored), saved);
    assert_eq!(restored.vitals().abandoned, 1);
    assert_eq!(text(&restored.dump()), text(&reader.dump()));
    let handled = Position(NonZeroU64::new(WINDOW).expect("a position"));
    let view = HeldView {
        handled: Handled::Through(handled),
        ids: BTreeSet::new(),
    };
    for each in [&mut reader, &mut restored] {
        each.held(&view);
        let slot = each.crew.open();
        each.crew.give(slot, Job::Steps(run(99)));
    }
    let (went, restored_went) = (text(&reader.finish()), text(&restored.finish()));
    assert!(went.contains("Job("), "{went}");
    assert_eq!(restored_went, went);
}

/// The crew gives its token only when no post holds a job, running or
/// waiting, and no effect waits; an abandoned worker, at no post, does not
/// keep it from being quiet.
#[test]
fn the_crew_is_quiet_only_with_no_job_at_a_post() {
    let mut reader = Outpost::default();
    let slot = reader.crew.open();
    assert_eq!(reader.crew.quiet().err(), Some(NotQuiet::Effects));
    reader.finish();
    assert!(reader.crew.quiet().is_ok());
    reader.crew.give(slot, Job::Steps(run(1)));
    assert_eq!(reader.crew.quiet().err(), Some(NotQuiet::Job), "waiting");
    reader.finish();
    assert_eq!(reader.crew.quiet().err(), Some(NotQuiet::Job), "running");
    reader.cancel(request(1), CancelReason::ForegroundStop);
    reader.finish();
    assert_eq!(reader.vitals().abandoned, 1);
    assert!(reader.crew.quiet().is_ok(), "abandoned at no post");
    let worker = reader.crew.worker(slot).expect("its new worker");
    reader.crew.give(slot, Job::Release(Vec::new(), Vec::new()));
    reader.finish();
    assert_eq!(reader.crew.quiet().err(), Some(NotQuiet::Job), "releasing");
    assert!(reader.crew.completed(worker, Outcome::Done).is_some());
    reader.finish();
    assert!(reader.crew.quiet().is_ok());
}

/// An element on its way, as a release waiting holds it, is restored with
/// the restore's stray; outside a restore, a record holding a lent element
/// is refused, so no lent element is made but by a restore.
#[test]
fn elements_on_their_way_are_restored_only_by_a_restore() {
    let released = Released::Lent(unopened("released"));
    let saved = saving(|serializer| released.serialize(serializer)).expect("saved");
    let read: Released<String> = restore(&saved, forget, |deserializer| {
        Released::deserialize(deserializer)
    })
    .expect("restored");
    let again = saving(|serializer| read.serialize(serializer)).expect("saved again");
    assert_eq!(again, saved);
    let missing = restore_part(&saved, |deserializer| {
        Released::<String>::deserialize(deserializer)
    });
    assert!(missing.is_err(), "restored with no stray");

    let mut ids = Ids::default();
    let slot = Outpost::default().crew.open();
    let kept = ids.keep(slot, Lent::new(unopened("lent"), window(7)), None);
    let _held = ids.hold(kept);
    let saved = saving(|serializer| ids.serialize(serializer)).expect("saved");
    let outside = serde_json::from_str::<Ids<String>>(saved.as_str());
    assert!(outside.is_err(), "{outside:?}");
}

fn id(n: u32) -> ObjectId {
    format!("o2.{n}").parse().expect("an object id")
}

/// A worker's arena, with an object of each kind it keeps, saves each as
/// its recording id and restores to an arena that saves to the same bytes;
/// another worker's part is refused.
#[test]
fn a_workers_arena_restores_to_the_same_bytes() {
    let worker = WorkerId::mint(4);
    let mut arena = Arena::<Apis>::new(worker, ReplayMayBlock);
    let held = HeldIds {
        event: None,
        held_child: 3,
    };
    let msaa = MsaaObject::held(id(2), held, b"identity".to_vec());
    let real = |class: &str| crate::platform::RealClass {
        class: verbatim_model::class::Class::of(class),
        control_id: 7,
    };
    let kept = [
        Held::Object(HeldObject::Node(Node::lent(id(1), window(3)))),
        Held::Object(HeldObject::Node(Node::read(
            Object::Msaa(msaa),
            window(4),
            real("Button"),
        ))),
        Held::Object(HeldObject::Window(WindowNode {
            window: window(5),
            class: real("Edit"),
        })),
        Held::Object(HeldObject::Plain(window(6))),
        Held::Point {
            at: id(3),
            text: "text".to_owned(),
        },
        Held::Selection {
            range: id(6),
            start: id(4),
            end: id(5),
        },
        Held::EditPoint {
            at: 2,
            text: "edit".to_owned(),
        },
        Held::EditSelection(EditSelection { start: 1, end: 4 }),
    ];
    for each in kept {
        arena.keep(each);
    }
    let saved = saving(|serializer| arena.form().serialize(serializer)).expect("saved");
    let restored = restore_part(&saved, |deserializer| {
        Arena::<Apis>::restore(
            worker,
            ReplayMayBlock,
            Deserialize::deserialize(deserializer)?,
        )
    })
    .expect("restored");
    let again = saving(|serializer| restored.form().serialize(serializer)).expect("saved again");
    assert_eq!(again, saved);
    assert_eq!(text(&restored), text(&arena));
    let other = restore_part(&saved, |deserializer| {
        Arena::<Apis>::restore(
            WorkerId::mint(5),
            ReplayMayBlock,
            Deserialize::deserialize(deserializer)?,
        )
    });
    assert!(other.is_err(), "another worker's part");
}
