//! The reads of a focus, a caret key, a review key, say-all and terminal
//! output, made by an outpost over the readers' world
//! (`verbatim-reader-rules-rewrite`'s `tests/worlds/readers.jsonl`), which
//! was written by hand, not recorded.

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

use served::{Served, focus, read_text, shape};
use verbatim_model::batch::EffectTest;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::Sealed;
use verbatim_model::peer::batch::{
    Ancestors, Ancestry, BatchStep, Candidates, Caret, CaretWait, Check, Chunks, Condition as When,
    Done, Holds, IsOneOf, Known, Missing, Move, Op, Point, PointOf, Read, Redirect, Related,
    Relation, Select, StepHolds, StepOutcome, StepPlace, Subject, TextCondition, Verdict, Visible,
    WaitForCaret, Waited, WalkEnd, WindowOf,
};
use verbatim_model::peer::fixtures::{request, text};
use verbatim_model::peer::{
    Answer, Ask, CancelReason, FromOutpost, NamesIds, NonEmpty, Outcome, OutpostAsk, OutpostResult,
    Time, ToAssignedOutpost, Told,
};
use verbatim_model::property::{PropertyId, PropertyValue, PropertyValues, TextSummary};
use verbatim_model::request::{HeldIds, MsaaIds, ProviderAnswer};
use verbatim_model::{Backend, Role, TextMovement, TextUnit, WindowHandle};
use verbatim_outpost_logic_rewrite::Input;
use verbatim_reader_rules_rewrite::bench::{Bench, Did, Given};
use verbatim_reader_rules_rewrite::platform::{Condition, Platform, Walk};
use verbatim_world::format::{Action, ElementId, Span};
use verbatim_world::{Deed, SimTime};

fn texts(chunks: &Chunks) -> Vec<&str> {
    chunks
        .chunks
        .iter()
        .map(|chunk| chunk.text.as_str())
        .collect()
}

fn value(values: &PropertyValues, id: PropertyId) -> Option<&PropertyValue> {
    values.answer(id)?.value.as_ref()
}

fn caret(subject: Subject) -> Op {
    Op::Caret(BatchStep::boxed(Caret {
        subject,
        adopt: None,
        char_offset: true,
    }))
}

#[test]
fn a_focus_is_read_with_its_ancestors() {
    let mut served = Served::new(0);
    let set = vec![PropertyId::Name, PropertyId::Role];
    let steps = vec![
        Op::Read(BatchStep::boxed(Read {
            subject: Subject::Focus(Sealed::fixture()),
            set: set.clone(),
        })),
        Op::Ancestors(BatchStep::boxed(Ancestors {
            subject: Subject::Result(StepPlace(0)),
            set,
            until: Vec::new(),
            depth: 8,
            include_subject: false,
            verdicts: Vec::new(),
        })),
    ];
    let done = served.ask(1, steps);
    let [Done::Read(read), Done::Ancestors(above)] = done.as_slice() else {
        panic!("{done:?}");
    };
    let role = |values| value(values, PropertyId::Role).cloned();
    let name = |values| value(values, PropertyId::Name).cloned();
    let text = |text: &str| Some(PropertyValue::Text(text.to_owned()));
    assert_eq!(name(&read.values), text("Text editor"));
    assert_eq!(
        role(&read.values),
        Some(PropertyValue::Role(Role::Document))
    );
    assert_eq!(read.window.top_level, WindowHandle(30));
    let names: Vec<_> = above
        .ancestors
        .iter()
        .map(|above| name(&above.values))
        .collect();
    assert_eq!(names, [text("fruit - Notepad")]);
    assert_eq!(above.end, WalkEnd::Top);
    served.bench.no_misses();
}

#[test]
fn a_caret_key_is_read_once_its_effect_shows() {
    let mut served = Served::new(900_000);
    let line = |place| {
        read_text(
            Subject::Result(place),
            Point::Of(StepPlace(1), PointOf::Caret),
        )
    };
    let first = StepPlace(0);
    let steps = vec![focus(), caret(Subject::Result(first)), line(first)];
    let done = served.ask(1, steps);
    let [Done::Read(node), Done::Caret(start), Done::ReadText(before)] = done.as_slice() else {
        panic!("{done:?}");
    };
    assert_eq!(start.char_offset, Some(0));
    assert_eq!(texts(before), ["one two\r"]);

    served.now = 1_000_400;
    served.pass_down();
    let (node, from) = (node.node.clone(), start.held.clone());
    let wait = CaretWait {
        from: from.clone(),
        line: "one two\r".to_owned(),
        offset: 0,
        word: None,
        effect: EffectTest {
            unit: false,
            line: false,
        },
        poll_us: 10_000,
        bound_us: 100_000,
        events: true,
    };
    let subject = || Subject::from(&node);
    let steps = vec![
        Op::WaitForCaret(BatchStep::boxed(WaitForCaret {
            subject: subject(),
            wait,
        })),
        caret(subject()),
        read_text(subject(), Point::Of(StepPlace(1), PointOf::Caret)),
    ];
    served.send(2, steps);
    served.work();
    // No effect shows, so it looks again an interval later.
    assert_eq!(served.outpost.next_due(), Some(Time(1_010_400)));
    served.now = 1_010_400;
    served.due();
    assert_eq!(served.outpost.next_due(), Some(Time(1_020_400)));
    served.now = 1_020_400;
    served.due();
    let (done, rest) = served.bench.result_and(2);
    assert_eq!(
        shape(&rest),
        ["Gave(0, Look(2))", "Gave(0, Look(2))", "Gave(0, Look(2))"]
    );
    let [
        Done::WaitForCaret(waited),
        Done::Caret(now),
        Done::ReadText(line),
    ] = done.as_slice()
    else {
        panic!("{done:?}");
    };
    assert_eq!(*waited, Waited::Effect);
    assert_eq!(now.char_offset, Some(8));
    assert_eq!(texts(line), ["red fox\r"]);
    assert_eq!(served.outpost.next_due(), None);
    served.bench.no_misses();
}

/// Reads the focus's caret, and begins a watch for a key's effect from its
/// selection, in a batch of number 3 that watches `times` times.
fn watching(served: &mut Served, at: u64, word: Option<&str>, times: usize) {
    let first = Subject::Result(StepPlace(0));
    let steps = vec![focus(), caret(first)];
    let done = served.ask(1, steps);
    let [Done::Read(node), Done::Caret(start)] = done.as_slice() else {
        panic!("{done:?}");
    };
    let (node, from) = (node.node.clone(), start.held.clone());
    served.follow(20, &node);
    served.now = at;
    let wait = || {
        let wait = CaretWait {
            from: from.clone(),
            line: "one two\r".to_owned(),
            offset: 0,
            word: word.map(str::to_owned),
            effect: EffectTest {
                unit: true,
                line: false,
            },
            poll_us: 10_000,
            bound_us: 100_000,
            events: true,
        };
        let subject = Subject::from(&node);
        Op::WaitForCaret(BatchStep::boxed(WaitForCaret { subject, wait }))
    };
    served.send(3, std::iter::repeat_with(wait).take(times).collect());
    served.work();
}

#[test]
fn a_key_that_collapses_a_selection_has_had_its_effect() {
    let mut served = Served::new(3_100_000);
    // The recorded reader selected text here, and what follows waits for it.
    let select = Deed::Act(Action::SelectText {
        element: ElementId("document".to_owned()),
        span: Span(16, 16),
    });
    let done = served
        .bench
        .server
        .borrow_mut()
        .did(SimTime(3_100_000), select);
    done.expect("the recording has the act");
    served.now = 4_000_000;
    watching(&mut served, 5_000_000, None, 2);
    let (done, rest) = served.bench.result_and(3);
    assert_eq!(
        shape(&rest),
        [
            "Gave(0, Open(20))",
            "Registers(20)",
            "Gave(0, Look(3))",
            "Gave(0, Look(3))"
        ]
    );
    // The second watch looks at once, as the first did.
    let effect = || Done::WaitForCaret(Waited::Effect);
    assert_eq!(text(&done), text(&[effect(), effect()]));
    served.bench.no_misses();
}

#[test]
fn a_watchs_bound_is_counted_from_its_start() {
    let mut served = Served::new(0);
    watching(&mut served, 500_000, Some("one "), 1);
    served.now = 590_000;
    served.due();
    assert_eq!(served.outpost.next_due(), Some(Time(600_000)));
    served.now = 600_000;
    served.due();
    let (done, rest) = served.bench.result_and(3);
    assert_eq!(
        shape(&rest),
        [
            "Gave(0, Open(20))",
            "Registers(20)",
            "Gave(0, Look(3))",
            "Gave(0, Look(3))",
            "Gave(0, Look(3))"
        ]
    );
    assert_eq!(text(&done), text(&[Done::WaitForCaret(Waited::Bound)]));
}

/// A caret wait waits at the root between its looks, so its worker reads
/// another batch, which hangs. When Core stops that one, the worker is
/// abandoned to its call with every object it read, and the wait's next
/// look, given to the worker that replaces it, finds the wait's subject
/// lost, as does the step after it (`docs/design/rewrite/design.md`,
/// "References and held views").
#[test]
fn an_abandoned_workers_elements_are_lost_to_a_wait_at_the_root() {
    const NEXT: u64 = 1;
    let mut served = Served::new(0);
    let first = || Subject::Result(StepPlace(0));
    let mut done = served.ask(1, vec![focus(), caret(first())]);
    let [Done::Read(_), Done::Caret(start)] = done.as_slice() else {
        panic!("{done:?}");
    };
    let from = start.held.clone();
    // Every object the first batch brought, which the worker keeps.
    let mut brought = Vec::new();
    done.names_ids(&mut |named| brought.push(named.id()));
    served.now = 500_000;
    let wait = CaretWait {
        from: from.clone(),
        line: "one two\r".to_owned(),
        offset: 0,
        word: Some("one ".to_owned()),
        effect: EffectTest {
            unit: true,
            line: false,
        },
        poll_us: 10_000,
        bound_us: 100_000,
        events: true,
    };
    let wait = Op::WaitForCaret(BatchStep::boxed(WaitForCaret {
        subject: first(),
        wait,
    }));
    let read_first = Op::Read(BatchStep::boxed(Read {
        subject: first(),
        set: Vec::new(),
    }));
    served.send(2, vec![focus(), wait, read_first]);
    // Its focus is read, and its first look shows no effect, so it waits
    // at the root for its next.
    for _ in 0..2 {
        let (worker, ran) = served.bench.run(served.now).expect("a job");
        served.input(Input::Completed(worker, ran));
    }
    assert_eq!(
        shape(&served.bench.did()),
        ["Gave(0, Steps(2))", "Gave(0, Look(2))"]
    );
    assert_eq!(served.outpost.next_due(), Some(Time(510_000)));
    served.send(3, vec![focus()]);
    assert_eq!(served.bench.did(), [Did::Gave(0, Given::Steps(3))]);
    let cancel = served.bench.cancel(3, CancelReason::ForegroundStop);
    served.core(cancel);
    assert_eq!(served.bench.did(), [Did::Started(NEXT), Did::Abandoned(0)]);
    served.now = 510_000;
    served.due();
    let (sent, rest) = served.bench.sent_and();
    assert_eq!(
        shape(&rest),
        [
            "Gave(1, Look(2))",
            "Ended(0)",
            "Logged(\"an abandoned worker's answer\")"
        ]
    );
    let [
        FromOutpost::Answer(Answer {
            outcome: Outcome::Result(OutpostResult::Steps(answered)),
            ..
        }),
    ] = sent.as_slice()
    else {
        panic!("{sent:?}");
    };
    let [StepOutcome::Done(Done::Read(node)), waited, last] = answered.steps.as_slice() else {
        panic!("{answered:?}");
    };
    let gone = (
        StepOutcome::NotThere(Missing::Object),
        StepOutcome::NotThere(Missing::Object),
    );
    assert_eq!(text(&(waited, last)), text(&gone));
    let node = node.node.clone();
    brought.push(node.id());
    let ids: Vec<_> = brought.into_iter().map(|id| (id, true)).collect();
    assert_eq!(served.outpost.dump().ids, ids);
    served.send(
        4,
        vec![Op::Read(BatchStep::boxed(Read {
            subject: Subject::from(&node),
            set: Vec::new(),
        }))],
    );
    served.work();
    let (sent, rest) = served.bench.sent_and();
    assert_eq!(shape(&rest), ["Gave(1, Steps(4))"]);
    let missing = [StepOutcome::NotThere(Missing::Id)];
    let [
        FromOutpost::Answer(Answer {
            outcome: Outcome::Result(OutpostResult::Steps(answered)),
            ..
        }),
    ] = sent.as_slice()
    else {
        panic!("{sent:?}");
    };
    assert_eq!(text(&answered.steps), text(&missing));
}

/// The document's text as the world has it, but from 2.5 seconds on with no
/// selection.
const NO_SELECTION: &str = r#"{"text":{"t0":2500000,"t1":2500000,"element":"document","model":"uia","content":"one two\rred fox\rend\r","runs":[{"span":[0,20],"attributes":{"Culture":{"i4":2057}}}],"selection":{"complete":true,"items":[]},"caret":{"is":{"at":0,"active":true}},"visible":{"complete":true,"items":[[0,20]]},"boundaries":{"character":"code_points","word":{"starts":[0,4,8,12,16]},"line":{"starts":[0,8,16]},"paragraph":{"starts":[0,8,16]},"document":"whole"},"end":"final_mark","embedded":{"complete":true,"items":[]}}}"#;

#[test]
fn a_text_with_no_selection_has_no_caret() {
    let mut served = Served::over(NO_SELECTION, 2_500_000);
    served.send(1, vec![caret(Subject::Focus(Sealed::fixture()))]);
    served.work();
    let sent = served.answer(1);
    let FromOutpost::Answer(Answer {
        outcome: Outcome::Result(OutpostResult::Steps(results)),
        ..
    }) = sent
    else {
        panic!("{sent:?}");
    };
    let [StepOutcome::NotThere(Missing::Object)] = results.steps.as_slice() else {
        panic!("{results:?}");
    };
}

#[test]
fn a_text_with_no_selection_is_summed_up_by_its_first_line() {
    let mut served = Served::over(NO_SELECTION, 2_500_000);
    let read = Op::Read(BatchStep::boxed(Read {
        subject: Subject::Focus(Sealed::fixture()),
        set: vec![PropertyId::TextSummary],
    }));
    let done = served.ask(1, vec![read]);
    let [Done::Read(read)] = done.as_slice() else {
        panic!("{done:?}");
    };
    let line = TextSummary::Line("one two\r".to_owned());
    assert_eq!(
        value(&read.values, PropertyId::TextSummary),
        Some(&PropertyValue::TextSummary(line))
    );
}

#[test]
fn a_watch_that_finds_no_caret_goes_on_looking() {
    let mut served = Served::over(NO_SELECTION, 2_400_000);
    watching(&mut served, 2_500_000, None, 1);
    assert_eq!(served.outpost.next_due(), Some(Time(2_510_000)));
    served.now = 2_600_000;
    served.due();
    let (done, rest) = served.bench.result_and(3);
    assert_eq!(
        shape(&rest),
        [
            "Gave(0, Open(20))",
            "Registers(20)",
            "Gave(0, Look(3))",
            "Gave(0, Look(3))"
        ]
    );
    assert_eq!(text(&done), text(&[Done::WaitForCaret(Waited::Bound)]));
}

#[test]
fn an_event_of_the_texts_caret_or_content_brings_the_next_look_forward() {
    let mut served = Served::new(0);
    // Its word is compared 30 ms after the key, or once an event says so.
    watching(&mut served, 100_000, Some("no word of the line"), 1);
    served.now = 101_000;
    served.heard(20, EventKind::UiaPropertyChanged);
    assert_eq!(served.outpost.next_due(), Some(Time(110_000)));
    assert_eq!(
        shape(&served.bench.did()),
        [
            "Gave(0, Open(20))",
            "Registers(20)",
            "Gave(0, Look(3))",
            "sent 20 item",
            "Gave(0, Release(0, 1))"
        ]
    );
    served.heard(20, EventKind::UiaTextChanged);
    served.work();
    let (done, rest) = served.bench.result_and(3);
    assert_eq!(
        shape(&rest),
        ["sent 20 item", "Gave(0, Release(0, 1))", "Gave(0, Look(3))"]
    );
    assert_eq!(text(&done), text(&[Done::WaitForCaret(Waited::Effect)]));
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
    let done = served.ask(5, vec![focus(), parent]);
    let [Done::Read(_), Done::Related(parent)] = done.as_slice() else {
        panic!("{done:?}");
    };
    served.follow(21, &parent[0].node);
    let opened = ["Gave(0, Open(21))", "Registers(21)"];
    assert_eq!(shape(&served.bench.did()), opened);
    watching(&mut served, 100_000, Some("one "), 1);
    served.now = 101_000;
    served.heard(21, EventKind::UiaTextChanged);
    assert_eq!(served.outpost.next_due(), Some(Time(110_000)));
    served.heard(20, EventKind::UiaTextChanged);
    served.work();
    assert_eq!(served.outpost.next_due(), Some(Time(111_000)));
    // The watch's follow opens; each event is told and its look given
    // again; what each look read is released.
    let looked = [
        "Gave(0, Open(20))",
        "Registers(20)",
        "Gave(0, Look(3))",
        "sent 21 item",
        "Gave(0, Release(0, 1))",
        "sent 20 item",
        "Gave(0, Release(0, 1))",
        "Gave(0, Look(3))",
    ];
    assert_eq!(shape(&served.bench.did()), looked);
}

#[test]
fn a_watched_node_that_is_read_again_still_brings_its_looks_forward() {
    let mut served = Served::new(0);
    watching(&mut served, 100_000, Some("one "), 1);
    served.now = 101_000;
    let (_, rest) = served.focus_and(4);
    assert_eq!(
        shape(&rest),
        [
            "Gave(0, Open(20))",
            "Registers(20)",
            "Gave(0, Look(3))",
            "Gave(0, Steps(4))"
        ]
    );
    // The first event's element is kept, as another object again.
    for now in [102_000, 103_000] {
        served.now = now;
        served.heard(20, EventKind::UiaTextSelectionChanged);
        served.work();
        let jobs = ["sent 20 item", "Gave(0, Look(3))"];
        assert_eq!(shape(&served.bench.did()), jobs);
        assert_eq!(served.outpost.next_due(), Some(Time(now + 10_000)));
    }
}

#[test]
fn a_watch_cancelled_between_two_looks_releases_what_its_batch_kept() {
    let mut served = Served::new(0);
    let first = Subject::Result(StepPlace(0));
    let done = served.ask(1, vec![focus(), caret(first)]);
    let [Done::Read(node), Done::Caret(start)] = done.as_slice() else {
        panic!("{done:?}");
    };
    let held = served.bench.kept(0);
    let wait = CaretWait {
        from: start.held.clone(),
        line: "one two\r".to_owned(),
        offset: 0,
        word: None,
        effect: EffectTest {
            unit: false,
            line: false,
        },
        poll_us: 10_000,
        bound_us: 100_000,
        events: true,
    };
    let subject = Subject::from(&node.node);
    let wait = Op::WaitForCaret(BatchStep::boxed(WaitForCaret { subject, wait }));
    served.send(2, vec![focus(), wait]);
    served.work();
    let looks = [Did::Gave(0, Given::Steps(2)), Did::Gave(0, Given::Look(2))];
    assert_eq!(served.bench.did(), looks);
    assert_eq!(served.outpost.next_due(), Some(Time(10_000)));
    assert_eq!(served.bench.kept(0), held + 1);
    let cancel = served.bench.cancel(2, CancelReason::Withdrawn);
    served.core(cancel);
    served.work();
    assert_eq!(served.bench.did(), [Did::Gave(0, Given::Release(1, 0))]);
    assert_eq!(served.bench.kept(0), held);
}

#[test]
fn a_barrier_waits_for_a_caret_watch() {
    let mut served = Served::new(0);
    watching(&mut served, 100_000, Some("no word of the line"), 1);
    assert_eq!(
        shape(&served.bench.did()),
        ["Gave(0, Open(20))", "Registers(20)", "Gave(0, Look(3))"]
    );
    served.ask_for(4, OutpostAsk::Barrier);
    assert_eq!(served.bench.did(), []);
    served.now = 101_000;
    served.heard(20, EventKind::UiaTextChanged);
    served.work();
    let (sent, rest) = served.bench.sent_and();
    let numbers: Vec<_> = sent.iter().map(served::number_of).collect();
    assert_eq!(numbers, [20, 3, 4].map(request));
    assert_eq!(shape(&rest), ["Gave(0, Release(0, 1))", "Gave(0, Look(3))"]);
}

#[test]
fn an_act_past_its_due_time_fails() {
    let mut served = Served::new(3_100_000);
    let select = || {
        Op::Select(BatchStep::boxed(Select {
            subject: Subject::Focus(Sealed::fixture()),
            start: Point::End,
            end: Point::End,
            through: None,
        }))
    };
    for (number, late) in [(1, true), (2, false)] {
        let steps = vec![select(), focus()];
        let mut batch = served.bench.batch(number, steps);
        if let ToAssignedOutpost::Ask(Ask { deadline, .. }) = &mut batch {
            *deadline = Some(Time(3_100_000 - u64::from(late)));
        }
        served.core(batch);
        served.work();
        let sent = served.answer(number);
        let FromOutpost::Answer(Answer {
            outcome: Outcome::Result(OutpostResult::Steps(results)),
            ..
        }) = sent
        else {
            panic!("{sent:?}");
        };
        // The recording has no selection of its text's end.
        let then = if late { "Failed" } else { "Done" };
        assert_eq!(kinds(&results.steps), ["Failed", then]);
    }
}

/// What each step came to, with no answer's content.
fn kinds(steps: &[StepOutcome]) -> Vec<&'static str> {
    let kind = |step: &StepOutcome| match step {
        StepOutcome::Done(_) => "Done",
        StepOutcome::Refused(_) => "Refused",
        StepOutcome::NotThere(_) => "NotThere",
        StepOutcome::Failed => "Failed",
        StepOutcome::Skipped => "Skipped",
    };
    steps.iter().map(kind).collect()
}

/// So Core takes a step not run for a false condition, and nothing else.
#[test]
fn a_step_is_skipped_for_its_condition_alone() {
    // A step with no text tests an earlier step alone.
    let when = |step: Read, test, negated| {
        let when = Some(When { test, negated });
        Op::from(BatchStep { step, when })
    };
    let found = |on| StepHolds {
        on: StepPlace(on),
        check: Check::Found,
    };
    // A text step, a caret's read of the focus, also compares points.
    let when_caret = |test, negated| {
        let when = Some(TextCondition { test, negated });
        let step = Caret {
            subject: Subject::Focus(Sealed::fixture()),
            adopt: None,
            char_offset: true,
        };
        Op::from(BatchStep { step, when })
    };
    let order = |point, than| Holds::NotAfter { point, than };
    let caret_of = |step| Point::Of(StepPlace(step), PointOf::Caret);
    let read_step = |subject| Read {
        subject,
        set: Vec::new(),
    };
    let read = |subject| Op::from(read_step(subject));
    let focus_read = || read_step(Subject::Focus(Sealed::fixture()));
    let none = Subject::Item {
        of: StepPlace(0),
        index: 9,
    };
    let mut served = Served::new(0);
    let done = served.ask(1, vec![caret(Subject::Focus(Sealed::fixture()))]);
    let [Done::Caret(start)] = done.as_slice() else {
        panic!("{done:?}");
    };
    // Past the text Core was told follows it.
    let outside = Point::Held {
        anchor: start.caret.clone(),
        offset: 99,
    };
    let steps = vec![
        (focus(), "Done"),
        (read(none), "NotThere"),
        (when(focus_read(), found(1), false), "Skipped"),
        (when(focus_read(), found(1), true), "Done"),
        // Each names the answer of a step that was not run.
        (read(Subject::Result(StepPlace(2))), "NotThere"),
        (
            when(read_step(Subject::Result(StepPlace(2))), found(0), false),
            "NotThere",
        ),
        (caret(Subject::Focus(Sealed::fixture())), "Done"),
        (when_caret(Holds::Step(found(1)), false), "Skipped"),
        (
            when_caret(order(caret_of(7), Point::End), false),
            "NotThere",
        ),
        // A comparison that fails, which a negated condition is no answer to.
        (
            when_caret(order(outside.clone(), Point::End), false),
            "Refused",
        ),
        (when_caret(order(outside, Point::End), true), "Refused"),
        (when_caret(order(Point::Start, Point::End), false), "Done"),
        (
            when_caret(order(Point::End, Point::Start), false),
            "Skipped",
        ),
        // Nothing is known of a test that was refused, so "unless" is no
        // answer to it either.
        (when(focus_read(), found(9), true), "Skipped"),
    ];
    let (steps, expected): (Vec<_>, Vec<_>) = steps.into_iter().unzip();
    served.send(2, steps);
    served.work();
    let sent = served.answer(2);
    let FromOutpost::Answer(Answer {
        outcome: Outcome::Result(OutpostResult::Steps(results)),
        ..
    }) = sent
    else {
        panic!("{sent:?}");
    };
    assert_eq!(kinds(&results.steps), expected);
}

/// An item of the tree view, 5 for Fruit, as its focus event names it.
const fn item(child: i32) -> Subject {
    Subject::Msaa {
        ids: MsaaIds {
            window: WindowHandle(33),
            object: -4,
            child,
        },
        redirect: Redirect::No,
    }
}

#[test]
fn an_msaa_objects_ancestors_are_met_by_nvdas_equality() {
    let mut served = Served::new(0);
    let up = |until| {
        let subject = Subject::Result(StepPlace(0));
        Op::Ancestors(BatchStep::boxed(Ancestors {
            subject,
            set: vec![PropertyId::Name],
            until,
            depth: 8,
            include_subject: false,
            verdicts: Vec::new(),
        }))
    };
    let read = || {
        Op::Read(BatchStep::boxed(Read {
            subject: item(5),
            set: vec![PropertyId::Name],
        }))
    };
    let done = served.ask(1, vec![read(), up(Vec::new())]);
    let [Done::Read(fruit), Done::Ancestors(above)] = done.as_slice() else {
        panic!("{done:?}");
    };
    let name = |text: &str| Some(PropertyValue::Text(text.to_owned()));
    let own = value(&fruit.values, PropertyId::Name).cloned();
    assert_eq!(own, name("Fruit"));
    let [tree] = above.ancestors.as_slice() else {
        panic!("{above:?}");
    };
    let own = value(&tree.values, PropertyId::Name).cloned();
    assert_eq!(own, name("Folders"));

    // The tree view was reached from its item, so no event's ids name it.
    let steps = vec![read(), up(vec![Known::Node(tree.node.clone())])];
    let done = served.ask(2, steps);
    let [_, Done::Ancestors(above)] = done.as_slice() else {
        panic!("{done:?}");
    };
    assert_eq!((above.ancestors.len(), above.end), (0, WalkEnd::Met(0)));
}

#[test]
fn an_msaa_object_is_one_of_those_core_names_by_nvdas_equality() {
    let mut served = Served::new(0);
    let read = |child| {
        Op::Read(BatchStep::boxed(Read {
            subject: item(child),
            set: Vec::new(),
        }))
    };
    let done = served.ask(1, vec![read(5)]);
    let [Done::Read(fruit)] = done.as_slice() else {
        panic!("{done:?}");
    };
    let is = |child, equal: bool| {
        Op::IsOneOf(BatchStep::boxed(IsOneOf {
            subject: item(child),
            candidates: if equal {
                Candidates::Equal(fruit.node.clone(), Vec::new())
            } else {
                Candidates::AtAddress(NonEmpty::one(fruit.node.clone()))
            },
        }))
    };
    for (number, child, which) in [(2, 5, Some(0)), (3, 6, None)] {
        let done = served.ask(number, vec![is(child, true), is(child, false)]);
        let expected = [Done::IsOneOf(which), Done::IsOneOf(which)];
        assert_eq!(text(&done), text(&expected));
    }
    served.bench.no_misses();
}

/// A list view of Notepad's main window, "Desktop", whose client object is
/// a list at child 0 and whose `accFocus` names its item "Recycle Bin",
/// child 1.
const LIST: &str = r#"{"window":{"t":0,"hwnd":52,"class":"SysListView32","text":"","style":1442840576,"exstyle":0,"control_id":0,"parent":30,"owner":null,"pid":8120,"tid":8124,"visible":true,"enabled":true,"rect":[0,0,800,600],"hung":false,"uia_server_side":false,"ghost":null}}
{"msaa":{"t0":0,"t1":0,"id":{"hwnd":52,"object":-4,"child":0},"props":{"role":{"i4":33},"states":{"i4":1048576},"name":{"text":"Desktop"},"value":"empty","description":"empty","help":"empty","shortcut":"empty","default_action":"empty","location":{"i4s":[1,2,3,4]}},"parent":"none","children":{"complete":true,"items":[{"hwnd":52,"object":-4,"child":1},{"hwnd":52,"object":-4,"child":2}]},"focus":{"is":{"hwnd":52,"object":-4,"child":1}}}}
{"msaa":{"t0":0,"t1":0,"id":{"hwnd":52,"object":-4,"child":1},"props":{"role":{"i4":34},"states":{"i4":1048582},"name":{"text":"Recycle Bin"},"value":"empty","description":"empty","help":"empty","shortcut":"empty","default_action":"empty","location":{"i4s":[1,2,3,4]}},"parent":{"is":{"hwnd":52,"object":-4,"child":0}},"children":{"complete":true,"items":[]},"focus":{"is":{"hwnd":52,"object":-4,"child":1}}}}
{"msaa":{"t0":0,"t1":0,"id":{"hwnd":52,"object":-4,"child":2},"props":{"role":{"i4":34},"states":{"i4":1048576},"name":{"text":"This PC"},"value":"empty","description":"empty","help":"empty","shortcut":"empty","default_action":"empty","location":{"i4s":[1,2,3,4]}},"parent":{"is":{"hwnd":52,"object":-4,"child":0}},"children":{"complete":true,"items":[]},"focus":"none"}}
"#;

/// A focus event on a list at child 0 is read as the item its `accFocus`
/// names, held by the event's window and object with that child, as NVDA
/// redirects it (`IAccessibleHandler/__init__.py` 740 to 758); without the
/// redirect it is the list itself.
#[test]
fn a_focus_on_a_list_at_child_0_is_read_as_its_focused_item() {
    let list = MsaaIds {
        window: WindowHandle(52),
        object: -4,
        child: 0,
    };
    let read = |redirect| {
        let mut served = Served::over(LIST, 0);
        let done = served.ask(
            1,
            vec![read_of(
                Subject::Msaa {
                    ids: list,
                    redirect,
                },
                vec![PropertyId::Name, PropertyId::MsaaAddress],
            )],
        );
        served.bench.no_misses();
        let [Done::Read(read)] = done.as_slice() else {
            panic!("{done:?}");
        };
        (
            value(&read.values, PropertyId::Name).cloned(),
            value(&read.values, PropertyId::MsaaAddress).cloned(),
        )
    };
    let text = |text: &str| Some(PropertyValue::Text(text.to_owned()));
    let held = |child| {
        Some(PropertyValue::MsaaAddress(HeldIds {
            event: Some(MsaaIds { child, ..list }),
            held_child: child,
        }))
    };
    assert_eq!(read(Redirect::ListChild), (text("Recycle Bin"), held(1)));
    assert_eq!(read(Redirect::No), (text("Desktop"), held(0)));
}

/// A Windows Forms form of Notepad's process, a top-level window whose
/// class decides no API and which has no provider, holding an edit box's
/// window: each window's own object and client object, the edit box's
/// window object's `accParent` the form's client.
const FORM: &str = r#"{"window":{"t":0,"hwnd":50,"class":"WindowsForms10.Window.8.app.0.1","text":"","style":349110272,"exstyle":0,"control_id":0,"parent":10,"owner":null,"pid":8120,"tid":8124,"visible":true,"enabled":true,"rect":[0,0,800,600],"hung":false,"uia_server_side":false,"ghost":null}}
{"window":{"t":0,"hwnd":51,"class":"WindowsForms10.EDIT.app.0.1","text":"","style":1442840576,"exstyle":0,"control_id":0,"parent":50,"owner":null,"pid":8120,"tid":8124,"visible":true,"enabled":true,"rect":[0,0,800,600],"hung":false,"uia_server_side":false,"ghost":null}}
{"msaa":{"t0":0,"t1":0,"id":{"hwnd":51,"object":-4,"child":0},"props":{"role":{"i4":42},"states":{"i4":1048576},"name":{"text":"Box"},"value":"empty","description":"empty","help":"empty","shortcut":"empty","default_action":"empty","location":{"i4s":[1,2,3,4]}},"parent":{"is":{"hwnd":51,"object":0,"child":0}},"children":{"complete":true,"items":[]},"focus":"none"}}
{"msaa":{"t0":0,"t1":0,"id":{"hwnd":51,"object":0,"child":0},"props":{"role":{"i4":9},"states":{"i4":1048576},"name":{"text":"Box"},"value":"empty","description":"empty","help":"empty","shortcut":"empty","default_action":"empty","location":{"i4s":[1,2,3,4]}},"parent":{"is":{"hwnd":50,"object":-4,"child":0}},"children":{"complete":true,"items":[{"hwnd":51,"object":-4,"child":0}]},"focus":"none"}}
{"msaa":{"t0":0,"t1":0,"id":{"hwnd":50,"object":-4,"child":0},"props":{"role":{"i4":10},"states":{"i4":1048576},"name":{"text":"Form"},"value":"empty","description":"empty","help":"empty","shortcut":"empty","default_action":"empty","location":{"i4s":[1,2,3,4]}},"parent":{"is":{"hwnd":50,"object":0,"child":0}},"children":{"complete":true,"items":[{"hwnd":51,"object":0,"child":0}]},"focus":"none"}}
{"msaa":{"t0":0,"t1":0,"id":{"hwnd":50,"object":0,"child":0},"props":{"role":{"i4":9},"states":{"i4":1048576},"name":{"text":"Form"},"value":"empty","description":"empty","help":"empty","shortcut":"empty","default_action":"empty","location":{"i4s":[1,2,3,4]}},"parent":"none","children":{"complete":true,"items":[{"hwnd":50,"object":-4,"child":0}]},"focus":"none"}}
"#;

/// The form's window.
const FORM_WINDOW: WindowHandle = WindowHandle(50);

/// The edit box's window.
const BOX_WINDOW: WindowHandle = WindowHandle(51);

/// A walk up from the edit box's client object, reading `set`, with
/// `verdicts` sent.
fn walk_from_box(set: Vec<PropertyId>, verdicts: Vec<Verdict>) -> Ancestry {
    let mut served = Served::over(FORM, 0);
    let edit_box = Subject::Msaa {
        ids: MsaaIds {
            window: BOX_WINDOW,
            object: -4,
            child: 0,
        },
        redirect: Redirect::No,
    };
    let done = served.ask(
        1,
        vec![Op::Ancestors(BatchStep::boxed(Ancestors {
            subject: edit_box,
            set,
            until: Vec::new(),
            depth: 8,
            include_subject: false,
            verdicts,
        }))],
    );
    served.bench.no_misses();
    let done: [Done; 1] = done.try_into().unwrap_or_else(|done| panic!("{done:?}"));
    let [Done::Ancestors(walked)] = done else {
        panic!("{done:?}");
    };
    walked
}

/// The walk from the Windows Forms box crosses from its window object to
/// its form by window, where the form's class decides no API: a verdict
/// Core sends decides it with no probe, and with none sent the window is
/// probed and the probe returned for Core to write (`window/__init__.py`
/// 84 to 121 and 287 to 293).
#[test]
fn a_walk_probes_a_window_only_when_core_sent_no_verdict_on_it() {
    let windows = |walked: &Ancestry| {
        let windows = walked.ancestors.iter().map(|read| read.window.handle);
        windows.collect::<Vec<_>>()
    };
    let probed = walk_from_box(vec![PropertyId::Name], Vec::new());
    assert_eq!(probed.end, WalkEnd::Top);
    let answers: Vec<_> = probed
        .probes
        .iter()
        .map(|probe| (probe.window, probe.answer))
        .collect();
    assert_eq!(answers, [(FORM_WINDOW, ProviderAnswer::NoProvider)]);
    // The box's window object, then the form's client and window object.
    assert_eq!(windows(&probed), [BOX_WINDOW, FORM_WINDOW, FORM_WINDOW]);
    let sent = vec![Verdict {
        window: FORM_WINDOW,
        backend: Backend::Msaa,
    }];
    let decided = walk_from_box(vec![PropertyId::Name], sent);
    assert_eq!(decided.probes, []);
    assert_eq!(decided.end, WalkEnd::Top);
    assert_eq!(windows(&decided), windows(&probed));
}

/// A window's own object goes up by window, to its parent window's client
/// object made by that window's event ids, as NVDA's `WindowRoot` takes its
/// parent (`NVDAObjects/IAccessible/__init__.py` 2325 to 2328,
/// `NVDAObjects/window/__init__.py` 287 to 293). By `accParent` the same
/// object would be reached with no event ids, which NVDA's equality judges
/// otherwise.
#[test]
fn a_window_objects_parent_is_its_parent_windows_client_by_event_ids() {
    let walked = walk_from_box(vec![PropertyId::MsaaAddress], Vec::new());
    let held = |event| {
        Some(PropertyValue::MsaaAddress(HeldIds {
            event,
            held_child: 0,
        }))
    };
    let form_client = MsaaIds {
        window: FORM_WINDOW,
        object: -4,
        child: 0,
    };
    let addresses: Vec<_> = walked
        .ancestors
        .iter()
        .map(|read| value(&read.values, PropertyId::MsaaAddress).cloned())
        .collect();
    // The box's window object and the form's, reached by `accParent`; the
    // form's client, reached by window.
    assert_eq!(addresses, [held(None), held(Some(form_client)), held(None)]);
    assert_eq!(walked.end, WalkEnd::Top);
}

/// The program's focus is read as UI Automation's focused element, whatever
/// a probe of its window would say: Core asks for it only for a UI
/// Automation focus it judged native by its own verdict on the window, and
/// NVDA's focus object is the element that focus event built, with no
/// second choice of API (`docs/parity/backends.md`, "The UIA provider
/// probe"). Here Notepad's `RichEditD2DPT` is busy, so a probe of it would
/// time out and answer "no provider".
#[test]
fn the_programs_focus_is_read_through_ui_automation_when_its_window_is_busy() {
    let edit = WindowHandle(31);
    let mut bench = Bench::new(served::WORLD).expect("the world loads");
    bench.busy.insert(edit);
    let mut served = Served::on(bench, 0);
    let done = served.ask(
        1,
        vec![Op::Read(BatchStep::boxed(Read {
            subject: Subject::Focus(Sealed::fixture()),
            set: vec![PropertyId::Name, PropertyId::MsaaAddress],
        }))],
    );
    served.bench.no_misses();
    let [Done::Read(read)] = done.as_slice() else {
        panic!("{done:?}");
    };
    assert_eq!(read.window.handle, edit);
    assert_eq!(
        value(&read.values, PropertyId::Name),
        Some(&PropertyValue::Text("Text editor".to_owned()))
    );
    assert_eq!(value(&read.values, PropertyId::MsaaAddress), None);
}

#[test]
fn a_review_key_reads_on_from_the_point_core_holds() {
    let mut served = Served::new(0);
    let node = served.focus(1);
    let steps = vec![read_text(Subject::from(&node), Point::Start)];
    let done = served.ask(2, steps);
    let [Done::ReadText(line)] = done.as_slice() else {
        panic!("{done:?}");
    };
    let start = line.chunks.first().start.clone();
    let subject = || Subject::from(&node);
    let steps = vec![
        Op::Move(BatchStep::boxed(Move {
            subject: subject(),
            at: Point::Held {
                anchor: start,
                offset: 4,
            },
            movement: TextMovement {
                unit: TextUnit::Word,
                count: 1,
            },
            char_offset: true,
        })),
        read_text(subject(), Point::Of(StepPlace(0), PointOf::Moved)),
    ];
    let done = served.ask(3, steps);
    let [Done::Move(moved), Done::ReadText(line)] = done.as_slice() else {
        panic!("{done:?}");
    };
    assert_eq!((moved.moved, moved.char_offset), (1, Some(8)));
    assert_eq!(texts(line), ["red fox\r"]);
    served.bench.no_misses();
}

#[test]
fn say_all_reads_lines_ahead_and_moves_the_caret() {
    let mut served = Served::new(2_000_000);
    let node = served.focus(1);
    let mut read = read_text(Subject::from(&node), Point::Start);
    if let Op::ReadText(read) = &mut read {
        read.count = 8;
    }
    let done = served.ask(2, vec![read]);
    let [Done::ReadText(lines)] = done.as_slice() else {
        panic!("{done:?}");
    };
    assert_eq!(texts(lines), ["one two\r", "red fox\r", "end\r"]);
    let last: Vec<_> = lines.chunks.iter().map(|chunk| chunk.last).collect();
    assert_eq!(last, [false, false, true]);

    served.now = 3_100_000;
    let point = Point::Held {
        anchor: lines
            .chunks
            .iter()
            .nth(2)
            .expect("a third line")
            .start
            .clone(),
        offset: 0,
    };
    let select = Op::Select(BatchStep::boxed(Select {
        subject: Subject::from(&node),
        start: point.clone(),
        end: point,
        through: None,
    }));
    let done = served.ask(3, vec![select]);
    assert_eq!(text(&done), text(&[Done::Select(Time(3_100_000))]));
    served.bench.no_misses();
}

#[test]
fn a_terminals_screen_is_read_as_its_changes_are_told() {
    let mut served = Served::new(0);
    let window = Op::Read(BatchStep::boxed(Read {
        subject: Subject::Window {
            which: WindowOf::Handle(WindowHandle(40)),
            backend: Backend::Uia,
            visible: true,
        },
        set: Vec::new(),
    }));
    let child = Op::Related(BatchStep::boxed(Related {
        subject: Subject::Result(StepPlace(0)),
        relation: Relation::FirstChild,
        set: Vec::new(),
    }));
    let steps = vec![window, child];
    let done = served.ask(1, steps);
    let [Done::Read(_), Done::Related(screen)] = done.as_slice() else {
        panic!("{done:?}");
    };
    let screen = &screen[0].node;
    served.follow(20, screen);
    let opened = ["Gave(0, Open(20))", "Registers(20)"];
    assert_eq!(shape(&served.bench.did()), opened);
    let visible = || {
        Op::Visible(BatchStep::boxed(Visible {
            subject: screen.into(),
        }))
    };
    let done = served.ask(3, vec![visible()]);
    let [Done::Visible(shown)] = done.as_slice() else {
        panic!("{done:?}");
    };
    assert_eq!(shown.text, "PS> dir\r\nfruit\r\n");
    assert!(shown.at_text_start);

    served.now = 2_000_000;
    let mut platform = served.bench.platform(served.now);
    let window = platform.window_element(WindowHandle(40), &[]);
    let window = window.expect("the terminal's window");
    let own = platform.walk(&window, Walk::FirstChild, &Condition::Raw, &[]);
    let own = own.expect("a walk").expect("the terminal");
    served.heard_of(20, EventKind::TerminalChanged, own, None);
    let (mut told, rest) = served.bench.sent_and();
    assert_eq!(shape(&rest), ["Gave(0, Release(0, 1))"]);
    assert_eq!(told.len(), 1, "{told:?}");
    let told = told.remove(0);
    let FromOutpost::Event { follow, tell } = told else {
        panic!("{told:?}");
    };
    assert_eq!(follow, request(20));
    assert!(
        matches!(&tell.object, Told::Node(node) if node.id() == screen.id()),
        "{tell:?}"
    );
    let done = served.ask(4, vec![visible()]);
    let [Done::Visible(shown)] = done.as_slice() else {
        panic!("{done:?}");
    };
    assert_eq!(shown.text, "PS> dir\r\nfruit\r\nveg\r\n");
    served.bench.no_misses();
}

/// A window read through MSAA, as Core asks its provider probe.
fn msaa_window(window: u64) -> Subject {
    Subject::Window {
        which: WindowOf::Handle(WindowHandle(window)),
        backend: Backend::Msaa,
        visible: false,
    }
}

fn read_of(subject: Subject, set: Vec<PropertyId>) -> Op {
    Op::Read(BatchStep::boxed(Read { subject, set }))
}

/// A property of the window's object itself fetches the object.
#[test]
fn a_windows_own_property_is_read_from_its_msaa_object() {
    let mut served = Served::new(0);
    let done = served.ask(1, vec![read_of(msaa_window(33), vec![PropertyId::Name])]);
    let [Done::Read(read)] = done.as_slice() else {
        panic!("{done:?}");
    };
    let name = value(&read.values, PropertyId::Name);
    assert_eq!(name, Some(&PropertyValue::Text("Folders".to_owned())));
    served.bench.no_misses();
}

/// A window kept by an empty read is a node that a later step names and
/// reads, as a step on any MSAA node reads it. That the read fetched no
/// object is the reader's unit test's (`execute/window_tests.rs`).
#[test]
fn a_kept_windows_object_is_fetched_by_the_step_that_needs_it() {
    let mut served = Served::new(0);
    let child = Op::Related(BatchStep::boxed(Related {
        subject: Subject::Result(StepPlace(0)),
        relation: Relation::FirstChild,
        set: vec![PropertyId::Name],
    }));
    let done = served.ask(1, vec![read_of(msaa_window(33), Vec::new()), child]);
    let [Done::Read(window), Done::Related(children)] = done.as_slice() else {
        panic!("{done:?}");
    };
    assert_eq!(window.window.handle, WindowHandle(33));
    let names: Vec<_> = children
        .iter()
        .map(|read| value(&read.values, PropertyId::Name))
        .collect();
    assert_eq!(names, [Some(&PropertyValue::Text("Fruit".to_owned()))]);
    let is = Op::IsOneOf(BatchStep::boxed(IsOneOf {
        subject: item(0),
        candidates: Candidates::Equal(window.node.clone(), Vec::new()),
    }));
    let done = served.ask(2, vec![is]);
    assert_eq!(text(&done), text(&[Done::IsOneOf(Some(0))]));
    served.bench.no_misses();
}

/// A window that is not there is no object, even with nothing to read.
#[test]
fn a_window_that_is_not_there_is_no_object() {
    let mut served = Served::new(0);
    served.send(1, vec![read_of(msaa_window(99), Vec::new())]);
    served.work();
    let sent = served.answer(1);
    let FromOutpost::Answer(Answer {
        outcome: Outcome::Result(OutpostResult::Steps(results)),
        ..
    }) = sent
    else {
        panic!("{sent:?}");
    };
    let [StepOutcome::NotThere(Missing::Object)] = results.steps.as_slice() else {
        panic!("{results:?}");
    };
}

/// A batch whose last step is a caret wait its condition skips is answered
/// at the root, which gives the worker that read it the release of what
/// the batch read and its answer does not name: here, the ends of the
/// line's text (`docs/design/rewrite/design.md`, "References and held
/// views").
#[test]
fn a_batch_the_root_answers_releases_what_its_answer_does_not_name() {
    let mut served = Served::new(0);
    let first = || Subject::Result(StepPlace(0));
    let done = served.ask(1, vec![focus(), caret(first())]);
    let [Done::Read(_), Done::Caret(start)] = done.as_slice() else {
        panic!("{done:?}");
    };
    let wait = CaretWait {
        from: start.held.clone(),
        line: "one two\r".to_owned(),
        offset: 0,
        word: None,
        effect: EffectTest {
            unit: true,
            line: false,
        },
        poll_us: 10_000,
        bound_us: 100_000,
        events: true,
    };
    let mut wait = BatchStep::boxed(WaitForCaret {
        subject: first(),
        wait,
    });
    // It waits only when no focus was found, and one is.
    let found = StepHolds {
        on: StepPlace(0),
        check: Check::Found,
    };
    wait.when = Some(When {
        test: found,
        negated: true,
    });
    let line = read_text(first(), Point::Start);
    served.send(2, vec![focus(), line, Op::WaitForCaret(wait)]);
    served.work();
    let (sent, rest) = served.bench.sent_and();
    assert_eq!(
        shape(&rest),
        ["Gave(0, Steps(2))", "Gave(0, Release(2, 0))"]
    );
    let [
        FromOutpost::Answer(Answer {
            outcome: Outcome::Result(OutpostResult::Steps(answered)),
            ..
        }),
    ] = sent.as_slice()
    else {
        panic!("{sent:?}");
    };
    let [
        StepOutcome::Done(Done::Read(_)),
        StepOutcome::Done(Done::ReadText(_)),
        StepOutcome::Skipped,
    ] = answered.steps.as_slice()
    else {
        panic!("{answered:?}");
    };
}
