//! Core saved at a quiet turn and restored: saved again, the same; stepped
//! on, the same as the Core it was saved from; and the quiet token refused
//! while anything is under way, for each reason.

mod filled;

use std::sync::Arc;
use std::time::Duration;

use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{Time, fixtures};

use super::APP;
use super::effects::{at, plan};
use super::focus::{entered, gained, held, live};
use super::inputs::{activated, ask, first, gains, joined, reacted};
use super::rig::{Did, Rig, stray};
use crate::machinery::harness::{ControlInput, Reply};
use crate::probe::{self, Job};
use crate::{Busy, Drain, Input, LaunchTicket, Pressed, Reducer, ReducerStart, Restoring, Saved};

/// What a test's restore supplies: the rig's stray, and a sink no test
/// reads.
pub(super) fn restoring() -> Restoring {
    Restoring::new(Arc::new(stray), Arc::new(|_, _| {}))
}

/// Core's saved form, at a quiet turn.
#[track_caller]
pub(super) fn saved(rig: &Rig) -> Saved {
    let quiet = rig.reducer.quiet().expect("Core is quiet");
    rig.reducer.core().save(quiet).expect("saved")
}

/// What keeps Core from being quiet.
#[track_caller]
fn busy(rig: &Rig) -> Vec<Busy> {
    let refused = rig.reducer.quiet().expect_err("Core is not quiet");
    refused.busy().to_vec()
}

#[test]
fn core_restored_at_a_quiet_turn_saves_the_same_and_goes_on_as_the_core_it_was_saved_from() {
    let mut kept = Rig::listening_with(&[APP]);
    first(&mut kept);
    let mut restored = Rig::listening_with(&[APP]);
    first(&mut restored);
    let saving = saved(&restored);
    let watched = r#""Watch":{"Focus""#;
    assert!(
        saving.as_str().contains(watched),
        "the focus's watch is saved"
    );
    assert_eq!(saved(&kept), saving, "two runs alike save alike");
    restored.reducer = Reducer::restore(&saving, restoring())
        .expect("restored")
        .into_parts()
        .0;
    assert_eq!(saved(&restored), saving);
    // The rest of a focus test, on both: a focus that joins the ancestry,
    // whose watch replaces the first's.
    for rig in [&mut kept, &mut restored] {
        let did = gains(rig, 4, (&[5], ReaderCrossingWalkEnd::Before(1)), 4);
        assert_eq!(did, joined(&[1], "c4"));
        assert_eq!(held(rig), live(3, Some(4), &[4, 5, 2, 3]));
        assert_eq!(reacted(rig), [entered(5), gained(4, true)]);
    }
    assert_eq!(saved(&restored), saved(&kept));
}

#[test]
fn a_job_queued_refuses_quiet() {
    let reducer = Reducer::new(Time(0), ReducerStart::of_test());
    let refused = reducer.quiet().expect_err("its first job is queued");
    assert_eq!(refused.busy(), [Busy::Queued]);
}

#[test]
fn a_job_asking_refuses_quiet_and_one_queued_behind_it_too() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    assert_eq!(busy(&rig), [Busy::Running, Busy::AwaitedByFront]);
    rig.step(Input::Probe(Job::new("second", |cx| ask(cx, APP, 2))))
        .nothing();
    assert_eq!(
        busy(&rig),
        [Busy::Running, Busy::Queued, Busy::AwaitedByFront]
    );
}

#[test]
fn a_job_asleep_refuses_quiet() {
    let mut rig = Rig::new();
    rig.probe(|mut cx| async move {
        cx.sleep(Duration::from_secs(1)).await;
        Ok(())
    })
    .nothing();
    assert_eq!(busy(&rig), [Busy::Running]);
}

#[test]
fn a_job_paused_under_a_pump_refuses_quiet() {
    let mut rig = Rig::with(&[APP]);
    let pumps = rig.probe(|mut cx| async move {
        cx.queue(Job::new("holding", |cx| ask(cx, APP, 1)));
        cx.drain(Drain::Flush(Pressed::fixture().may_flush())).await;
        Ok(())
    });
    assert_eq!(pumps, ["ask 40 Activate"]);
    assert_eq!(
        busy(&rig),
        [Busy::Paused, Busy::Running, Busy::AwaitedByFront]
    );
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
    assert!(rig.reducer.quiet().is_ok());
}

#[test]
fn a_records_request_refuses_quiet() {
    let mut rig = Rig::with(&[APP]);
    let calls = rig.does(move |cx| {
        cx.call(&at(APP, 1), plan().0, probe::answered)
            .keep(|core, call| core.features.probe.keep_call(Some(call)));
    });
    assert_eq!(calls, ["ask 40 Activate"]);
    assert_eq!(busy(&rig), [Busy::AwaitedByCall]);
}

#[test]
fn a_control_requests_read_refuses_quiet() {
    let mut rig = Rig::listening_with(&[APP]);
    let window = fixtures::window(1);
    let commit = move |core: &mut crate::Core| core.commit_focus_fixture(None, window);
    rig.change(commit).nothing();
    let dump = ControlInput::DumpTree {
        locations: false,
        reply: Reply::new(|_| {}),
    };
    assert_eq!(rig.step(Input::Control(dump)), ["ask 40 Read Subtree"]);
    assert_eq!(busy(&rig), [Busy::AwaitedByControl]);
}

#[test]
fn a_tests_watch_refuses_quiet() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.focus_app();
    assert_eq!(busy(&rig), [Busy::AwaitedByTestWatch]);
}

#[test]
fn core_outside_a_save_has_no_saved_form() {
    let rig = Rig::new();
    let core = rig.reducer.core();
    let mut text = Vec::new();
    let written = crate::Core::serialize(&core, &mut serde_json::Serializer::new(&mut text));
    assert!(written.is_err());
}

/// `twin`, made as `kept` was, takes the reducer restored with `supplied`
/// from what `kept` saves at this quiet turn, which holds each of `holds`:
/// the restored saves the same, and awaits each launch that `kept` does.
#[track_caller]
pub(super) fn restore_into(kept: &Rig, twin: &mut Rig, holds: &[&str], supplied: Restoring) {
    let saving = saved(kept);
    for held in holds {
        assert!(
            saving.as_str().contains(held),
            "{held} is not saved: {saving:?}"
        );
    }
    let restored = Reducer::restore(&saving, supplied).expect("restored");
    let (reducer, tickets) = restored.into_parts();
    twin.reducer = reducer;
    assert_eq!(saved(twin), saving, "saved again, the same");
    let launches = tickets.iter().map(|ticket| {
        let launch = ticket.downcast_ref::<LaunchTicket>();
        launch.expect("a launch's").generation()
    });
    let launches: Vec<_> = launches.collect();
    let pending: Vec<_> = kept.launches.keys().copied().collect();
    assert_eq!(launches, pending, "each launch still out is awaited");
}

/// What a step taken alike did on the kept and the restored, which is the
/// same: its lines.
#[track_caller]
pub(super) fn alike(kept: Did, restored: Did) -> Vec<String> {
    let lines = kept.lines.clone();
    assert_eq!(kept, lines);
    assert_eq!(restored, lines, "the restored did as the kept");
    drop((kept, restored));
    lines
}

/// What the kept and the restored decided and saw end, the same, and their
/// saved forms, when quiet, the same.
#[track_caller]
pub(super) fn ends_alike(kept: &mut Rig, restored: &mut Rig) {
    assert_eq!(restored.decided(), kept.decided());
    assert_eq!(restored.ended(), kept.ended());
    if kept.reducer.quiet().is_ok() {
        assert_eq!(saved(restored), saved(kept));
    }
}
