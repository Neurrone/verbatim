//! What a walk up from a node answers: each end it has, and the node it is
//! at.

use super::super::calls_tests::{
    DESKTOP, NOTEPAD, NOTEPAD_TOP, Reader, facts, notepad, place, read,
};
use super::{
    BOX, FORM, WHOLE, always, at, focuses_document, msaa_ids, place_in, read_first, shown, up_from,
};
use crate::platform::{Ancestor, Condition, Field};
use crate::platform::{CallError, GoneBy, Value};
use crate::scripted::{Script, el};
use crate::values::uia::NATIVE_WINDOW;
use verbatim_model::objects::{EventIds, HeldIds, MsaaIds};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Backend, Pid, Role, WindowHandle};
use verbatim_protocol::peer::AppFailure;
use verbatim_protocol::peer::batch::{
    BatchStep, Done, Op, ReadSet, Redirect, StepOutcome, Subject, Verdict,
};
use verbatim_protocol::peer::fixtures::focus_subject;
use verbatim_protocol::peer::walk::{Ancestors, Steps, UpBy, WalkStop};
use verbatim_protocol::peer::walk_answers::{
    ReaderCrossingWalkAnswer, ReaderCrossingWalkEnd as WalkEnd,
};
use verbatim_protocol::peer::{CoreRef, MsaaNodeRef, NodeRef, Time, UiaNode};
use verbatim_test_log::{kinds, logged};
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
        UiaPropertyId(30003),
        UiaPropertyId(30012),
        NATIVE_WINDOW,
        UiaPropertyId(30086),
        UiaPropertyId(30174),
    ];
    script.focused(&cache, Ok::<_, CallError>(el("notepad")));
    script.caches("notepad", NATIVE_WINDOW, &Value::I4(30));
    script.caches("notepad", UiaPropertyId(30003), &Value::I4(50004));
    script.caches("notepad", UiaPropertyId(30012), &Value::Absent);
    script.caches("notepad", UiaPropertyId(30174), &Value::Absent);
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

/// A read of the focus with its ancestors: the document's name and role,
/// its window's top level, and Notepad's own window above it, its walk
/// ending at the top, the desktop (`nvda/source/api.py` 109 to 147).
#[test]
fn a_focus_is_read_with_its_ancestors() {
    let mut reader = Reader::new();
    let script = reader.script();
    let cache: &[UiaPropertyId] = &[
        UiaPropertyId(30003),
        UiaPropertyId(30005),
        UiaPropertyId(30012),
        NATIVE_WINDOW,
        UiaPropertyId(30086),
        UiaPropertyId(30174),
    ];
    focuses_document(script, true, cache);
    script.caches(
        "document",
        UiaPropertyId(30005),
        &Value::Text("Text editor".to_owned()),
    );
    script.caches(
        "document",
        UiaPropertyId(30012),
        &Value::Text("RichEditD2DPT".to_owned()),
    );
    script.caches("document", UiaPropertyId(30174), &Value::Absent);
    script.caches("document", UiaPropertyId(30003), &Value::I4(50030));
    let notepad = Ok::<_, CallError>(Some(el("notepad")));
    script.walk(
        el("document"),
        TreeStep::Parent,
        &Condition::Raw,
        cache,
        notepad,
    );
    script.caches("notepad", NATIVE_WINDOW, &Value::I4(30));
    script.desktop(Some(DESKTOP));
    script.hung(WindowHandle::of::<30>(), false);
    script.window(WindowHandle::of::<30>(), facts("Notepad", NOTEPAD));
    script.ancestor(WindowHandle::of::<30>(), Ancestor::Root, Some(NOTEPAD_TOP));
    script.window(WindowHandle::of::<30>(), facts("Notepad", NOTEPAD));
    script.now(Time(0));
    let provider = verbatim_model::objects::ProviderAnswer::Provider;
    script.provider(WindowHandle::of::<30>(), Ok::<_, CallError>(provider));
    script.window(WindowHandle::of::<30>(), facts("Notepad", NOTEPAD));
    script.window(WindowHandle::of::<30>(), facts("Notepad", NOTEPAD));
    place(script, (NOTEPAD_TOP, "Notepad", NOTEPAD), false);
    let desktop = Ok::<_, CallError>(Some(el("desktop")));
    script.walk(
        el("notepad"),
        TreeStep::Parent,
        &Condition::Raw,
        cache,
        desktop,
    );
    script.caches("desktop", NATIVE_WINDOW, &Value::I4(10));
    script.desktop(Some(DESKTOP));
    script.caches(
        "notepad",
        UiaPropertyId(30005),
        &Value::Text("fruit - Notepad".to_owned()),
    );
    script.caches(
        "notepad",
        UiaPropertyId(30012),
        &Value::Text("Notepad".to_owned()),
    );
    script.caches("notepad", UiaPropertyId(30174), &Value::Absent);
    script.caches("notepad", UiaPropertyId(30003), &Value::I4(50032));
    let set = vec![PropertyId::Name, PropertyId::Role];
    let outcomes = reader.ask(vec![
        read(focus_subject(), set.clone()),
        up_from(read_first(), WalkStop::default(), &set),
    ]);
    let [
        StepOutcome::Done(Done::Read(document)),
        StepOutcome::Done(Done::Ancestors(above)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    let document_read = "WindowHandle(31) PropertyReads([PropertyRead { id: Name, value: \
                         Ok(Some(Text(\"Text editor\"))) }, PropertyRead { id: Role, value: \
                         Ok(Some(Role(Document))) }])";
    assert_eq!(shown(document), document_read);
    assert_eq!(at(document).top_level, NOTEPAD_TOP);
    let [notepad] = above.nodes.as_slice() else {
        panic!("{above:?}");
    };
    let notepad_read = "WindowHandle(30) PropertyReads([PropertyRead { id: Name, value: \
                        Ok(Some(Text(\"fruit - Notepad\"))) }, PropertyRead { id: Role, value: \
                        Ok(Some(Role(Window))) }])";
    assert_eq!(shown(notepad), notepad_read);
    let probe = "[Probe { window: WindowHandle(30), thread: ThreadId(8124), answer: Provider, began_us: 0 }]";
    assert_eq!(above.end, WalkEnd::Exhausted);
    assert_eq!(format!("{:?}", above.probes), probe);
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
        let none = verbatim_model::objects::ProviderAnswer::NoProvider;
        script.provider(WindowHandle::of::<50>(), Ok::<_, CallError>(none));
        script.window(WindowHandle::of::<50>(), facts(FORM.1, NOTEPAD));
    }
    script.object(
        MsaaIds {
            window: WindowHandle::of::<50>(),
            object: -4,
            child: 0,
        },
        Ok::<_, CallError>(el("form")),
    );
    place_in(script, FORM, 50);
    script.object_ids(el("form"), WHOLE);
    script.object_address(el("form"), msaa_ids(50, -4, 0));
    let parent = Ok::<_, CallError>(Some(el("form_window")));
    script.object_parent(el("form"), parent);
    script.object_window(el("form_window"), Ok::<_, CallError>(FORM.0));
    place_in(script, FORM, 50);
    script.object_ids(el("form_window"), WHOLE);
    script.object_address(el("form_window"), msaa_ids(50, 0, 0));
    script.field(
        el("form_window"),
        Field::Role,
        Ok::<_, CallError>(Value::I4(9)),
    );
    script.ancestor(WindowHandle::of::<50>(), Ancestor::Parent, Some(DESKTOP));
    script.desktop(Some(DESKTOP));
}

/// Scripts a walk up from the edit box's client object to its window
/// object, whose parent window is the form's, up to the form's API.
fn walks_to_form(script: &mut Script) {
    walks_to_form_from(script, msaa_ids(51, 0, 0));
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
            object: -4,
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
    script.object_address(el("box"), ids(51, -4, 0));
    let parent = Ok::<_, CallError>(Some(el("box_window")));
    script.object_parent(el("box"), parent);
    script.object_window(el("box_window"), Ok::<_, CallError>(BOX.0));
    place_in(script, BOX, 50);
    script.object_ids(el("box_window"), WHOLE);
    script.object_address(el("box_window"), box_window);
    script.field(
        el("box_window"),
        Field::Role,
        Ok::<_, CallError>(Value::I4(9)),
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

/// An object whose `accParent` answers none goes on from its window's
/// parent window, as NVDA's `super().parent` does
/// (`nvda/source/NVDAObjects/IAccessible/__init__.py` 1260 and 1261): from
/// the edit box's client object straight to the form's window, here hung.
#[test]
fn an_empty_parent_goes_on_from_the_window_above() {
    let mut reader = Reader::new();
    let script = reader.script();
    script.object(
        MsaaIds {
            window: WindowHandle::of::<51>(),
            object: -4,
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
    script.object_address(el("box"), msaa_ids(51, -4, 0));
    script.object_parent(el("box"), Ok::<_, CallError>(None::<ObjectId>));
    script.ancestor(WindowHandle::of::<51>(), Ancestor::Parent, Some(FORM.0));
    script.desktop(Some(DESKTOP));
    script.hung(WindowHandle::of::<50>(), true);
    script.window(WindowHandle::of::<50>(), facts(FORM.1, NOTEPAD));
    let outcomes = reader.ask(vec![walk_from_box(WalkStop::default(), &[])]);
    let walked = walked(&outcomes);
    assert_eq!(walked.nodes.len(), 0);
    assert_eq!(walked.end, WalkEnd::PlainFrom(FORM.0));
}

/// A walk up from the edit box's client object, until `stop`, `set` read of
/// each node.
pub(super) fn walk_from_box(stop: WalkStop, set: &[PropertyId]) -> Op {
    let client = MsaaIds {
        window: BOX.0,
        object: -4,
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
            let role = if object.ends_with("window") { 9 } else { 10 };
            script.field(el(object), Field::Role, Ok::<_, CallError>(Value::I4(role)));
            script.field(el(object), Field::Name, name);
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
/// form's window objects are at (51, 0, 0) and (50, 0, 0), not unaddressed.
#[test]
fn a_window_objects_parent_is_its_parent_windows_client_by_event_ids() {
    let mut reader = Reader::new();
    let script = reader.script();
    walks_from_box(script, true);
    let client = MsaaIds {
        window: FORM.0,
        object: -4,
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
        script.caches(parent, UiaPropertyId(30005), &name);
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
    script.caches(
        "pane",
        UiaPropertyId(30005),
        &Value::Text("pane".to_owned()),
    );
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
