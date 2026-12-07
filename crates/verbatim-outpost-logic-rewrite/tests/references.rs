//! What ends each object an outpost keeps, and what a reference to one
//! answers (`docs/design/rewrite/design.md`, "References and held views").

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

use std::collections::BTreeSet;

use served::{Served, focus, read_text, shape};
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::NodeRead;
use verbatim_model::peer::batch::Sealed;
use verbatim_model::peer::batch::{
    Barrier, BatchStep, Descendants, Done, Missing, Op, Ping, Point, Read, Results, StepOutcome,
    StepPlace, Subject, View, Walk, WindowOf,
};
use verbatim_model::peer::fixtures::text;
use verbatim_model::peer::{
    Answer, AppName, CancelReason, Id, IdRef, Item, Keeper, NodeWindow, Outcome, Part, ProcessKey,
    ProcessRun, Program, ProgramOf, ServedBy, Token, Told,
};

/// Notepad's run in the readers' world.
const NOTEPAD: ProcessKey = ProcessKey::Run(ProcessRun {
    pid: Pid(8120),
    created: 1,
});
use verbatim_model::property::PropertyValues;
use verbatim_model::{Backend, Pid, WindowHandle};
use verbatim_outpost_logic_rewrite::Input;
use verbatim_reader_rules_rewrite::bench::{Did, Given};

/// The reading worker, the registering one, and the first to replace one.
const READING: u64 = 0;
const REGISTERING: u64 = 1;
const NEXT: u64 = 2;

fn read(subject: impl Into<Subject>) -> Op {
    Op::Read(BatchStep::boxed(Read {
        subject: subject.into(),
        set: Vec::new(),
    }))
}

/// Reads the options' pane and what is in it.
fn options() -> Op {
    Op::Descendants(BatchStep::boxed(Descendants {
        subject: Subject::Window {
            which: WindowOf::Handle(WindowHandle(34)),
            backend: Backend::Uia,
            visible: false,
        },
        set: Vec::new(),
        walk: Walk {
            depth: 2,
            view: View::Control,
            matcher: None,
            prune: None,
            include_subject: true,
            limit: 8,
            nodes: 8,
        },
    }))
}

/// Of the focus's first line.
fn line() -> Op {
    read_text(Subject::Result(StepPlace(0)), Point::Start)
}

/// The ids Core may hold.
fn held(served: &Served) -> Vec<Id> {
    let ids = served.outpost.dump().ids.into_iter();
    ids.map(|(id, _)| id).collect()
}

/// The outcomes of the steps of the one answer sent, and the shape of
/// every other effect, for the test to assert.
#[must_use = "a test asserts every effect"]
fn outcomes(served: &mut Served) -> (Vec<StepOutcome>, Vec<String>) {
    let (sent, rest) = served.bench.sent_and();
    match <[Answer; 1]>::try_from(sent).map(|[answer]| answer.part) {
        Ok(Part::Final(Outcome::Result(Results { steps }))) => (steps, shape(&rest)),
        sent => panic!("{sent:?}"),
    }
}

/// The elements of the caret's events sent, which were every message, and
/// the shape of every other effect, for the test to assert.
#[must_use = "a test asserts every effect"]
fn elements(served: &mut Served) -> (Vec<IdRef<Token>>, Vec<String>) {
    let (sent, rest) = served.bench.sent_and();
    let told = sent.into_iter().map(|answer| match answer.part {
        Part::Item {
            item: Item::Event(tell),
            ..
        } => tell.object,
        part => panic!("{part:?}"),
    });
    let elements = told.map(|told| match told {
        Told::Element { token, .. } => token,
        told => panic!("{told:?}"),
    });
    (elements.collect(), shape(&rest))
}

#[test]
fn what_an_answer_does_not_name_is_released_with_it() {
    // The worker does it when it answers the last step.
    let mut served = Served::new(0);
    served.send(1, vec![focus(), line()]);
    served.work();
    let did = ["Gave(0, Steps(1))", "sent 1 final"];
    assert_eq!(shape(&served.bench.did()), did);
    // The node, and where its line starts; not the ends of what was read.
    assert_eq!((held(&served).len(), served.bench.kept(READING)), (2, 2));

    // The root gives it the release when it answers the last step itself.
    served.send(2, vec![focus(), line(), Ping {}.into()]);
    served.work();
    let did = [
        "Gave(0, Steps(2))",
        "sent 2 final",
        "Gave(0, Release(2, 0))",
    ];
    assert_eq!(shape(&served.bench.did()), did);
    assert_eq!((held(&served).len(), served.bench.kept(READING)), (4, 4));
}

#[test]
fn a_step_that_fails_partway_releases_what_it_had_kept() {
    let gone = r#"{"gone":{"t":500000,"what":{"element":"wrap"}}}"#;
    for (now, kept) in [(0, 3), (500_000, 0)] {
        let mut served = Served::over(gone, now);
        served.send(1, vec![options()]);
        served.work();
        let (steps, rest) = outcomes(&mut served);
        assert_eq!(rest, ["Gave(0, Steps(1))"]);
        let done = matches!(steps.as_slice(), [StepOutcome::Done(_)]);
        assert_eq!((done, served.bench.kept(READING)), (kept > 0, kept));
    }
}

#[test]
fn a_cancelled_answer_that_waits_to_be_sent_releases_what_it_brought() {
    let mut served = Served::new(0);
    let node = served.focus(1);
    served.follow(20, &node);
    // These and the read's answer are all that Core has room for.
    for _ in 1..64 {
        served.heard(20, EventKind::UiaPropertyChanged);
    }
    served.work();
    served.send(3, vec![focus()]);
    served.work();
    let did = [
        &["Gave(0, Steps(20))"][..],
        &["Gave(1, Register(20))"][..],
        &["sent 20 item"][..],
        &["Gave(1, Release(0, 1))"][..],
        &["sent 20 item"; 62][..],
        &["Gave(1, Release(0, 1))"; 62][..],
        &["Gave(0, Steps(3))"][..],
    ]
    .concat();
    assert_eq!(shape(&served.bench.did()), did);
    let cancel = served.bench.cancel(3, CancelReason::Withdrawn);
    served.input(Input::Core(cancel));
    let released = [Did::Gave(READING, Given::Release(1, 0))];
    assert_eq!(served.bench.did(), released);
    assert_eq!(held(&served), [node.id()]);
}

#[test]
fn an_abandoned_workers_elements_are_lost_to_a_question_that_waits_at_the_root() {
    let mut served = Served::new(0);
    let earlier = || read(Subject::Result(StepPlace(0)));
    served.send(1, vec![focus(), Barrier {}.into(), earlier()]);
    served.send(2, vec![focus()]);
    let (worker, ran) = served.bench.run(0).expect("a job");
    served.input(Input::Completed(worker, ran));
    // It waits at its barrier for the second, which hangs.
    assert_eq!(
        shape(&served.bench.did()),
        ["Gave(0, Steps(1))", "Gave(0, Steps(2))"]
    );
    let cancel = served.bench.cancel(2, CancelReason::ForegroundStop);
    served.input(Input::Core(cancel));
    let did = [
        Did::Started(NEXT),
        Did::Abandoned(READING),
        Did::Gave(NEXT, Given::Steps(1)),
    ];
    assert_eq!(served.bench.did(), did);
    served.work();
    let (steps, rest) = outcomes(&mut served);
    assert_eq!(
        rest,
        ["Ended(0)", "Logged(\"an abandoned worker's answer\")"]
    );
    let [StepOutcome::Done(Done::Read(node)), barrier, last] = steps.as_slice() else {
        panic!("{steps:?}");
    };
    let expected = (
        StepOutcome::Done(Done::Barrier(())),
        StepOutcome::NotThere(Missing::Object),
    );
    assert_eq!(text(&(barrier, last)), text(&expected));
    assert_eq!(served.outpost.dump().ids, [(node.node.id(), true)]);
    served.send(3, vec![read(&node.node)]);
    served.work();
    let missing = [StepOutcome::NotThere(Missing::Id)];
    let (steps, rest) = outcomes(&mut served);
    assert_eq!(text(&steps), text(&missing));
    assert_eq!(rest, ["Gave(2, Steps(3))"]);
}

#[test]
fn an_event_merged_into_a_newer_one_releases_its_element() {
    let mut served = Served::new(0);
    let node = served.focus(1);
    served.follow(20, &node);
    for _ in 1..64 {
        served.heard(20, EventKind::UiaPropertyChanged);
    }
    served.work();
    let did = [
        &["Gave(0, Steps(20))"][..],
        &["Gave(1, Register(20))"][..],
        &["sent 20 item"][..],
        &["Gave(1, Release(0, 1))"][..],
        &["sent 20 item"; 62][..],
        &["Gave(1, Release(0, 1))"; 62][..],
    ]
    .concat();
    assert_eq!(shape(&served.bench.did()), did);
    let caret = EventKind::UiaTextSelectionChanged;
    served.heard(20, caret);
    assert_eq!(served.bench.did(), []);
    served.heard(20, caret);
    let released = [Did::Gave(REGISTERING, Given::Release(0, 1))];
    assert_eq!(served.bench.did(), released);
    let ack = served.bench.hold(1, &[node.id()]);
    served.input(Input::Core(ack));
    let (elements, rest) = elements(&mut served);
    assert_eq!(rest, [""; 0]);
    let [newer] = elements.try_into().expect("one event");
    assert!(held(&served).contains(&newer.id()));
}

#[test]
fn a_reference_to_what_was_released_or_is_of_the_wrong_sort_is_not_there() {
    let mut served = Served::new(0);
    let done = served.ask(1, vec![focus(), line()]);
    let [Done::Read(node), Done::ReadText(text_read)] = done.as_slice() else {
        panic!("{done:?}");
    };
    let start = &text_read.chunks.first().start;
    // A reader in error answers with a place in a text as a node, and with a
    // node as such a place.
    let wrong: IdRef = IdRef::sent(start.id(), None);
    let place = Point::Held {
        anchor: IdRef::sent(node.node.id(), None),
        offset: 0,
    };
    served.send(2, vec![read(&wrong)]);
    served.send(3, vec![read_text((&node.node).into(), place)]);
    // Both are released by now.
    let ack = served.bench.hold(3, &[]);
    let given = ["Gave(0, Steps(2))"];
    assert_eq!(shape(&served.bench.did()), given);
    // The second job is given once the first is done.
    for (number, given) in [(2, &["Gave(0, Steps(3))"][..]), (3, &[])] {
        let (worker, ran) = served.bench.run(0).expect("a job");
        served.input(Input::Completed(worker, ran));
        let missing = [StepOutcome::NotThere(Missing::Id)];
        let (steps, rest) = outcomes(&mut served);
        assert_eq!(rest, given, "{number}");
        assert_eq!(text(&steps), text(&missing), "{number}");
    }
    served.input(Input::Core(ack));
    served.work();
    served.send(4, vec![read(&node.node)]);
    served.work();
    let missing = [StepOutcome::NotThere(Missing::Id)];
    let (steps, rest) = outcomes(&mut served);
    assert_eq!(text(&steps), text(&missing));
    assert_eq!(
        rest,
        [
            "Gave(0, Release(1, 0))",
            "Gave(0, Release(1, 0))",
            "Gave(0, Steps(4))"
        ]
    );
}

#[test]
fn a_reference_to_what_another_reader_keeps_is_not_there() {
    let mut served = Served::new(0);
    let id = Id::mint(Keeper::Elsewhere, 0);
    let node: IdRef = IdRef::sent(id, None);
    let place = Point::Held {
        anchor: IdRef::sent(id, None),
        offset: 0,
    };
    let about_place = read_text(Subject::Focus(Sealed::fixture()), place);
    served.send(
        1,
        vec![
            read(&node),
            about_place,
            read(Subject::Focus(Sealed::fixture())),
        ],
    );
    served.work();
    let (steps, rest) = outcomes(&mut served);
    assert_eq!(rest, ["Gave(0, Steps(1))"]);
    let [by_node, by_place, StepOutcome::Done(_)] = steps.as_slice() else {
        panic!("{steps:?}");
    };
    let missing = StepOutcome::NotThere(Missing::Id);
    assert_eq!(text(&(by_node, by_place)), text(&(&missing, &missing)));
}

#[test]
fn no_two_objects_ever_share_an_id() {
    let mut served = Served::new(0);
    let node = served.focus(1);
    served.follow(20, &node);
    let opened = ["Gave(0, Steps(20))", "Gave(1, Register(20))"];
    assert_eq!(shape(&served.bench.did()), opened);
    let done = served.ask(2, vec![options(), options()]);
    let found = done.iter().map(|done| match done {
        Done::Descendants(found) => found.nodes.len(),
        done => panic!("{done:?}"),
    });
    assert_eq!(found.collect::<Vec<_>>(), [3, 3]);
    let caret = EventKind::UiaTextSelectionChanged;
    served.heard(20, caret);
    served.heard(20, caret);
    served.work();
    let (elements, rest) = elements(&mut served);
    assert_eq!(rest, [""; 0]);
    let mut ids: Vec<_> = elements.iter().map(IdRef::id).collect();
    assert_eq!(ids, [0, 1].map(|number| Id::mint(Keeper::Root, number)));
    // The reading worker, its successor, and the successor's own; the
    // worker abandoned before ends as its late answer comes.
    let turns = [(3, 0, 2, None), (5, 2, 3, Some(0)), (7, 3, 4, Some(2))];
    for (number, reading, next, abandoned) in turns {
        let (done, rest) = served.ask_and(number, vec![options(), options()]);
        let mut given = vec![Did::Gave(reading, Given::Steps(number))];
        if let Some(abandoned) = abandoned {
            given.push(Did::Ended(abandoned));
            given.push(Did::Logged("an abandoned worker's answer"));
        }
        assert_eq!(rest, given, "{number}");
        for done in &done {
            let Done::Descendants(found) = done else {
                panic!("{done:?}");
            };
            assert_eq!(found.nodes.len(), 3);
            ids.extend(found.nodes.iter().map(|found| found.node.node.id()));
        }
        served.send(number + 1, vec![focus()]);
        let cancel = served
            .bench
            .cancel(number + 1, CancelReason::ForegroundStop);
        served.input(Input::Core(cancel));
        let stopped = [
            Did::Gave(reading, Given::Steps(number + 1)),
            Did::Started(next),
            Did::Abandoned(reading),
        ];
        assert_eq!(served.bench.did(), stopped, "{number}");
    }
    let distinct: BTreeSet<_> = ids.iter().collect();
    assert_eq!((ids.len(), distinct.len()), (20, 20));
}

#[test]
fn an_element_with_anothers_runtime_id_is_another_object() {
    // Half a second on, the text editor is replaced by one with its runtime id.
    let (_, document) = served::WORLD
        .lines()
        .find_map(|line| line.split_once(r#"{"element":{"t0":0,"t1":0,"id":"document""#))
        .expect("the text editor");
    let world = format!(
        r#"{{"gone":{{"t":500000,"what":{{"element":"document"}}}}}}
{{"element":{{"t0":500000,"t1":500000,"id":"later"{document}
{{"focus":{{"t":500000,"id":"later"}}}}"#
    );
    let mut served = Served::over(&world, 0);
    let old = served.focus(1);
    served.now = 500_000;
    let new = served.focus(2);
    served.send(3, vec![read(&old), read(&new)]);
    served.work();
    let (steps, rest) = outcomes(&mut served);
    assert_eq!(rest, ["Gave(0, Steps(3))"]);
    // The old one is not there, and the new one is read, named by the
    // reading worker's next number.
    let window = NodeWindow {
        handle: WindowHandle(31),
        top_level: WindowHandle(30),
        root_owner: WindowHandle(30),
        process: ServedBy::Process(NOTEPAD),
        program: ProgramOf::Owner(Program {
            key: NOTEPAD,
            name: AppName::of("notepad"),
        }),
        thread: verbatim_model::peer::fixtures::thread(8124),
        desktop: false,
    };
    let read = NodeRead {
        node: IdRef::sent(
            Id::mint(Keeper::Worker(verbatim_model::peer::WorkerId::mint(0)), 2),
            Some(window.clone()),
        ),
        window,
        values: PropertyValues::default(),
    };
    let expected = [
        StepOutcome::NotThere(Missing::Object),
        StepOutcome::Done(Done::Read(read)),
    ];
    assert_eq!(text(&steps), text(&expected));
}
