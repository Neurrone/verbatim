//! When an outpost looks for a caret key's effect, what an event of the
//! text changes of that, and how a batch that waits at the root is
//! answered, cancelled and lost: the test is its Core and its workers.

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
    Did, Given, NEXT, READING, Served, answered, chunks, element, focus, followed, found, gave,
    idle, kept_by, line, missing, node_read, read, told, wait, waited,
};
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{
    BatchStep, Check, Condition, Done, Missing, Op, Point, ReadText, Related, Relation, StepHolds,
    StepOutcome, StepPlace, Subject, Waited,
};
use verbatim_model::peer::{CancelReason, IdRef, Node, OutpostAsk, Time};
use verbatim_model::{TextDetails, TextUnit};
use verbatim_reader_rules_rewrite::worker::Look;

/// The first look, and each before its word is compared.
const FIRST: Look = Look {
    word: false,
    last: false,
};

/// A look that compares the word at the caret.
const WORD: Look = Look {
    word: true,
    last: false,
};

/// A wait of request 3, begun at `at`, for a key's effect on `node`, which
/// compares its word when `word` is given; its first look, at once, shows
/// no effect.
fn watching(served: &mut Served, node: &IdRef<Node>, at: u64, word: Option<&str>) {
    served.now = at;
    served.send(3, vec![wait(Subject::from(node), node.id(), word)]);
    assert_eq!(served.did(), [gave(READING, Given::Look(3))]);
    assert_eq!(served.outpost.next_due(), None);
    served.look(3, FIRST, vec![]);
    assert_eq!(served.did(), []);
    assert_eq!(served.outpost.next_due(), Some(Time(at + 10_000)));
}

/// The focus, read by request 1, followed as request 20, and watched by
/// request 3 from `at`.
fn watched(at: u64, word: Option<&str>) -> (Served, IdRef<Node>) {
    let mut served = Served::new(0);
    let node = served.focused(1, kept_by(READING, 0));
    served.followed(20, &node);
    watching(&mut served, &node, at, word);
    (served, node)
}

/// A caret key's wait looks at once, then at each interval while the key
/// shows no effect, and the steps after it run once it shows.
#[test]
fn a_caret_wait_looks_at_once_then_each_interval_until_its_effect_shows() {
    let mut served = Served::new(1_000_400);
    let node = served.focused(1, kept_by(READING, 0));
    let steps = vec![wait(Subject::from(&node), node.id(), None), read(&node)];
    served.send(2, steps);
    assert_eq!(served.did(), [gave(READING, Given::Look(2))]);
    served.look(2, FIRST, vec![]);
    assert_eq!(served.did(), []);
    // No effect shows, so it looks again an interval later.
    assert_eq!(served.outpost.next_due(), Some(Time(1_010_400)));
    served.now = 1_010_399;
    served.input(verbatim_outpost_logic_rewrite::Input::Due);
    assert_eq!(served.did(), []);
    served.now = 1_010_400;
    served.input(verbatim_outpost_logic_rewrite::Input::Due);
    assert_eq!(served.did(), [gave(READING, Given::Look(2))]);
    served.look(2, FIRST, vec![]);
    assert_eq!(served.did(), []);
    assert_eq!(served.outpost.next_due(), Some(Time(1_020_400)));
    served.now = 1_020_400;
    served.input(verbatim_outpost_logic_rewrite::Input::Due);
    assert_eq!(served.did(), [gave(READING, Given::Look(2))]);
    let again = kept_by(READING, 1);
    served.look(2, FIRST, vec![waited(Waited::Effect), found(again)]);
    let effect = StepOutcome::Done(Done::WaitForCaret(Waited::Effect));
    let read = StepOutcome::Done(Done::Read(node_read(again)));
    assert_eq!(served.did(), [answered(2, vec![effect, read])]);
    assert_eq!(served.outpost.next_due(), None);
}

/// A second wait of a batch, after the first saw its effect, looks at once
/// as the first did.
#[test]
fn a_second_wait_of_a_batch_looks_at_once() {
    let mut served = Served::new(4_000_000);
    let node = served.focused(1, kept_by(READING, 0));
    served.now = 5_000_000;
    let wait = || wait(Subject::from(&node), node.id(), None);
    served.send(3, vec![wait(), wait()]);
    assert_eq!(served.did(), [gave(READING, Given::Look(3))]);
    // The worker stops at the second wait, which the root answers.
    served.look(3, FIRST, vec![waited(Waited::Effect)]);
    assert_eq!(served.did(), [gave(READING, Given::Look(3))]);
    served.look(3, FIRST, vec![waited(Waited::Effect)]);
    let effect = || StepOutcome::Done(Done::WaitForCaret(Waited::Effect));
    assert_eq!(served.did(), [answered(3, vec![effect(), effect()])]);
    assert_eq!(served.outpost.next_due(), None);
}

/// A wait compares its word 30 ms after it began, and its last look is at
/// its bound, counted from its start.
#[test]
fn a_watchs_bound_is_counted_from_its_start() {
    let mut served = Served::new(0);
    let node = served.focused(1, kept_by(READING, 0));
    watching(&mut served, &node, 500_000, Some("one "));
    served.now = 590_000;
    served.input(verbatim_outpost_logic_rewrite::Input::Due);
    assert_eq!(served.did(), [gave(READING, Given::Look(3))]);
    served.look(3, WORD, vec![]);
    assert_eq!(served.did(), []);
    assert_eq!(served.outpost.next_due(), Some(Time(600_000)));
    served.now = 600_000;
    served.input(verbatim_outpost_logic_rewrite::Input::Due);
    assert_eq!(served.did(), [gave(READING, Given::Look(3))]);
    let last = Look {
        word: true,
        last: true,
    };
    served.look(3, last, vec![waited(Waited::Bound)]);
    let bound = StepOutcome::Done(Done::WaitForCaret(Waited::Bound));
    assert_eq!(served.did(), [answered(3, vec![bound])]);
    assert_eq!(served.outpost.next_due(), None);
}

/// A caret wait waits at the root between its looks, so its worker reads
/// another batch, which hangs. When Core stops that one, the worker is
/// abandoned to its call with every object it read, which is lost, and the
/// wait's next look goes to the worker that replaces it
/// (`docs/design/rewrite/design.md`, "References and held views").
#[test]
fn an_abandoned_workers_elements_are_lost_to_a_wait_at_the_root() {
    let mut served = Served::new(0);
    let first = kept_by(READING, 0);
    let node = served.focused(1, first);
    served.now = 500_000;
    let result = || Subject::Result(StepPlace(0));
    let steps = vec![
        focus(),
        wait(result(), node.id(), Some("one ")),
        read(result()),
    ];
    served.send(2, steps);
    assert_eq!(served.did(), [gave(READING, Given::Steps(2))]);
    // Its focus is read, and its first look shows no effect, so it waits
    // at the root for its next.
    let focused = kept_by(READING, 1);
    served.steps(2, vec![found(focused)]);
    assert_eq!(served.did(), [gave(READING, Given::Look(2))]);
    served.look(2, FIRST, vec![]);
    assert_eq!(served.did(), []);
    assert_eq!(served.outpost.next_due(), Some(Time(510_000)));
    served.send(3, vec![focus()]);
    assert_eq!(served.did(), [gave(READING, Given::Steps(3))]);
    let hung = served.job();
    served.cancel(3, CancelReason::ForegroundStop);
    assert_eq!(served.did(), [Did::Started(NEXT), Did::Abandoned(READING)]);
    assert_eq!(served.outpost.dump().ids, [(first, true)]);
    served.now = 510_000;
    served.input(verbatim_outpost_logic_rewrite::Input::Due);
    assert_eq!(served.did(), [gave(NEXT, Given::Look(2))]);
    // The new worker has none of the objects the wait names.
    let gone = || missing(Missing::Object);
    served.look(2, FIRST, vec![gone(), gone()]);
    let read = StepOutcome::Done(Done::Read(node_read(focused)));
    let gone = || StepOutcome::NotThere(Missing::Object);
    assert_eq!(served.did(), [answered(2, vec![read, gone(), gone()])]);
    // What its answer names is lost with the worker that read it.
    assert_eq!(served.outpost.dump().ids, [(first, true), (focused, true)]);
    served.ran(hung, 3, vec![found(kept_by(READING, 2))]);
    assert_eq!(
        served.did(),
        [
            Did::Ended(READING),
            Did::Logged("an abandoned worker's answer")
        ]
    );
}

/// An event of the watched node's text, caret or content, soon after the
/// key brings the next look forward, which compares the word at once; an
/// event of another kind does not.
#[test]
fn an_event_of_the_texts_caret_or_content_brings_the_next_look_forward() {
    let (mut served, _) = watched(100_000, Some("no word of the line"));
    served.now = 101_000;
    let property = EventKind::UiaPropertyChanged;
    served.heard(20, property);
    let release = || gave(READING, Given::Release(0, 1));
    assert_eq!(
        served.did(),
        [told(20, property, 101_000, followed()), release()]
    );
    assert_eq!(served.release(), (vec![], vec!["document"]));
    assert_eq!(served.outpost.next_due(), Some(Time(110_000)));
    let changed = EventKind::UiaTextChanged;
    served.heard(20, changed);
    assert_eq!(
        served.did(),
        [told(20, changed, 101_000, followed()), release()]
    );
    // The look is given once the release before it is done.
    assert_eq!(served.release(), (vec![], vec!["document"]));
    assert_eq!(served.did(), [gave(READING, Given::Look(3))]);
    served.look(3, WORD, vec![waited(Waited::Effect)]);
    let effect = StepOutcome::Done(Done::WaitForCaret(Waited::Effect));
    assert_eq!(served.did(), [answered(3, vec![effect])]);
    assert_eq!(served.outpost.next_due(), None);
}

#[test]
fn an_event_of_another_followed_node_brings_no_look_forward() {
    let mut served = Served::new(0);
    let parent = Op::Related(BatchStep::boxed(Related {
        subject: Subject::Result(StepPlace(0)),
        relation: Relation::Parent,
        set: Vec::new(),
    }));
    served.send(5, vec![focus(), parent]);
    assert_eq!(served.did(), [gave(READING, Given::Steps(5))]);
    let (node, above) = (kept_by(READING, 0), kept_by(READING, 1));
    let reached = served::Step::done(Done::Related(vec![node_read(above)]), vec![above]);
    served.steps(5, vec![found(node), reached]);
    let steps = vec![
        StepOutcome::Done(Done::Read(node_read(node))),
        StepOutcome::Done(Done::Related(vec![node_read(above)])),
    ];
    assert_eq!(served.did(), [answered(5, steps)]);
    let (node, above) = (served::reference(node), served::reference(above));
    served.followed(21, &above);
    served.followed(20, &node);
    watching(&mut served, &node, 100_000, Some("one "));
    served.now = 101_000;
    let changed = EventKind::UiaTextChanged;
    served.heard(21, changed);
    let release = || gave(READING, Given::Release(0, 1));
    assert_eq!(
        served.did(),
        [told(21, changed, 101_000, followed()), release()]
    );
    assert_eq!(served.release(), (vec![], vec!["document"]));
    assert_eq!(served.outpost.next_due(), Some(Time(110_000)));
    served.heard(20, changed);
    assert_eq!(
        served.did(),
        [told(20, changed, 101_000, followed()), release()]
    );
    assert_eq!(served.release(), (vec![], vec!["document"]));
    assert_eq!(served.did(), [gave(READING, Given::Look(3))]);
    served.look(3, WORD, vec![]);
    assert_eq!(served.did(), []);
    assert_eq!(served.outpost.next_due(), Some(Time(111_000)));
}

/// Each caret event of the watched node brings the next look forward, its
/// element kept as another object each time, while the node's follow lasts
/// past another read of the focus.
#[test]
fn each_caret_event_of_the_watched_node_brings_a_look_forward() {
    let (mut served, _) = watched(100_000, Some("one "));
    served.now = 101_000;
    served.send(4, vec![focus()]);
    assert_eq!(served.did(), [gave(READING, Given::Steps(4))]);
    let again = kept_by(READING, 1);
    served.steps(4, vec![found(again)]);
    let read = StepOutcome::Done(Done::Read(node_read(again)));
    assert_eq!(served.did(), [answered(4, vec![read])]);
    let caret = EventKind::UiaTextSelectionChanged;
    for (kept, now) in [(0, 102_000), (1, 103_000)] {
        served.now = now;
        served.heard(20, caret);
        let did = [
            told(20, caret, now, element(kept)),
            gave(READING, Given::Look(3)),
        ];
        assert_eq!(served.did(), did, "{now}");
        served.look(3, WORD, vec![]);
        assert_eq!(served.did(), [], "{now}");
        assert_eq!(served.outpost.next_due(), Some(Time(now + 10_000)));
    }
}

#[test]
fn a_watch_cancelled_between_two_looks_releases_what_its_batch_kept() {
    let mut served = Served::new(0);
    let node = served.focused(1, kept_by(READING, 0));
    served.send(
        2,
        vec![focus(), wait(Subject::from(&node), node.id(), None)],
    );
    assert_eq!(served.did(), [gave(READING, Given::Steps(2))]);
    let focused = kept_by(READING, 1);
    served.steps(2, vec![found(focused)]);
    assert_eq!(served.did(), [gave(READING, Given::Look(2))]);
    served.look(2, FIRST, vec![]);
    assert_eq!(served.did(), []);
    assert_eq!(served.outpost.next_due(), Some(Time(10_000)));
    served.cancel(2, CancelReason::Withdrawn);
    assert_eq!(served.did(), [gave(READING, Given::Release(1, 0))]);
    assert_eq!(served.release(), (vec![focused], vec![]));
    assert_eq!(served.outpost.next_due(), None);
    assert_eq!(served.did(), []);
}

#[test]
fn a_barrier_waits_for_a_caret_watch() {
    let (mut served, _) = watched(100_000, Some("no word of the line"));
    served.ask_for(4, OutpostAsk::Barrier);
    assert_eq!(served.did(), []);
    served.now = 101_000;
    let changed = EventKind::UiaTextChanged;
    served.heard(20, changed);
    let release = gave(READING, Given::Release(0, 1));
    assert_eq!(
        served.did(),
        [told(20, changed, 101_000, followed()), release]
    );
    assert_eq!(served.release(), (vec![], vec!["document"]));
    assert_eq!(served.did(), [gave(READING, Given::Look(3))]);
    served.look(3, WORD, vec![waited(Waited::Effect)]);
    let effect = StepOutcome::Done(Done::WaitForCaret(Waited::Effect));
    assert_eq!(served.did(), [answered(3, vec![effect]), idle(4)]);
}

/// A batch whose last step is a caret wait its condition skips is answered
/// at the root, which gives the worker that read it the release of what
/// the batch read and its answer does not name: here, the ends of the
/// line's text (`docs/design/rewrite/design.md`, "References and held
/// views").
#[test]
fn a_batch_the_root_answers_releases_what_its_answer_does_not_name() {
    let mut served = Served::new(0);
    let node = served.focused(1, kept_by(READING, 0));
    let first = || Subject::Result(StepPlace(0));
    let mut skipped = BatchStep::boxed(served::wait_step(first(), node.id(), None));
    // It waits only when no focus was found, and one is.
    skipped.when = Some(Condition {
        test: StepHolds {
            on: StepPlace(0),
            check: Check::Found,
        },
        negated: true,
    });
    let line_read = Op::ReadText(BatchStep::boxed(ReadText {
        subject: first(),
        at: Point::Start,
        movement: None,
        unit: TextUnit::Line,
        count: 1,
        details: TextDetails::NONE,
        whole: false,
        trim: false,
        char_offset: false,
    }));
    served.send(2, vec![focus(), line_read, Op::WaitForCaret(skipped)]);
    assert_eq!(served.did(), [gave(READING, Given::Steps(2))]);
    let (focused, start) = (kept_by(READING, 1), kept_by(READING, 2));
    let ends = [kept_by(READING, 3), kept_by(READING, 4)];
    served.steps(2, vec![found(focused), line(start, &ends)]);
    let steps = vec![
        StepOutcome::Done(Done::Read(node_read(focused))),
        StepOutcome::Done(Done::ReadText(chunks(start))),
        StepOutcome::Skipped,
    ];
    let release = gave(READING, Given::Release(2, 0));
    assert_eq!(served.did(), [answered(2, steps), release]);
    assert_eq!(served.release(), (ends.to_vec(), vec![]));
    let ids = [
        (kept_by(READING, 0), false),
        (focused, false),
        (start, false),
    ];
    assert_eq!(served.outpost.dump().ids, ids);
}

/// A terminal's change is told as the node its follow follows, whose
/// screen Core reads, and its element is released.
#[test]
fn a_terminals_change_is_told_as_its_followed_node() {
    let mut served = Served::new(0);
    let node = served.focused(1, kept_by(READING, 0));
    served.followed(20, &node);
    let terminal = EventKind::TerminalChanged;
    served.now = 2_000_000;
    served.heard(20, terminal);
    let release = gave(READING, Given::Release(0, 1));
    let node = verbatim_model::peer::Told::Node(node);
    assert_eq!(served.did(), [told(20, terminal, 2_000_000, node), release]);
    assert_eq!(served.release(), (vec![], vec!["document"]));
}
