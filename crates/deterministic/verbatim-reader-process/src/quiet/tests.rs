//! The saved forms' round trips, each with its records filled, and the
//! crew's quiet token: a restored record saves to the same bytes and goes
//! on as the one saved.

use std::collections::BTreeSet;
use std::num::NonZeroU64;

use serde::{Deserialize, Serialize, Serializer};
use verbatim_protocol::peer::batch::{Batch, BatchStep, Op, Read, ReadSet};
use verbatim_protocol::peer::fixtures::{focus_subject, request, text, window};
use verbatim_protocol::peer::{
    CancelReason, Failure, FromOutpost, Handled, HeldView, Id, Keeper, Outcome as Ending, Position,
    Spent, WINDOW,
};
use verbatim_rule_types::RulesGeneration;

use crate::crew::WorkerId;
use crate::ids::{Ids, Released};
use crate::job::{Job, Outcome};
use crate::quiet::{NotQuiet, Quiet, Quiets, Saves as _, Scoped};
use crate::reader::Reader;
use verbatim_reading::arena::{Lent, ReadIn};
use verbatim_reading::platform::UnopenedElement;
use verbatim_reading::run::Run;
use verbatim_reading::saved::{Saved, restore, restore_part, saving};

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
    Run::of_test(number, batch)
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
    let kept = reader.ids.keep(
        slot,
        Lent::of_kept(unopened("lent"), &ReadIn::of_test(window(7))),
        None,
    );
    let _held = reader.ids.hold(kept);
    let worker = reader.crew.worker(slot).expect("its new worker");
    let at = (slot, Some(worker));
    reader.ids.bring(
        at,
        (
            Id::mint(Keeper::Worker(worker), 0),
            Some(ReadIn::of_test(window(8))),
        ),
    );
    let lost = Id::mint(Keeper::Worker(WorkerId::mint(0)), 0);
    reader
        .ids
        .bring((slot, None), (lost, Some(ReadIn::of_test(window(9)))));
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

/// A root of a test's, which is always quiet.
#[derive(Serialize)]
#[serde(remote = "Self")]
struct Root {
    #[serde(with = "crate::quiet::scope")]
    scoped: Scoped,
}

impl Quiets for Root {
    fn quiet(&self) -> Result<Quiet<'_>, NotQuiet> {
        Ok(Quiet::minted())
    }

    fn write<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Self::serialize(self, serializer)
    }
}

/// A root is written only by [`Saves::saved`], which asks that it is quiet: not in the
/// save of another record, and not after its own save has ended.
#[test]
fn a_root_is_written_only_by_its_own_save() {
    let root = Root {
        scoped: Scoped::default(),
    };
    let within_another = || saving(|serializer| root.write(serializer));
    assert!(within_another().is_err(), "before its save");
    assert!(root.saved().expect("quiet").is_ok());
    assert!(within_another().is_err(), "after its save");
}

/// A batch its worker gave back is read back only by a restore, since its outcomes name
/// windows that its root keeps as read in ([`ReadIn`]).
#[test]
fn a_run_is_read_back_only_by_a_restore() {
    let mut began = run(1);
    began.fail_next(Failure::Defect);
    let saved = saving(|serializer| began.returned().serialize(serializer)).expect("saved");
    let read = restore_part(&saved, |deserializer| {
        Run::<RulesGeneration>::deserialize(deserializer)
    });
    assert!(read.is_ok(), "{read:?}");
    let outside = serde_json::from_str::<Run<RulesGeneration>>(saved.as_str());
    assert!(outside.is_err(), "{outside:?}");
}

/// The window an object its worker keeps was read in is read back only by a restore.
#[test]
fn a_window_read_in_is_read_back_only_by_a_restore() {
    let mut ids = Ids::<String>::default();
    let slot = Outpost::default().crew.open();
    let id = Id::mint(Keeper::Worker(WorkerId::mint(0)), 0);
    ids.bring(
        (slot, Some(WorkerId::mint(0))),
        (id, Some(ReadIn::of_test(window(7)))),
    );
    let saved = saving(|serializer| ids.serialize(serializer)).expect("saved");
    let read = restore_part(&saved, |deserializer| {
        Ids::<String>::deserialize(deserializer)
    });
    assert_eq!(
        read.expect("restored")
            .window(id)
            .map(|window| window.handle),
        Some(window(7).handle)
    );
    let outside = serde_json::from_str::<Ids<String>>(saved.as_str());
    assert!(outside.is_err(), "{outside:?}");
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
    let kept = ids.keep(
        slot,
        Lent::of_kept(unopened("lent"), &ReadIn::of_test(window(7))),
        None,
    );
    let _held = ids.hold(kept);
    let saved = saving(|serializer| ids.serialize(serializer)).expect("saved");
    let outside = serde_json::from_str::<Ids<String>>(saved.as_str());
    assert!(outside.is_err(), "{outside:?}");
}
