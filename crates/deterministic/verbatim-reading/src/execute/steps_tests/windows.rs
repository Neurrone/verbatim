//! The relations NVDA takes by window (`node/windows.rs`): a window a relation
//! reaches that no program's object stands for, the usable windows beside a
//! window's own object, and a window's own object that `accParent` skips. A
//! call no test scripted fails the test, and so does one scripted that is not
//! made.

use std::sync::Arc;

use super::super::calls_tests::{DESKTOP, NOTEPAD, Reader, facts, notepad};
use super::ancestors::walked;
use super::{BOX, FORM, OWN, WHOLE, always, at, msaa_ids, msaa_verdict, place_in};
use crate::arena::{Lent, Names, ReadIn};
use crate::node::AnswerPrograms;
use crate::platform::{
    Ancestor, CallError, Condition, Field, Step, Stepped, UnopenedElement, Value,
};
use crate::run::Run;
use crate::scripted::rules::{rules, rules_of};
use crate::scripted::{Apis, MayBlock, Script, el, scripted, scripted_listener, window_now};
use crate::values::cache_for;
use crate::values::tests::of_uia;
use crate::values::uia::{self, NATIVE_WINDOW};
use crate::worker::{Progress, Worker};
use verbatim_model::objects::{MsaaIds, objid};
use verbatim_model::property::PropertyId;
use verbatim_model::{Pid, WindowHandle};
use verbatim_protocol::peer::WorkerId;
use verbatim_protocol::peer::batch::{
    Batch, BatchStep, Done, Op, Read, ReadSet, Redirect, StepOutcome, Subject,
};
use verbatim_protocol::peer::fixtures::{self, head};
use verbatim_protocol::peer::walk::{
    Ancestors, NamedChild, PathFrom, RawPath, Relation, StepMove, Steps, UpBy, WalkStop,
};
use verbatim_protocol::peer::walk_answers::ReaderPathAnswer;
use verbatim_protocol::peer::{
    AppFailure, AppName, CoreRef, Id, Keeper, MsaaNodeRef, NodeRef, NodeWindow, ProcessKey,
    ProcessRun, Program, ProgramOf, ReaderNodeRef, ReaderRef, Time, UiaNode,
};
use verbatim_rule_types::WindowRules;
use verbatim_window_facts::answers::AskedProvider;
use verbatim_window_facts::{PlainFacts, PlainRead};
use verbatim_windows_calls::api::msaa::numbers::role;
use verbatim_windows_calls::api::msaa::{MsaaCall, NavDir};
use verbatim_windows_calls::api::uia::TreeStep;
use verbatim_windows_calls::object::ObjectId;

/// The window that the listener's path enters.
const INNER: WindowHandle = WindowHandle::of::<35>();

/// The ids of `window`'s own object, its window object or its client.
fn own(window: WindowHandle, object: i32) -> MsaaIds {
    MsaaIds {
        window,
        object,
        child: 0,
    }
}

/// The path of `relations` from the MSAA object at `start`.
fn path(start: MsaaIds, relations: &[Relation]) -> Op {
    let start: Subject<NodeRef> = Subject::<MsaaNodeRef>::event(start, Redirect::No).into();
    path_from(start, relations)
}

pub(super) fn path_from(start: Subject<NodeRef>, relations: &[Relation]) -> Op {
    Op::PathFrom(BatchStep::boxed(PathFrom::Raw {
        start,
        path: RawPath::try_from(relations.to_vec()).expect("a path"),
        reads: always(&[]),
    }))
}

/// What a path reached.
#[derive(Debug, PartialEq, Eq)]
enum To {
    /// An object of a program's, in this window.
    Object(WindowHandle),
    /// This window, as NVDA's plain `Window`, served by no program.
    Plain(WindowHandle),
    /// This window, read through MSAA, by the relation at this place.
    Msaa(u8, WindowHandle),
    /// Nothing, by the relation at this place.
    Missed(u8),
}

fn reached(outcomes: &[StepOutcome]) -> To {
    let [StepOutcome::Done(Done::PathFrom(answer))] = outcomes else {
        panic!("{outcomes:?}");
    };
    match answer {
        ReaderPathAnswer::Node(node) => match &node.node {
            ReaderNodeRef::Window(_) => {
                assert!(at(node).process.is_plain(), "{node:?}");
                To::Plain(at(node).handle)
            }
            ReaderNodeRef::Uia(_) | ReaderNodeRef::Msaa(_) => To::Object(at(node).handle),
        },
        ReaderPathAnswer::Missed { at } => To::Missed(*at),
        ReaderPathAnswer::Msaa { at, window } => To::Msaa(*at, *window),
    }
}

/// `object`, `window`'s own window object, fetched as a path's start, the
/// first of its answer to name Notepad.
fn starts_at_root(script: &mut Script, object: &'static str, window: WindowHandle) {
    let ids = own(window, objid::WINDOW);
    script.object(ids, Ok::<_, CallError>(el(object)));
    script.object_window(el(object), Ok::<_, CallError>(window));
    script.window(window, facts("Static", NOTEPAD));
    script.ancestor(window, Ancestor::Root, Some(FORM.0));
    script.ancestor(window, Ancestor::RootOwner, Some(FORM.0));
    script.program(NOTEPAD, notepad());
    script.desktop(Some(DESKTOP));
    is_root(script, object, window);
}

/// `object` is `window`'s own window object, NVDA's `WindowRoot`.
fn is_root(script: &mut Script, object: &'static str, window: WindowHandle) {
    script.object_ids(el(object), WHOLE);
    script.object_address(el(object), Some(own(window, objid::WINDOW)));
    let role = Ok::<_, CallError>(Value::I4(role::WINDOW));
    script.field(el(object), Field::Role, role);
}

/// `window` is found plain, with nothing read of it but its place.
fn is_plain(script: &mut Script, window: WindowHandle) {
    let found = PlainRead::Found(PlainFacts {
        text: String::new(),
        visible: true,
        disabled: false,
        multiline: false,
    });
    script.plain(window, found);
    place_in(script, (window, "Any", NOTEPAD), window.get());
}

/// The parent of a top-level window's own object is the desktop, NVDA's plain
/// `Window`, which has none, so a menu with nothing above it but the desktop
/// is told by its parent's missing parent
/// (`nvda/source/appModules/explorer.py` 407 to 414). It names no child.
#[test]
fn the_desktop_is_a_parent_that_has_none() {
    let parent = Relation::Move(StepMove::Parent);
    let cases: [(&[Relation], To); 3] = [
        (&[parent], To::Plain(DESKTOP)),
        (&[parent, parent], To::Missed(1)),
        (
            &[parent, Relation::Names(NamedChild::Focused)],
            To::Missed(1),
        ),
    ];
    for (relations, to) in cases {
        let mut reader = Reader::new();
        let script = reader.script();
        starts_at_root(script, "form_window", FORM.0);
        script.ancestor(FORM.0, Ancestor::Parent, Some(DESKTOP));
        script.desktop(Some(DESKTOP));
        match relations {
            [_] => is_plain(script, DESKTOP),
            [_, Relation::Move(_)] => {
                script.ancestor(DESKTOP, Ancestor::Parent, None);
            }
            _ => {}
        }
        let outcomes = reader.ask(vec![path(own(FORM.0, objid::WINDOW), relations)]);
        assert_eq!(reached(&outcomes), to, "{relations:?}");
    }
}

/// Scripts the element `pane` of window 34, whose first child is window 35's
/// root.
fn pane_with_a_window(script: &mut Script, first: bool) -> Subject<NodeRef> {
    let pane = WindowHandle::of::<34>();
    script.window(pane, facts("Fruit", NOTEPAD));
    script.window_element(pane, OWN, Ok::<_, CallError>(el("pane")));
    if first {
        script.window(pane, facts("Fruit", NOTEPAD));
        script.ancestor(pane, Ancestor::Root, Some(pane));
        script.ancestor(pane, Ancestor::RootOwner, Some(pane));
        script.program(NOTEPAD, notepad());
        script.desktop(Some(DESKTOP));
    }
    names_inner(script);
    Subject::<CoreRef<UiaNode>>::window(pane).into()
}

/// Scripts the pane's first child, an element that is the root of [`INNER`].
fn names_inner(script: &mut Script) {
    let child = Ok::<_, CallError>(Some(el("inner")));
    script.walk(
        el("pane"),
        TreeStep::FirstChild,
        &Condition::Raw,
        OWN,
        child,
    );
    script.caches("inner", NATIVE_WINDOW, &Value::I4(35));
    script.desktop(Some(DESKTOP));
}

/// A hung window a relation reaches is NVDA's plain `Window`, read by calls to
/// Windows alone (`nvda/source/NVDAObjects/window/__init__.py` 94 to 98); one
/// that has gone since is nothing.
#[test]
fn a_hung_window_a_relation_reaches_is_read_plain() {
    for gone in [false, true] {
        let mut reader = Reader::new();
        let script = reader.script();
        let start = pane_with_a_window(script, true);
        script.hung(INNER, true);
        if gone {
            script.plain(INNER, PlainRead::Gone);
        } else {
            is_plain(script, INNER);
        }
        let first = Relation::Move(StepMove::FirstChild);
        let outcomes = reader.ask(vec![path_from(start, &[first])]);
        let to = if gone {
            To::Missed(0)
        } else {
            To::Plain(INNER)
        };
        assert_eq!(reached(&outcomes), to);
    }
}

/// What the listener's path to a window of the class `class` reaches, in a run
/// that brings `rules`; `asks_top` when one of them names its top-level window.
fn listeners_path(
    worker: &mut Worker<Apis>,
    class: &str,
    (rules, asks_top): (Arc<WindowRules>, bool),
) -> To {
    let script = worker.platform.world();
    let (names, start) = super::listener::held("pane", super::listener::of_notepad(34));
    names_inner(script);
    script.hung(INNER, false);
    let before = script.whole_reads(INNER);
    script.window(INNER, facts(class, NOTEPAD));
    if asks_top {
        script.ancestor(INNER, Ancestor::Root, Some(INNER));
        script.window(INNER, facts(class, NOTEPAD));
    }
    let relations = [StepMove::FirstChild, StepMove::Next].map(Relation::Move);
    let batch = Batch::new(vec![path_from(start, &relations)], Vec::new()).expect("a batch");
    let run = Run::reading_owners(head(1), batch, rules);
    let outcome = worker.steps(run, &names);
    let Progress::Ran(run) = outcome else {
        panic!("the steps ran");
    };
    let to = reached(&run.finish());
    assert!(worker.platform.world().done(), "{:?}", worker.platform);
    // Read as it is judged, and as its own top-level window, and not again to say which
    // process serves it.
    let reads = worker.platform.world().whole_reads(INNER) - before;
    assert_eq!(reads, 1 + usize::from(asks_top), "{class}");
    to
}

/// A worker judges the windows of each run by the rules the run brings, not by
/// those it judged the run before by: only they say that the window of each is
/// read through MSAA, and it is asked for no provider. The listener, which reads
/// nothing through MSAA, answers which window the relation reached and at which
/// place of the path, with no call into it.
#[test]
fn each_run_is_judged_by_the_rules_it_brings() {
    const PEAR: &str = r#"
applications = "any"
[[window-rules]]
id = "a"
[window-rules.match]
window-class = "Pear"
[window-rules.action]
read-with = "msaa"
"#;
    let mut worker = Worker::new(WorkerId::mint(1), scripted_listener(), MayBlock);
    for (class, rules) in [
        ("Pear", (rules_of(&[PEAR]), false)),
        ("Edit", (rules(), true)),
    ] {
        let to = listeners_path(&mut worker, class, rules);
        assert_eq!(to, To::Msaa(0, INNER), "{class}");
    }
}

/// An outpost reads a child window of another program by the rules for that
/// program, as NVDA asks the module of the window's own process
/// (`UIAHandler/__init__.py`, `_isUIAWindowHelper`): a rule for the program the
/// outpost serves, which would have it read through UI Automation, says nothing of it.
/// The outpost knows its own program, and reads the other's once.
#[test]
fn an_outpost_reads_a_window_of_another_program_by_that_programs_rules() {
    const OF_ITS_OWN: &str = r#"
applications = ["notepad"]
[[window-rules]]
id = "a"
[window-rules.match]
window-class = "Static"
[window-rules.action]
read-with = "uia"
"#;
    const OF_THE_OTHER: &str = r#"
applications = ["other"]
[[window-rules]]
id = "a"
[window-rules.match]
window-class = "Static"
[window-rules.action]
read-with = "msaa"
"#;
    const OTHER: Pid = Pid::of::<9000>();
    let mut worker = Worker::new(WorkerId::mint(1), scripted(), MayBlock);
    let script = worker.platform.world();
    let pane = WindowHandle::of::<34>();
    let start = pane_with_a_window(script, false);
    script.window(pane, facts("Fruit", NOTEPAD));
    script.ancestor(pane, Ancestor::Root, Some(pane));
    script.ancestor(pane, Ancestor::RootOwner, Some(pane));
    script.hung(INNER, false);
    script.window(INNER, facts("Static", OTHER));
    let other = Program {
        key: ProcessKey::Run(ProcessRun {
            pid: OTHER,
            created: 1,
        }),
        name: AppName::of("other"),
    };
    script.program(OTHER, Some(other));
    script.object(
        own(INNER, objid::WINDOW),
        Ok::<_, CallError>(el("inner_window")),
    );
    place_in(script, (INNER, "Static", OTHER), INNER.get());
    script.desktop(Some(DESKTOP));
    let first = Relation::Move(StepMove::FirstChild);
    let batch = Batch::new(vec![path_from(start, &[first])], Vec::new()).expect("a batch");
    let run = Run::of_test(1, batch)
        .by_rules(rules_of(&[OF_ITS_OWN, OF_THE_OTHER]))
        .knowing(AnswerPrograms::seeded(NOTEPAD, notepad()));
    let Progress::Ran(run) = worker.steps(run, &Names::new()) else {
        panic!("the steps ran");
    };
    assert_eq!(reached(&run.finish()), To::Object(INNER));
    assert!(worker.platform.world().done(), "{:?}", worker.platform);
}

/// The listener's read of a focused element that is a window makes the same calls
/// with the rules of one program as with none: one of UI Automation, one read of the
/// window, and none of a program, since the element is kept with the program its
/// window is of.
#[test]
fn a_focused_window_element_is_read_with_no_call_for_the_rules() {
    const OF_ANOTHER: &str = r#"
applications = ["explorer"]
[[window-rules]]
id = "a"
[window-rules.match]
window-class = "Drawn"
[window-rules.action]
read-with = "uia"
"#;
    let calls = |modules: &[&str]| {
        let mut worker = Worker::new(WorkerId::mint(1), scripted_listener(), MayBlock);
        let focused = Id::mint(Keeper::Root, 1);
        let window = NodeWindow {
            program: ProgramOf::Owner(notepad().expect("a program")),
            ..fixtures::window(35)
        };
        let names = Names::from([(
            focused,
            Lent::of_kept(
                UnopenedElement::of::<Apis>(el("focused")),
                &ReadIn::of_test(window.clone()),
            ),
        )]);
        let script = worker.platform.world();
        let set = [PropertyId::WindowLineCount];
        let cached = cache_for(&of_uia(&set));
        script.refresh(el("focused"), &cached, Ok::<_, CallError>(el("focused")));
        for (property, value) in [
            (NATIVE_WINDOW, Value::I4(35)),
            (uia::HAS_TEXT, Value::Bool(false)),
        ] {
            script.caches("focused", property, &value);
        }
        script.window(INNER, facts("Drawn", NOTEPAD));
        script.blinking_caret(window_now().thread, None);
        let subject = Subject::from(&ReaderRef::<UiaNode>::sent(focused, Some(window)));
        let step = Op::Read(BatchStep::boxed(Read {
            subject,
            set: ReadSet::of(&set),
        }));
        let batch = Batch::new(vec![step], Vec::new()).expect("a batch");
        let run = Run::reading_owners(head(1), batch, rules_of(modules));
        let Progress::Ran(run) = worker.steps(run, &names) else {
            panic!("the steps ran");
        };
        let outcomes = run.finish();
        let [StepOutcome::Done(Done::Read(read))] = outcomes.as_slice() else {
            panic!("{outcomes:?}");
        };
        let [lines] = read.values.0.as_slice() else {
            panic!("{read:?}");
        };
        assert_eq!(lines.value, Ok(None));
        worker.platform.world().made().to_vec()
    };
    let made = calls(&[OF_ANOTHER]);
    assert_eq!(made, calls(&[]));
    let count = |of: &str| made.iter().filter(|call| call.starts_with(of)).count();
    let counts = ["[\"uia ", "[\"windows class_name\"", "[\"process "].map(count);
    assert_eq!(counts, [1, 1, 0], "{made:?}");
}

/// The windows beside the edit box: hidden, hung, then one NVDA steps to.
const HIDDEN: WindowHandle = WindowHandle::of::<61>();
const HUNG: WindowHandle = WindowHandle::of::<62>();
const USABLE: WindowHandle = WindowHandle::of::<63>();

/// Scripts `step` from one window to the next through [`HIDDEN`] and [`HUNG`]
/// to [`USABLE`], when `ends` is not set, or to no window.
fn past_unusable(
    script: &mut Script,
    from: WindowHandle,
    step: fn(&mut Script, WindowHandle, Option<WindowHandle>) -> &mut Script,
    ends: bool,
) {
    step(script, from, Some(HIDDEN));
    script.window_visible(HIDDEN, false);
    step(script, HIDDEN, Some(HUNG));
    script.window_visible(HUNG, true);
    script.hung(HUNG, true);
    step(script, HUNG, (!ends).then_some(USABLE));
    if !ends {
        script.window_visible(USABLE, true);
        script.hung(USABLE, false);
    }
}

/// `window` is entered in its own API, MSAA by the batch's verdict, by the
/// object `object`, its window object (`NVDAObjects/IAccessible/__init__.py`
/// 572 to 575).
fn enters_root(script: &mut Script, window: WindowHandle, object: &'static str) {
    script.desktop(Some(DESKTOP));
    is_msaa(script, window);
    script.object(own(window, objid::WINDOW), Ok::<_, CallError>(el(object)));
    place_in(script, (window, "Static", NOTEPAD), FORM.0.get());
}

/// `window`, of a class that says nothing, is not hung: the batch's verdict
/// has its API.
fn is_msaa(script: &mut Script, window: WindowHandle) {
    script.hung(window, false);
    script.window(window, facts("Static", NOTEPAD));
    script.ancestor(window, Ancestor::Root, Some(FORM.0));
    script.window(FORM.0, facts(FORM.1, NOTEPAD));
}

/// The sibling of a window's own object is the nearest usable window's
/// window object: hidden and hung windows are passed over with no call into
/// their application, and there is none past the last
/// (`NVDAObjects/IAccessible/__init__.py` 2330 to 2334,
/// `NVDAObjects/window/__init__.py` 29 to 42 and 255 to 267).
#[test]
fn a_window_objects_siblings_are_the_usable_windows_beside_it() {
    type Beside = fn(&mut Script, WindowHandle, Option<WindowHandle>) -> &mut Script;
    let directions: [(StepMove, Beside); 2] = [
        (StepMove::Next, |script, window, to| script.next(window, to)),
        (StepMove::Previous, |script, window, to| {
            script.previous(window, to)
        }),
    ];
    for (step, beside) in directions {
        for ends in [false, true] {
            let mut reader = Reader::new();
            let script = reader.script();
            starts_at_root(script, "box_window", BOX.0);
            past_unusable(script, BOX.0, beside, ends);
            if !ends {
                enters_root(script, USABLE, "beside");
            }
            let to = path(own(BOX.0, objid::WINDOW), &[Relation::Move(step)]);
            let verdicts = vec![msaa_verdict(63)];
            let outcomes = reader.ask_judged(vec![to], verdicts);
            let expected = if ends {
                To::Missed(0)
            } else {
                To::Object(USABLE)
            };
            assert_eq!(reached(&outcomes), expected, "{step:?}");
            // As it is judged, and once its application gave the object, which places it.
            let reads = reader.script().whole_reads(USABLE);
            assert_eq!(reads, if ends { 0 } else { 2 }, "{step:?}");
        }
    }
}

/// A window that is its own sibling ends the search, which would not end.
#[test]
fn a_window_that_is_its_own_sibling_ends_the_search() {
    let mut reader = Reader::new();
    let script = reader.script();
    starts_at_root(script, "box_window", BOX.0);
    script.next(BOX.0, Some(HIDDEN));
    script.window_visible(HIDDEN, false);
    script.next(HIDDEN, Some(HIDDEN));
    let to = path(own(BOX.0, objid::WINDOW), &[Relation::Move(StepMove::Next)]);
    assert_eq!(reached(&reader.ask(vec![to])), To::Missed(0));
}

/// The first and last child of the desktop are its first and last usable
/// windows (`NVDAObjects/window/__init__.py` 269 to 285): the last is looked
/// for backwards from the last of all.
#[test]
fn a_plain_windows_children_are_its_usable_windows() {
    for step in [StepMove::FirstChild, StepMove::LastChild] {
        let mut reader = Reader::new();
        let script = reader.script();
        starts_at_root(script, "form_window", FORM.0);
        script.ancestor(FORM.0, Ancestor::Parent, Some(DESKTOP));
        script.desktop(Some(DESKTOP));
        if step == StepMove::FirstChild {
            script.top_child(DESKTOP, Some(HIDDEN));
            script.window_visible(HIDDEN, false);
            script.next(HIDDEN, Some(USABLE));
        } else {
            script.top_child(DESKTOP, Some(USABLE));
            script.next(USABLE, Some(HIDDEN));
            script.next(HIDDEN, None);
            script.window_visible(HIDDEN, false);
            script.previous(HIDDEN, Some(USABLE));
        }
        script.window_visible(USABLE, true);
        script.hung(USABLE, false);
        enters_root(script, USABLE, "beside");
        let relations = [StepMove::Parent, step].map(Relation::Move);
        let to = path(own(FORM.0, objid::WINDOW), &relations);
        let outcomes = reader.ask_judged(vec![to], vec![msaa_verdict(63)]);
        assert_eq!(reached(&outcomes), To::Object(USABLE), "{step:?}");
    }
}

/// The edit box's client object, whose `accParent` is `above`, an object of
/// the form's window, up to the reads that ask whether it skipped the box's
/// window object: the form is the parent window of the box's.
fn skips(script: &mut Script) {
    script.object(own(BOX.0, objid::CLIENT), Ok::<_, CallError>(el("box")));
    script.object_window(el("box"), Ok::<_, CallError>(BOX.0));
    script.window(BOX.0, facts(BOX.1, NOTEPAD));
    script.ancestor(BOX.0, Ancestor::Root, Some(FORM.0));
    script.ancestor(BOX.0, Ancestor::RootOwner, Some(FORM.0));
    script.program(NOTEPAD, notepad());
    script.desktop(Some(DESKTOP));
    script.object_ids(el("box"), WHOLE);
    script.object_address(el("box"), msaa_ids(51, objid::CLIENT, 0));
    script.object_parent(el("box"), Ok::<_, CallError>(Some(el("above"))));
    script.object_window(el("above"), Ok::<_, CallError>(FORM.0));
    script.desktop(Some(DESKTOP));
}

/// The box's role, as it is asked, `role`.
fn has_role(script: &mut Script, object: &'static str, role: i32) {
    script.field(el(object), Field::Role, Ok(Value::I4(role)));
}

/// The walk goes on to `above`, an object of the form.
fn goes_to_above(script: &mut Script) {
    script.desktop(Some(DESKTOP));
    script.hung(FORM.0, false);
    script.window(FORM.0, facts(FORM.1, NOTEPAD));
    script.ancestor(FORM.0, Ancestor::Root, Some(FORM.0));
    script.window(FORM.0, facts(FORM.1, NOTEPAD));
    place_in(script, FORM, 50);
}

/// The API of the box's window is asked, MSAA by its class, then the form's,
/// which the batch's verdict has.
fn both_are_msaa(script: &mut Script) {
    script.hung(BOX.0, false);
    script.window(BOX.0, facts(BOX.1, NOTEPAD));
    script.ancestor(BOX.0, Ancestor::Root, Some(FORM.0));
    script.window(FORM.0, facts(FORM.1, NOTEPAD));
    script.hung(FORM.0, false);
    script.window(FORM.0, facts(FORM.1, NOTEPAD));
    script.ancestor(FORM.0, Ancestor::Root, Some(FORM.0));
    script.window(FORM.0, facts(FORM.1, NOTEPAD));
}

/// The first `MOST` above the box's client object, `set` read of each.
fn above<const MOST: u8>(set: &[PropertyId]) -> Op {
    let start = Subject::<MsaaNodeRef>::event(own(BOX.0, objid::CLIENT), Redirect::No).into();
    Op::Ancestors(BatchStep::boxed(Ancestors::Raw {
        start,
        up: UpBy::Parent,
        include_start: false,
        stop: WalkStop {
            most: Some(Steps::of::<MOST>()),
            ..WalkStop::default()
        },
        reads: always(set),
    }))
}

/// An `accParent` that skips the window's own object, answering the parent
/// window's client, has that object put back, and the client above it is the
/// one fetched to tell so, not asked for again
/// (`NVDAObjects/IAccessible/__init__.py` 1245 to 1255). With no verdict on
/// the parent window, one probe answers for the whole walk.
#[test]
fn a_window_object_that_acc_parent_skips_is_put_back() {
    for probed in [false, true] {
        let mut reader = Reader::new();
        let script = reader.script();
        skips(script);
        script.ancestor(BOX.0, Ancestor::Parent, Some(FORM.0));
        has_role(script, "box", role::CLIENT);
        both_are_msaa(script);
        if probed {
            script.now(Time(0));
            script.provider(FORM.0, Ok::<_, CallError>(AskedProvider::NoProvider));
            script.window(FORM.0, facts(FORM.1, NOTEPAD));
        }
        script.object(own(FORM.0, objid::CLIENT), Ok::<_, CallError>(el("form")));
        script.same_object(el("form"), el("above"), true);
        script.object(
            own(BOX.0, objid::WINDOW),
            Ok::<_, CallError>(el("box_window")),
        );
        has_role(script, "box_window", role::WINDOW);
        place_in(script, BOX, 50);
        // The step up from it, by its window.
        is_root(script, "box_window", BOX.0);
        script.ancestor(BOX.0, Ancestor::Parent, Some(FORM.0));
        goes_to_above(script);
        let verdicts = if probed {
            Vec::new()
        } else {
            vec![msaa_verdict(50)]
        };
        let outcomes = reader.ask_judged(vec![above::<2>(&[])], verdicts);
        let walked = walked(&outcomes);
        let windows: Vec<_> = walked.nodes.iter().map(|node| at(node).handle).collect();
        assert_eq!(windows, [BOX.0, FORM.0]);
        assert_eq!(walked.probes.len(), usize::from(probed));
        let fetches = reader.script().fetches(FORM.0, objid::CLIENT);
        assert_eq!(fetches, 1, "the parent's client");
    }
}

/// A window's object that does not say so by its address, as Windows Forms'
/// edit box's, goes up by `accParent`, and the role the walk read of it tells
/// that nothing was skipped, with no second read of it.
#[test]
fn a_role_the_walk_read_is_not_asked_for_again() {
    let mut reader = Reader::new();
    let script = reader.script();
    script.object(own(BOX.0, objid::CLIENT), Ok::<_, CallError>(el("box")));
    script.object_window(el("box"), Ok::<_, CallError>(BOX.0));
    script.window(BOX.0, facts(BOX.1, NOTEPAD));
    script.ancestor(BOX.0, Ancestor::Root, Some(FORM.0));
    script.ancestor(BOX.0, Ancestor::RootOwner, Some(FORM.0));
    script.program(NOTEPAD, notepad());
    script.desktop(Some(DESKTOP));
    script.object_ids(el("box"), WHOLE);
    script.object_address(el("box"), msaa_ids(51, objid::CLIENT, 0));
    script.object_parent(el("box"), Ok::<_, CallError>(Some(el("box_window"))));
    script.object_window(el("box_window"), Ok::<_, CallError>(BOX.0));
    place_in(script, BOX, 50);
    let reads_role = |script: &mut Script, object, role| {
        has_role(script, object, role);
        script.field(el(object), Field::State, Ok(Value::I4(0)));
    };
    reads_role(script, "box_window", role::WINDOW);
    script.object_ids(el("box_window"), WHOLE);
    script.object_address(el("box_window"), None::<MsaaIds>);
    script.object_parent(el("box_window"), Ok::<_, CallError>(Some(el("form"))));
    script.object_window(el("form"), Ok::<_, CallError>(FORM.0));
    goes_to_above(script);
    reads_role(script, "form", role::CLIENT);
    let walk = above::<2>(&[PropertyId::Role]);
    let outcomes = reader.ask_judged(vec![walk], vec![msaa_verdict(50)]);
    let windows = walked(&outcomes).nodes.iter().map(|node| at(node).handle);
    assert_eq!(windows.collect::<Vec<_>>(), [BOX.0, FORM.0]);
    let role = MsaaCall::Role {
        object: el("box_window"),
    };
    assert_eq!(reader.script().times(role), 1);
    // As it is judged, and as its own top-level window, and not again to place the object
    // that was reached before.
    assert_eq!(reader.script().whole_reads(FORM.0), 2);
}

/// What a case scripts.
type Scripts<'a> = &'a dyn Fn(&mut Script);

/// The parent stays what `accParent` answers where the box's window is not a
/// child of its window, where the object is itself a window, where the parent
/// window is read through UI Automation, where `accParent` answers another object of
/// the parent window than its client, and where that client, or the box's
/// window object, cannot be read: each asks the application for the box's
/// role, that client and the box's window object no more than tells it so.
#[test]
fn an_acc_parent_that_skips_no_window_object_is_kept() {
    let unread = || Err::<ObjectId, _>(CallError::Failed(AppFailure::Unreadable));
    let other_parent = |script: &mut Script| {
        script.ancestor(BOX.0, Ancestor::Parent, Some(HIDDEN));
    };
    let a_window = |script: &mut Script| {
        script.ancestor(BOX.0, Ancestor::Parent, Some(FORM.0));
        has_role(script, "box", role::WINDOW);
    };
    let is_skipper = |script: &mut Script| {
        script.ancestor(BOX.0, Ancestor::Parent, Some(FORM.0));
        has_role(script, "box", role::CLIENT);
    };
    let of_uia = move |script: &mut Script| {
        is_skipper(script);
        both_are_msaa(script);
        // The walk's step into the form, which reaches its element.
        script.window_element(FORM.0, OWN, Ok::<_, CallError>(el("form")));
    };
    let of_another = move |script: &mut Script| {
        is_skipper(script);
        both_are_msaa(script);
        script.object(own(FORM.0, objid::CLIENT), Ok::<_, CallError>(el("form")));
        script.same_object(el("form"), el("above"), false);
        script.object_address(el("above"), msaa_ids(50, objid::WINDOW, 0));
    };
    let no_client = move |script: &mut Script| {
        is_skipper(script);
        both_are_msaa(script);
        script.object(own(FORM.0, objid::CLIENT), unread());
    };
    let no_root = move |script: &mut Script| {
        is_skipper(script);
        both_are_msaa(script);
        script.object(own(FORM.0, objid::CLIENT), Ok::<_, CallError>(el("form")));
        script.same_object(el("form"), el("above"), true);
        script.object(own(BOX.0, objid::WINDOW), unread());
    };
    let uia = verbatim_protocol::peer::batch::Verdict {
        backend: verbatim_model::Backend::Uia,
        ..msaa_verdict(50)
    };
    let cases: [(&str, Scripts<'_>, _, _); 6] = [
        // Then how often the box's role, the parent's client, a comparison of that
        // client, the box's window object and the parent's element are asked for.
        (
            "another parent window",
            &other_parent,
            msaa_verdict(50),
            [0, 0, 0, 0, 0],
        ),
        (
            "a window itself",
            &a_window,
            msaa_verdict(50),
            [1, 0, 0, 0, 0],
        ),
        (
            "a parent window of UI Automation",
            &of_uia,
            uia,
            [1, 0, 0, 0, 1],
        ),
        (
            "another object",
            &of_another,
            msaa_verdict(50),
            [1, 1, 1, 0, 0],
        ),
        (
            "a client not read",
            &no_client,
            msaa_verdict(50),
            [1, 1, 0, 0, 0],
        ),
        (
            "a window object not read",
            &no_root,
            msaa_verdict(50),
            [1, 1, 1, 1, 0],
        ),
    ];
    for (case, scripts, verdict, asked) in cases {
        let mut reader = Reader::new();
        let script = reader.script();
        skips(script);
        scripts(script);
        goes_to_above(script);
        let verdicts = vec![verdict];
        let outcomes = reader.ask_judged(vec![above::<1>(&[])], verdicts);
        let [node] = walked(&outcomes).nodes.as_slice() else {
            panic!("{case}: {outcomes:?}");
        };
        assert_eq!(at(node).handle, FORM.0, "{case}");
        let script = reader.script();
        let calls = [
            script.times(MsaaCall::Role { object: el("box") }),
            script.fetches(FORM.0, objid::CLIENT),
            script.times(MsaaCall::Canonical { object: el("form") }),
            script.fetches(BOX.0, objid::WINDOW),
            script.element_fetches(FORM.0, OWN),
        ];
        assert_eq!(calls, asked, "{case}");
    }
}

/// The siblings of a window's client object, which is no window's own object,
/// are its `accNavigate`'s, though its window has usable ones beside it.
#[test]
fn an_object_that_is_no_window_steps_by_navigation() {
    let mut reader = Reader::new();
    let script = reader.script();
    script.object(own(BOX.0, objid::CLIENT), Ok::<_, CallError>(el("box")));
    script.object_window(el("box"), Ok::<_, CallError>(BOX.0));
    script.window(BOX.0, facts(BOX.1, NOTEPAD));
    script.ancestor(BOX.0, Ancestor::Root, Some(FORM.0));
    script.ancestor(BOX.0, Ancestor::RootOwner, Some(FORM.0));
    script.program(NOTEPAD, notepad());
    script.desktop(Some(DESKTOP));
    script.object_ids(el("box"), WHOLE);
    script.object_address(el("box"), msaa_ids(51, objid::CLIENT, 0));
    let nothing = Ok::<_, CallError>(Stepped::<ObjectId>::Nothing);
    script.object_step(el("box"), Step::Navigate(NavDir::Next), nothing);
    let to = path(own(BOX.0, objid::CLIENT), &[Relation::Move(StepMove::Next)]);
    assert_eq!(reached(&reader.ask(vec![to])), To::Missed(0));
}
