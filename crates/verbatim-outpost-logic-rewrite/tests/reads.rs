//! The reads of a focus, a caret key, a review key, say-all and terminal
//! output, made by an outpost over a recorded world
//! (`verbatim-reader-rules-rewrite`'s `tests/worlds/readers.jsonl`).

mod served;

use served::{Served, focus, read_text};
use verbatim_model::batch::EffectTest;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{
    Ancestors, Barrier, Caret, CaretWait, Chunks, Done, IsOneOf, Known, Move, Op, Point, PointOf,
    Read, Related, Relation, Select, StepOutcome, StepPlace, Subject, Visible, WaitForCaret,
    Waited, WalkEnd, WindowOf,
};
use verbatim_model::peer::fixtures::request;
use verbatim_model::peer::{Bound, Id, Item, Outcome, Part, Time, ToPeer, Told};
use verbatim_model::property::{PropertyId, PropertyValue, PropertyValues};
use verbatim_model::request::MsaaIds;
use verbatim_model::{Backend, Role, TextMovement, TextUnit, WindowHandle};
use verbatim_outpost_logic_rewrite::Input;
use verbatim_reader_rules_rewrite::bench::{id_of, named, step};
use verbatim_reader_rules_rewrite::platform::{Condition, Platform, Walk};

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
            subject: Subject::Focus,
            set: set.clone(),
        }))),
        step(Op::Ancestors(Box::new(Ancestors {
            subject: Subject::Result(StepPlace(0)),
            set,
            until: Vec::new(),
            depth: 8,
        }))),
    ];
    let (ids, done) = served.ask(1, &[], steps);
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
    assert_eq!(ids.len(), 2);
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
    let (ids, done) = served.ask(1, &[], steps);
    let [Done::Read(node), Done::Caret(start), Done::ReadText(before)] = done.as_slice() else {
        panic!("{done:?}");
    };
    assert_eq!((start.char_offset, start.reported), (Some(0), true));
    assert_eq!(texts(before), ["one two\r"]);

    served.now = 1_000_400;
    served.pass_down();
    let node = id_of(&ids, node.node.as_ref().expect("a node"));
    let from = id_of(&ids, &start.held);
    let wait = CaretWait {
        from: named(&from),
        line: "one two\r".to_owned(),
        offset: 0,
        word: None,
        effect: EffectTest {
            unit: false,
            line: false,
        },
        passed_at: Time(1_000_400),
        poll_us: 10_000,
        bound_us: 100_000,
        events: true,
    };
    let subject = || Subject::Node(named(&node));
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
    served.send(2, &[node, from], steps);
    served.work();
    // No effect shows, so it looks again an interval later.
    assert_eq!(served.outpost.next_due(), Some(Time(1_010_400)));
    served.now = 1_010_400;
    served.due();
    assert_eq!(served.outpost.next_due(), Some(Time(1_020_400)));
    served.now = 1_020_400;
    served.due();
    let (_, done) = served.bench.result(2);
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
fn watching(served: &mut Served, at: u64, word: Option<&str>, times: usize) -> Id {
    let first = Subject::Result(StepPlace(0));
    let steps = vec![
        step(focus()),
        step(caret(first)),
        step(served::follow(Subject::Focus, 20)),
    ];
    let (ids, done) = served.ask(1, &[], steps);
    let [Done::Read(node), Done::Caret(start), Done::Follow(_)] = done.as_slice() else {
        panic!("{done:?}");
    };
    let node = id_of(&ids, node.node.as_ref().expect("a node"));
    let from = id_of(&ids, &start.held);
    served.now = at;
    let wait = || {
        let wait = CaretWait {
            from: named(&from),
            line: "one two\r".to_owned(),
            offset: 0,
            word: word.map(str::to_owned),
            effect: EffectTest {
                unit: true,
                line: false,
            },
            passed_at: Time(at),
            poll_us: 10_000,
            bound_us: 100_000,
            events: true,
        };
        let subject = Subject::Node(named(&node));
        step(Op::WaitForCaret(Box::new(WaitForCaret { subject, wait })))
    };
    served.send(
        3,
        &[node, from],
        std::iter::repeat_with(wait).take(times).collect(),
    );
    served.work();
    node
}

#[test]
fn a_key_that_collapses_a_selection_has_had_its_effect() {
    let mut served = Served::new(4_000_000);
    watching(&mut served, 5_000_000, None, 2);
    let (_, done) = served.bench.result(3);
    // The second watch looks at once, as the first did.
    let effect = || Done::WaitForCaret(Waited::Effect);
    assert_eq!(done, [effect(), effect()]);
    served.bench.no_misses();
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
    let (_, done) = served.bench.result(3);
    assert_eq!(done, [Done::WaitForCaret(Waited::Effect)]);
    assert_eq!(served.outpost.next_due(), None);
}

#[test]
fn a_barrier_waits_for_a_caret_watch() {
    let mut served = Served::new(0);
    watching(&mut served, 100_000, Some("no word of the line"), 1);
    served.bench.did();
    served.send(4, &[], vec![step(Barrier {}.into())]);
    assert_eq!(served.bench.did(), []);
    served.now = 101_000;
    served.heard(20, EventKind::UiaTextChanged);
    served.work();
    let sent = served.bench.sent().into_iter();
    let numbers: Vec<_> = sent.map(|answer| answer.number).collect();
    assert_eq!(numbers, [20, 3, 4].map(request));
}

#[test]
fn an_act_past_its_due_time_is_skipped() {
    let mut served = Served::new(3_100_000);
    let select = || {
        step(Op::Select(Box::new(Select {
            subject: Subject::Focus,
            start: Point::End,
            end: Point::End,
            through: None,
        })))
    };
    for (number, late) in [(1, true), (2, false)] {
        let mut batch = served.bench.batch(number, &[], vec![select()]);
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
        let outcome = if late {
            StepOutcome::Skipped
        } else {
            StepOutcome::Failed
        };
        assert_eq!(results.steps, [outcome]);
    }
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
    let (ids, done) = served.ask(1, &[], vec![read(), up(Vec::new())]);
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
    let tree = id_of(&ids, tree.node.as_ref().expect("a node"));
    let steps = vec![read(), up(vec![Known::Node(named(&tree))])];
    let (_, done) = served.ask(2, &[tree], steps);
    let [_, Done::Ancestors(above)] = done.as_slice() else {
        panic!("{done:?}");
    };
    assert_eq!((above.ancestors.len(), above.end), (0, WalkEnd::Met(0)));
}

#[test]
fn an_msaa_object_takes_no_kept_id_and_is_one_by_nvdas_equality() {
    let mut served = Served::new(0);
    let read = |child| {
        step(Op::Read(Box::new(Read {
            subject: item(child),
            set: Vec::new(),
        })))
    };
    let (ids, _) = served.ask(1, &[], vec![read(5), read(5)]);
    let [fruit, again] = [ids[0].id, ids[1].id];
    assert_ne!(fruit, again);
    let is = |child, equal: bool| {
        step(Op::IsOneOf(Box::new(IsOneOf {
            subject: item(child),
            equal: equal.then(|| named(&fruit)),
            at_address: Vec::from_iter((!equal).then(|| named(&fruit))),
        })))
    };
    for (number, child, which) in [(2, 5, Some(0)), (3, 6, None)] {
        let (_, done) = served.ask(number, &[fruit], vec![is(child, true), is(child, false)]);
        assert_eq!(done, [Done::IsOneOf(which), Done::IsOneOf(which)]);
    }
    served.bench.no_misses();
}

#[test]
fn a_review_key_reads_on_from_the_point_core_holds() {
    let mut served = Served::new(0);
    let node = served.focus(1);
    let steps = vec![step(read_text(Subject::Node(named(&node)), Point::Start))];
    let (ids, done) = served.ask(2, &[node], steps);
    let [Done::ReadText(line)] = done.as_slice() else {
        panic!("{done:?}");
    };
    let start = id_of(&ids, &line.chunks[0].start);
    let subject = || Subject::Node(named(&node));
    let steps = vec![
        step(Op::Move(Box::new(Move {
            subject: subject(),
            at: Point::Held {
                anchor: named(&start),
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
    let (_, done) = served.ask(3, &[node, start], steps);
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
    let mut read = read_text(Subject::Node(named(&node)), Point::Start);
    if let Op::ReadText(read) = &mut read {
        read.count = 8;
    }
    let (ids, done) = served.ask(2, &[node], vec![step(read)]);
    let [Done::ReadText(lines)] = done.as_slice() else {
        panic!("{done:?}");
    };
    assert_eq!(texts(lines), ["one two\r", "red fox\r", "end\r"]);
    let last: Vec<_> = lines.chunks.iter().map(|chunk| chunk.last).collect();
    assert_eq!(last, [false, false, true]);

    served.now = 3_100_000;
    let at = id_of(&ids, &lines.chunks[2].start);
    let point = Point::Held {
        anchor: named(&at),
        offset: 0,
    };
    let select = Op::Select(Box::new(Select {
        subject: Subject::Node(named(&node)),
        start: point,
        end: point,
        through: None,
    }));
    let (_, done) = served.ask(3, &[node, at], vec![step(select)]);
    assert_eq!(done, [Done::Select(Time(3_100_000))]);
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
    let follow = served::follow(
        Subject::Item {
            of: StepPlace(1),
            index: 0,
        },
        20,
    );
    let steps = vec![step(window), step(child), step(follow)];
    let (ids, done) = served.ask(1, &[], steps);
    let [Done::Read(_), Done::Related(screen), Done::Follow(_)] = done.as_slice() else {
        panic!("{done:?}");
    };
    let screen: Id = id_of(&ids, screen[0].node.as_ref().expect("a node"));
    let visible = || {
        step(Op::Visible(Box::new(Visible {
            subject: Subject::Node(named(&screen)),
        })))
    };
    let (_, done) = served.ask(2, &[screen], vec![visible()]);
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
    assert!(matches!(tell.object, Told::Node(_)), "{tell:?}");
    assert_eq!(tell.ids[0].id, screen);
    let (_, done) = served.ask(3, &[screen], vec![visible()]);
    let [Done::Visible(shown)] = done.as_slice() else {
        panic!("{done:?}");
    };
    assert_eq!(shown.text, "PS> dir\r\nfruit\r\nveg\r\n");
    served.bench.no_misses();
}
