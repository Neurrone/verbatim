//! The reads of a focus, a caret key, a review key, say-all and terminal
//! output, made by an outpost over a recorded world
//! (`verbatim-reader-rules-rewrite`'s `tests/worlds/readers.jsonl`).

mod served;

use served::{Served, focus, read_text};
use verbatim_model::batch::EffectTest;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{
    Ancestors, Caret, CaretWait, Chunks, Done, Move, Op, Point, PointOf, Read, Related, Relation,
    Select, StepPlace, Subject, Visible, WaitForCaret, Waited, WalkEnd, WindowOf,
};
use verbatim_model::peer::fixtures::request;
use verbatim_model::peer::{Id, Item, Part, Time, Told};
use verbatim_model::property::{PropertyId, PropertyValue, PropertyValues};
use verbatim_model::{Backend, Role, TextMovement, TextUnit, WindowHandle};
use verbatim_reader_rules_rewrite::bench::{id_of, named, step};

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
    served.heard(20, EventKind::TerminalChanged);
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
