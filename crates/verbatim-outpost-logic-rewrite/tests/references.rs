//! What ends each object an outpost keeps, and how each is numbered
//! (`books/dev/src/reference/adr/0007-the-rewrite.md`, "Where state lives"): the
//! test is its Core and its workers.

// Test code may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]

mod served;

use served::{
    Did, Given, READING, Served, answered, chunks, element, focus, followed, found, gave, kept_by,
    kept_by_root, line, node_read, told,
};
use verbatim_model::{TextDetails, TextUnit};
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::batch::{
    BatchStep, Done, Earlier, Op, Point, ReadText, StepOutcome, StepPlace, Subject,
};
use verbatim_protocol::peer::{CancelReason, ReaderRef, UiaNode};

/// The focus, read by request 1 as the reading worker's first object,
/// followed as request 20, and 63 events of it told, which with the read's
/// answer fill Core's window of 64 unstepped messages.
fn filled() -> (Served, ReaderRef<UiaNode>) {
    let mut served = Served::new(0);
    let node = served.focused(1, kept_by(READING, 0));
    served.followed(20, &node);
    let property = EventKind::UiaPropertyChanged;
    for heard in 1..64 {
        served.heard(20, property);
        let release = gave(READING, Given::Release(0, 1));
        let did = [told(20, property, 0, followed()), release];
        assert_eq!(served.did(), did, "event {heard}");
        assert_eq!(served.release(), (vec![], vec!["document"]));
    }
    (served, node)
}

/// An answer gives Core the ids it names, each kept by the worker that
/// read it: here the node and where its line starts.
#[test]
fn an_answer_gives_core_the_ids_it_names() {
    let mut served = Served::new(0);
    let line_read = Op::ReadText(BatchStep::boxed(ReadText {
        subject: Subject::earlier(Earlier::fixture(StepPlace(0), None)),
        at: Point::Start,
        movement: None,
        unit: TextUnit::Line,
        count: 1,
        details: TextDetails::NONE,
        whole: false,
        trim: false,
        char_offset: false,
    }));
    served.send(1, vec![focus(), line_read]);
    assert_eq!(served.did(), [gave(READING, Given::Steps(1))]);
    let (node, start) = (kept_by(READING, 0), kept_by(READING, 1));
    // The worker released the ends of what it read as it answered the last
    // step, so it keeps only what the answer names.
    served.steps(1, vec![found(node), line(start, &[])]);
    let steps = vec![
        StepOutcome::Done(Done::Read(node_read(node))),
        StepOutcome::Done(Done::ReadText(chunks(start))),
    ];
    assert_eq!(served.did(), [answered(1, steps)]);
    assert_eq!(served.outpost.dump().ids, [(node, false), (start, false)]);
}

#[test]
fn a_cancelled_answer_that_waits_to_be_sent_releases_what_it_brought() {
    let (mut served, node) = filled();
    served.send(3, vec![focus()]);
    assert_eq!(served.did(), [gave(READING, Given::Steps(3))]);
    let focused = kept_by(READING, 1);
    served.steps(3, vec![found(focused)]);
    // Core has no room for its answer.
    assert_eq!(served.did(), []);
    let ids = [(node.id(), false), (focused, false)];
    assert_eq!(served.outpost.dump().ids, ids);
    served.cancel(3, CancelReason::Withdrawn);
    assert_eq!(served.did(), [gave(READING, Given::Release(1, 0))]);
    assert_eq!(served.release(), (vec![focused], vec![]));
    assert_eq!(served.outpost.dump().ids, [(node.id(), false)]);
}

#[test]
fn an_event_merged_into_a_newer_one_releases_its_element() {
    let (mut served, node) = filled();
    let caret = EventKind::UiaTextSelectionChanged;
    served.heard(20, caret);
    assert_eq!(served.did(), []);
    served.heard(20, caret);
    assert_eq!(served.did(), [gave(READING, Given::Release(0, 1))]);
    assert_eq!(served.release(), (vec![], vec!["document"]));
    served.hold(1, &[node.id()]);
    assert_eq!(served.did(), [told(20, caret, 0, element(1))]);
    let ids = [(node.id(), false), (kept_by_root(1), false)];
    assert_eq!(served.outpost.dump().ids, ids);
}

/// No two objects share an id: the root numbers the elements it keeps in
/// turn, and each worker that replaces an abandoned one has a number of
/// its own, which the ids of what it reads carry.
#[test]
fn kept_elements_and_replacing_workers_are_numbered_anew() {
    let mut served = Served::new(0);
    let node = served.focused(1, kept_by(READING, 0));
    served.followed(20, &node);
    let caret = EventKind::UiaTextSelectionChanged;
    for kept in [0, 1] {
        served.heard(20, caret);
        assert_eq!(served.did(), [told(20, caret, 0, element(kept))]);
    }
    let mut hung = None;
    for (number, reading, next) in [(3, 0, 1), (5, 1, 2), (7, 2, 3)] {
        served.send(number, vec![focus()]);
        assert_eq!(served.did(), [gave(reading, Given::Steps(number))]);
        // A worker's ids are its own: the reading worker's second object,
        // or a later worker's first.
        let focused = kept_by(reading, u64::from(reading == 0));
        served.steps(number, vec![found(focused)]);
        let read = StepOutcome::Done(Done::Read(node_read(focused)));
        assert_eq!(served.did(), [answered(number, vec![read])]);
        served.send(number + 1, vec![focus()]);
        assert_eq!(served.did(), [gave(reading, Given::Steps(number + 1))]);
        let running = served.job();
        served.cancel(number + 1, CancelReason::ForegroundStop);
        let stopped = [Did::Started(next), Did::Abandoned(reading)];
        assert_eq!(served.did(), stopped, "{number}");
        // The worker abandoned before ends as its late answer comes: the
        // focus it read last.
        if let Some((late, of, worker)) = hung.replace((running, number + 1, reading)) {
            let last = kept_by(worker, 1 + u64::from(worker == 0));
            served.ran(late, of, vec![found(last)]);
            let ended = [
                Did::Ended(worker),
                Did::Logged("an abandoned worker's answer"),
            ];
            assert_eq!(served.did(), ended, "{number}");
        }
    }
    let (late, of, worker) = hung.expect("the last worker abandoned");
    served.ran(late, of, vec![found(kept_by(worker, 1))]);
    let ended = [
        Did::Ended(worker),
        Did::Logged("an abandoned worker's answer"),
    ];
    assert_eq!(served.did(), ended);
    // Every object is lost with the worker that read it, but the root's.
    let ids = [
        (kept_by(0, 0), true),
        (kept_by(0, 1), true),
        (kept_by(1, 0), true),
        (kept_by(2, 0), true),
        (kept_by_root(0), false),
        (kept_by_root(1), false),
    ];
    assert_eq!(served.outpost.dump().ids, ids);
}
