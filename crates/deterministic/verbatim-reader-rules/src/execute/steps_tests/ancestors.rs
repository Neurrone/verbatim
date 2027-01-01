//! What a walk up from a node answers: each end it has, and the node it is
//! at.

use super::super::calls_tests::{
    DESKTOP, NOTEPAD, NOTEPAD_TOP, REUSER, Reader, facts, notepad, place, read,
};
use super::{BOX, FORM, WHOLE, always, at, msaa_ids, place_in, read_first, up_from};
use crate::platform::{Ancestor, Condition, Field, TextField};
use crate::platform::{CallError, GoneBy, Value};
use crate::scripted::{Script, el};
use crate::values::uia;
use crate::values::uia::NATIVE_WINDOW;
use verbatim_model::objects::{EventIds, HeldIds, MsaaIds, objid};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Backend, Pid, Role, State, StateSet, WindowHandle};
use verbatim_protocol::peer::AppFailure;
use verbatim_protocol::peer::batch::{
    BatchStep, Done, Op, ReadSet, Redirect, StepOutcome, Subject, Verdict,
};
use verbatim_protocol::peer::fixtures::{focus_subject, raw_window};
use verbatim_protocol::peer::walk::{Ancestors, NodeReads, Steps, UpBy, WalkStop};
use verbatim_protocol::peer::walk_answers::{
    ReaderCrossingWalkAnswer, ReaderCrossingWalkEnd as WalkEnd,
};
use verbatim_protocol::peer::{
    AppName, CoreRef, Matcher, MsaaNodeRef, NodeRef, ProcessKey, ProcessRun, Program, ServedBy,
    Time, UiaNode,
};
use verbatim_test_log::{kinds, logged};
use verbatim_window_facts::{PlainFacts, PlainRead};
use verbatim_windows_calls::api::msaa::numbers::role;
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::api::uia::{ConditionValue, TreeStep};
use verbatim_windows_calls::object::ObjectId;

/// A walk up from a top-level window's node whose first parent read times
/// out has nothing to go on from, so the step fails with the read: the
/// failure is logged once, by the step's outcome, not by the walk too.
#[test]
fn a_walk_that_fails_at_its_first_parent_logs_the_failure_once() {
    let mut reader = Reader::new();
    let script = reader.script();
    script.focused(&[NATIVE_WINDOW], Ok::<_, CallError>(el("notepad")));
    script.caches("notepad", NATIVE_WINDOW, &Value::I4(30));
    place(script, (NOTEPAD_TOP, "Notepad", NOTEPAD), true);
    let timed_out = CallError::Failed(AppFailure::TimedOut);
    let up = Err::<Option<ObjectId>, _>(timed_out);
    script.walk(
        el("notepad"),
        TreeStep::Parent,
        &Condition::Raw,
        &[NATIVE_WINDOW],
        up,
    );
    let steps = vec![
        read(focus_subject(), Vec::new()),
        up_from(read_first(), WalkStop::default(), &[]),
    ];
    let (outcomes, lines) = logged(|| reader.ask(steps));
    let [StepOutcome::Done(Done::Read(_)), walked] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert_eq!(format!("{walked:?}"), "Failed(Call(TimedOut))");
    assert_eq!(kinds(&lines), [verbatim_log::LineKind::DebugWarning]);
}

/// An element that goes right after its cache is filled, as an edit whose flyout
/// closes, is answered with what the cache holds: its role asks nothing of its
/// parent, and the walk goes on from its window's parent, here the desktop.
#[test]
fn an_element_gone_after_its_cache_fill_answers_its_role() {
    let mut reader = Reader::new();
    let script = reader.script();
    let cache = [
        uia::CONTROL_TYPE,
        NATIVE_WINDOW,
        uia::TOGGLE_STATE,
        uia::IS_DIALOG,
    ];
    script.focused(&cache, Ok::<_, CallError>(el("notepad")));
    script.caches("notepad", NATIVE_WINDOW, &Value::I4(30));
    script.caches(
        "notepad",
        uia::CONTROL_TYPE,
        &Value::I4(uia::control_type::EDIT),
    );
    script.caches("notepad", uia::IS_DIALOG, &Value::Absent);
    place(script, (NOTEPAD_TOP, "Notepad", NOTEPAD), true);
    script.walk(
        el("notepad"),
        TreeStep::Parent,
        &Condition::Raw,
        &[NATIVE_WINDOW],
        Err::<Option<ObjectId>, _>(CallError::Gone(GoneBy::Check)),
    );
    script.ancestor(NOTEPAD_TOP, Ancestor::Parent, Some(DESKTOP));
    script.desktop(Some(DESKTOP));
    let steps = vec![
        read(focus_subject(), vec![PropertyId::Role]),
        up_from(read_first(), WalkStop::default(), &[]),
    ];
    let outcomes = reader.ask(steps);
    let [
        StepOutcome::Done(Done::Read(answered)),
        StepOutcome::Done(Done::Ancestors(walked)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    let role = answered
        .values
        .0
        .iter()
        .find(|read| read.id == PropertyId::Role);
    assert_eq!(
        role.map(|read| &read.value),
        Some(&Ok(Some(PropertyValue::Role(Role::EditableText))))
    );
    assert_eq!((walked.nodes.len(), walked.end), (0, WalkEnd::Exhausted));
}

/// Scripts a walk up from the edit box's client object: its window object,
/// then the form's client, by the window object's parent window, and the
/// form's window object, at the top; the form's provider is probed when
/// `probes`.
fn walks_from_box(script: &mut Script, probes: bool) {
    walks_to_form(script);
    walks_on_from_form(script, probes);
}

/// The rest of [`walks_from_box`], from the step into the form.
pub(super) fn walks_on_from_form(script: &mut Script, probes: bool) {
    script.hung(WindowHandle::of::<50>(), false);
    script.window(WindowHandle::of::<50>(), facts(FORM.1, NOTEPAD));
    script.ancestor(WindowHandle::of::<50>(), Ancestor::Root, Some(FORM.0));
    script.window(WindowHandle::of::<50>(), facts(FORM.1, NOTEPAD));
    if probes {
        script.now(Time(0));
        let none = verbatim_window_facts::answers::AskedProvider::NoProvider;
        script.provider(WindowHandle::of::<50>(), Ok::<_, CallError>(none));
        script.window(WindowHandle::of::<50>(), facts(FORM.1, NOTEPAD));
    }
    script.object(
        MsaaIds {
            window: WindowHandle::of::<50>(),
            object: objid::CLIENT,
            child: 0,
        },
        Ok::<_, CallError>(el("form")),
    );
    place_in(script, FORM, 50);
    script.object_ids(el("form"), WHOLE);
    script.object_address(el("form"), msaa_ids(50, objid::CLIENT, 0));
    let parent = Ok::<_, CallError>(Some(el("form_window")));
    script.object_parent(el("form"), parent);
    script.object_window(el("form_window"), Ok::<_, CallError>(FORM.0));
    place_in(script, FORM, 50);
    script.object_ids(el("form_window"), WHOLE);
    script.object_address(el("form_window"), msaa_ids(50, objid::WINDOW, 0));
    script.field(
        el("form_window"),
        Field::Role,
        Ok::<_, CallError>(Value::I4(role::WINDOW)),
    );
    script.ancestor(WindowHandle::of::<50>(), Ancestor::Parent, Some(DESKTOP));
    script.desktop(Some(DESKTOP));
}

/// Scripts a walk up from the edit box's client object to its window
/// object, whose parent window is the form's, up to the form's API.
fn walks_to_form(script: &mut Script) {
    walks_to_form_from(script, msaa_ids(51, objid::WINDOW, 0));
}

/// [`walks_to_form`], the box's window object at `box_window`.
pub(super) fn walks_to_form_from(script: &mut Script, box_window: Option<impl Into<EventIds>>) {
    walks_to_box_window(script, box_window);
    goes_to_form(script);
}

/// The step from the box's window object to its parent window, the form.
pub(super) fn goes_to_form(script: &mut Script) {
    script.ancestor(WindowHandle::of::<51>(), Ancestor::Parent, Some(FORM.0));
    script.desktop(Some(DESKTOP));
}

/// Scripts a walk up from the edit box's client object to its window
/// object, at `box_window`.
pub(super) fn walks_to_box_window(script: &mut Script, box_window: Option<impl Into<EventIds>>) {
    let ids = msaa_ids;
    script.object(
        MsaaIds {
            window: WindowHandle::of::<51>(),
            object: objid::CLIENT,
            child: 0,
        },
        Ok::<_, CallError>(el("box")),
    );
    script.object_window(el("box"), Ok::<_, CallError>(BOX.0));
    script.window(WindowHandle::of::<51>(), facts(BOX.1, NOTEPAD));
    script.ancestor(WindowHandle::of::<51>(), Ancestor::Root, Some(FORM.0));
    script.ancestor(WindowHandle::of::<51>(), Ancestor::RootOwner, Some(FORM.0));
    script.program(Pid::of::<8120>(), notepad());
    script.desktop(Some(DESKTOP));
    script.object_ids(el("box"), WHOLE);
    script.object_address(el("box"), ids(51, objid::CLIENT, 0));
    let parent = Ok::<_, CallError>(Some(el("box_window")));
    script.object_parent(el("box"), parent);
    script.object_window(el("box_window"), Ok::<_, CallError>(BOX.0));
    place_in(script, BOX, 50);
    script.object_ids(el("box_window"), WHOLE);
    script.object_address(el("box_window"), box_window);
    script.field(
        el("box_window"),
        Field::Role,
        Ok::<_, CallError>(Value::I4(role::WINDOW)),
    );
}

/// A walk into a hung window ends there, its API plain whatever its
/// class, so neither its class nor its provider is read
/// (`nvda/source/NVDAObjects/window/__init__.py` 97 to 98).
#[test]
fn a_walk_into_a_hung_window_reads_no_class() {
    let mut reader = Reader::new();
    walks_to_form(reader.script());
    reader.script().hung(WindowHandle::of::<50>(), true);
    // The hung window's own facts, which the walk's end judges.
    reader
        .script()
        .window(WindowHandle::of::<50>(), facts(FORM.1, NOTEPAD));
    let outcomes = reader.ask(vec![walk_from_box(WalkStop::default(), &[])]);
    let walked = walked(&outcomes);
    let windows: Vec<_> = walked.nodes.iter().map(|read| at(read).handle).collect();
    assert_eq!(windows, [BOX.0]);
    assert_eq!(walked.end, WalkEnd::PlainFrom(FORM.0));
    assert_eq!(walked.probes, []);
}

/// A walk up from the edit box's client object, until `stop`, `set` read of
/// each node.
pub(super) fn walk_from_box(stop: WalkStop, set: &[PropertyId]) -> Op {
    let client = MsaaIds {
        window: BOX.0,
        object: objid::CLIENT,
        child: 0,
    };
    up_from(
        Subject::<MsaaNodeRef>::event(client, Redirect::No).into(),
        stop,
        set,
    )
}

/// The one walk a batch answered.
pub(super) fn walked(outcomes: &[StepOutcome]) -> &ReaderCrossingWalkAnswer {
    let [StepOutcome::Done(Done::Ancestors(walked))] = outcomes else {
        panic!("{outcomes:?}");
    };
    walked
}

/// A walk into a window no class decides probes its provider only when
/// Core sent no verdict on it, and gives Core the probe; with a verdict it
/// makes no probe, and walks alike
/// (`nvda/source/NVDAObjects/window/__init__.py` 84 to 121).
#[test]
fn a_walk_probes_a_window_only_when_core_sent_no_verdict_on_it() {
    let names = |script: &mut Script| {
        let names = [
            ("box_window", "Box"),
            ("form", "Form"),
            ("form_window", "Form"),
        ];
        for (object, name) in names {
            let name = Ok::<_, CallError>(Value::Text(name.to_owned()));
            let role = if object.ends_with("window") {
                role::WINDOW
            } else {
                role::CLIENT
            };
            script.field(el(object), Field::Role, Ok::<_, CallError>(Value::I4(role)));
            script.field(el(object), Field::Text(TextField::Name), name);
        }
    };
    let mut reader = Reader::new();
    walks_from_box(reader.script(), true);
    names(reader.script());
    let probed = reader.ask(vec![walk_from_box(
        WalkStop::default(),
        &[PropertyId::Name],
    )]);
    walks_from_box(reader.script(), false);
    names(reader.script());
    let verdict = Verdict {
        window: FORM.0,
        backend: Backend::Msaa,
    };
    let walk = walk_from_box(WalkStop::default(), &[PropertyId::Name]);
    let decided = reader.ask_judged(vec![walk], vec![verdict]);
    let windows = |walked: &ReaderCrossingWalkAnswer| {
        let windows = walked.nodes.iter().map(|read| at(read).handle);
        windows.collect::<Vec<_>>()
    };
    let (probed, decided) = (walked(&probed), walked(&decided));
    let probe = "[Probe { window: WindowHandle(50), thread: ThreadId(8124), answer: NoProvider, began_us: 0 }]";
    assert_eq!(format!("{:?}", probed.probes), probe);
    assert_eq!(decided.probes, []);
    for walked in [probed, decided] {
        assert_eq!(walked.end, WalkEnd::Exhausted);
        assert_eq!(windows(walked), [BOX.0, FORM.0, FORM.0]);
    }
}

/// A window object's parent is its parent window's client object, at that
/// window's event ids, as `WindowRoot`'s parent is
/// (`nvda/source/NVDAObjects/IAccessible/__init__.py` 2325 to 2328, through
/// `NVDAObjects/window/__init__.py` 287 to 292, whose `relation="parent"`
/// gives `OBJID_CLIENT` at child 0 in `IAccessible.kwargsFromSuper`, 564 to
/// 578). A window object reached by `accParent` takes its event ids from its
/// identity, as NVDA's object built with no event ids does (`__init__.py`
/// 803 to 808): its window's `OBJID_WINDOW` at child 0, so the box's and the
/// form's window objects are at (51, 0, 0) and (50, 0, 0), not unaddressed. A
/// walk by parent looks for no group box: no window beside the box's is asked for.
#[test]
fn a_window_objects_parent_is_its_parent_windows_client_by_event_ids() {
    let mut reader = Reader::new();
    let script = reader.script();
    walks_from_box(script, true);
    let client = MsaaIds {
        window: FORM.0,
        object: objid::CLIENT,
        child: 0,
    };
    let at_client = HeldIds {
        event: Some(client.event_ids()),
        held_child: 0,
    };
    script.object_ids(el("form"), at_client);
    let outcomes = reader.ask(vec![walk_from_box(
        WalkStop::default(),
        &[PropertyId::MsaaAddress],
    )]);
    let walked = walked(&outcomes);
    let addresses: Vec<_> = walked
        .nodes
        .iter()
        .map(|read| format!("{:?}", read.values))
        .collect();
    let address = |event: &str| {
        format!(
            "PropertyReads([PropertyRead {{ id: MsaaAddress, value: Ok(Some(MsaaAddress(HeldIds \
             {{ event: {event}, held_child: 0 }}))) }}])"
        )
    };
    let form_client = "Some(EventIds { window: Some(WindowHandle(50)), object: -4, child: 0 })";
    let box_window = "Some(EventIds { window: Some(WindowHandle(51)), object: 0, child: 0 })";
    let form_window = "Some(EventIds { window: Some(WindowHandle(50)), object: 0, child: 0 })";
    let expected = [
        address(box_window),
        address(form_client),
        address(form_window),
    ];
    assert_eq!(addresses, expected);
    assert_eq!(walked.end, WalkEnd::Exhausted);
}

/// Scripts the pane of window 34 and `up`, each the one before's parent in
/// that window, with its name; and gives the pane as a walk's start, fetched
/// with `start`.
fn below(
    script: &mut Script,
    up: &[&'static str],
    (start, cache): (&[UiaPropertyId], &[UiaPropertyId]),
) -> Subject<NodeRef> {
    let pane = WindowHandle::of::<34>();
    script.window(pane, facts("Fruit", NOTEPAD));
    script.window_element(pane, start, Ok::<_, CallError>(el("pane")));
    place(script, (pane, "Fruit", NOTEPAD), true);
    let mut from = "pane";
    for parent in up {
        let above = Ok::<_, CallError>(Some(el(parent)));
        let raw = &Condition::Raw;
        script.walk(el(from), TreeStep::Parent, raw, cache, above);
        script.caches(parent, NATIVE_WINDOW, &Value::I4(34));
        let name = Value::Text((*parent).to_owned());
        script.caches(parent, uia::NAME, &name);
        from = parent;
    }
    Subject::<CoreRef<UiaNode>>::window(pane).into()
}

/// A walk up ends with the node its `at` holds of, which it answers, and
/// after its most nodes; a match at its last node is told as the match. The
/// start is judged and answered too, when the walk takes it.
#[test]
fn a_walk_up_ends_with_the_node_it_is_at_or_after_its_most() {
    use verbatim_model::property::props;
    use verbatim_protocol::peer::Matcher;
    let named = |name: &str| Matcher::is::<props::Name>(name.to_owned());
    let until = |at: Option<Matcher>, most: Option<Steps>| WalkStop {
        before: Vec::new(),
        at,
        most,
    };
    let cache = crate::values::cache_for(&ReadSet::of(&[PropertyId::Name]).of_uia());
    let cases = [
        (until(Some(named("second")), None), WalkEnd::Matched, 2),
        (until(None, Some(Steps::of::<2>())), WalkEnd::Most, 2),
        (
            until(Some(named("second")), Some(Steps::of::<2>())),
            WalkEnd::Matched,
            2,
        ),
        (
            until(Some(named("second")), Some(Steps::of::<1>())),
            WalkEnd::Most,
            1,
        ),
    ];
    for (stop, end, count) in cases {
        let mut reader = Reader::new();
        let up = &["first", "second"][..count];
        let start = below(reader.script(), up, (&[NATIVE_WINDOW], &cache));
        // The walk reads nothing but what its matcher asks.
        let asked: &[PropertyId] = if stop.at.is_some() {
            &[]
        } else {
            &[PropertyId::Name]
        };
        let outcomes = reader.ask(vec![up_from(start, stop, asked)]);
        let walked = walked(&outcomes);
        assert_eq!((walked.nodes.len(), &walked.end), (count, &end));
    }

    let mut reader = Reader::new();
    let start = below(reader.script(), &[], (&cache, &cache));
    let script = reader.script();
    script.caches("pane", uia::NAME, &Value::Text("pane".to_owned()));
    let outcomes = reader.ask(vec![Op::Ancestors(BatchStep::boxed(Ancestors::Raw {
        start,
        up: UpBy::Parent,
        include_start: true,
        stop: until(Some(named("pane")), None),
        reads: always(&[]),
    }))]);
    let walked = walked(&outcomes);
    assert_eq!((walked.nodes.len(), &walked.end), (1, &WalkEnd::Matched));
}

/// An ancestor that is no window, above one that is none, is in that one's
/// window with no call to find it (`NVDAObjects/UIA/__init__.py` 2146 to
/// 2153), as in a web page, whose elements are all in one window; one above a
/// window is asked for its own.
#[test]
fn an_ancestor_above_one_that_is_no_window_is_in_its_window_with_no_call() {
    let mut reader = Reader::new();
    let cache = crate::values::cache_for(&ReadSet::of(&[]).of_uia());
    let script = reader.script();
    let start = below(script, &[], (&[NATIVE_WINDOW], &cache));
    script.caches("pane", NATIVE_WINDOW, &Value::I4(34));
    for (from, parent) in [("pane", "group"), ("group", "page")] {
        let above = Ok::<_, CallError>(Some(el(parent)));
        script.walk(el(from), TreeStep::Parent, &Condition::Raw, &cache, above);
        script.caches(parent, NATIVE_WINDOW, &Value::I4(0));
    }
    // The pane is a window, so what the group is in is asked, once.
    script.walk(
        el("group"),
        TreeStep::Normalize,
        &Condition::Not(Box::new(Condition::Property(
            NATIVE_WINDOW,
            ConditionValue::I4(0),
        ))),
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(Some(el("frame"))),
    );
    script.caches("frame", NATIVE_WINDOW, &Value::I4(34));
    let stop = WalkStop {
        before: Vec::new(),
        at: None,
        most: Some(Steps::of::<2>()),
    };
    let outcomes = reader.ask(vec![up_from(start, stop, &[])]);
    let walked = walked(&outcomes);
    let windows = walked.nodes.iter().map(|node| at(node).handle);
    let in_the_pane = WindowHandle::of::<34>();
    assert_eq!(windows.collect::<Vec<_>>(), [in_the_pane, in_the_pane]);
}

/// A walk by [`UpBy::ParentPastEdge`] from `start`, `set` read of each node.
fn past_edge(start: Subject<NodeRef>, set: &[PropertyId]) -> Op {
    Op::Ancestors(BatchStep::boxed(Ancestors::Raw {
        start,
        up: UpBy::ParentPastEdge,
        include_start: false,
        stop: WalkStop::default(),
        reads: always(set),
    }))
}

/// Scripts the program that shows the windows past the edge.
fn host(script: &mut Script) {
    let program = Program {
        key: ProcessKey::Run(ProcessRun {
            pid: REUSER,
            created: 1,
        }),
        name: AppName::of("host"),
    };
    script.program(REUSER, Some(program));
}

/// Scripts `window`, of `class` and `title`, served by `process`, as a walk past
/// the edge asks Windows of it, with the window `above` it.
fn plain_above(
    script: &mut Script,
    (window, class, process): (WindowHandle, &str, Pid),
    title: &str,
    above: WindowHandle,
) {
    let facts = PlainFacts {
        text: title.to_owned(),
        visible: true,
        disabled: false,
        multiline: false,
    };
    place(script, (window, class, process), false);
    script
        .plain(window, PlainRead::Found(facts))
        .ancestor(window, Ancestor::Parent, Some(above));
}

/// What a walk answered of each node: its handle, its name, its role and its class.
fn above(walked: &ReaderCrossingWalkAnswer) -> Vec<(u64, Vec<Option<PropertyValue>>)> {
    let nodes = walked.nodes.iter().map(|node| {
        let reads = node.values.0.iter();
        let values = reads.map(|read| read.value.clone().expect("a read"));
        (at(node).handle.get(), values.collect())
    });
    nodes.collect()
}

const PLAIN: [PropertyId; 3] = [PropertyId::Name, PropertyId::Role, PropertyId::RawWindow];

/// A plain window's name, role, which is NVDA's `Window`'s
/// (`nvda/source/NVDAObjects/window/__init__.py` 193 to 194), and class.
fn plain(title: &str, class: &str) -> Vec<Option<PropertyValue>> {
    vec![
        Some(PropertyValue::Text(title.to_owned())),
        Some(PropertyValue::Role(Role::Window)),
        Some(PropertyValue::RawWindow(raw_window(class))),
    ]
}

const HOST: WindowHandle = WindowHandle::of::<40>();
const FRAME: WindowHandle = WindowHandle::of::<41>();

/// Past the edge of the start's program a walk by [`UpBy::ParentPastEdge`] answers
/// each window from what Windows holds of it, to the desktop: neither the element
/// below the edge is asked for its parent, nor a window above it for its provider or
/// its object, one of the start's own program too.
#[test]
fn a_walk_past_the_edge_answers_the_windows_above_with_no_call() {
    let mut reader = Reader::new();
    let script = reader.script();
    let start = below(script, &[], (&[NATIVE_WINDOW], &[]));
    script.caches("pane", NATIVE_WINDOW, &Value::I4(34));
    script.ancestor(WindowHandle::of::<34>(), Ancestor::Parent, Some(HOST));
    host(script);
    plain_above(script, (HOST, "Host", REUSER), "Search", FRAME);
    plain_above(script, (FRAME, "Frame", NOTEPAD), "Outer", DESKTOP);
    let outcomes = reader.ask(vec![past_edge(start, &PLAIN)]);
    let walked = walked(&outcomes);
    let expected = [(40, plain("Search", "Host")), (41, plain("Outer", "Frame"))];
    assert_eq!(above(walked), expected);
    assert_eq!(walked.end, WalkEnd::Exhausted);
    let served: Vec<_> = walked.nodes.iter().map(|node| at(node).process).collect();
    assert!(
        matches!(served[..], [ServedBy::Plain, ServedBy::Plain]),
        "{served:?}"
    );
}

/// The windows past the edge say which of them has the keyboard focus on its own
/// thread, by a call to Windows, also where a matcher alone reads their states.
#[test]
fn a_walk_past_the_edge_says_which_window_is_focused() {
    let always = NodeReads::always(ReadSet::of(&[PropertyId::States]));
    let when = NodeReads {
        always: ReadSet::new(),
        when: vec![(
            Matcher::HasState(State::Focused),
            ReadSet::of(&[PropertyId::States]),
        )],
    };
    let focused = Some(PropertyValue::States(StateSet::new().with(State::Focused)));
    let none = Some(PropertyValue::States(StateSet::new()));
    for (reads, expected) in [
        (always, [vec![focused.clone()], vec![none]]),
        (when, [vec![focused], Vec::new()]),
    ] {
        let mut reader = Reader::new();
        let script = reader.script();
        let set = [PropertyId::States];
        let cache = crate::values::cache_for(&ReadSet::of(&set).of_uia());
        let start = below(script, &[], (&[NATIVE_WINDOW], &cache));
        script.caches("pane", NATIVE_WINDOW, &Value::I4(34));
        script.ancestor(WindowHandle::of::<34>(), Ancestor::Parent, Some(HOST));
        host(script);
        plain_above(script, (HOST, "Host", REUSER), "Search", FRAME);
        plain_above(script, (FRAME, "Frame", REUSER), "Outer", DESKTOP);
        let thread = facts("Host", REUSER).expect("facts").thread;
        script.thread_focus(thread, Some(HOST));
        let mut step = past_edge(start, &[]);
        let Op::Ancestors(walk) = &mut step else {
            unreachable!("a walk up");
        };
        let Ancestors::Raw { reads: asked, .. } = &mut walk.step;
        *asked = reads;
        let outcomes = reader.ask(vec![step]);
        let walked = walked(&outcomes);
        let states: Vec<_> = above(walked).into_iter().map(|(_, read)| read).collect();
        assert_eq!(states, expected);
    }
}

/// A window that is a top-level one to Windows, whose element UI Automation places in
/// another program's window, as it places a Start menu result's web view, is below
/// the edge too: the walk goes on from the window UI Automation names.
#[test]
fn a_walk_past_the_edge_goes_on_from_the_window_the_parent_is_in() {
    let mut reader = Reader::new();
    let script = reader.script();
    let set = [PropertyId::RawWindow];
    let cache = crate::values::cache_for(&ReadSet::of(&set).of_uia());
    let start = below(script, &[], (&[NATIVE_WINDOW], &cache));
    script.caches("pane", NATIVE_WINDOW, &Value::I4(34));
    script.ancestor(WindowHandle::of::<34>(), Ancestor::Parent, Some(DESKTOP));
    let above_pane = Ok::<_, CallError>(Some(el("host")));
    script.walk(
        el("pane"),
        TreeStep::Parent,
        &Condition::Raw,
        &cache,
        above_pane,
    );
    script.caches("host", NATIVE_WINDOW, &Value::I4(40));
    host(script);
    plain_above(script, (HOST, "Host", REUSER), "Input", FRAME);
    plain_above(script, (FRAME, "Frame", REUSER), "Search", DESKTOP);
    let outcomes = reader.ask(vec![past_edge(start, &set)]);
    let walked = walked(&outcomes);
    let class = |class| vec![Some(PropertyValue::RawWindow(raw_window(class)))];
    assert_eq!(above(walked), [(40, class("Host")), (41, class("Frame"))]);
    assert_eq!(walked.end, WalkEnd::Exhausted);
}

/// It is one walk from an MSAA object too, whose own program's objects it asks: here
/// the edit box's window object, then the form, of another program, unasked.
#[test]
fn a_walk_past_the_edge_from_an_msaa_object_asks_its_own_program_alone() {
    let mut reader = Reader::new();
    let script = reader.script();
    walks_to_form(script);
    host(script);
    plain_above(script, (FORM.0, FORM.1, REUSER), "Form", DESKTOP);
    let client = MsaaIds {
        window: BOX.0,
        object: objid::CLIENT,
        child: 0,
    };
    let start = Subject::<MsaaNodeRef>::event(client, Redirect::No).into();
    let outcomes = reader.ask(vec![past_edge(start, &[PropertyId::RawWindow])]);
    let walked = walked(&outcomes);
    let class = |class| vec![Some(PropertyValue::RawWindow(raw_window(class)))];
    assert_eq!(above(walked), [(51, class(BOX.1)), (50, class(FORM.1))]);
    assert_eq!(walked.end, WalkEnd::Exhausted);
}

/// A window that goes as it is reached past the edge ends the walk with why, naming
/// it, as one below the edge does.
#[test]
fn a_window_gone_past_the_edge_ends_the_walk() {
    let mut reader = Reader::new();
    let script = reader.script();
    let start = below(script, &[], (&[NATIVE_WINDOW], &[]));
    script.caches("pane", NATIVE_WINDOW, &Value::I4(34));
    script
        .ancestor(WindowHandle::of::<34>(), Ancestor::Parent, Some(HOST))
        .window(HOST, None)
        .plain(HOST, PlainRead::Gone);
    let outcomes = reader.ask(vec![past_edge(start, &PLAIN)]);
    let walked = walked(&outcomes);
    assert!(walked.nodes.is_empty(), "{walked:?}");
    let WalkEnd::ParentFailed { from, .. } = walked.end else {
        panic!("{walked:?}");
    };
    assert_eq!(from, Some(HOST));
}
