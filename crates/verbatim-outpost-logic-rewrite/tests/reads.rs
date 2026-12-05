//! The reads of a focus, a caret key, a review key, say-all and terminal
//! output, made by an outpost over a recorded world
//! (`verbatim-reader-rules-rewrite`'s `tests/worlds/readers.jsonl`).

mod served;

use served::{Served, focus, read_text};
use verbatim_model::batch::EffectTest;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::Sealed;
use verbatim_model::peer::batch::{
    Ancestors, Barrier, BatchStep, Caret, CaretWait, Check, Chunks, Condition as When, Done, Holds,
    IsOneOf, Known, Missing, Move, Op, Point, PointOf, Read, Related, Relation, Select,
    StepOutcome, StepPlace, StepRefusal, Subject, Visible, WaitForCaret, Waited, WalkEnd, WindowOf,
};
use verbatim_model::peer::fixtures::{request, text};
use verbatim_model::peer::{Bound, CancelReason, Item, Outcome, Part, Time, ToPeer, Told};
use verbatim_model::property::{PropertyId, PropertyValue, PropertyValues, TextSummary};
use verbatim_model::request::MsaaIds;
use verbatim_model::{Backend, Role, TextMovement, TextUnit, WindowHandle};
use verbatim_outpost_logic_rewrite::{Input, Outpost};
use verbatim_reader_rules_rewrite::bench::{Bench, Did, Given, step};
use verbatim_reader_rules_rewrite::platform::{Condition, Platform, Walk};
use verbatim_world::format::{Action, ElementId, Span};
use verbatim_world::{Deed, SimTime};

const SWITCHING_WINDOWS: &str = include_str!(
    "../../verbatim-core-rewrite/src/features/focus/scenarios/switching_windows/world-1.jsonl"
);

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
    Op::Caret(Box::new(Caret {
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
        step(Op::Read(Box::new(Read {
            subject: Subject::Focus(Sealed::fixture()),
            set: set.clone(),
        }))),
        step(Op::Ancestors(Box::new(Ancestors {
            subject: Subject::Result(StepPlace(0)),
            set,
            until: Vec::new(),
            depth: 8,
        }))),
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
    let steps = vec![
        step(focus()),
        step(caret(Subject::Result(first))),
        step(line(first)),
    ];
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
        step(Op::WaitForCaret(Box::new(WaitForCaret {
            subject: subject(),
            wait,
        }))),
        step(caret(subject())),
        step(read_text(
            subject(),
            Point::Of(StepPlace(1), PointOf::Caret),
        )),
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
    let done = served.bench.result(2);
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
    let steps = vec![step(focus()), step(caret(first))];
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
        step(Op::WaitForCaret(Box::new(WaitForCaret { subject, wait })))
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
    let done = served.bench.result(3);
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
    let done = served.bench.result(3);
    assert_eq!(text(&done), text(&[Done::WaitForCaret(Waited::Bound)]));
}

/// The document's text as the world has it, but from 2.5 seconds on with no
/// selection.
const NO_SELECTION: &str = r#"{"text":{"t0":2500000,"t1":2500000,"element":"document","model":"uia","content":"one two\rred fox\rend\r","runs":[{"span":[0,20],"attributes":{"Culture":{"i4":2057}}}],"selection":{"complete":true,"items":[]},"caret":{"is":{"at":0,"active":true}},"visible":{"complete":true,"items":[[0,20]]},"boundaries":{"character":"code_points","word":{"starts":[0,4,8,12,16]},"line":{"starts":[0,8,16]},"paragraph":{"starts":[0,8,16]},"document":"whole"},"end":"final_mark","embedded":{"complete":true,"items":[]}}}"#;

#[test]
fn a_text_with_no_selection_has_no_caret() {
    let mut served = Served::over(NO_SELECTION, 2_500_000);
    served.send(1, vec![step(caret(Subject::Focus(Sealed::fixture())))]);
    served.work();
    let sent = served.bench.sent().pop().expect("an answer");
    let Part::Final(Outcome::Result(results)) = sent.part else {
        panic!("{sent:?}");
    };
    let [StepOutcome::NotThere(Missing::Object)] = results.steps.as_slice() else {
        panic!("{results:?}");
    };
}

#[test]
fn a_text_with_no_selection_is_summed_up_by_its_first_line() {
    let mut served = Served::over(NO_SELECTION, 2_500_000);
    let read = Op::Read(Box::new(Read {
        subject: Subject::Focus(Sealed::fixture()),
        set: vec![PropertyId::TextSummary],
    }));
    let done = served.ask(1, vec![step(read)]);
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
    let done = served.bench.result(3);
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
    served.bench.did();
    served.heard(20, EventKind::UiaTextChanged);
    served.work();
    let done = served.bench.result(3);
    assert_eq!(text(&done), text(&[Done::WaitForCaret(Waited::Effect)]));
    assert_eq!(served.outpost.next_due(), None);
}

#[test]
fn an_event_of_another_followed_node_brings_no_look_forward() {
    let mut served = Served::new(0);
    let parent = Op::Related(Box::new(Related {
        subject: Subject::Result(StepPlace(0)),
        relation: Relation::Parent,
        set: Vec::new(),
    }));
    let done = served.ask(5, vec![step(focus()), step(parent)]);
    let [Done::Read(_), Done::Related(parent)] = done.as_slice() else {
        panic!("{done:?}");
    };
    served.follow(21, &parent[0].node);
    watching(&mut served, 100_000, Some("one "), 1);
    served.now = 101_000;
    served.heard(21, EventKind::UiaTextChanged);
    assert_eq!(served.outpost.next_due(), Some(Time(110_000)));
    served.heard(20, EventKind::UiaTextChanged);
    served.work();
    assert_eq!(served.outpost.next_due(), Some(Time(111_000)));
}

#[test]
fn a_watched_node_that_is_read_again_still_brings_its_looks_forward() {
    let mut served = Served::new(0);
    watching(&mut served, 100_000, Some("one "), 1);
    served.now = 101_000;
    served.focus(4);
    // The first event's element is kept, as another object again.
    for now in [102_000, 103_000] {
        served.now = now;
        served.heard(20, EventKind::UiaTextSelectionChanged);
        served.work();
        let jobs = served.bench.did();
        assert!(jobs.contains(&Did::Gave(0, Given::Look(3))), "{jobs:?}");
        assert_eq!(served.outpost.next_due(), Some(Time(now + 10_000)));
    }
}

#[test]
fn a_watch_cancelled_between_two_looks_releases_what_its_batch_kept() {
    let mut served = Served::new(0);
    let first = Subject::Result(StepPlace(0));
    let done = served.ask(1, vec![step(focus()), step(caret(first))]);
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
    let wait = Op::WaitForCaret(Box::new(WaitForCaret { subject, wait }));
    served.send(2, vec![step(focus()), step(wait)]);
    served.work();
    assert_eq!(served.outpost.next_due(), Some(Time(10_000)));
    assert_eq!(served.bench.kept(0), held + 1);
    let cancel = served.bench.cancel(2, CancelReason::Withdrawn);
    served.input(Input::Core(cancel));
    served.work();
    assert_eq!(served.bench.kept(0), held);
}

#[test]
fn a_barrier_waits_for_a_caret_watch() {
    let mut served = Served::new(0);
    watching(&mut served, 100_000, Some("no word of the line"), 1);
    served.bench.did();
    served.send(4, vec![step(Barrier {}.into())]);
    assert_eq!(served.bench.did(), []);
    served.now = 101_000;
    served.heard(20, EventKind::UiaTextChanged);
    served.work();
    let sent = served.bench.sent().into_iter();
    let numbers: Vec<_> = sent.map(|answer| answer.number).collect();
    assert_eq!(numbers, [20, 3, 4].map(request));
}

#[test]
fn an_act_past_its_due_time_fails() {
    let mut served = Served::new(3_100_000);
    let select = || {
        step(Op::Select(Box::new(Select {
            subject: Subject::Focus(Sealed::fixture()),
            start: Point::End,
            end: Point::End,
            through: None,
        })))
    };
    for (number, late) in [(1, true), (2, false)] {
        let steps = vec![select(), step(focus())];
        let mut batch = served.bench.batch(number, steps);
        if let ToPeer::Ask(ask) = &mut batch {
            ask.due = Bound::At(Time(3_100_000 - u64::from(late)));
        }
        served.input(Input::Core(batch));
        served.work();
        let sent = served.bench.sent().pop().expect("an answer");
        let Part::Final(Outcome::Result(results)) = sent.part else {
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
    let when = |op, test, negated| BatchStep {
        op,
        when: Some(When { test, negated }),
    };
    let found = |on| Holds::Step {
        on: StepPlace(on),
        check: Check::Found,
    };
    let order = |point, than| Holds::NotAfter { point, than };
    let caret_of = |step| Point::Of(StepPlace(step), PointOf::Caret);
    let read = |subject| {
        let set = Vec::new();
        Op::Read(Box::new(Read { subject, set }))
    };
    let none = Subject::Item {
        of: StepPlace(0),
        index: 9,
    };
    let mut served = Served::new(0);
    let done = served.ask(1, vec![step(caret(Subject::Focus(Sealed::fixture())))]);
    let [Done::Caret(start)] = done.as_slice() else {
        panic!("{done:?}");
    };
    // Past the text Core was told follows it.
    let outside = Point::Held {
        anchor: start.caret.clone(),
        offset: 99,
    };
    let steps = vec![
        (step(focus()), "Done"),
        (step(read(none)), "NotThere"),
        (when(focus(), found(1), false), "Skipped"),
        (when(focus(), found(1), true), "Done"),
        // Each names the answer of a step that was not run.
        (step(read(Subject::Result(StepPlace(2)))), "NotThere"),
        (
            when(read(Subject::Result(StepPlace(2))), found(0), false),
            "NotThere",
        ),
        (step(caret(Subject::Focus(Sealed::fixture()))), "Done"),
        (
            when(caret(Subject::Focus(Sealed::fixture())), found(1), false),
            "Skipped",
        ),
        (
            when(focus(), order(caret_of(7), Point::End), false),
            "NotThere",
        ),
        // A comparison that fails, which a negated condition is no answer to.
        (
            when(focus(), order(outside.clone(), Point::End), false),
            "Refused",
        ),
        (when(focus(), order(outside, Point::End), true), "Refused"),
        (
            when(focus(), order(Point::Start, Point::End), false),
            "Done",
        ),
        (
            when(focus(), order(Point::End, Point::Start), false),
            "Skipped",
        ),
        // Nothing is known of a test that was refused, so "unless" is no
        // answer to it either.
        (when(focus(), found(9), true), "Skipped"),
    ];
    let (steps, expected): (Vec<_>, Vec<_>) = steps.into_iter().unzip();
    served.send(2, steps);
    served.work();
    let sent = served.bench.sent().pop().expect("an answer");
    let Part::Final(Outcome::Result(results)) = sent.part else {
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
        redirect: false,
    }
}

#[test]
fn an_msaa_objects_ancestors_are_met_by_nvdas_equality() {
    let mut served = Served::new(0);
    let up = |until| {
        let subject = Subject::Result(StepPlace(0));
        step(Op::Ancestors(Box::new(Ancestors {
            subject,
            set: vec![PropertyId::Name],
            until,
            depth: 8,
        })))
    };
    let read = || {
        step(Op::Read(Box::new(Read {
            subject: item(5),
            set: vec![PropertyId::Name],
        })))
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
        step(Op::Read(Box::new(Read {
            subject: item(child),
            set: Vec::new(),
        })))
    };
    let done = served.ask(1, vec![read(5)]);
    let [Done::Read(fruit)] = done.as_slice() else {
        panic!("{done:?}");
    };
    let is = |child, equal: bool| {
        step(Op::IsOneOf(Box::new(IsOneOf {
            subject: item(child),
            equal: equal.then(|| fruit.node.clone()),
            at_address: Vec::from_iter((!equal).then(|| fruit.node.clone())),
        })))
    };
    for (number, child, which) in [(2, 5, Some(0)), (3, 6, None)] {
        let done = served.ask(number, vec![is(child, true), is(child, false)]);
        let expected = [Done::IsOneOf(which), Done::IsOneOf(which)];
        assert_eq!(text(&done), text(&expected));
    }
    served.bench.no_misses();
}

/// `NOT_BUILT` in `crates/verbatim-scenario/src/files.rs` has an entry that
/// waits for this.
#[test]
fn an_edit_controls_text_is_not_built_yet() {
    let mut served = Served {
        outpost: Outpost::default(),
        bench: Bench::new(SWITCHING_WINDOWS).expect("the recording loads"),
        now: 55_000_000,
    };
    served.input(Input::Due);
    let edit = Subject::Msaa {
        ids: MsaaIds {
            window: WindowHandle(96_732_510),
            object: -4,
            child: 0,
        },
        redirect: false,
    };
    served.send(1, vec![step(caret(edit))]);
    served.work();
    let sent = served.bench.sent().pop().expect("an answer");
    let Part::Final(Outcome::Result(results)) = sent.part else {
        panic!("{sent:?}");
    };
    let refused = StepOutcome::Refused(StepRefusal::NoText);
    assert_eq!(
        text(&results.steps),
        text(&[refused]),
        "edit control text is built: remove its entry from NOT_BUILT, and record switching_windows again"
    );
    served.bench.no_misses();
}

#[test]
fn a_review_key_reads_on_from_the_point_core_holds() {
    let mut served = Served::new(0);
    let node = served.focus(1);
    let steps = vec![step(read_text(Subject::from(&node), Point::Start))];
    let done = served.ask(2, steps);
    let [Done::ReadText(line)] = done.as_slice() else {
        panic!("{done:?}");
    };
    let start = line.chunks[0].start.clone();
    let subject = || Subject::from(&node);
    let steps = vec![
        step(Op::Move(Box::new(Move {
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
        }))),
        step(read_text(
            subject(),
            Point::Of(StepPlace(0), PointOf::Moved),
        )),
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
    let done = served.ask(2, vec![step(read)]);
    let [Done::ReadText(lines)] = done.as_slice() else {
        panic!("{done:?}");
    };
    assert_eq!(texts(lines), ["one two\r", "red fox\r", "end\r"]);
    let last: Vec<_> = lines.chunks.iter().map(|chunk| chunk.last).collect();
    assert_eq!(last, [false, false, true]);

    served.now = 3_100_000;
    let point = Point::Held {
        anchor: lines.chunks[2].start.clone(),
        offset: 0,
    };
    let select = Op::Select(Box::new(Select {
        subject: Subject::from(&node),
        start: point.clone(),
        end: point,
        through: None,
    }));
    let done = served.ask(3, vec![step(select)]);
    assert_eq!(text(&done), text(&[Done::Select(Time(3_100_000))]));
    served.bench.no_misses();
}

#[test]
fn a_terminals_screen_is_read_as_its_changes_are_told() {
    let mut served = Served::new(0);
    let window = Op::Read(Box::new(Read {
        subject: Subject::Window {
            which: WindowOf::Handle(WindowHandle(40)),
            backend: Backend::Uia,
            visible: true,
        },
        set: Vec::new(),
    }));
    let child = Op::Related(Box::new(Related {
        subject: Subject::Result(StepPlace(0)),
        relation: Relation::FirstChild,
        set: Vec::new(),
    }));
    let steps = vec![step(window), step(child)];
    let done = served.ask(1, steps);
    let [Done::Read(_), Done::Related(screen)] = done.as_slice() else {
        panic!("{done:?}");
    };
    let screen = &screen[0].node;
    served.follow(20, screen);
    let visible = || {
        step(Op::Visible(Box::new(Visible {
            subject: screen.into(),
        })))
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
    let told = served.bench.sent().pop().expect("a tell");
    let Part::Item {
        item: Item::Event(tell),
        ..
    } = told.part
    else {
        panic!("{told:?}");
    };
    assert_eq!(told.number, request(20));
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
