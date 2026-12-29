//! What reads of the focus and of a window, acts and follows answer.

use super::super::calls_tests::{DESKTOP, NOTEPAD, Reader, facts, place, read, values};
use super::{
    always, at, caret, element, focus, focuses_document, kept, moved, read_first, read_of,
    read_text, up_from,
};
use crate::arena::Names;
use crate::platform::{Ancestor, Condition};
use crate::platform::{CallError, Value};
use crate::scripted::el;
use crate::values::uia::NATIVE_WINDOW;
use crate::worker::{Job, Opening, Outcome, OutpostJob};
use std::num::NonZeroU8;
use verbatim_model::objects::FollowGroup;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, State, StateSet, WindowHandle};
use verbatim_protocol::peer::Follow;
use verbatim_protocol::peer::batch::{
    BatchStep, Candidates, Check, Condition as When, Done, Earlier, FindText, IsOneOf, Known,
    Locate, MoveBySentence, Op, Point, Read, ReadColours, ReadSet, Select, StepHolds, StepOutcome,
    StepPlace, Subject, Visible,
};
use verbatim_protocol::peer::fixtures::focus_subject;
use verbatim_protocol::peer::walk::{
    Budget, DepthAndPause, StepMove, Subtree, WalkOrder, WalkStop,
};
use verbatim_protocol::peer::walk_answers::{ReaderCrossingWalkEnd, ReaderPathAnswer};
use verbatim_protocol::peer::{AppFailure, FailureCode, FromOutpost};
use verbatim_protocol::peer::{
    CoreRef, Id, Keeper, MsaaNodeRef, NonEmpty, PlainWindow, PropertyRead, PropertyReads,
    ReaderNodeRef, ReaderRef, Time, UiaNode,
};
use verbatim_windows_calls::api::uia::{ConditionValue, UiaPropertyId};
use verbatim_windows_calls::api::uia::{Endpoint, TreeStep};

/// The program's focus is read through UI Automation whatever its
/// window's state: no hung check, provider probe or MSAA object is asked
/// of a focus read, so a busy window reads alike
/// (`nvda/source/UIAHandler/__init__.py` 1344 to 1361).
#[test]
fn the_programs_focus_is_read_through_ui_automation_with_no_hung_check() {
    let mut reader = Reader::new();
    let script = reader.script();
    focuses_document(script, true, &[UiaPropertyId(30005), NATIVE_WINDOW]);
    script.caches(
        "document",
        UiaPropertyId(30005),
        &Value::Text("Text editor".to_owned()),
    );
    let set = vec![PropertyId::Name, PropertyId::MsaaAddress];
    let outcomes = reader.ask(vec![read(focus_subject(), set)]);
    // An MSAA object's address is not asked of an element.
    let read = "PropertyReads([PropertyRead { id: Name, value: Ok(Some(Text(\"Text editor\"))) }])";
    assert_eq!(values(&outcomes), read);
}

/// A test reads what its matcher reads of its subject, once, and answers
/// whether the matcher holds with the node it read: the focus's name is
/// read once for two tests of it, one holding and one not.
#[test]
fn a_test_answers_whether_its_matcher_holds_with_what_it_read() {
    use verbatim_model::property::props;
    use verbatim_protocol::peer::Matcher;
    use verbatim_protocol::peer::batch::Test;
    let mut reader = Reader::new();
    let script = reader.script();
    focuses_document(script, true, &[UiaPropertyId(30005), NATIVE_WINDOW]);
    script.caches(
        "document",
        UiaPropertyId(30005),
        &Value::Text("Text editor".to_owned()),
    );
    let named = Matcher::is::<props::Name>("Text editor".to_owned());
    let test = |matcher| {
        Op::Test(BatchStep::boxed(Test {
            subject: focus_subject(),
            matcher,
        }))
    };
    let outcomes = reader.ask(vec![test(named.clone()), test(!named)]);
    let tested = |matched, number| {
        format!(
            "Done(Test(ReaderTested {{ matched: {matched}, node: ReaderNodeAnswer {{ node: Uia({}), \
             values: PropertyReads([PropertyRead {{ id: Name, value: Ok(Some(Text(\"Text editor\"))) }}]) }} }}))",
            kept(number, 31)
        )
    };
    // Each read of the focus keeps it anew.
    assert_eq!(
        outcomes
            .iter()
            .map(|outcome| format!("{outcome:?}"))
            .collect::<Vec<_>>(),
        [tested(true, 0), tested(false, 1)]
    );
}

/// Taking the focus calls UI Automation's `SetFocus` on an element, as
/// NVDA's `setFocus` does, and a call that times out fails the step.
#[test]
fn taking_the_focus_sets_an_elements_focus_and_fails_with_its_call() {
    use verbatim_protocol::peer::batch::TakeFocus;
    let take = || {
        Op::TakeFocus(BatchStep::boxed(TakeFocus {
            subject: focus_subject(),
        }))
    };
    for (answer, outcome) in [
        (Ok(()), "[Done(TakeFocus(()))]"),
        (
            Err(CallError::Failed(AppFailure::TimedOut)),
            "[Failed(Call(TimedOut))]",
        ),
    ] {
        let mut reader = Reader::new();
        let script = reader.script();
        focuses_document(script, true, &[]);
        script.set_focus(el("document"), answer);
        let outcomes = reader.ask(vec![take()]);
        assert_eq!(format!("{outcomes:?}"), outcome);
    }
}

/// A window that is not there is no object, even with nothing to read:
/// `IsWindow` fails for a handle with no window.
#[test]
fn a_window_that_is_not_there_is_no_object() {
    let mut reader = Reader::new();
    reader
        .script()
        .window(WindowHandle::of::<99>(), None::<crate::platform::WindowNow>);
    let window = Subject::<MsaaNodeRef>::window(WindowHandle::of::<99>()).into();
    let outcomes = reader.ask(vec![read(window, Vec::new())]);
    assert_eq!(format!("{outcomes:?}"), "[NotThere(Object)]");
}

/// An act past its request's due fails, and every step after it, with no
/// call into the application; one at its due runs. Here the act, a
/// selection of the text's end, fails as Notepad refuses it, and the read
/// after it runs.
#[test]
fn an_act_past_its_due_time_fails() {
    let select = || {
        Op::Select(BatchStep::boxed(Select {
            subject: focus_subject(),
            start: Point::End,
            end: Point::End,
            through: None,
        }))
    };
    let mut reader = Reader::new();
    reader.script().now(Time(3_100_000));
    let late = reader.ask_due(vec![select(), focus()], Some(Time(3_099_999)));
    assert_eq!(format!("{late:?}"), "[Failed(PastDue), Failed(PastDue)]");
    let script = reader.script();
    script.now(Time(3_100_000));
    focuses_document(script, true, &[]);
    script.document(el("document"), Ok::<_, CallError>(Some(el("whole"))));
    script.set_end(
        el("whole"),
        Endpoint::Start,
        el("whole"),
        Endpoint::End,
        Ok::<_, CallError>(el("end")),
    );
    script.document(el("document"), Ok::<_, CallError>(Some(el("whole"))));
    script.set_end(
        el("whole"),
        Endpoint::Start,
        el("whole"),
        Endpoint::End,
        Ok::<_, CallError>(el("end")),
    );
    script.compare(
        el("end"),
        Endpoint::Start,
        el("end"),
        Endpoint::Start,
        Ok::<_, CallError>(0_i64),
    );
    script.set_end(
        el("end"),
        Endpoint::End,
        el("end"),
        Endpoint::Start,
        Ok::<_, CallError>(el("end")),
    );
    script.now(Time(3_100_000));
    let denied = FailureCode::try_from(0x8007_0005_u32.cast_signed()).expect("a failure");
    let denied = AppFailure::Code(denied);
    script.select(el("end"), Err::<(), _>(CallError::Failed(denied)));
    focuses_document(script, false, &[NATIVE_WINDOW]);
    let due = reader.ask_due(vec![select(), focus()], Some(Time(3_100_000)));
    let answered = format!(
        "[Failed(Call(Code(E_ACCESSDENIED (0x80070005)))), Done(Read({}))]",
        read_of(0, 31)
    );
    assert_eq!(format!("{due:?}"), answered);
}

/// A step over a text that no reader has yet is refused before its subject is
/// found: an element that is not kept, which a step that a reader has says is not
/// there, is not looked for.
#[test]
fn a_step_no_reader_has_is_refused_before_its_subject_is_found() {
    fn gone<T>() -> ReaderRef<T> {
        ReaderRef::sent(Id::mint(Keeper::Elsewhere, 0), None)
    }
    let text = || element(&ReaderNodeRef::Uia(gone()));
    let steps = || {
        vec![
            // It acts, so later it would begin a job of its own.
            Op::from(MoveBySentence {
                subject: text(),
                from: gone(),
                forward: true,
            }),
            Op::from(Visible { subject: text() }),
            read_text(text(), Point::Start),
            Op::from(Locate {
                subject: text(),
                at: Point::Start,
            }),
            Op::from(FindText {
                subject: text(),
                at: Point::Start,
                needle: "one".to_owned(),
                backward: false,
                unit_start: None,
                read: 1,
                limit: NonZeroU8::MIN,
                calls: NonZeroU8::MIN,
            }),
            Op::from(ReadColours {
                subject: Subject::<CoreRef<UiaNode>>::from(&gone()),
                screen: StepPlace(1),
                top: StepPlace(2),
            }),
        ]
    };
    for mut reader in [Reader::new(), Reader::running_programs()] {
        let outcomes = reader.ask(steps());
        assert_eq!(
            format!("{outcomes:?}"),
            "[Refused(Unsupported), NotThere(Id), NotThere(Id), Refused(Unsupported), \
             Refused(Unsupported), Refused(Unsupported)]"
        );
    }
}

/// A follow of an element with no window of its own, the pane's "Save"
/// button, opens on the window its read found nearest, the pane's, with no
/// call into its application: so a follow of an element gone since is
/// opened as any other, as UI Automation registers on a gone element with
/// no error (the API matrix's `ask_follow::gone`), and its events are
/// judged by that window with no call to find it.
#[test]
fn a_follow_opens_on_the_nearest_window_its_read_found_with_no_call() {
    let mut reader = Reader::new();
    let script = reader.script();
    let pane = (WindowHandle::of::<34>(), "Fruit", NOTEPAD);
    script.window(WindowHandle::of::<34>(), facts("Fruit", NOTEPAD));
    script.window_element(
        WindowHandle::of::<34>(),
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(el("pane")),
    );
    place(script, pane, true);
    script.walk(
        el("pane"),
        TreeStep::FirstChild,
        &Condition::Raw,
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(Some(el("save"))),
    );
    script.caches("save", NATIVE_WINDOW, &Value::I4(0));
    script.walk(
        el("save"),
        TreeStep::Normalize,
        &Condition::Not(Box::new(Condition::Property(
            NATIVE_WINDOW,
            ConditionValue::I4(0),
        ))),
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(Some(el("pane"))),
    );
    script.caches("pane", NATIVE_WINDOW, &Value::I4(34));
    place(script, pane, false);
    let start = Subject::<CoreRef<UiaNode>>::window(WindowHandle::of::<34>()).into();
    let first_child = moved(start, StepMove::FirstChild, &[]);
    let outcomes = reader.ask(vec![first_child]);
    let [StepOutcome::Done(Done::PathFrom(ReaderPathAnswer::Node(save)))] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    let ReaderNodeRef::Uia(save_node) = &save.node else {
        panic!("an element is a UI Automation node: {save:?}");
    };
    let opening = Opening::new(
        verbatim_protocol::peer::fixtures::request(20),
        Follow::fixture(save_node, FollowGroup::Base),
        verbatim_protocol::peer::fixtures::TRACE,
        crate::node::AnswerPrograms::default(),
    );
    // The crew runs an opening as the outpost's own job.
    let job = Job::<_, FromOutpost>::Own(OutpostJob::Open(opening));
    let Outcome::Own(opened) = reader.worker.run(job, Names::new()) else {
        panic!("an opening gives what it opened");
    };
    assert!(reader.worker.platform.world().done());
    assert_eq!(
        opened.number,
        verbatim_protocol::peer::fixtures::request(20)
    );
    let opened_save = format!(
        "Ok(Opened {{ elements: [FollowedElement {{ element: UnopenedElement({:?}), \
         window: WindowHandle(34) }}], group: Base }})",
        el("save")
    );
    assert_eq!(format!("{:?}", opened.opened), opened_save);
}

/// The desktop window and a ghost, read as NVDA's plain `Window` with calls to
/// Windows alone: no element is fetched, its text is its name, its role the
/// window's, its window served by no program, and its walk ends at the top.
#[test]
fn a_plain_window_is_read_with_calls_to_windows_alone() {
    use crate::platform::{PlainFacts, PlainRead};
    for (window, class, text) in [
        (DESKTOP, "#32769", ""),
        (
            WindowHandle::of::<50>(),
            "Ghost",
            "hungwin (Not Responding)",
        ),
    ] {
        let mut reader = Reader::new();
        let script = reader.script();
        let found = PlainRead::Found(PlainFacts {
            text: text.to_owned(),
            visible: true,
            disabled: false,
            multiline: false,
        });
        script.plain(window, found);
        // The read takes the facts its reach read: one read of the window.
        place(script, (window, class, NOTEPAD), true);
        let set = vec![PropertyId::Name, PropertyId::Role, PropertyId::States];
        let steps = vec![
            read(Subject::<CoreRef<PlainWindow>>::plain(window).into(), set),
            up_from(read_first(), WalkStop::default(), &[]),
        ];
        script.ancestor(window, Ancestor::Parent, Some(DESKTOP));
        script.desktop(Some(DESKTOP));
        let outcomes = reader.ask(steps);
        let [
            StepOutcome::Done(Done::Read(read)),
            StepOutcome::Done(Done::Ancestors(walked)),
        ] = outcomes.as_slice()
        else {
            panic!("a read and a walk: {outcomes:?}");
        };
        assert!(at(read).process.is_plain(), "{class}");
        let name = if text.is_empty() {
            "Ok(None)".to_owned()
        } else {
            format!("Ok(Some(Text({text:?})))")
        };
        assert_eq!(
            format!("{:?}", read.values),
            format!(
                "PropertyReads([PropertyRead {{ id: Name, value: {name} }}, \
                 PropertyRead {{ id: Role, value: Ok(Some(Role(Window))) }}, \
                 PropertyRead {{ id: States, value: Ok(Some(States(StateSet(0)))) }}])"
            ),
            "{class}"
        );
        assert_eq!(
            (walked.nodes.len(), walked.end),
            (0, ReaderCrossingWalkEnd::Exhausted)
        );
    }
}

/// Core asks a focus read plain, as the desktop is when no window is in front,
/// for the same properties as any other focus, so each one that both APIs read
/// is answered and none fails the focus.
#[test]
fn a_plain_window_answers_every_property_both_apis_read() {
    use crate::platform::{PlainFacts, PlainRead};
    use verbatim_model::property::PROPERTIES;
    let set: Vec<PropertyId> = PROPERTIES
        .iter()
        .filter(|property| property.apis.uia.is_some() && property.apis.msaa)
        .map(|property| property.id)
        .collect();
    let mut reader = Reader::new();
    let script = reader.script();
    let found = PlainRead::Found(PlainFacts {
        text: "Program Manager".to_owned(),
        visible: true,
        disabled: true,
        multiline: false,
    });
    script.plain(DESKTOP, found);
    script.window(DESKTOP, facts("#32769", NOTEPAD));
    script.ancestor(DESKTOP, Ancestor::Root, Some(DESKTOP));
    script.ancestor(DESKTOP, Ancestor::RootOwner, Some(DESKTOP));
    script.ancestor(DESKTOP, Ancestor::Parent, Some(DESKTOP));
    script.program(NOTEPAD, None);
    script.desktop(Some(DESKTOP));
    let plain = Subject::<CoreRef<PlainWindow>>::plain(DESKTOP);
    let outcomes = reader.ask(vec![read(plain.into(), set.clone())]);
    let [StepOutcome::Done(Done::Read(read))] = outcomes.as_slice() else {
        panic!("a read: {outcomes:?}");
    };
    let answered: Vec<PropertyId> = read.values.0.iter().map(|read| read.id).collect();
    assert_eq!(answered, set);
    let said: Vec<_> = (read.values.0.iter())
        .filter_map(|read| Some((read.id, read.value.clone().expect("no read failed")?)))
        .collect();
    let desktop_class = || PropertyValue::Text("#32769".to_owned());
    let has = [
        (
            PropertyId::Name,
            PropertyValue::Text("Program Manager".to_owned()),
        ),
        (PropertyId::Role, PropertyValue::Role(Role::Window)),
        (
            PropertyId::States,
            PropertyValue::States(StateSet::from_iter([State::Disabled])),
        ),
        (PropertyId::NativeWindow, PropertyValue::Window(DESKTOP)),
        (PropertyId::Process, PropertyValue::Process(NOTEPAD)),
        (PropertyId::WindowClass, desktop_class()),
        (PropertyId::WindowShown, PropertyValue::Flag(true)),
        (PropertyId::WindowControlId, PropertyValue::Integer(0)),
        (PropertyId::ParentWindowClass, desktop_class()),
        (PropertyId::TopLevelWindowClass, desktop_class()),
    ];
    assert_eq!(said, has);
}

/// A hung edit window read plain is an edit field by its class, as NVDA's
/// window classes make it: multiline by its style, a Scintilla always, and no
/// window of another class, whose style's same bit says something else.
#[test]
fn a_plain_window_of_an_edit_class_is_an_edit_field() {
    use crate::platform::{PlainFacts, PlainRead};
    let window = WindowHandle::of::<50>();
    let field = Role::EditableText;
    for (class, multiline, role, states) in [
        ("Edit", false, field, StateSet::new()),
        ("WindowsForms10.EDIT.app.0.1", true, field, multi_line()),
        ("RICHEDIT50W", true, field, multi_line()),
        ("Scintilla", false, field, multi_line()),
        ("VerbatimHungStart", true, Role::Window, StateSet::new()),
    ] {
        let mut reader = Reader::new();
        let script = reader.script();
        let found = PlainRead::Found(PlainFacts {
            text: String::new(),
            visible: true,
            disabled: false,
            multiline,
        });
        script.plain(window, found);
        place(script, (window, class, NOTEPAD), true);
        let set = vec![PropertyId::Role, PropertyId::States];
        let plain = Subject::<CoreRef<PlainWindow>>::plain(window);
        let outcomes = reader.ask(vec![read(plain.into(), set)]);
        let [StepOutcome::Done(Done::Read(read))] = outcomes.as_slice() else {
            panic!("a read: {outcomes:?}");
        };
        let values = PropertyReads(vec![
            PropertyRead {
                id: PropertyId::Role,
                value: Ok(Some(PropertyValue::Role(role))),
            },
            PropertyRead {
                id: PropertyId::States,
                value: Ok(Some(PropertyValue::States(states))),
            },
        ]);
        assert_eq!(read.values, values, "{class}");
    }
}

/// The role and the states of a plain window are judged from one read of its
/// class, so both ask Windows no more than one does.
#[test]
fn a_plain_windows_role_and_states_share_one_read() {
    use crate::platform::{PlainFacts, PlainRead};
    let window = WindowHandle::of::<50>();
    let asked = |set: Vec<PropertyId>| {
        let mut reader = Reader::new();
        let script = reader.script();
        let found = PlainFacts {
            text: String::new(),
            visible: true,
            disabled: false,
            multiline: false,
        };
        script.plain(window, PlainRead::Found(found));
        place(script, (window, "Edit", NOTEPAD), true);
        let plain = Subject::<CoreRef<PlainWindow>>::plain(window);
        reader.ask(vec![read(plain.into(), set)]);
        reader.script().answered()
    };
    let one = asked(vec![PropertyId::Role]);
    assert_eq!(asked(vec![PropertyId::Role, PropertyId::States]), one);
}

/// A walk up from a plain window ends before a plain window Core knows, met
/// by its handle, as NVDA finds two plain windows of one handle equal
/// (`Window._isEqual`, `NVDAObjects/window/__init__.py` 187 to 188), and
/// found a node, as a walk of an application's nodes that meets one does.
#[test]
fn a_plain_walk_ends_before_a_plain_window_core_knows() {
    use crate::platform::{PlainFacts, PlainRead};
    let (child, form) = (WindowHandle::of::<50>(), WindowHandle::of::<60>());
    let mut reader = Reader::new();
    let plain = |reader: &mut Reader, window, first| {
        let found = PlainFacts {
            text: String::new(),
            visible: true,
            disabled: false,
            multiline: false,
        };
        reader.script().plain(window, PlainRead::Found(found));
        place(
            reader.script(),
            (window, "VerbatimHungStart", NOTEPAD),
            first,
        );
    };
    let subject = |window| Subject::<CoreRef<PlainWindow>>::plain(window).into();
    let mut held = Vec::new();
    for (window, first) in [(child, true), (form, false)] {
        plain(&mut reader, window, first);
        let outcomes = reader.ask(vec![read(subject(window), Vec::new())]);
        let [StepOutcome::Done(read)] = outcomes.as_slice() else {
            panic!("a read: {outcomes:?}");
        };
        held.push(Known::Node(super::super::calls_tests::node(read)));
    }
    plain(&mut reader, child, false);
    let script = reader.script();
    script.ancestor(child, Ancestor::Parent, Some(form));
    script.desktop(Some(DESKTOP));
    let stop = WalkStop {
        before: held,
        ..WalkStop::default()
    };
    let outcomes = reader.ask(vec![up_from(subject(child), stop, &[])]);
    let ended =
        "[Done(Ancestors(ReaderCrossingWalkAnswer { nodes: [], end: Before(1), probes: [] }))]";
    assert_eq!(format!("{outcomes:?}"), ended);
}

/// The multiline state alone.
fn multi_line() -> StateSet {
    StateSet::new().with(State::Multiline)
}

/// A plain window's steps end as NVDA's plain `Window` ends them:
/// a handle gone before its first read is not there; one
/// gone after it reads as NVDA reads a dead handle; it has no child, descendant
/// or related object it reads, is one of no node Core names, its walk ends at a
/// parent that is not the desktop, and a step that needs an object is refused.
#[test]
fn a_plain_windows_steps_end_as_nvdas_plain_window() {
    use crate::platform::{PlainFacts, PlainRead};
    let window = WindowHandle::of::<50>();
    let mut reader = Reader::new();
    let script = reader.script();
    script.plain(WindowHandle::of::<50>(), PlainRead::Gone);
    let set = vec![PropertyId::Name, PropertyId::States];
    let outcomes = reader.ask(vec![read(
        Subject::<CoreRef<PlainWindow>>::plain(window).into(),
        set.clone(),
    )]);
    assert_eq!(format!("{outcomes:?}"), "[NotThere(Object)]");

    let script = reader.script();
    let found = PlainRead::Found(PlainFacts {
        text: "Ghost".to_owned(),
        visible: true,
        disabled: false,
        multiline: false,
    });
    script.plain(WindowHandle::of::<50>(), found);
    place(script, (window, "Ghost", NOTEPAD), true);
    script.ancestor(
        WindowHandle::of::<50>(),
        Ancestor::Parent,
        Some(WindowHandle::of::<60>()),
    );
    script.desktop(Some(DESKTOP));
    script.plain(WindowHandle::of::<50>(), PlainRead::Gone);
    let it = || Subject::earlier(Earlier::fixture(StepPlace(0), None));
    let unknown = ReaderNodeRef::Uia(ReaderRef::sent(Id::mint(Keeper::Root, 77), None));
    let steps = vec![
        read(
            Subject::<CoreRef<PlainWindow>>::plain(window).into(),
            set.clone(),
        ),
        moved(it(), StepMove::FirstChild, &[]),
        Op::Subtree(BatchStep::boxed(Subtree::Raw {
            start: it(),
            enter: None,
            levels: DepthAndPause::default(),
            order: WalkOrder::Depth,
            reads: always(&[]),
            budget: Budget::MAX,
        })),
        Op::IsOneOf(BatchStep::boxed(IsOneOf {
            subject: it(),
            candidates: Candidates::AtAddress(NonEmpty::one(unknown)),
        })),
        up_from(it(), WalkStop::default(), &[]),
        read(it(), set),
        // A text step's earlier answer that names a plain window is
        // refused as it runs.
        caret(Subject::earlier(Earlier::fixture(StepPlace(0), None))),
        // A walk up that answered no node found nothing a later step's
        // condition holds of.
        Op::from(BatchStep {
            step: Read {
                subject: it(),
                set: ReadSet::new(),
            },
            when: Some(When {
                test: StepHolds {
                    on: StepPlace(4),
                    check: Check::Found,
                },
                negated: false,
            }),
        }),
    ];
    let outcomes = reader.ask(steps);
    let shown: Vec<String> = outcomes
        .iter()
        .map(|outcome| match outcome {
            StepOutcome::Done(Done::Read(read)) => format!("read {:?}", read.values),
            StepOutcome::Done(Done::Ancestors(walked)) => {
                format!("walk {} {:?}", walked.nodes.len(), walked.end)
            }
            other @ (StepOutcome::Done(_)
            | StepOutcome::Refused(_)
            | StepOutcome::NotThere(_)
            | StepOutcome::Failed(_)
            | StepOutcome::Skipped) => format!("{other:?}"),
        })
        .collect();
    let read = |name: &str, states: u32| {
        format!(
            "read PropertyReads([PropertyRead {{ id: Name, value: Ok({name}) }}, \
             PropertyRead {{ id: States, value: Ok(Some(States(StateSet({states})))) }}])"
        )
    };
    // A dead handle reads as NVDA's: no text, and invisible.
    let gone = read("None", 2_097_152);
    assert_eq!(
        shown,
        [
            read("Some(Text(\"Ghost\"))", 0).as_str(),
            "Done(PathFrom(Missed { at: 0 }))",
            "Done(Subtree(Tree(ReaderTreeAnswer { nodes: [], probes: [], end: Done })))",
            "Done(IsOneOf(None))",
            "walk 0 PlainFrom(WindowHandle(60))",
            gone.as_str(),
            "Refused(Unsupported)",
            "Skipped",
        ]
    );
}
