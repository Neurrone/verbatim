//! What the step executor's steps answer, over a platform whose every call
//! the test scripts with its answer ([`crate::scripted`]), as
//! `calls_tests` does: reads of the focus, of text and of MSAA objects,
//! acts, conditions, follows and references.

use verbatim_model::ThreadId;
use verbatim_model::objects::{EventIds, FollowGroup, HeldIds, MsaaIds};
use verbatim_model::property::PropertyId;
use verbatim_model::{Backend, Pid, TextMovement, TextUnit, WindowHandle};
use verbatim_windows_calls::api::msaa::NavDir;
use verbatim_windows_calls::api::uia::{ConditionValue, UiaPropertyId};
use verbatim_windows_calls::api::uia::{Endpoint, TextUnit as UiaTextUnit, TreeStep};

use crate::values::uia::{CULTURE, NATIVE_WINDOW};
use verbatim_model::window::ServingProcess;
use verbatim_protocol::peer::Follow;
use verbatim_protocol::peer::batch::{
    Ancestors, Ancestry, BatchStep, Candidates, Caret, Check, Condition as When, Descended, Done,
    Earlier, Holds, IsOneOf, Missing, Move, NodeRead, Op, Point, PointOf, Read, ReadSet,
    ReaderChunks, Redirect, Related, Relation, Select, StepHolds, StepOutcome, StepPlace, Subject,
    TextCondition, Verdict, Visible, WalkEnd,
};
use verbatim_protocol::peer::fixtures::focus_subject;
use verbatim_protocol::peer::{AppName, ProcessKey, ProcessRun, Program};
use verbatim_protocol::peer::{
    CoreRef, Id, Keeper, MsaaNodeRef, NonEmpty, PlainWindow, ReaderMsaaNodeRef, ReaderNodeRef,
    ReaderRef, TextNodeRef, Time,
};

use super::calls_tests::{
    DESKTOP, IN_EDIT, IN_TREE, NOTEPAD, NOTEPAD_TOP, Reader, facts, fruit, node, notepad, place,
    read, values,
};
use crate::arena::Names;
use crate::platform::{CallError, GoneBy, Stepped, Value, WindowFacts};

use crate::platform::{Ancestor, Condition, Field, Step, TextLength};
use crate::scripted::{Script, el, logged, most};
use crate::worker::{Job, Opening, Outcome, OutpostJob};
use verbatim_protocol::peer::batch::{
    ComparePoints, Descendants, SelectionEdge, View, Walk as DescendantWalk, Windows,
};
use verbatim_windows_calls::object::ObjectId;

use verbatim_protocol::peer::{AppFailure, FailureCode, FromOutpost};

/// A matcher that holds of no node a test walks: none is in window 1.
fn holds_of_none() -> verbatim_protocol::peer::Matcher {
    verbatim_protocol::peer::Matcher::is::<verbatim_model::property::props::NativeWindow>(
        WindowHandle::of::<1>(),
    )
}

/// The element `node` names, which a test read through UI Automation.
fn element(node: &ReaderNodeRef) -> Subject<TextNodeRef> {
    match node {
        ReaderNodeRef::Uia(element) => Subject::from(element),
        ReaderNodeRef::Msaa(_) | ReaderNodeRef::Window(_) => panic!("{node:?} is not an element"),
    }
}

/// The focus read with nothing asked of it.
fn focus() -> Op {
    read(focus_subject(), Vec::new())
}

/// Scripts the read of the focus, Notepad's document, `first` of its
/// answer to name Notepad, and the element's refresh for `cache`.
fn focuses_document(script: &mut Script, first: bool, cache: &[UiaPropertyId]) {
    script.focused(&[NATIVE_WINDOW], Ok::<_, CallError>(el("document")));
    script.caches("document", NATIVE_WINDOW, &Value::I4(31));
    place(script, IN_EDIT, first);
    if !cache.is_empty() {
        script.refresh(el("document"), cache, Ok::<_, CallError>(el("document")));
    }
}

/// The place, as text, of a node of Notepad's in `window`.
fn notepad_window(window: u64) -> String {
    format!(
        "NodeWindow {{ handle: WindowHandle({window}), top_level: WindowHandle(30), \
         root_owner: WindowHandle(30), process: Process(Run(ProcessRun {{ pid: Pid(8120), \
         created: 1 }})), program: Owner(Program {{ key: Run(ProcessRun {{ pid: Pid(8120), \
         created: 1 }}), name: Read(Executable(\"notepad\")) }}), thread: ThreadId(8124) }}"
    )
}

/// The worker's `number`th kept object, in Notepad's `window`, as text.
fn kept(number: u64, window: u64) -> String {
    format!(
        "Wire {{ id: Id {{ keeper: Worker(WorkerId(1)), number: {number} }}, window: Some({}) }}",
        notepad_window(window)
    )
}

/// A read with no properties of the worker's `number`th kept element, in
/// Notepad's `window`, as text.
fn read_of(number: u64, window: u64) -> String {
    format!(
        "NodeRead {{ node: Uia({}), window: {}, values: PropertyReads([]) }}",
        kept(number, window),
        notepad_window(window)
    )
}

/// A caret read at the document's start, kept as the worker's `caret`th
/// object with its selection as the `held`th, as text.
fn caret_at(caret: u64, held: u64) -> String {
    format!(
        "Done(Caret(ReaderCaretAt {{ caret: {}, selection: None, held: {}, offsets: None, \
         char_offset: Some(0) }}))",
        kept(caret, 31),
        kept(held, 31)
    )
}

/// A read's nearest window and the values it read, as text.
fn shown(read: &NodeRead) -> String {
    format!("{:?} {:?}", read.window.handle, read.values)
}

/// The text of a string as a platform answers it.
fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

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
    let notepad = Ok::<_, CallError>(el("notepad"));
    script.refresh(el("notepad"), &[NATIVE_WINDOW], notepad);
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
        Op::Ancestors(BatchStep::boxed(Ancestors {
            subject: Subject::earlier(Earlier::fixture(StepPlace(0), None)),
            set: ReadSet::new(),
            until: Vec::new(),
            depth: 8,
            include_subject: false,
            verdicts: Vec::new(),
        })),
    ];
    let (outcomes, lines) = logged(|| reader.ask(steps));
    let [StepOutcome::Done(Done::Read(_)), walked] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert_eq!(format!("{walked:?}"), "Failed(Call(TimedOut))");
    assert_eq!(lines, [(false, tracing::Level::DEBUG)]);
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
    // The role's raw parent, for NVDA's suggestion list item rule.
    script.walk(
        el("document"),
        TreeStep::Parent,
        &Condition::Raw,
        &[UiaPropertyId(30011)],
        Ok::<_, CallError>(Some(el("raw"))),
    );
    script.caches("raw", UiaPropertyId(30011), &Value::Absent);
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
    let runtime_id = verbatim_protocol::peer::fixtures::element_key(&[42, 30]);
    script.runtime_id(el("notepad"), Ok::<_, CallError>(runtime_id));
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
    script.walk(
        el("notepad"),
        TreeStep::Parent,
        &Condition::Raw,
        &[UiaPropertyId(30011)],
        Ok::<_, CallError>(Some(el("desktop"))),
    );
    script.caches("desktop", UiaPropertyId(30011), &Value::Absent);
    let set = vec![PropertyId::Name, PropertyId::Role];
    let outcomes = reader.ask(vec![
        read(focus_subject(), set.clone()),
        Op::Ancestors(BatchStep::boxed(Ancestors {
            subject: Subject::earlier(Earlier::fixture(StepPlace(0), None)),
            set: ReadSet::of(&set),
            until: Vec::new(),
            depth: 8,
            include_subject: false,
            verdicts: Vec::new(),
        })),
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
    assert_eq!(document.window.top_level, NOTEPAD_TOP);
    let [notepad] = above.ancestors.as_slice() else {
        panic!("{above:?}");
    };
    let notepad_read = "WindowHandle(30) PropertyReads([PropertyRead { id: Name, value: \
                        Ok(Some(Text(\"fruit - Notepad\"))) }, PropertyRead { id: Role, value: \
                        Ok(Some(Role(Window))) }])";
    assert_eq!(shown(notepad), notepad_read);
    let probe = "[Probe { window: WindowHandle(30), thread: ThreadId(8124), answer: Provider, began_us: 0 }]";
    assert_eq!(above.end, WalkEnd::Top);
    assert_eq!(format!("{:?}", above.probes), probe);
}

/// A text with no selection has no caret, and is summed up by its first
/// line (`nvda/source/NVDAObjects/UIA/__init__.py`, the text's selection
/// read; UI Automation answers an empty selection array).
#[test]
fn a_text_with_no_selection_has_no_caret_and_is_summed_up_by_its_first_line() {
    let mut reader = Reader::new();
    let script = reader.script();
    focuses_document(script, true, &[]);
    script.selection(
        el("document"),
        Ok::<_, CallError>(Some(Vec::<ObjectId>::new())),
    );
    let caret = Op::Caret(BatchStep::boxed(verbatim_protocol::peer::batch::Caret {
        subject: focus_subject(),
        char_offset: true,
    }));
    let outcomes = reader.ask(vec![caret]);
    assert_eq!(format!("{outcomes:?}"), "[NotThere(Object)]");
    let script = reader.script();
    focuses_document(script, true, &[NATIVE_WINDOW, UiaPropertyId(30040)]);
    script.caches("document", UiaPropertyId(30040), &Value::Bool(true));
    script.selection(
        el("document"),
        Ok::<_, CallError>(Some(Vec::<ObjectId>::new())),
    );
    script.document(el("document"), Ok::<_, CallError>(Some(el("whole"))));
    script.set_end(
        el("whole"),
        Endpoint::End,
        el("whole"),
        Endpoint::Start,
        Ok::<_, CallError>(el("start")),
    );
    script.expand(
        el("start"),
        UiaTextUnit::Line,
        Ok::<_, CallError>(el("line")),
    );
    script.set_end(
        el("line"),
        Endpoint::End,
        el("line"),
        Endpoint::Start,
        Ok::<_, CallError>(el("start")),
    );
    script.set_end(
        el("start"),
        Endpoint::End,
        el("start"),
        Endpoint::Start,
        Ok::<_, CallError>(el("start")),
    );
    script.text(el("start"), most(65536), Ok::<_, CallError>(units("")));
    script.text(
        el("line"),
        most(65537),
        Ok::<_, CallError>(units("one two\r")),
    );
    script.attribute(el("line"), CULTURE, Ok::<_, CallError>(Value::I4(2057)));
    script.locale(2057, Some("en-GB"));
    let summary = read(focus_subject(), vec![PropertyId::TextSummary]);
    let outcomes = reader.ask(vec![summary]);
    let line = "PropertyReads([PropertyRead { id: TextSummary, value: \
                Ok(Some(TextSummary(Line(\"one two\\r\")))) }])";
    assert_eq!(values(&outcomes), line);
}

/// The focus's text summary, a selection of `selected`, as the reader
/// asked for it answers, with what it logged.
fn selection_summary(selected: &str) -> (Vec<StepOutcome>, Vec<(bool, tracing::Level)>) {
    let mut reader = Reader::new();
    let script = reader.script();
    focuses_document(script, true, &[NATIVE_WINDOW, UiaPropertyId(30040)]);
    script.caches("document", UiaPropertyId(30040), &Value::Bool(true));
    script.selection(
        el("document"),
        Ok::<_, CallError>(Some(vec![el("selected")])),
    );
    script.compare(
        el("selected"),
        Endpoint::End,
        el("selected"),
        Endpoint::Start,
        Ok::<_, CallError>(1),
    );
    script.set_end(
        el("selected"),
        Endpoint::End,
        el("selected"),
        Endpoint::Start,
        Ok::<_, CallError>(el("caret")),
    );
    script.text(
        el("selected"),
        TextLength::Whole,
        Ok::<_, CallError>(units(selected)),
    );
    let summary = read(focus_subject(), vec![PropertyId::TextSummary]);
    logged(|| reader.ask(vec![summary]))
}

/// A selection at the focus is read whole, as NVDA's `getObjectSpeech`
/// reads it (`speech/speech.py` 905 to 911), past the megabyte a range
/// copied to the clipboard is cut at.
#[test]
fn a_selection_at_the_focus_is_read_whole_past_a_megabyte() {
    let selected = "a".repeat(verbatim_model::MAX_RANGE_BYTES + 1);
    let (outcomes, lines) = selection_summary(&selected);
    let whole = format!(
        "PropertyReads([PropertyRead {{ id: TextSummary, \
         value: Ok(Some(TextSummary(Selected({selected:?})))) }}])"
    );
    assert_eq!(values(&outcomes), whole);
    assert_eq!(lines, []);
}

/// A selection whose JSON form could pass what one message carries fails
/// its read, logged, since the answer's write would end the reader.
#[test]
fn a_selection_too_large_for_one_message_fails_its_read_logged() {
    // Each control character may take six bytes as JSON.
    let selected = "\u{1}".repeat(verbatim_model::MAX_SUMMARY_JSON_BYTES / 6 + 1);
    let (outcomes, lines) = selection_summary(&selected);
    let failed = "PropertyReads([PropertyRead { id: TextSummary, value: Err(Unreadable) }])";
    assert_eq!(values(&outcomes), failed);
    // The warning says why; the failed read is logged as any is.
    let logged = [
        (false, tracing::Level::WARN),
        (false, tracing::Level::DEBUG),
    ];
    assert_eq!(lines, logged);
}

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
            "Done(Test(Tested {{ matched: {matched}, node: NodeRead {{ node: Uia({}), window: {}, \
             values: PropertyReads([PropertyRead {{ id: Name, value: Ok(Some(Text(\"Text editor\"))) }}]) }} }}))",
            kept(number, 31),
            notepad_window(31)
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
    reader.script().window(
        WindowHandle::of::<99>(),
        None::<crate::platform::WindowFacts>,
    );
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
    let first_child = Op::Related(BatchStep::boxed(Related {
        subject: Subject::<TextNodeRef>::window(WindowHandle::of::<34>()).into(),
        relation: Relation::FirstChild,
        set: ReadSet::new(),
    }));
    let outcomes = reader.ask(vec![first_child]);
    let [StepOutcome::Done(Done::Related(reached))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let [save] = reached.as_slice() else {
        panic!("{reached:?}");
    };
    let ReaderNodeRef::Uia(save_node) = &save.node else {
        panic!("an element is a UI Automation node: {save:?}");
    };
    let opening = Opening::new(
        verbatim_protocol::peer::fixtures::request(20),
        Follow::fixture(save_node, FollowGroup::Base),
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

/// A UI Automation child that is its own window's root, in another window,
/// is read in that window's API, as NVDA's `correctAPIForRelation` gives it
/// (`nvda/source/NVDAObjects/UIA/__init__.py` 2130 to 2134): here an edit
/// window read through MSAA, so its client object.
#[test]
fn a_ui_automation_child_that_is_another_windows_root_changes_api() {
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
        Ok::<_, CallError>(Some(el("inner"))),
    );
    script.caches("inner", NATIVE_WINDOW, &Value::I4(35));
    script.desktop(Some(DESKTOP));
    script.hung(WindowHandle::of::<35>(), false);
    script.window(WindowHandle::of::<35>(), facts("Edit", NOTEPAD));
    script.ancestor(
        WindowHandle::of::<35>(),
        Ancestor::Root,
        Some(WindowHandle::of::<35>()),
    );
    script.window(WindowHandle::of::<35>(), facts("Edit", NOTEPAD));
    script.object(
        MsaaIds {
            window: WindowHandle::of::<35>(),
            object: -4,
            child: 0,
        },
        Ok::<_, CallError>(el("client")),
    );
    place(script, (WindowHandle::of::<35>(), "Edit", NOTEPAD), false);
    let first_child = Op::Related(BatchStep::boxed(Related {
        subject: Subject::<TextNodeRef>::window(WindowHandle::of::<34>()).into(),
        relation: Relation::FirstChild,
        set: ReadSet::new(),
    }));
    let outcomes = reader.ask(vec![first_child]);
    let [StepOutcome::Done(Done::Related(reached))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let [client] = reached.as_slice() else {
        panic!("{reached:?}");
    };
    assert_eq!(client.window.handle, WindowHandle::of::<35>());
    assert!(reader.worker.platform.world().done());
}

/// The elements a UI Automation element's property names, read as nodes:
/// every element its controller-for names, and only the first of its
/// selected items, as NVDA's `controllerFor` and `firstSelectedItem` give.
#[test]
fn a_relation_by_a_property_reads_the_elements_it_names() {
    let mut reader = Reader::new();
    let pane = (WindowHandle::of::<34>(), "Fruit", NOTEPAD);
    let related = |relation| {
        Op::Related(BatchStep::boxed(Related {
            subject: Subject::<TextNodeRef>::window(WindowHandle::of::<34>()).into(),
            relation,
            set: ReadSet::new(),
        }))
    };
    let mut first = true;
    for (relation, property, named, read) in [
        (
            Relation::ControllerFor,
            crate::values::uia::CONTROLLER_FOR,
            ["list", "menu"],
            2,
        ),
        (
            Relation::FirstSelectedItem,
            crate::values::uia::SELECTED_ITEMS,
            ["apple", "pear"],
            1,
        ),
    ] {
        let script = reader.script();
        script.window(WindowHandle::of::<34>(), facts("Fruit", NOTEPAD));
        script.window_element(
            WindowHandle::of::<34>(),
            &[NATIVE_WINDOW],
            Ok::<_, CallError>(el("pane")),
        );
        place(script, pane, first);
        first = false;
        script.elements(el("pane"), property, Ok(named.map(el).to_vec()));
        for element in named.into_iter().take(read) {
            script.caches(element, NATIVE_WINDOW, &Value::I4(34));
            place(script, pane, false);
        }
        let outcomes = reader.ask(vec![related(relation)]);
        let [StepOutcome::Done(Done::Related(reached))] = outcomes.as_slice() else {
            panic!("{outcomes:?}");
        };
        let windows: Vec<_> = reached.iter().map(|node| node.window.handle).collect();
        assert_eq!(
            windows,
            vec![WindowHandle::of::<34>(); read],
            "{relation:?}"
        );
        assert!(reader.worker.platform.world().done(), "{relation:?}");
    }
}

/// A walk to a UI Automation element's sibling or last child takes one
/// step of the raw view, in its direction; none there is no node.
#[test]
fn a_relation_with_nothing_there_reads_no_node() {
    let mut reader = Reader::new();
    let pane = (WindowHandle::of::<34>(), "Fruit", NOTEPAD);
    let mut first = true;
    for (relation, step) in [
        (Relation::LastChild, TreeStep::LastChild),
        (Relation::NextSibling, TreeStep::Next),
        (Relation::PreviousSibling, TreeStep::Previous),
    ] {
        let script = reader.script();
        script.window(WindowHandle::of::<34>(), facts("Fruit", NOTEPAD));
        script.window_element(
            WindowHandle::of::<34>(),
            &[NATIVE_WINDOW],
            Ok::<_, CallError>(el("pane")),
        );
        place(script, pane, first);
        first = false;
        script.walk(
            el("pane"),
            step,
            &Condition::Raw,
            &[NATIVE_WINDOW],
            Ok::<_, CallError>(None),
        );
        let outcomes = reader.ask(vec![Op::Related(BatchStep::boxed(Related {
            subject: Subject::<TextNodeRef>::window(WindowHandle::of::<34>()).into(),
            relation,
            set: ReadSet::new(),
        }))]);
        let [StepOutcome::Done(Done::Related(reached))] = outcomes.as_slice() else {
            panic!("{outcomes:?}");
        };
        assert!(reached.is_empty(), "{relation:?}: {reached:?}");
    }
}

/// A reference to what another reader keeps, or to what this one released,
/// is not there, with no call. A kept thing named as the wrong sort, a
/// place in a text named as a node or a node named as a place, is a defect
/// of Core's or the reader's, never an object gone: an id names only what
/// its keeper holds, of the sort it was given as.
#[test]
fn a_reference_to_what_is_not_kept_here_is_not_there_and_as_another_sort_a_defect() {
    let mut reader = Reader::new();
    let elsewhere = ReaderNodeRef::Uia(ReaderRef::sent(Id::mint(Keeper::Elsewhere, 0), None));
    let place = Point::Held {
        anchor: ReaderRef::sent(elsewhere.id(), None),
        offset: 0,
    };
    focuses_document(reader.script(), true, &[]);
    focuses_document(reader.script(), false, &[NATIVE_WINDOW]);
    let outcomes = reader.ask(vec![
        read(Subject::from(&elsewhere), Vec::new()),
        read_text(focus_subject(), place),
        focus(),
    ]);
    let document_read = read_of(0, 31);
    let expected = format!("[NotThere(Id), NotThere(Id), Done(Read({document_read}))]");
    assert_eq!(format!("{outcomes:?}"), expected);
    let [_, _, StepOutcome::Done(document)] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let document = node(document);
    let script = reader.script();
    script.document(el("document"), Ok::<_, CallError>(Some(el("whole"))));

    script.set_end(
        el("whole"),
        Endpoint::End,
        el("whole"),
        Endpoint::Start,
        Ok::<_, CallError>(el("start")),
    );
    script.expand(
        el("start"),
        UiaTextUnit::Line,
        Ok::<_, CallError>(el("line")),
    );
    script.set_end(
        el("line"),
        Endpoint::End,
        el("line"),
        Endpoint::Start,
        Ok::<_, CallError>(el("start")),
    );
    script.set_end(
        el("start"),
        Endpoint::End,
        el("start"),
        Endpoint::Start,
        Ok::<_, CallError>(el("start")),
    );
    script.text(el("start"), most(65536), Ok::<_, CallError>(units("")));
    script.text(
        el("line"),
        most(65537),
        Ok::<_, CallError>(units("one two\r")),
    );
    script.attribute(el("line"), CULTURE, Ok::<_, CallError>(Value::I4(2057)));
    script.locale(2057, Some("en-GB"));
    script.set_end(
        el("line"),
        Endpoint::Start,
        el("line"),
        Endpoint::End,
        Ok::<_, CallError>(el("end")),
    );
    let line = reader.ask(vec![read_text(element(&document), Point::Start)]);
    let [StepOutcome::Done(Done::ReadText(line))] = line.as_slice() else {
        panic!("{line:?}");
    };
    let start = &line.chunks.first().start;
    let place_as_node = ReaderNodeRef::Uia(ReaderRef::sent(start.id(), None));
    let node_as_place = Point::Held {
        anchor: ReaderRef::sent(document.id(), None),
        offset: 0,
    };
    let element_as_msaa = ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Plain(ReaderRef::sent(
        document.id(),
        None,
    )));
    let wrong = reader.ask(vec![
        read(Subject::from(&place_as_node), Vec::new()),
        read_text(element(&document), node_as_place),
        read(Subject::from(&element_as_msaa), Vec::new()),
    ]);
    assert_eq!(
        format!("{wrong:?}"),
        "[Failed(Defect), Failed(Defect), Failed(Defect)]"
    );
    let release = Job::<_, FromOutpost>::Release(vec![document.id()], Vec::new());
    let Outcome::Done = reader.worker.run(release, Names::new()) else {
        panic!("a release tells nothing");
    };
    let released = reader.ask(vec![read(Subject::from(&document), Vec::new())]);
    assert_eq!(format!("{released:?}"), "[NotThere(Id)]");
}

/// A focus that is another element with the same runtime id, as a text
/// editor replaced by one like it, is another object: the element gone is
/// not there, and the new one is read under a new id. An element is kept
/// as the platform gave it, never matched by its runtime id.
#[test]
fn an_element_with_anothers_runtime_id_is_another_object() {
    let mut reader = Reader::new();
    focuses_document(reader.script(), true, &[NATIVE_WINDOW]);
    let old = reader.ask(vec![focus()]);
    let script = reader.script();
    script.focused(&[NATIVE_WINDOW], Ok::<_, CallError>(el("later")));
    script.caches("later", NATIVE_WINDOW, &Value::I4(31));
    place(script, IN_EDIT, true);
    script.refresh(
        el("later"),
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(el("later")),
    );
    let new = reader.ask(vec![focus()]);
    let ([StepOutcome::Done(old)], [StepOutcome::Done(new)]) = (old.as_slice(), new.as_slice())
    else {
        panic!("{old:?} {new:?}");
    };
    let (old, new) = (node(old), node(new));
    let script = reader.script();
    script.refresh(
        el("document"),
        &[NATIVE_WINDOW],
        Err::<ObjectId, _>(CallError::Gone(GoneBy::Check)),
    );
    script.refresh(
        el("later"),
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(el("later")),
    );
    let outcomes = reader.ask(vec![
        read(Subject::from(&old), Vec::new()),
        read(Subject::from(&new), Vec::new()),
    ]);
    let [
        StepOutcome::NotThere(Missing::Object),
        StepOutcome::Done(Done::Read(read)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    // A read names what it kept by the worker's next number.
    assert_eq!(
        format!("{:?}", [old.id(), new.id(), read.node.id()]),
        "[Id { keeper: Worker(WorkerId(1)), number: 0 }, \
         Id { keeper: Worker(WorkerId(1)), number: 1 }, \
         Id { keeper: Worker(WorkerId(1)), number: 2 }]"
    );
}

/// A read of a list's client object at child 0 that Core redirects reads
/// the list's focused item, at its own child id; one not redirected reads
/// the list itself (`nvda/source/IAccessibleHandler/__init__.py` 740 to
/// 758).
#[test]
fn a_focus_on_a_list_at_child_0_is_read_as_its_focused_item() {
    let list = MsaaIds {
        window: WindowHandle::of::<52>(),
        object: -4,
        child: 0,
    };
    let in_list = (WindowHandle::of::<52>(), "SysListView32", NOTEPAD);
    let subject = |redirect| Subject::<MsaaNodeRef>::event(list, redirect).into();
    let set = || vec![PropertyId::Name, PropertyId::MsaaAddress];
    let mut reader = Reader::new();
    let script = reader.script();
    script.object(
        MsaaIds {
            window: WindowHandle::of::<52>(),
            object: -4,
            child: 0,
        },
        Ok::<_, CallError>(el("list")),
    );
    script.field(el("list"), Field::Role, Ok::<_, CallError>(Value::I4(33)));
    script.window(WindowHandle::of::<52>(), facts("SysListView32", NOTEPAD));
    let unaddressed = HeldIds {
        event: None,
        held_child: 1,
    };
    script.object_ids(el("focused"), unaddressed);
    script.object_focus(el("list"), Ok::<_, CallError>(Some(el("focused"))));
    script.object_child(el("list"), 1, el("bin"));
    script.object_window(el("bin"), Ok::<_, CallError>(WindowHandle::of::<52>()));
    place(script, in_list, true);
    let name = Value::Text("Recycle Bin".to_owned());
    script.field(el("bin"), Field::Role, Ok::<_, CallError>(Value::I4(34)));
    script.field(el("bin"), Field::Name, Ok::<_, CallError>(name));
    let at = |child| HeldIds {
        event: Some(MsaaIds { child, ..list }.event_ids()),
        held_child: child,
    };
    script.object_ids(el("bin"), at(1));
    let redirected = reader.ask(vec![read(subject(Redirect::ListChild), set())]);
    let script = reader.script();
    script.object(
        MsaaIds {
            window: WindowHandle::of::<52>(),
            object: -4,
            child: 0,
        },
        Ok::<_, CallError>(el("list")),
    );
    script.object_window(el("list"), Ok::<_, CallError>(WindowHandle::of::<52>()));
    place(script, in_list, true);
    let name = Value::Text("Desktop".to_owned());
    script.field(el("list"), Field::Role, Ok::<_, CallError>(Value::I4(33)));
    script.field(el("list"), Field::Name, Ok::<_, CallError>(name));
    script.object_ids(el("list"), at(0));
    let plain = reader.ask(vec![read(subject(Redirect::No), set())]);
    let item = "PropertyReads([PropertyRead { id: Name, value: Ok(Some(Text(\"Recycle Bin\"))) }, \
                PropertyRead { id: MsaaAddress, value: Ok(Some(MsaaAddress(HeldIds { event: \
                Some(EventIds { window: Some(WindowHandle(52)), object: -4, child: 1 }), held_child: 1 \
                }))) }])";
    assert_eq!(values(&redirected), item);
    let list = "PropertyReads([PropertyRead { id: Name, value: Ok(Some(Text(\"Desktop\"))) }, \
                PropertyRead { id: MsaaAddress, value: Ok(Some(MsaaAddress(HeldIds { event: \
                Some(EventIds { window: Some(WindowHandle(52)), object: -4, child: 0 }), held_child: 0 \
                }))) }])";
    assert_eq!(values(&plain), list);
}

/// An MSAA object is one of those Core names by NVDA's equality, though
/// the two are different COM objects: at the same window, with the same
/// event ids, location, role and name
/// (`nvda/source/NVDAObjects/IAccessible/__init__.py`, `_isEqual`); and
/// at the same address, by its event ids alone. Another child is neither.
#[test]
fn an_msaa_object_is_one_of_those_core_names_by_nvdas_equality() {
    let mut reader = Reader::new();
    reader.fetches_fruit(true);
    let outcomes = reader.ask(vec![read(fruit(), Vec::new())]);
    let [StepOutcome::Done(kept)] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let kept = node(kept);
    let is = |child, equal: bool| {
        let subject = Subject::<MsaaNodeRef>::event(
            MsaaIds {
                window: WindowHandle::of::<33>(),
                object: -4,
                child,
            },
            Redirect::No,
        )
        .into();
        let candidates = if equal {
            Candidates::Equal(kept.clone(), Vec::new())
        } else {
            Candidates::AtAddress(NonEmpty::one(kept.clone()))
        };
        Op::IsOneOf(BatchStep::boxed(IsOneOf {
            subject,
            candidates,
        }))
    };
    let at = |child| HeldIds {
        event: Some(
            MsaaIds {
                window: WindowHandle::of::<33>(),
                object: -4,
                child,
            }
            .event_ids(),
        ),
        held_child: child,
    };
    let script = reader.script();
    script.object(
        MsaaIds {
            window: WindowHandle::of::<33>(),
            object: -4,
            child: 5,
        },
        Ok::<_, CallError>(el("again")),
    );
    script.object_window(el("again"), Ok::<_, CallError>(WindowHandle::of::<33>()));
    place(script, IN_TREE, true);
    script.object_ids(el("again"), at(5));
    script.object_ids(el("fruit"), at(5));
    script.same_object(el("again"), el("fruit"), false);
    script.object_window(el("again"), Ok::<_, CallError>(WindowHandle::of::<33>()));
    script.object_window(el("fruit"), Ok::<_, CallError>(WindowHandle::of::<33>()));
    script.object_identity(el("again"), None::<Vec<u8>>);
    script.object_identity(el("fruit"), None::<Vec<u8>>);
    let fields = [
        (Field::Location, Value::I4s(vec![1, 2, 3, 4])),
        (Field::Role, Value::I4(36)),
        (Field::Name, Value::Text("Fruit".to_owned())),
    ];
    for (field, value) in fields {
        for object in ["again", "fruit"] {
            script.field(el(object), field, Ok::<_, CallError>(value.clone()));
        }
    }
    script.object(
        MsaaIds {
            window: WindowHandle::of::<33>(),
            object: -4,
            child: 5,
        },
        Ok::<_, CallError>(el("again")),
    );
    script.object_window(el("again"), Ok::<_, CallError>(WindowHandle::of::<33>()));
    place(script, IN_TREE, false);
    script.object_ids(el("again"), at(5));
    script.object_ids(el("fruit"), at(5));
    let same = reader.ask(vec![is(5, true), is(5, false)]);
    let script = reader.script();
    script.object(
        MsaaIds {
            window: WindowHandle::of::<33>(),
            object: -4,
            child: 6,
        },
        Ok::<_, CallError>(el("veg")),
    );
    script.object_window(el("veg"), Ok::<_, CallError>(WindowHandle::of::<33>()));
    place(script, IN_TREE, true);
    script.object_ids(el("veg"), at(6));
    script.object_ids(el("fruit"), at(5));
    script.object(
        MsaaIds {
            window: WindowHandle::of::<33>(),
            object: -4,
            child: 6,
        },
        Ok::<_, CallError>(el("veg")),
    );
    script.object_window(el("veg"), Ok::<_, CallError>(WindowHandle::of::<33>()));
    place(script, IN_TREE, false);
    script.object_ids(el("veg"), at(6));
    script.object_ids(el("fruit"), at(5));
    let other = reader.ask(vec![is(6, true), is(6, false)]);
    assert_eq!(
        format!("{same:?}"),
        "[Done(IsOneOf(Some(0))), Done(IsOneOf(Some(0)))]"
    );
    assert_eq!(
        format!("{other:?}"),
        "[Done(IsOneOf(None)), Done(IsOneOf(None))]"
    );
}

/// Two MSAA objects whose window reads both failed, as while their
/// application hangs, are never judged one: the comparison fails, since
/// NVDA's window handle is fixed as an object is made and never fails.
#[test]
fn two_msaa_objects_whose_windows_cannot_be_read_are_not_judged_one() {
    let mut reader = Reader::new();
    reader.fetches_fruit(true);
    let outcomes = reader.ask(vec![read(fruit(), Vec::new())]);
    let [StepOutcome::Done(kept)] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let kept = node(kept);
    let ids = MsaaIds {
        window: WindowHandle::of::<33>(),
        object: -4,
        child: 5,
    };
    let step = Op::IsOneOf(BatchStep::boxed(IsOneOf {
        subject: Subject::<MsaaNodeRef>::event(ids, Redirect::No).into(),
        candidates: Candidates::Equal(kept, Vec::new()),
    }));
    let at = HeldIds {
        event: Some(ids.event_ids()),
        held_child: 5,
    };
    let script = reader.script();
    script.object(
        MsaaIds {
            window: WindowHandle::of::<33>(),
            object: -4,
            child: 5,
        },
        Ok::<_, CallError>(el("again")),
    );
    script.object_window(el("again"), Ok::<_, CallError>(WindowHandle::of::<33>()));
    place(script, IN_TREE, true);
    script.object_ids(el("again"), at);
    script.object_ids(el("fruit"), at);
    script.same_object(el("again"), el("fruit"), false);
    let hung = Err::<WindowHandle, _>(CallError::Failed(AppFailure::TimedOut));
    script.object_window(el("again"), hung);
    let judged = reader.ask(vec![step]);
    assert_eq!(format!("{judged:?}"), "[Failed(Call(TimedOut))]");
}

/// A Windows Forms edit box, in its form.
const BOX: (WindowHandle, &str, Pid) = (
    WindowHandle::of::<51>(),
    "WindowsForms10.EDIT.app.0.1",
    NOTEPAD,
);
/// The form, a top-level window.
const FORM: (WindowHandle, &str, Pid) = (
    WindowHandle::of::<50>(),
    "WindowsForms10.Window.8.app.0.1",
    NOTEPAD,
);

/// Scripts the calls that place a node in `window`, whose top level and
/// root owner is `top`.
fn place_in(script: &mut Script, (window, class, process): (WindowHandle, &str, Pid), top: u64) {
    script.window(window, facts(class, process));
    script.ancestor(
        window,
        Ancestor::Root,
        Some(WindowHandle::try_from(top).expect("a window")),
    );
    script.ancestor(
        window,
        Ancestor::RootOwner,
        Some(WindowHandle::try_from(top).expect("a window")),
    );
    script.desktop(Some(DESKTOP));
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
fn walks_on_from_form(script: &mut Script, probes: bool) {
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

/// The ids of an object held at child 0, which a walk asks before its
/// parent, a simple child's being its object at child 0.
const WHOLE: HeldIds = HeldIds {
    event: None,
    held_child: 0,
};

/// MSAA ids, as an object's address answers them.
#[expect(clippy::unnecessary_wraps, reason = "the platform's answer")]
fn msaa_ids(window: u64, object: i32, child: i32) -> Option<MsaaIds> {
    Some(MsaaIds {
        window: WindowHandle::try_from(window).expect("a window"),
        object,
        child,
    })
}

/// Scripts a walk up from the edit box's client object to its window
/// object, whose parent window is the form's, up to the form's API.
fn walks_to_form(script: &mut Script) {
    walks_to_form_from(script, msaa_ids(51, 0, 0));
}

/// [`walks_to_form`], the box's window object at `box_window`.
fn walks_to_form_from(script: &mut Script, box_window: Option<impl Into<EventIds>>) {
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
    script.ancestor(WindowHandle::of::<51>(), Ancestor::Parent, Some(FORM.0));
    script.desktop(Some(DESKTOP));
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
    let outcomes = reader.ask(vec![walk_from_box(Vec::new(), Vec::new())]);
    let walked = walked(&outcomes);
    let windows: Vec<_> = walked
        .ancestors
        .iter()
        .map(|read| read.window.handle)
        .collect();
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
    let outcomes = reader.ask(vec![walk_from_box(Vec::new(), Vec::new())]);
    let walked = walked(&outcomes);
    assert_eq!(walked.ancestors.len(), 0);
    assert_eq!(walked.end, WalkEnd::PlainFrom(FORM.0));
}

/// A walk up from the edit box's client object, reading `set`, with Core's
/// `verdicts`.
#[expect(
    clippy::needless_pass_by_value,
    reason = "each test writes its read's list in place"
)]
fn walk_from_box(set: Vec<PropertyId>, verdicts: Vec<Verdict>) -> Op {
    Op::Ancestors(BatchStep::boxed(Ancestors {
        subject: Subject::<MsaaNodeRef>::event(
            MsaaIds {
                window: BOX.0,
                object: -4,
                child: 0,
            },
            Redirect::No,
        )
        .into(),
        set: ReadSet::of(&set),
        until: Vec::new(),
        depth: 8,
        include_subject: false,
        verdicts,
    }))
}

/// The one walk a batch answered.
fn walked(outcomes: &[StepOutcome]) -> &Ancestry {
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
    let probed = reader.ask(vec![walk_from_box(vec![PropertyId::Name], Vec::new())]);
    walks_from_box(reader.script(), false);
    names(reader.script());
    let verdict = Verdict {
        window: FORM.0,
        backend: Backend::Msaa,
    };
    let decided = reader.ask(vec![walk_from_box(vec![PropertyId::Name], vec![verdict])]);
    let windows = |walked: &Ancestry| {
        let windows = walked.ancestors.iter().map(|read| read.window.handle);
        windows.collect::<Vec<_>>()
    };
    let (probed, decided) = (walked(&probed), walked(&decided));
    let probe = "[Probe { window: WindowHandle(50), thread: ThreadId(8124), answer: NoProvider, began_us: 0 }]";
    assert_eq!(format!("{:?}", probed.probes), probe);
    assert_eq!(decided.probes, []);
    for walked in [probed, decided] {
        assert_eq!(walked.end, WalkEnd::Top);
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
        vec![PropertyId::MsaaAddress],
        Vec::new(),
    )]);
    let walked = walked(&outcomes);
    let addresses: Vec<_> = walked
        .ancestors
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
    assert_eq!(walked.end, WalkEnd::Top);
}

/// The lines of a text read.
fn texts(chunks: &ReaderChunks) -> Vec<&str> {
    let texts = chunks.chunks.iter().map(|chunk| chunk.text.as_str());
    texts.collect()
}

/// A caret read of `subject`.
fn caret(subject: Subject<TextNodeRef>) -> Op {
    Op::Caret(BatchStep::boxed(Caret {
        subject,
        char_offset: true,
    }))
}

/// Scripts the calls of a caret key's text read of Notepad's document,
/// the line at its caret answering `line`.
fn scripts_the_line_at_the_caret(script: &mut Script, line: &'static str) {
    focuses_document(script, true, &[]);
    script.refresh(el("document"), OWN, Ok::<_, CallError>(el("document")));
    script.selection(
        el("document"),
        Ok::<_, CallError>(Some(vec![el("rdocument_0_0")])),
    );
    script.compare(
        el("rdocument_0_0"),
        Endpoint::End,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(0_i64),
    );
    script.set_end(
        el("rdocument_0_0"),
        Endpoint::End,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.document(
        el("document"),
        Ok::<_, CallError>(Some(el("rdocument_0_20"))),
    );
    script.set_end(
        el("rdocument_0_20"),
        Endpoint::End,
        el("rdocument_0_20"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.compare(
        el("rdocument_0_0"),
        Endpoint::Start,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(0_i64),
    );
    script.set_end(
        el("rdocument_0_0"),
        Endpoint::End,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.text(
        el("rdocument_0_0"),
        TextLength::Whole,
        Ok::<_, CallError>(units("")),
    );
    script.expand(
        el("rdocument_0_0"),
        UiaTextUnit::Line,
        Ok::<_, CallError>(el("rdocument_0_8")),
    );
    script.set_end(
        el("rdocument_0_8"),
        Endpoint::End,
        el("rdocument_0_8"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.set_end(
        el("rdocument_0_0"),
        Endpoint::End,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.text(
        el("rdocument_0_0"),
        most(65536),
        Ok::<_, CallError>(units("")),
    );
    script.text(
        el("rdocument_0_8"),
        most(65537),
        Ok::<_, CallError>(units(line)),
    );
    script.attribute(
        el("rdocument_0_8"),
        CULTURE,
        Ok::<_, CallError>(Value::I4(2057)),
    );
    script.locale(2057, Some("en-GB"));
    script.set_end(
        el("rdocument_0_8"),
        Endpoint::Start,
        el("rdocument_0_8"),
        Endpoint::End,
        Ok::<_, CallError>(el("rdocument_8_8")),
    );
}

/// A caret key's text read: the focus, its caret at the text's start, and
/// the line at the caret, read from the line's start
/// (`nvda/source/editableText.py`, `_caretMovementScriptHelper`, which
/// speaks the line at the caret).
#[test]
fn the_line_at_the_caret_is_read_from_the_lines_start() {
    let mut reader = Reader::new();
    scripts_the_line_at_the_caret(reader.script(), "one two\r");
    let first = StepPlace(0);
    let line = read_text(
        Subject::earlier(Earlier::fixture(first, None)),
        Point::Of(StepPlace(1), PointOf::Caret),
    );
    let outcomes = reader.ask(vec![
        focus(),
        caret(Subject::earlier(Earlier::fixture(first, None))),
        line,
    ]);
    let [
        StepOutcome::Done(Done::Read(_)),
        StepOutcome::Done(Done::Caret(start)),
        StepOutcome::Done(Done::ReadText(line)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    assert_eq!(start.char_offset, Some(0));
    assert_eq!(texts(line), ["one two\r"]);
}

/// A terminal's line is read without the spaces at its end, with its
/// length padded, as the terminal reading compares rows by
/// (`docs/design/protocol.md`, the text read's trim).
#[test]
fn a_trimmed_read_takes_the_spaces_from_its_lines_ends() {
    let mut reader = Reader::new();
    scripts_the_line_at_the_caret(reader.script(), "one two   ");
    let first = StepPlace(0);
    let Op::ReadText(mut line) = read_text(
        Subject::earlier(Earlier::fixture(first, None)),
        Point::Of(StepPlace(1), PointOf::Caret),
    ) else {
        unreachable!("a text read");
    };
    line.trim = true;
    let outcomes = reader.ask(vec![
        focus(),
        caret(Subject::earlier(Earlier::fixture(first, None))),
        Op::ReadText(line),
    ]);
    let [_, _, StepOutcome::Done(Done::ReadText(line))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert_eq!(texts(line), ["one two"]);
    assert_eq!(line.padded, Some(vec![(1, 10)]));
}

/// A review key reads on from the point Core holds: from four characters
/// into the first line, the next word starts the second line, whose text
/// is read (`nvda/source/globalCommands.py`, the review cursor's
/// `script_review_nextWord`, and `nvda/source/textInfos/__init__.py`).
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scripted call per line, each a call the step makes"
)]
fn a_review_key_reads_on_from_the_point_core_holds() {
    let mut reader = Reader::new();
    focuses_document(reader.script(), true, &[NATIVE_WINDOW]);
    let asked = reader.ask(vec![focus()]);
    let [StepOutcome::Done(focused)] = asked.as_slice() else {
        panic!("{asked:?}");
    };
    let node = node(focused);
    let script = reader.script();
    script.document(
        el("document"),
        Ok::<_, CallError>(Some(el("rdocument_0_20"))),
    );
    script.set_end(
        el("rdocument_0_20"),
        Endpoint::End,
        el("rdocument_0_20"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.expand(
        el("rdocument_0_0"),
        UiaTextUnit::Line,
        Ok::<_, CallError>(el("rdocument_0_8")),
    );
    script.set_end(
        el("rdocument_0_8"),
        Endpoint::End,
        el("rdocument_0_8"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.set_end(
        el("rdocument_0_0"),
        Endpoint::End,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.text(
        el("rdocument_0_0"),
        most(65536),
        Ok::<_, CallError>(units("")),
    );
    script.text(
        el("rdocument_0_8"),
        most(65537),
        Ok::<_, CallError>(units("one two\r")),
    );
    script.attribute(
        el("rdocument_0_8"),
        CULTURE,
        Ok::<_, CallError>(Value::I4(2057)),
    );
    script.locale(2057, Some("en-GB"));
    script.set_end(
        el("rdocument_0_8"),
        Endpoint::Start,
        el("rdocument_0_8"),
        Endpoint::End,
        Ok::<_, CallError>(el("rdocument_8_8")),
    );
    let outcomes = reader.ask(vec![read_text(element(&node), Point::Start)]);
    let [StepOutcome::Done(Done::ReadText(line))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let start = line.chunks.first().start.clone();
    let script = reader.script();
    script.extend(
        el("rdocument_0_0"),
        4,
        Ok::<_, CallError>(el("rdocument_0_4")),
    );
    script.text(
        el("rdocument_0_4"),
        most(5),
        Ok::<_, CallError>(units("one ")),
    );
    script.set_end(
        el("rdocument_0_4"),
        Endpoint::Start,
        el("rdocument_0_4"),
        Endpoint::End,
        Ok::<_, CallError>(el("rdocument_4_4")),
    );
    script.expand(
        el("rdocument_4_4"),
        UiaTextUnit::Word,
        Ok::<_, CallError>(el("rdocument_4_8")),
    );
    script.set_end(
        el("rdocument_4_8"),
        Endpoint::End,
        el("rdocument_4_8"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_4_4")),
    );
    script.move_by(
        el("rdocument_4_4"),
        UiaTextUnit::Word,
        1,
        Ok::<_, CallError>((el("rdocument_8_8"), 1)),
    );
    script.document(
        el("document"),
        Ok::<_, CallError>(Some(el("rdocument_0_20"))),
    );
    script.set_end(
        el("rdocument_0_20"),
        Endpoint::End,
        el("rdocument_0_20"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.compare(
        el("rdocument_0_0"),
        Endpoint::Start,
        el("rdocument_8_8"),
        Endpoint::Start,
        Ok::<_, CallError>(-8_i64),
    );
    script.set_end(
        el("rdocument_0_0"),
        Endpoint::End,
        el("rdocument_8_8"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_8")),
    );
    script.text(
        el("rdocument_0_8"),
        TextLength::Whole,
        Ok::<_, CallError>(units("one two\r")),
    );
    script.expand(
        el("rdocument_8_8"),
        UiaTextUnit::Line,
        Ok::<_, CallError>(el("rdocument_8_16")),
    );
    script.set_end(
        el("rdocument_8_16"),
        Endpoint::End,
        el("rdocument_8_16"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_8_8")),
    );
    script.set_end(
        el("rdocument_8_8"),
        Endpoint::End,
        el("rdocument_8_8"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_8_8")),
    );
    script.text(
        el("rdocument_8_8"),
        most(65536),
        Ok::<_, CallError>(units("")),
    );
    script.text(
        el("rdocument_8_16"),
        most(65537),
        Ok::<_, CallError>(units("red fox\r")),
    );
    script.attribute(
        el("rdocument_8_16"),
        CULTURE,
        Ok::<_, CallError>(Value::I4(2057)),
    );
    script.locale(2057, Some("en-GB"));
    script.set_end(
        el("rdocument_8_16"),
        Endpoint::Start,
        el("rdocument_8_16"),
        Endpoint::End,
        Ok::<_, CallError>(el("rdocument_16_16")),
    );
    let next_word = Op::Move(BatchStep::boxed(Move {
        subject: element(&node),
        at: Point::Held {
            anchor: start,
            offset: 4,
        },
        movement: TextMovement {
            unit: TextUnit::Word,
            count: 1,
        },
        char_offset: true,
    }));
    let moved = Point::Of(StepPlace(0), PointOf::Moved);
    let outcomes = reader.ask(vec![next_word, read_text(element(&node), moved)]);
    let [
        StepOutcome::Done(Done::Move(moved)),
        StepOutcome::Done(Done::ReadText(line)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    assert_eq!((moved.moved, moved.char_offset), (1, Some(8)));
    assert_eq!(texts(line), ["red fox\r"]);
}

/// Say all reads lines ahead to the text's end, its last line marked so,
/// and moves the caret to a line it read
/// (`nvda/source/speech/sayAll.py`, `_TextReader`).
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scripted call per line, each a call the step makes"
)]
fn say_all_reads_lines_ahead_and_moves_the_caret() {
    let mut reader = Reader::new();
    focuses_document(reader.script(), true, &[NATIVE_WINDOW]);
    let asked = reader.ask(vec![focus()]);
    let [StepOutcome::Done(focused)] = asked.as_slice() else {
        panic!("{asked:?}");
    };
    let node = node(focused);
    let script = reader.script();
    script.document(
        el("document"),
        Ok::<_, CallError>(Some(el("rdocument_0_20"))),
    );
    script.set_end(
        el("rdocument_0_20"),
        Endpoint::End,
        el("rdocument_0_20"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.expand(
        el("rdocument_0_0"),
        UiaTextUnit::Line,
        Ok::<_, CallError>(el("rdocument_0_8")),
    );
    script.set_end(
        el("rdocument_0_8"),
        Endpoint::End,
        el("rdocument_0_8"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.set_end(
        el("rdocument_0_0"),
        Endpoint::End,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.text(
        el("rdocument_0_0"),
        most(65536),
        Ok::<_, CallError>(units("")),
    );
    script.text(
        el("rdocument_0_8"),
        most(65537),
        Ok::<_, CallError>(units("one two\r")),
    );
    script.attribute(
        el("rdocument_0_8"),
        CULTURE,
        Ok::<_, CallError>(Value::I4(2057)),
    );
    script.locale(2057, Some("en-GB"));
    script.expand(
        el("rdocument_0_0"),
        UiaTextUnit::Line,
        Ok::<_, CallError>(el("rdocument_0_8")),
    );
    script.set_end(
        el("rdocument_0_8"),
        Endpoint::End,
        el("rdocument_0_8"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.move_by(
        el("rdocument_0_0"),
        UiaTextUnit::Line,
        1,
        Ok::<_, CallError>((el("rdocument_8_8"), 1)),
    );
    script.expand(
        el("rdocument_8_8"),
        UiaTextUnit::Line,
        Ok::<_, CallError>(el("rdocument_8_16")),
    );
    script.set_end(
        el("rdocument_8_16"),
        Endpoint::End,
        el("rdocument_8_16"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_8_8")),
    );
    script.set_end(
        el("rdocument_8_8"),
        Endpoint::End,
        el("rdocument_8_8"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_8_8")),
    );
    script.text(
        el("rdocument_8_8"),
        most(65536),
        Ok::<_, CallError>(units("")),
    );
    script.text(
        el("rdocument_8_16"),
        most(65537),
        Ok::<_, CallError>(units("red fox\r")),
    );
    script.attribute(
        el("rdocument_8_16"),
        CULTURE,
        Ok::<_, CallError>(Value::I4(2057)),
    );
    script.locale(2057, Some("en-GB"));
    script.expand(
        el("rdocument_8_8"),
        UiaTextUnit::Line,
        Ok::<_, CallError>(el("rdocument_8_16")),
    );
    script.set_end(
        el("rdocument_8_16"),
        Endpoint::End,
        el("rdocument_8_16"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_8_8")),
    );
    script.move_by(
        el("rdocument_8_8"),
        UiaTextUnit::Line,
        1,
        Ok::<_, CallError>((el("rdocument_16_16"), 1)),
    );
    script.expand(
        el("rdocument_16_16"),
        UiaTextUnit::Line,
        Ok::<_, CallError>(el("rdocument_16_20")),
    );
    script.set_end(
        el("rdocument_16_20"),
        Endpoint::End,
        el("rdocument_16_20"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_16_16")),
    );
    script.set_end(
        el("rdocument_16_16"),
        Endpoint::End,
        el("rdocument_16_16"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_16_16")),
    );
    script.text(
        el("rdocument_16_16"),
        most(65536),
        Ok::<_, CallError>(units("")),
    );
    script.text(
        el("rdocument_16_20"),
        most(65537),
        Ok::<_, CallError>(units("end\r")),
    );
    script.attribute(
        el("rdocument_16_20"),
        CULTURE,
        Ok::<_, CallError>(Value::I4(2057)),
    );
    script.locale(2057, Some("en-GB"));
    script.expand(
        el("rdocument_16_16"),
        UiaTextUnit::Line,
        Ok::<_, CallError>(el("rdocument_16_20")),
    );
    script.set_end(
        el("rdocument_16_20"),
        Endpoint::End,
        el("rdocument_16_20"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_16_16")),
    );
    script.move_by(
        el("rdocument_16_16"),
        UiaTextUnit::Line,
        1,
        Ok::<_, CallError>((el("rdocument_16_16"), 0)),
    );
    script.set_end(
        el("rdocument_0_8"),
        Endpoint::Start,
        el("rdocument_0_8"),
        Endpoint::End,
        Ok::<_, CallError>(el("rdocument_8_8")),
    );
    let mut lines = read_text(element(&node), Point::Start);
    if let Op::ReadText(read) = &mut lines {
        read.count = 8;
    }
    let outcomes = reader.ask(vec![lines]);
    let [StepOutcome::Done(Done::ReadText(lines))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert_eq!(texts(lines), ["one two\r", "red fox\r", "end\r"]);
    let last: Vec<_> = lines.chunks.iter().map(|chunk| chunk.last).collect();
    assert_eq!(last, [false, false, true]);
    let third = lines.chunks.iter().nth(2).expect("a third line");
    let point = Point::Held {
        anchor: third.start.clone(),
        offset: 0,
    };
    let script = reader.script();
    script.compare(
        el("rdocument_16_16"),
        Endpoint::Start,
        el("rdocument_16_16"),
        Endpoint::Start,
        Ok::<_, CallError>(0_i64),
    );
    script.set_end(
        el("rdocument_16_16"),
        Endpoint::End,
        el("rdocument_16_16"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_16_16")),
    );
    script.now(Time(3_100_000));
    script.select(el("rdocument_16_16"), Ok::<_, CallError>(()));
    let select = Op::Select(BatchStep::boxed(Select {
        subject: element(&node),
        start: point.clone(),
        end: point,
        through: None,
    }));
    let outcomes = reader.ask(vec![select]);
    assert_eq!(format!("{outcomes:?}"), "[Done(Select(Time(3100000)))]");
}

/// A terminal's screen is read as the lines it shows, each with its
/// trailing blanks trimmed, and read again as it changes
/// (`nvda/source/NVDAObjects/UIA/winConsoleUIA.py`, the visible ranges'
/// text).
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scripted call per line, each a call the step makes"
)]
fn a_terminals_screen_is_read_as_the_lines_it_shows() {
    let facts = Some(WindowFacts {
        class: "CASCADIA_HOSTING_WINDOW_CLASS".to_owned(),
        process: ServingProcess::Process(Pid::of::<9000>()),
        program: Pid::of::<9000>(),
        thread: ThreadId::new(9004).expect("a thread"),
        visible: true,
        topmost: false,
        style: crate::platform::Style(0),
    });
    let program = Some(Program {
        key: ProcessKey::Run(ProcessRun {
            pid: Pid::of::<9000>(),
            created: 1,
        }),
        name: AppName::of("terminal"),
    });
    let mut reader = Reader::new();
    let script = reader.script();
    script.window(WindowHandle::of::<40>(), facts.clone());
    script.window_element(
        WindowHandle::of::<40>(),
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(el("terminal")),
    );
    script.window(WindowHandle::of::<40>(), facts.clone());
    script.ancestor(
        WindowHandle::of::<40>(),
        Ancestor::Root,
        Some(WindowHandle::of::<40>()),
    );
    script.ancestor(
        WindowHandle::of::<40>(),
        Ancestor::RootOwner,
        Some(WindowHandle::of::<40>()),
    );
    script.program(Pid::of::<9000>(), program);
    script.desktop(Some(DESKTOP));
    script.refresh(
        el("terminal"),
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(el("terminal")),
    );
    script.walk(
        el("terminal"),
        TreeStep::FirstChild,
        &Condition::Raw,
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(Some(el("screen"))),
    );
    script.caches("screen", NATIVE_WINDOW, &Value::I4(0));
    script.walk(
        el("screen"),
        TreeStep::Normalize,
        &Condition::Not(Box::new(Condition::Property(
            NATIVE_WINDOW,
            ConditionValue::I4(0),
        ))),
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(Some(el("terminal"))),
    );
    script.caches("terminal", NATIVE_WINDOW, &Value::I4(40));
    script.window(WindowHandle::of::<40>(), facts);
    script.ancestor(
        WindowHandle::of::<40>(),
        Ancestor::Root,
        Some(WindowHandle::of::<40>()),
    );
    script.ancestor(
        WindowHandle::of::<40>(),
        Ancestor::RootOwner,
        Some(WindowHandle::of::<40>()),
    );
    script.desktop(Some(WindowHandle::of::<10>()));

    let window = read(
        Subject::<TextNodeRef>::window(WindowHandle::of::<40>()).into(),
        Vec::new(),
    );
    let child = Op::Related(BatchStep::boxed(Related {
        subject: Subject::earlier(Earlier::fixture(StepPlace(0), None)),
        relation: Relation::FirstChild,
        set: ReadSet::new(),
    }));
    let outcomes = reader.ask(vec![window, child]);
    let [_, StepOutcome::Done(Done::Related(screen))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let [screen] = screen.as_slice() else {
        panic!("{screen:?}");
    };
    let visible = || {
        Op::Visible(BatchStep::boxed(Visible {
            subject: element(&screen.node),
        }))
    };
    let script = reader.script();
    script.visible(
        el("screen"),
        Ok::<_, CallError>(Some(vec![el("rscreen_0_24")])),
    );
    script.set_end(
        el("rscreen_0_24"),
        Endpoint::End,
        el("rscreen_0_24"),
        Endpoint::End,
        Ok::<_, CallError>(el("rscreen_0_24")),
    );
    script.document(el("screen"), Ok::<_, CallError>(Some(el("rscreen_0_24"))));
    script.set_end(
        el("rscreen_0_24"),
        Endpoint::End,
        el("rscreen_0_24"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rscreen_0_0")),
    );
    script.set_end(
        el("rscreen_0_24"),
        Endpoint::End,
        el("rscreen_0_24"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rscreen_0_0")),
    );
    script.set_end(
        el("rscreen_0_24"),
        Endpoint::Start,
        el("rscreen_0_24"),
        Endpoint::End,
        Ok::<_, CallError>(el("rscreen_24_24")),
    );
    script.compare(
        el("rscreen_0_0"),
        Endpoint::Start,
        el("rscreen_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(0_i64),
    );
    script.text(
        el("rscreen_0_24"),
        most(1_048_577),
        Ok::<_, CallError>(units("PS> dir   \r\nfruit     \r\n")),
    );
    let outcomes = reader.ask(vec![visible()]);
    let [StepOutcome::Done(Done::Visible(shown))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert_eq!(shown.text, "PS> dir\r\nfruit\r\n");
    assert!(shown.at_text_start);
    let script = reader.script();
    script.visible(
        el("screen"),
        Ok::<_, CallError>(Some(vec![el("rscreen_0_36")])),
    );
    script.set_end(
        el("rscreen_0_36"),
        Endpoint::End,
        el("rscreen_0_36"),
        Endpoint::End,
        Ok::<_, CallError>(el("rscreen_0_36")),
    );
    script.document(el("screen"), Ok::<_, CallError>(Some(el("rscreen_0_36"))));
    script.set_end(
        el("rscreen_0_36"),
        Endpoint::End,
        el("rscreen_0_36"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rscreen_0_0")),
    );
    script.set_end(
        el("rscreen_0_36"),
        Endpoint::End,
        el("rscreen_0_36"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rscreen_0_0")),
    );
    script.set_end(
        el("rscreen_0_36"),
        Endpoint::Start,
        el("rscreen_0_36"),
        Endpoint::End,
        Ok::<_, CallError>(el("rscreen_36_36")),
    );
    script.compare(
        el("rscreen_0_0"),
        Endpoint::Start,
        el("rscreen_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(0_i64),
    );
    script.text(
        el("rscreen_0_36"),
        most(1_048_577),
        Ok::<_, CallError>(units("PS> dir   \r\nfruit     \r\nveg       \r\n")),
    );
    let outcomes = reader.ask(vec![visible()]);
    let [StepOutcome::Done(Done::Visible(shown))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert_eq!(shown.text, "PS> dir\r\nfruit\r\nveg\r\n");
}

/// The cache of an element's own window alone.
const OWN: &[UiaPropertyId] = &[NATIVE_WINDOW];

/// Scripts the calls of the conditions test's steps: the focus read
/// again for each step that runs on it, and the text ranges its caret
/// reads and order tests compare.
fn conditions_calls(script: &mut Script) {
    focuses_document(script, true, &[]);
    script.refresh(el("document"), OWN, Ok::<_, CallError>(el("document")));
    focuses_document(script, false, &[]);
    script.refresh(el("document"), OWN, Ok::<_, CallError>(el("document")));
    focuses_document(script, false, &[]);
    script.selection(
        el("document"),
        Ok::<_, CallError>(Some(vec![el("rdocument_0_0")])),
    );
    script.compare(
        el("rdocument_0_0"),
        Endpoint::End,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(0_i64),
    );
    script.set_end(
        el("rdocument_0_0"),
        Endpoint::End,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.document(
        el("document"),
        Ok::<_, CallError>(Some(el("rdocument_0_20"))),
    );
    script.set_end(
        el("rdocument_0_20"),
        Endpoint::End,
        el("rdocument_0_20"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.compare(
        el("rdocument_0_0"),
        Endpoint::Start,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(0_i64),
    );
    script.set_end(
        el("rdocument_0_0"),
        Endpoint::End,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.text(
        el("rdocument_0_0"),
        TextLength::Whole,
        Ok::<_, CallError>(units("")),
    );
    focuses_document(script, false, &[]);
    focuses_document(script, false, &[]);
    focuses_document(script, false, &[]);
    focuses_document(script, false, &[]);
    script.document(
        el("document"),
        Ok::<_, CallError>(Some(el("rdocument_0_20"))),
    );
    script.set_end(
        el("rdocument_0_20"),
        Endpoint::End,
        el("rdocument_0_20"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.document(
        el("document"),
        Ok::<_, CallError>(Some(el("rdocument_0_20"))),
    );
    script.set_end(
        el("rdocument_0_20"),
        Endpoint::Start,
        el("rdocument_0_20"),
        Endpoint::End,
        Ok::<_, CallError>(el("rdocument_20_20")),
    );
    script.compare(
        el("rdocument_0_0"),
        Endpoint::Start,
        el("rdocument_20_20"),
        Endpoint::Start,
        Ok::<_, CallError>(-20_i64),
    );
    focuses_document(script, false, &[]);
    script.selection(
        el("document"),
        Ok::<_, CallError>(Some(vec![el("rdocument_0_0")])),
    );
    script.compare(
        el("rdocument_0_0"),
        Endpoint::End,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(0_i64),
    );
    script.set_end(
        el("rdocument_0_0"),
        Endpoint::End,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.document(
        el("document"),
        Ok::<_, CallError>(Some(el("rdocument_0_20"))),
    );
    script.set_end(
        el("rdocument_0_20"),
        Endpoint::End,
        el("rdocument_0_20"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.compare(
        el("rdocument_0_0"),
        Endpoint::Start,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(0_i64),
    );
    script.set_end(
        el("rdocument_0_0"),
        Endpoint::End,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.text(
        el("rdocument_0_0"),
        TextLength::Whole,
        Ok::<_, CallError>(units("")),
    );
    focuses_document(script, false, &[]);
    script.document(
        el("document"),
        Ok::<_, CallError>(Some(el("rdocument_0_20"))),
    );
    script.set_end(
        el("rdocument_0_20"),
        Endpoint::Start,
        el("rdocument_0_20"),
        Endpoint::End,
        Ok::<_, CallError>(el("rdocument_20_20")),
    );
    script.document(
        el("document"),
        Ok::<_, CallError>(Some(el("rdocument_0_20"))),
    );
    script.set_end(
        el("rdocument_0_20"),
        Endpoint::End,
        el("rdocument_0_20"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.compare(
        el("rdocument_20_20"),
        Endpoint::Start,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(20_i64),
    );
}

/// A step is skipped for its condition alone: one whose test does not
/// hold, or whose test is of a step refused, failed or skipped, of which
/// nothing is known, is skipped, and so is its negation; a step naming the
/// answer of a step not run is not there; and a text step's condition
/// that compares two points tests their order, a comparison that fails
/// failing the step whatever its negation. Core's conditions are the
/// protocol's (`docs/design/protocol.md`), not NVDA's.
#[test]
fn a_step_is_skipped_for_its_condition_alone() {
    let when = |step: Read, test, negated| {
        let when = Some(When { test, negated });
        Op::from(BatchStep { step, when })
    };
    let found = |on| StepHolds {
        on: StepPlace(on),
        check: Check::Found,
    };
    let when_caret = |test, negated| {
        let when = Some(TextCondition { test, negated });
        let step = Caret {
            subject: focus_subject(),
            char_offset: true,
        };
        Op::from(BatchStep { step, when })
    };
    let order = |point, than| Holds::NotAfter { point, than };
    let caret_of = |step| Point::Of(StepPlace(step), PointOf::Caret);
    let read_step = |subject| Read {
        subject,
        set: ReadSet::new(),
    };
    let focus_read = || read_step(focus_subject());
    let none = Subject::earlier(Earlier::fixture(StepPlace(0), Some(9)));
    let mut reader = Reader::new();
    let script = reader.script();
    focuses_document(script, true, &[]);
    script.selection(
        el("document"),
        Ok::<_, CallError>(Some(vec![el("rdocument_0_0")])),
    );
    script.compare(
        el("rdocument_0_0"),
        Endpoint::End,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(0_i64),
    );
    script.set_end(
        el("rdocument_0_0"),
        Endpoint::End,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.document(
        el("document"),
        Ok::<_, CallError>(Some(el("rdocument_0_20"))),
    );
    script.set_end(
        el("rdocument_0_20"),
        Endpoint::End,
        el("rdocument_0_20"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.compare(
        el("rdocument_0_0"),
        Endpoint::Start,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(0_i64),
    );
    script.set_end(
        el("rdocument_0_0"),
        Endpoint::End,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.text(
        el("rdocument_0_0"),
        TextLength::Whole,
        Ok::<_, CallError>(units("")),
    );
    let outcomes = reader.ask(vec![caret(focus_subject())]);
    let [StepOutcome::Done(Done::Caret(start))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    // Past the text Core was told follows it.
    let outside = Point::Held {
        anchor: start.caret.clone(),
        offset: 99,
    };
    // The caret batch kept objects 0 and 1, so this batch's reads keep
    // from 2 on.
    let focus_read_as = |number| format!("Done(Read({}))", read_of(number, 31));
    let not_there = || "NotThere(Object)".to_owned();
    let skipped = || "Skipped".to_owned();
    let outside_text = || "Refused(OutsideText)".to_owned();
    let steps = vec![
        (focus(), focus_read_as(2)),
        (read(none, Vec::new()), not_there()),
        (when(focus_read(), found(1), false), skipped()),
        (when(focus_read(), found(1), true), focus_read_as(3)),
        // Each names the answer of a step that was not run.
        (
            read(
                Subject::earlier(Earlier::fixture(StepPlace(2), None)),
                Vec::new(),
            ),
            not_there(),
        ),
        (
            when(
                read_step(Subject::earlier(Earlier::fixture(StepPlace(2), None))),
                found(0),
                false,
            ),
            not_there(),
        ),
        (caret(focus_subject()), caret_at(4, 5)),
        (when_caret(Holds::Step(found(1)), false), skipped()),
        (
            when_caret(order(caret_of(7), Point::End), false),
            not_there(),
        ),
        (
            when_caret(order(outside.clone(), Point::End), false),
            outside_text(),
        ),
        (when_caret(order(outside, Point::End), true), outside_text()),
        (
            when_caret(order(Point::Start, Point::End), false),
            caret_at(6, 7),
        ),
        (
            when_caret(order(Point::End, Point::Start), false),
            skipped(),
        ),
        (when(focus_read(), found(9), true), skipped()),
    ];
    let (steps, expected): (Vec<_>, Vec<_>) = steps.into_iter().unzip();
    conditions_calls(reader.script());
    let outcomes = reader.ask(steps);
    let outcomes: Vec<_> = outcomes
        .iter()
        .map(|outcome| format!("{outcome:?}"))
        .collect();
    assert_eq!(outcomes, expected);
}

/// A caret pass compares a point with the selection a caret step held
/// before the key, by either of its ends, as NVDA's `_hasCaretMoved`
/// compares the caret's bookmark (`nvda/source/editableText.py` 127 to
/// 137); a baseline the outpost no longer holds is not there.
#[test]
fn a_pass_compares_with_the_held_selections_ends() {
    let mut reader = Reader::new();
    let script = reader.script();
    focuses_document(script, true, &[]);
    script.refresh(el("document"), OWN, Ok::<_, CallError>(el("document")));
    script.selection(
        el("document"),
        Ok::<_, CallError>(Some(vec![el("rdocument_8_8")])),
    );
    script.compare(
        el("rdocument_8_8"),
        Endpoint::End,
        el("rdocument_8_8"),
        Endpoint::Start,
        Ok::<_, CallError>(0_i64),
    );
    script.set_end(
        el("rdocument_8_8"),
        Endpoint::End,
        el("rdocument_8_8"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_8_8")),
    );
    script.document(
        el("document"),
        Ok::<_, CallError>(Some(el("rdocument_0_20"))),
    );
    script.set_end(
        el("rdocument_0_20"),
        Endpoint::End,
        el("rdocument_0_20"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.compare(
        el("rdocument_0_0"),
        Endpoint::Start,
        el("rdocument_8_8"),
        Endpoint::Start,
        Ok::<_, CallError>(-8_i64),
    );
    script.set_end(
        el("rdocument_0_0"),
        Endpoint::End,
        el("rdocument_8_8"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_8")),
    );
    script.text(
        el("rdocument_0_8"),
        TextLength::Whole,
        Ok::<_, CallError>(units("one two\r")),
    );
    let first = Subject::earlier(Earlier::fixture(StepPlace(0), None));
    let outcomes = reader.ask(vec![focus(), caret(first)]);
    let [
        StepOutcome::Done(Done::Read(focused)),
        StepOutcome::Done(Done::Caret(start)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    let subject = || element(&focused.node);
    let compared = |point, than| {
        Op::ComparePoints(BatchStep::boxed(ComparePoints {
            subject: subject(),
            point,
            than,
        }))
    };
    let end = |end| Point::Baseline {
        baseline: start.held.clone(),
        end,
    };
    reader.script().set_end(
        el("rdocument_8_8"),
        Endpoint::End,
        el("rdocument_8_8"),
        Endpoint::Start,
        Ok::<_, CallError>(el("caret_start")),
    );
    reader.script().set_end(
        el("rdocument_8_8"),
        Endpoint::Start,
        el("rdocument_8_8"),
        Endpoint::End,
        Ok::<_, CallError>(el("caret_end")),
    );
    // The selection held is empty, so its ends lie at one place.
    reader.script().compare(
        el("caret_start"),
        Endpoint::Start,
        el("caret_end"),
        Endpoint::Start,
        Ok::<_, CallError>(0_i64),
    );
    let outcomes = reader.ask(vec![compared(
        end(SelectionEdge::Start),
        end(SelectionEdge::End),
    )]);
    assert_eq!(format!("{outcomes:?}"), "[Done(ComparePoints(Same))]");
    assert!(reader.worker.platform.world().done());
    let gone = Point::Baseline {
        baseline: verbatim_protocol::peer::fixtures::sent(99, 1),
        end: SelectionEdge::Start,
    };
    let outcomes = reader.ask(vec![compared(gone, end(SelectionEdge::End))]);
    assert_eq!(format!("{outcomes:?}"), "[NotThere(Id)]");
}

/// A step that fails partway, its walk finding a node gone, releases what
/// it had kept: the window's pane and the nodes it read before. One whose
/// walk ends keeps them. One whose walk is refused, its worker abandoned,
/// stops the run and releases them too.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scripted call per line, each a call the step makes"
)]
fn a_step_that_fails_partway_releases_what_it_had_kept() {
    let options = || {
        Op::Descendants(BatchStep::boxed(Descendants {
            subject: Subject::<TextNodeRef>::window(WindowHandle::of::<34>()).into(),
            set: ReadSet::new(),
            walk: DescendantWalk {
                depth: 2,
                view: View::Control,
                matcher: None,
                prune: None,
                descend: None,
                include_subject: true,
                limit: 8,
                nodes: 8,
                windows: Windows::Raw,
            },
        }))
    };
    let mut reader = Reader::new();
    let script = reader.script();
    identified(script, &["pane", "save", "wrap"]);
    script.window(WindowHandle::of::<34>(), facts("Fruit", Pid::of::<8120>()));
    script.window_element(
        WindowHandle::of::<34>(),
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(el("pane")),
    );
    script.window(WindowHandle::of::<34>(), facts("Fruit", Pid::of::<8120>()));
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::Root,
        Some(WindowHandle::of::<30>()),
    );
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::RootOwner,
        Some(WindowHandle::of::<30>()),
    );
    script.program(Pid::of::<8120>(), notepad());
    script.desktop(Some(WindowHandle::of::<10>()));
    script.refresh(el("pane"), &[NATIVE_WINDOW], Ok::<_, CallError>(el("pane")));
    script.walk(
        el("pane"),
        TreeStep::FirstChild,
        &Condition::Control,
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(Some(el("save"))),
    );
    script.walk(
        el("save"),
        TreeStep::Next,
        &Condition::Control,
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(Some(el("wrap"))),
    );
    script.walk(
        el("wrap"),
        TreeStep::Next,
        &Condition::Control,
        &[NATIVE_WINDOW],
        Ok::<Option<ObjectId>, CallError>(None),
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
    script.window(WindowHandle::of::<34>(), facts("Fruit", Pid::of::<8120>()));
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::Root,
        Some(WindowHandle::of::<30>()),
    );
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::RootOwner,
        Some(WindowHandle::of::<30>()),
    );
    script.desktop(Some(WindowHandle::of::<10>()));
    script.caches("wrap", NATIVE_WINDOW, &Value::I4(0));
    script.walk(
        el("wrap"),
        TreeStep::Normalize,
        &Condition::Not(Box::new(Condition::Property(
            NATIVE_WINDOW,
            ConditionValue::I4(0),
        ))),
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(Some(el("pane"))),
    );
    script.caches("pane", NATIVE_WINDOW, &Value::I4(34));
    script.window(WindowHandle::of::<34>(), facts("Fruit", Pid::of::<8120>()));
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::Root,
        Some(WindowHandle::of::<30>()),
    );
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::RootOwner,
        Some(WindowHandle::of::<30>()),
    );
    script.desktop(Some(WindowHandle::of::<10>()));
    script.walk(
        el("save"),
        TreeStep::FirstChild,
        &Condition::Control,
        &[NATIVE_WINDOW],
        Ok::<Option<ObjectId>, CallError>(None),
    );
    script.walk(
        el("wrap"),
        TreeStep::FirstChild,
        &Condition::Control,
        &[NATIVE_WINDOW],
        Ok::<Option<ObjectId>, CallError>(None),
    );
    let outcomes = reader.ask(vec![options()]);
    // The pane, then its two children, each of the pane's window.
    let descendant = |number, parent: &str| {
        format!(
            "Descendant {{ node: {}, parent: {parent}, root: 0 }}",
            read_of(number, 34)
        )
    };
    let descended = format!(
        "[Done(Descendants(Descended {{ nodes: [{}, {}, {}], complete: true, probes: [] }}))]",
        descendant(0, "None"),
        descendant(1, "Some(0)"),
        descendant(2, "Some(0)")
    );
    assert_eq!(format!("{outcomes:?}"), descended);
    assert_eq!(reader.worker.kept(), 3);
    let mut reader = Reader::new();
    let script = reader.script();
    identified(script, &["pane"]);
    script.window(WindowHandle::of::<34>(), facts("Fruit", Pid::of::<8120>()));
    script.window_element(
        WindowHandle::of::<34>(),
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(el("pane")),
    );
    script.window(WindowHandle::of::<34>(), facts("Fruit", Pid::of::<8120>()));
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::Root,
        Some(WindowHandle::of::<30>()),
    );
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::RootOwner,
        Some(WindowHandle::of::<30>()),
    );
    script.program(Pid::of::<8120>(), notepad());
    script.desktop(Some(WindowHandle::of::<10>()));
    script.refresh(el("pane"), &[NATIVE_WINDOW], Ok::<_, CallError>(el("pane")));
    script.walk(
        el("pane"),
        TreeStep::FirstChild,
        &Condition::Control,
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(Some(el("save"))),
    );
    script.walk(
        el("save"),
        TreeStep::Next,
        &Condition::Control,
        &[NATIVE_WINDOW],
        Err::<Option<ObjectId>, _>(CallError::Gone(GoneBy::Check)),
    );
    let outcomes = reader.ask(vec![options()]);
    assert_eq!(format!("{outcomes:?}"), "[NotThere(Object)]");
    assert_eq!(reader.worker.kept(), 0);
    let mut reader = Reader::new();
    let script = reader.script();
    identified(script, &["pane"]);
    script.window(WindowHandle::of::<34>(), facts("Fruit", Pid::of::<8120>()));
    script.window_element(
        WindowHandle::of::<34>(),
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(el("pane")),
    );
    script.window(WindowHandle::of::<34>(), facts("Fruit", Pid::of::<8120>()));
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::Root,
        Some(WindowHandle::of::<30>()),
    );
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::RootOwner,
        Some(WindowHandle::of::<30>()),
    );
    script.program(Pid::of::<8120>(), notepad());
    script.desktop(Some(WindowHandle::of::<10>()));
    script.refresh(el("pane"), &[NATIVE_WINDOW], Ok::<_, CallError>(el("pane")));
    script.walk(
        el("pane"),
        TreeStep::FirstChild,
        &Condition::Control,
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(Some(el("save"))),
    );
    // The walk on from "save" follows the window's element, its refresh
    // and the walk to its first child.
    script.refuse_from(3);
    let outcome = reader.outcome(vec![options()], None);
    assert!(matches!(outcome, Outcome::Abandoned(_)), "{outcome:?}");
    assert_eq!(reader.worker.kept(), 0);
}

/// A walk whose descend matcher holds of no node walks the start's children
/// and none of theirs: the dialog text's walk, which goes only into
/// containers (`getDialogText` in NVDA's `NVDAObjects/behaviors.py`).
#[test]
fn a_walk_descends_only_below_the_nodes_its_matcher_holds_of() {
    let mut reader = Reader::new();
    let script = reader.script();
    identified(script, &["pane", "save"]);
    script.window(WindowHandle::of::<34>(), facts("Fruit", Pid::of::<8120>()));
    script.window_element(
        WindowHandle::of::<34>(),
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(el("pane")),
    );
    script.window(WindowHandle::of::<34>(), facts("Fruit", Pid::of::<8120>()));
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::Root,
        Some(WindowHandle::of::<30>()),
    );
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::RootOwner,
        Some(WindowHandle::of::<30>()),
    );
    script.program(Pid::of::<8120>(), notepad());
    script.desktop(Some(WindowHandle::of::<10>()));
    script.refresh(el("pane"), &[NATIVE_WINDOW], Ok::<_, CallError>(el("pane")));
    script.walk(
        el("pane"),
        TreeStep::FirstChild,
        &Condition::Control,
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(Some(el("save"))),
    );
    script.walk(
        el("save"),
        TreeStep::Next,
        &Condition::Control,
        &[NATIVE_WINDOW],
        Ok::<Option<ObjectId>, CallError>(None),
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
    script.window(WindowHandle::of::<34>(), facts("Fruit", Pid::of::<8120>()));
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::Root,
        Some(WindowHandle::of::<30>()),
    );
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::RootOwner,
        Some(WindowHandle::of::<30>()),
    );
    script.desktop(Some(WindowHandle::of::<10>()));
    let walk = Op::Descendants(BatchStep::boxed(Descendants {
        subject: Subject::<TextNodeRef>::window(WindowHandle::of::<34>()).into(),
        set: ReadSet::new(),
        walk: DescendantWalk {
            depth: 2,
            view: View::Control,
            matcher: None,
            prune: None,
            descend: Some(holds_of_none()),
            include_subject: true,
            limit: 8,
            nodes: 8,
            windows: Windows::Raw,
        },
    }));
    let outcomes = reader.ask(vec![walk]);
    let descendant = |number, parent: &str| {
        format!(
            "Descendant {{ node: {}, parent: {parent}, root: 0 }}",
            read_of(number, 34)
        )
    };
    let descended = format!(
        "[Done(Descendants(Descended {{ nodes: [{}, {}], complete: true, probes: [] }}))]",
        descendant(0, "None"),
        descendant(1, "Some(0)"),
    );
    assert_eq!(format!("{outcomes:?}"), descended);
    assert!(reader.worker.platform.world().done());
}

/// A walk down reads at most its cap of nodes, and says it was cut, the
/// text read up to the cap kept: the dialog text's bound, where NVDA reads
/// every child (`docs/parity/focus-announcement.md`, "Dialog text, which
/// NVDA reads on entering a dialog").
#[test]
fn a_walk_down_ends_at_its_node_cap_keeping_what_it_read() {
    let mut reader = Reader::new();
    let script = reader.script();
    identified(script, &["pane"]);
    script.window(WindowHandle::of::<34>(), facts("Fruit", Pid::of::<8120>()));
    script.window_element(
        WindowHandle::of::<34>(),
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(el("pane")),
    );
    script.window(WindowHandle::of::<34>(), facts("Fruit", Pid::of::<8120>()));
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::Root,
        Some(WindowHandle::of::<30>()),
    );
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::RootOwner,
        Some(WindowHandle::of::<30>()),
    );
    script.program(Pid::of::<8120>(), notepad());
    script.desktop(Some(WindowHandle::of::<10>()));
    script.refresh(el("pane"), &[NATIVE_WINDOW], Ok::<_, CallError>(el("pane")));
    script.walk(
        el("pane"),
        TreeStep::FirstChild,
        &Condition::Control,
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(Some(el("save"))),
    );
    script.walk(
        el("save"),
        TreeStep::Next,
        &Condition::Control,
        &[NATIVE_WINDOW],
        Ok::<Option<ObjectId>, CallError>(None),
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
    script.window(WindowHandle::of::<34>(), facts("Fruit", Pid::of::<8120>()));
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::Root,
        Some(WindowHandle::of::<30>()),
    );
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::RootOwner,
        Some(WindowHandle::of::<30>()),
    );
    script.desktop(Some(WindowHandle::of::<10>()));
    let walk = Op::Descendants(BatchStep::boxed(Descendants {
        subject: Subject::<TextNodeRef>::window(WindowHandle::of::<34>()).into(),
        set: ReadSet::new(),
        walk: DescendantWalk {
            depth: 2,
            view: View::Control,
            matcher: None,
            prune: None,
            descend: Some(holds_of_none()),
            include_subject: true,
            limit: 1,
            nodes: 1,
            windows: Windows::Raw,
        },
    }));
    let outcomes = reader.ask(vec![walk]);
    let descendant = |number, parent: &str| {
        format!(
            "Descendant {{ node: {}, parent: {parent}, root: 0 }}",
            read_of(number, 34)
        )
    };
    let descended = format!(
        "[Done(Descendants(Descended {{ nodes: [{}], complete: false, probes: [] }}))]",
        descendant(0, "None"),
    );
    assert_eq!(format!("{outcomes:?}"), descended);
    assert!(reader.worker.platform.world().done());
}

/// A walk down that meets a node it has visited ends there, keeping what it
/// read: a provider whose tree loops, here a pane that is its own child, is
/// read no further (`docs/design/security-model.md`, U2).
#[test]
fn a_walk_down_ends_at_a_node_it_has_visited() {
    let mut reader = Reader::new();
    let script = reader.script();
    script.window(WindowHandle::of::<34>(), facts("Fruit", Pid::of::<8120>()));
    script.window_element(
        WindowHandle::of::<34>(),
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(el("pane")),
    );
    script.window(WindowHandle::of::<34>(), facts("Fruit", Pid::of::<8120>()));
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::Root,
        Some(WindowHandle::of::<30>()),
    );
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::RootOwner,
        Some(WindowHandle::of::<30>()),
    );
    script.program(Pid::of::<8120>(), notepad());
    script.desktop(Some(WindowHandle::of::<10>()));
    script.refresh(el("pane"), &[NATIVE_WINDOW], Ok::<_, CallError>(el("pane")));
    script.walk(
        el("pane"),
        TreeStep::FirstChild,
        &Condition::Control,
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(Some(el("save"))),
    );
    script.walk(
        el("save"),
        TreeStep::Next,
        &Condition::Control,
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(Some(el("pane again"))),
    );
    script.walk(
        el("pane again"),
        TreeStep::Next,
        &Condition::Control,
        &[NATIVE_WINDOW],
        Ok::<Option<ObjectId>, CallError>(None),
    );
    script.caches("pane again", NATIVE_WINDOW, &Value::I4(34));
    let key = |id: &[i32]| Ok::<_, CallError>(verbatim_protocol::peer::fixtures::element_key(id));
    script.runtime_id(el("pane"), key(&[42, 34]));
    script.runtime_id(el("save"), key(&[42, 35]));
    script.runtime_id(el("pane again"), key(&[42, 34]));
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
    script.window(WindowHandle::of::<34>(), facts("Fruit", Pid::of::<8120>()));
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::Root,
        Some(WindowHandle::of::<30>()),
    );
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::RootOwner,
        Some(WindowHandle::of::<30>()),
    );
    script.desktop(Some(WindowHandle::of::<10>()));
    let walk = Op::Descendants(BatchStep::boxed(Descendants {
        subject: Subject::<TextNodeRef>::window(WindowHandle::of::<34>()).into(),
        set: ReadSet::new(),
        walk: DescendantWalk {
            depth: 2,
            view: View::Control,
            matcher: None,
            prune: None,
            descend: Some(holds_of_none()),
            include_subject: true,
            limit: 8,
            nodes: 8,
            windows: Windows::Raw,
        },
    }));
    let outcomes = reader.ask(vec![walk]);
    let descendant = |number, parent: &str| {
        format!(
            "Descendant {{ node: {}, parent: {parent}, root: 0 }}",
            read_of(number, 34)
        )
    };
    let descended = format!(
        "[Done(Descendants(Descended {{ nodes: [{}, {}], complete: false, probes: [] }}))]",
        descendant(0, "None"),
        descendant(1, "Some(0)"),
    );
    assert_eq!(format!("{outcomes:?}"), descended);
    assert!(reader.worker.platform.world().done());
}

/// Each of `names` has its own runtime id, which a walk down reads to stop
/// at a node it has visited.
fn identified(script: &mut Script, names: &[&'static str]) {
    for (n, name) in (1..).zip(names) {
        let key = verbatim_protocol::peer::fixtures::element_key(&[42, n]);
        script.runtime_id(el(name), Ok::<_, CallError>(key));
    }
}

fn read_text(subject: Subject<TextNodeRef>, at: Point) -> Op {
    use verbatim_model::{TextDetails, TextUnit};
    use verbatim_protocol::peer::batch::ReadText;
    Op::ReadText(BatchStep::boxed(ReadText {
        subject,
        at,
        movement: None,
        unit: TextUnit::Line,
        count: 1,
        details: TextDetails::NONE,
        whole: false,
        trim: false,
        char_offset: false,
    }))
}

/// NVDA's `objectWithFocus` in an MSAA window: the client object's
/// `accFocus` is followed to the object that names itself, which is read
/// (`NVDAObjects/IAccessible/__init__.py` 549 to 557), each compared by its
/// COM object, so two objects held by the same ids with no identity string
/// are two; and a chain that comes back to an object already taken stops
/// at the last new one.
#[test]
fn a_focus_chain_follows_acc_focus_to_its_end_and_stops_on_a_repeat() {
    let client = MsaaIds {
        window: WindowHandle::of::<52>(),
        object: -4,
        child: 0,
    };
    let subject = || Subject::<MsaaNodeRef>::event(client, Redirect::FocusChain).into();
    // Every object here is held by the client's ids, with no identity.
    let held = HeldIds {
        event: Some(client.event_ids()),
        held_child: 0,
    };
    let in_window = (WindowHandle::of::<52>(), "Edit", NOTEPAD);
    let chain = |reader: &mut Reader, back_to: &'static str| {
        let script = reader.script();
        script.object(
            MsaaIds {
                window: WindowHandle::of::<52>(),
                object: -4,
                child: 0,
            },
            Ok::<_, CallError>(el("client")),
        );
        let focus = |script: &mut Script, object: &'static str, focused: &'static str| {
            let named = Ok::<_, CallError>(Some(el(focused)));
            script.object_focus(el(object), named);
        };
        let compared = |script: &mut Script,
                        taken: &[&'static str],
                        focus: &'static str,
                        same: Option<&str>| {
            for was in taken {
                let is = same == Some(*was);
                script.same_object(el(was), el(focus), is);
                if is {
                    script.object_ids(el(was), held);
                    script.object_ids(el(focus), held);
                    return;
                }
            }
        };
        focus(script, "client", "pane");
        compared(script, &["client"], "pane", None);
        focus(script, "pane", back_to);
        let ended = if back_to == "client" {
            compared(script, &["client"], "client", Some("client"));
            "pane"
        } else {
            compared(script, &["client", "pane"], back_to, None);
            focus(script, back_to, back_to);
            compared(script, &["client", "pane", back_to], back_to, Some(back_to));
            back_to
        };
        script.object_window(el(ended), Ok::<_, CallError>(WindowHandle::of::<52>()));
        place(script, in_window, true);
        let name = Value::Text(ended.to_owned());
        script.field(el(ended), Field::Role, Ok::<_, CallError>(Value::I4(10)));
        script.field(el(ended), Field::Name, Ok::<_, CallError>(name));
        let read = reader.ask(vec![read(subject(), vec![PropertyId::Name])]);
        values(&read)
    };
    let mut reader = Reader::new();
    let named = |name: &str| {
        format!("PropertyReads([PropertyRead {{ id: Name, value: Ok(Some(Text({name:?}))) }}])")
    };
    assert_eq!(chain(&mut reader, "edit"), named("edit"));
    let mut reader = Reader::new();
    assert_eq!(chain(&mut reader, "client"), named("pane"));
}

/// The desktop window and a ghost, read as NVDA's plain `Window` with calls
/// to Windows alone: no element is fetched, its text is its name, its role
/// the window's, its window served by no program, and its walk ends at the
/// top (`docs/design/live-focus.md`, section 8.5).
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
        });
        script.plain(window, found);
        // The read takes the facts its reach read: one read of the window.
        place(script, (window, class, NOTEPAD), true);
        let set = vec![PropertyId::Name, PropertyId::Role, PropertyId::States];
        let steps = vec![
            read(Subject::<CoreRef<PlainWindow>>::plain(window).into(), set),
            Op::Ancestors(BatchStep::boxed(Ancestors {
                subject: Subject::earlier(Earlier::fixture(StepPlace(0), None)),
                set: ReadSet::new(),
                until: Vec::new(),
                depth: 8,
                include_subject: false,
                verdicts: Vec::new(),
            })),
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
        assert!(read.window.process.is_plain(), "{class}");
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
        assert_eq!((walked.ancestors.len(), walked.end), (0, WalkEnd::Top));
    }
}

/// A plain window's steps end as NVDA's plain `Window` ends them
/// (`docs/design/live-focus.md`, section 8.5): a handle gone before its
/// first read is not there; one gone after it reads as NVDA reads a dead
/// handle; it has no child, descendant or related object it reads, is one
/// of no node Core names, its walk ends at a parent that is not the
/// desktop, and a step that needs an object is refused.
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
        Op::Related(BatchStep::boxed(Related {
            subject: it(),
            relation: Relation::FirstChild,
            set: ReadSet::new(),
        })),
        Op::Descendants(BatchStep::boxed(Descendants {
            subject: it(),
            set: ReadSet::new(),
            walk: DescendantWalk {
                depth: 2,
                view: View::Control,
                matcher: None,
                prune: None,
                descend: None,
                include_subject: true,
                limit: 8,
                nodes: 8,
                windows: Windows::Raw,
            },
        })),
        Op::IsOneOf(BatchStep::boxed(IsOneOf {
            subject: it(),
            candidates: Candidates::AtAddress(NonEmpty::one(unknown)),
        })),
        Op::Ancestors(BatchStep::boxed(Ancestors {
            subject: it(),
            set: ReadSet::new(),
            until: Vec::new(),
            depth: 8,
            include_subject: false,
            verdicts: Vec::new(),
        })),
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
                format!("walk {} {:?}", walked.ancestors.len(), walked.end)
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
            "Done(Related([]))",
            "Done(Descendants(Descended { nodes: [], complete: true, probes: [] }))",
            "Done(IsOneOf(None))",
            "walk 0 PlainFrom(WindowHandle(60))",
            gone.as_str(),
            "Refused(Unsupported)",
            "Skipped",
        ]
    );
}

/// The relation `relation` of the list item at child `child` of window
/// 52's client, its object `item`, scripted by `steps` after the subject's
/// own read: the child id of each object it reached.
fn msaa_related(child: i32, relation: Relation, steps: impl FnOnce(&mut Script)) -> Vec<i32> {
    let list = MsaaIds {
        window: WindowHandle::of::<52>(),
        object: -4,
        child,
    };
    let mut reader = Reader::new();
    let script = reader.script();
    script.object(
        MsaaIds {
            window: WindowHandle::of::<52>(),
            object: -4,
            child,
        },
        Ok::<_, CallError>(el("item")),
    );
    script.object_window(el("item"), Ok::<_, CallError>(WindowHandle::of::<52>()));
    place(
        script,
        (WindowHandle::of::<52>(), "SysListView32", NOTEPAD),
        true,
    );
    steps(script);
    let related = Op::Related(BatchStep::boxed(Related {
        subject: Subject::<MsaaNodeRef>::event(list, Redirect::No).into(),
        relation,
        set: ReadSet::of(&[PropertyId::MsaaAddress]),
    }));
    let outcomes = reader.ask(vec![related]);
    assert!(
        reader.worker.platform.world().done(),
        "every scripted call made"
    );
    let [StepOutcome::Done(Done::Related(reached))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let held = |read: &NodeRead| match read.values.0.as_slice() {
        [
            verbatim_protocol::peer::PropertyRead {
                value: Ok(Some(verbatim_model::property::PropertyValue::MsaaAddress(ids))),
                ..
            },
        ] => ids.held_child,
        values => panic!("{values:?}"),
    };
    reached.iter().map(held).collect()
}

/// NVDA's MSAA relations (`nvda/source/NVDAObjects/IAccessible/__init__.py`
/// 1263 to 1369): one `accNavigate` from the object's child id, a child id
/// it answers kept only past the object's own for the next sibling, and
/// none for a simple child's first child; at child 0 a first child that
/// `accNavigate` does not give is `AccessibleChildren`'s.
#[test]
fn an_msaa_relation_is_one_navigation_from_the_objects_child_id() {
    let next = msaa_related(2, Relation::NextSibling, |script| {
        script.object_ids(
            el("item"),
            HeldIds {
                event: None,
                held_child: 2,
            },
        );
        script.object_step(
            el("item"),
            Step::Navigate(NavDir::Next),
            Ok::<_, CallError>(Stepped::<ObjectId>::Child(3)),
        );
        script.object_child(el("item"), 3, el("third"));
        place(
            script,
            (WindowHandle::of::<52>(), "SysListView32", NOTEPAD),
            false,
        );
        script.object_ids(
            el("third"),
            HeldIds {
                event: None,
                held_child: 3,
            },
        );
    });
    assert_eq!(next, [3]);
    let backwards = msaa_related(2, Relation::NextSibling, |script| {
        script.object_ids(
            el("item"),
            HeldIds {
                event: None,
                held_child: 2,
            },
        );
        script.object_step(
            el("item"),
            Step::Navigate(NavDir::Next),
            Ok::<_, CallError>(Stepped::<ObjectId>::Child(1)),
        );
    });
    assert_eq!(backwards, Vec::<i32>::new());
    let simple = msaa_related(2, Relation::FirstChild, |script| {
        script.object_ids(
            el("item"),
            HeldIds {
                event: None,
                held_child: 2,
            },
        );
        script.object_step(
            el("item"),
            Step::Navigate(NavDir::FirstChild),
            Ok::<_, CallError>(Stepped::<ObjectId>::Child(1)),
        );
    });
    assert_eq!(simple, Vec::<i32>::new());
    let by_children = msaa_related(0, Relation::FirstChild, |script| {
        script.object_ids(
            el("item"),
            HeldIds {
                event: None,
                held_child: 0,
            },
        );
        script.object_step(
            el("item"),
            Step::Navigate(NavDir::FirstChild),
            Ok::<_, CallError>(Stepped::<ObjectId>::Nothing),
        );
        script.object_step(
            el("item"),
            Step::FirstOfChildren,
            Ok::<_, CallError>(Stepped::<ObjectId>::Child(1)),
        );
        script.object_child(el("item"), 1, el("first"));
        place(
            script,
            (WindowHandle::of::<52>(), "SysListView32", NOTEPAD),
            false,
        );
        script.object_ids(
            el("first"),
            HeldIds {
                event: None,
                held_child: 1,
            },
        );
    });
    assert_eq!(by_children, [1]);
}

/// NVDA's MSAA relations that reach an object rather than a child id
/// (`nvda/source/NVDAObjects/IAccessible/__init__.py` 1263 to 1369): a
/// previous sibling in the object's own window is read there; a child in a
/// window not below the object's, where the object is not the desktop's,
/// is none (1329 to 1333); a previous sibling's child id not before the
/// object's own is none; and at child 0 a last child neither
/// `accNavigate` nor `AccessibleChildren` gives is none.
#[test]
fn an_msaa_relation_to_an_object_is_read_in_its_window() {
    let at = |child| HeldIds {
        event: None,
        held_child: child,
    };
    let previous = msaa_related(2, Relation::PreviousSibling, |script| {
        script.object_ids(el("item"), at(2));
        script.object_step(
            el("item"),
            Step::Navigate(NavDir::Previous),
            Ok::<_, CallError>(Stepped::Object(el("before"))),
        );
        script.object_window(el("before"), Ok::<_, CallError>(WindowHandle::of::<52>()));
        place(
            script,
            (WindowHandle::of::<52>(), "SysListView32", NOTEPAD),
            false,
        );
        script.object_ids(el("before"), at(0));
    });
    assert_eq!(previous, [0]);
    let elsewhere = msaa_related(0, Relation::FirstChild, |script| {
        script.object_ids(el("item"), at(0));
        script.object_step(
            el("item"),
            Step::Navigate(NavDir::FirstChild),
            Ok::<_, CallError>(Stepped::Object(el("popup"))),
        );
        script.object_window(el("popup"), Ok::<_, CallError>(WindowHandle::of::<60>()));
        script.ancestor(WindowHandle::of::<60>(), Ancestor::Parent, None);
    });
    assert_eq!(elsewhere, Vec::<i32>::new());
    let after = msaa_related(2, Relation::PreviousSibling, |script| {
        script.object_ids(el("item"), at(2));
        script.object_step(
            el("item"),
            Step::Navigate(NavDir::Previous),
            Ok::<_, CallError>(Stepped::<ObjectId>::Child(3)),
        );
    });
    assert_eq!(after, Vec::<i32>::new());
    let no_last = msaa_related(0, Relation::LastChild, |script| {
        script.object_ids(el("item"), at(0));
        script.object_step(
            el("item"),
            Step::Navigate(NavDir::LastChild),
            Ok::<_, CallError>(Stepped::<ObjectId>::Nothing),
        );
        script.object_step(
            el("item"),
            Step::LastOfChildren,
            Ok::<_, CallError>(Stepped::<ObjectId>::Nothing),
        );
    });
    assert_eq!(no_last, Vec::<i32>::new());
}

/// A walk down the form's client object's children, one deep, its child
/// windows read as `windows` says, with Core's verdict that every window
/// it may cross is read through MSAA.
fn walk_down_form(windows: Windows) -> Op {
    Op::Descendants(BatchStep::boxed(Descendants {
        subject: Subject::<MsaaNodeRef>::event(
            MsaaIds {
                window: FORM.0,
                object: -4,
                child: 0,
            },
            Redirect::No,
        )
        .into(),
        set: ReadSet::new(),
        walk: DescendantWalk {
            depth: 1,
            view: View::Control,
            matcher: None,
            prune: None,
            descend: None,
            include_subject: false,
            limit: 8,
            nodes: 8,
            windows,
        },
    }))
}

/// The one walk down a batch answered.
fn descended(outcomes: &[StepOutcome]) -> &Descended {
    let [StepOutcome::Done(Done::Descendants(walked))] = outcomes else {
        panic!("{outcomes:?}");
    };
    walked
}

/// The windows of the nodes a walk down answered, in order.
fn windows_of(walked: &Descended) -> Vec<WindowHandle> {
    let windows = walked.nodes.iter().map(|each| each.node.window.handle);
    windows.collect()
}

/// Scripts the start of a walk down the form's client object, up to its
/// children, `children`.
fn starts_at_form(script: &mut Script, children: &[&'static str]) {
    script.object(
        MsaaIds {
            window: WindowHandle::of::<50>(),
            object: -4,
            child: 0,
        },
        Ok::<_, CallError>(el("form")),
    );
    script.object_window(el("form"), Ok::<_, CallError>(FORM.0));
    script.window(WindowHandle::of::<50>(), facts(FORM.1, NOTEPAD));
    script.ancestor(WindowHandle::of::<50>(), Ancestor::Root, Some(FORM.0));
    script.ancestor(WindowHandle::of::<50>(), Ancestor::RootOwner, Some(FORM.0));
    script.program(Pid::of::<8120>(), notepad());
    script.desktop(Some(DESKTOP));
    let children: Vec<ObjectId> = children.iter().map(|&child| el(child)).collect();
    script.object_children(el("form"), Ok::<_, CallError>(children));
}

/// A walk down across windows takes a child window's own object as NVDA's
/// children take it, by its address alone: as what a step into that window
/// reaches, its client object; it keeps a child of the subject's own
/// window as it is; and it leaves out a child window gone as it is
/// crossed and one that does not descend from the subject's window
/// (`nvda/source/NVDAObjects/IAccessible/__init__.py` 1398 to 1417).
#[test]
fn a_walk_down_crosses_into_a_child_window_by_its_address() {
    let mut reader = Reader::new();
    let script = reader.script();
    starts_at_form(
        script,
        &["box_window", "label", "gone_window", "stray_window"],
    );
    // The edit box's window object: its client object instead.
    script.object_address(el("box_window"), msaa_ids(51, 0, 0));
    script.desktop(Some(DESKTOP));
    script.hung(WindowHandle::of::<51>(), false);
    script.window(WindowHandle::of::<51>(), facts(BOX.1, NOTEPAD));
    script.ancestor(WindowHandle::of::<51>(), Ancestor::Root, Some(FORM.0));
    script.window(WindowHandle::of::<50>(), facts(FORM.1, NOTEPAD));
    script.object(
        MsaaIds {
            window: WindowHandle::of::<51>(),
            object: -4,
            child: 0,
        },
        Ok::<_, CallError>(el("box")),
    );
    place_in(script, BOX, 50);
    script.ancestor(WindowHandle::of::<51>(), Ancestor::Parent, Some(FORM.0));
    // A child of the form's own window, kept as it is.
    script.object_address(el("label"), msaa_ids(50, -4, 1));
    script.object_window(el("label"), Ok::<_, CallError>(FORM.0));
    place_in(script, FORM, 50);
    // A child window gone as its client object is fetched.
    script.object_address(el("gone_window"), msaa_ids(52, 0, 0));
    script.desktop(Some(DESKTOP));
    script.hung(WindowHandle::of::<52>(), false);
    script.window(WindowHandle::of::<52>(), facts("Button", NOTEPAD));
    script.ancestor(WindowHandle::of::<52>(), Ancestor::Root, Some(FORM.0));
    script.window(WindowHandle::of::<50>(), facts(FORM.1, NOTEPAD));
    script.object(
        MsaaIds {
            window: WindowHandle::of::<52>(),
            object: -4,
            child: 0,
        },
        Err::<ObjectId, _>(CallError::Gone(GoneBy::Check)),
    );
    // A window object whose window is not below the form's.
    script.object_address(el("stray_window"), msaa_ids(60, 0, 0));
    script.desktop(Some(DESKTOP));
    script.hung(WindowHandle::of::<60>(), false);
    script.window(WindowHandle::of::<60>(), facts("Button", NOTEPAD));
    script.ancestor(
        WindowHandle::of::<60>(),
        Ancestor::Root,
        Some(WindowHandle::of::<60>()),
    );
    script.window(WindowHandle::of::<60>(), facts("Button", NOTEPAD));
    script.object(
        MsaaIds {
            window: WindowHandle::of::<60>(),
            object: -4,
            child: 0,
        },
        Ok::<_, CallError>(el("stray")),
    );
    place_in(script, (WindowHandle::of::<60>(), "Button", NOTEPAD), 60);
    script.ancestor(WindowHandle::of::<60>(), Ancestor::Parent, Some(DESKTOP));
    script.ancestor(DESKTOP, Ancestor::Parent, None::<WindowHandle>);
    let outcomes = reader.ask(vec![walk_down_form(Windows::Cross {
        verdicts: [51, 52, 60].map(msaa_verdict).to_vec(),
    })]);
    let walked = descended(&outcomes);
    // The box's client object, fetched in its window, then the label.
    assert_eq!(windows_of(walked), [BOX.0, FORM.0]);
    assert_eq!(walked.probes, []);
    assert!(reader.worker.platform.world().done());
}

/// A child that is a window's own object but names window 0 is taken as it
/// is, as NVDA takes it (`NVDAObjects/IAccessible/__init__.py` 1404 to
/// 1407), no window being crossed into; and a walk up from a window's own
/// object that names window 0 goes by its parent window (752 to 754).
#[test]
fn a_walk_meets_a_window_object_that_names_window_0() {
    let at_window_0 = EventIds {
        window: None,
        object: 0,
        child: 0,
    };
    let mut reader = Reader::new();
    let script = reader.script();
    starts_at_form(script, &["box_window"]);
    script.object_address(el("box_window"), Some(at_window_0));
    script.object_window(el("box_window"), Ok::<_, CallError>(BOX.0));
    place_in(script, BOX, 50);
    script.ancestor(WindowHandle::of::<51>(), Ancestor::Parent, Some(FORM.0));
    let outcomes = reader.ask(vec![walk_down_form(Windows::Cross {
        verdicts: Vec::new(),
    })]);
    let walked = descended(&outcomes);
    assert_eq!(windows_of(walked), [BOX.0]);
    assert!(reader.worker.platform.world().done());
    let mut reader = Reader::new();
    let script = reader.script();
    walks_to_form_from(script, Some(at_window_0));
    walks_on_from_form(script, true);
    let outcomes = reader.ask(vec![walk_from_box(Vec::new(), Vec::new())]);
    assert_eq!(self::walked(&outcomes).ancestors.len(), 3);
    assert_eq!(self::walked(&outcomes).end, WalkEnd::Top);
}

/// Core's verdict that `window` is read through MSAA.
fn msaa_verdict(window: u64) -> Verdict {
    Verdict {
        window: WindowHandle::try_from(window).expect("a window"),
        backend: Backend::Msaa,
    }
}

/// A raw walk down, the tree dump's, keeps a child window's own object as
/// the tree gives it, reads no child's address, and makes no probe.
#[test]
fn a_raw_walk_down_keeps_a_child_windows_own_object() {
    let mut reader = Reader::new();
    let script = reader.script();
    starts_at_form(script, &["box_window"]);
    script.object_window(el("box_window"), Ok::<_, CallError>(BOX.0));
    place_in(script, BOX, 50);
    let outcomes = reader.ask(vec![walk_down_form(Windows::Raw)]);
    let walked = descended(&outcomes);
    assert_eq!(windows_of(walked), [BOX.0]);
    assert_eq!(walked.probes, []);
    assert!(reader.worker.platform.world().done());
}

/// A walk down across windows probes a child window no class or verdict
/// decides, and answers the probe for Core to write, as a walk up does.
#[test]
fn a_walk_down_answers_the_probe_it_made_crossing() {
    // A Windows Forms panel, whose class decides no API.
    const PANEL: (WindowHandle, &str, Pid) = (BOX.0, FORM.1, NOTEPAD);
    let mut reader = Reader::new();
    let script = reader.script();
    starts_at_form(script, &["box_window"]);
    script.object_address(el("box_window"), msaa_ids(51, 0, 0));
    script.desktop(Some(DESKTOP));
    script.hung(WindowHandle::of::<51>(), false);
    script.window(WindowHandle::of::<51>(), facts(PANEL.1, NOTEPAD));
    script.ancestor(WindowHandle::of::<51>(), Ancestor::Root, Some(FORM.0));
    script.window(WindowHandle::of::<50>(), facts(FORM.1, NOTEPAD));
    script.now(Time(0));
    let none = verbatim_model::objects::ProviderAnswer::NoProvider;
    script.provider(WindowHandle::of::<51>(), Ok::<_, CallError>(none));
    script.window(WindowHandle::of::<51>(), facts(PANEL.1, NOTEPAD));
    script.object(
        MsaaIds {
            window: WindowHandle::of::<51>(),
            object: -4,
            child: 0,
        },
        Ok::<_, CallError>(el("box")),
    );
    place_in(script, PANEL, 50);
    script.ancestor(WindowHandle::of::<51>(), Ancestor::Parent, Some(FORM.0));
    let outcomes = reader.ask(vec![walk_down_form(Windows::Cross {
        verdicts: Vec::new(),
    })]);
    let walked = descended(&outcomes);
    assert_eq!(windows_of(walked), [PANEL.0]);
    let probe = "[Probe { window: WindowHandle(51), thread: ThreadId(8124), answer: NoProvider, began_us: 0 }]";
    assert_eq!(format!("{:?}", walked.probes), probe);
    assert!(reader.worker.platform.world().done());
}

/// A walk down across windows reads a child element that is another
/// window's root in that window's API, here UI Automation's, as NVDA's
/// `correctAPIForRelation` does
/// (`nvda/source/NVDAObjects/UIA/__init__.py` 2130 to 2134), and leaves out
/// one whose window does not descend from its parent's; its own window is
/// read from the walk's cache, with no call.
#[test]
fn a_walk_down_reads_a_child_element_in_its_own_windows_api() {
    let mut reader = Reader::new();
    let script = reader.script();
    identified(script, &["pane", "inner"]);
    script.window(WindowHandle::of::<34>(), facts("Fruit", Pid::of::<8120>()));
    script.window_element(
        WindowHandle::of::<34>(),
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(el("pane")),
    );
    script.window(WindowHandle::of::<34>(), facts("Fruit", Pid::of::<8120>()));
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::Root,
        Some(WindowHandle::of::<30>()),
    );
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::RootOwner,
        Some(WindowHandle::of::<30>()),
    );
    script.program(Pid::of::<8120>(), notepad());
    script.desktop(Some(DESKTOP));
    script.refresh(el("pane"), &[NATIVE_WINDOW], Ok::<_, CallError>(el("pane")));
    script.walk(
        el("pane"),
        TreeStep::FirstChild,
        &Condition::Control,
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(Some(el("inner"))),
    );
    script.walk(
        el("inner"),
        TreeStep::Next,
        &Condition::Control,
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(Some(el("popup"))),
    );
    script.walk(
        el("popup"),
        TreeStep::Next,
        &Condition::Control,
        &[NATIVE_WINDOW],
        Ok::<Option<ObjectId>, CallError>(None),
    );
    // Each child is read in its own window's API, as the verdicts say.
    let crosses = |script: &mut Script, element: &'static str, window: u64| {
        script.caches(
            element,
            NATIVE_WINDOW,
            &Value::I4(i32::try_from(window).unwrap()),
        );
        script.desktop(Some(DESKTOP));
        script.hung(WindowHandle::try_from(window).expect("a window"), false);
        script.window(
            WindowHandle::try_from(window).expect("a window"),
            facts("Fruit", Pid::of::<8120>()),
        );
        script.ancestor(
            WindowHandle::try_from(window).expect("a window"),
            Ancestor::Root,
            Some(WindowHandle::of::<30>()),
        );
        script.window(WindowHandle::of::<30>(), facts("Fruit", Pid::of::<8120>()));
        script.window(
            WindowHandle::try_from(window).expect("a window"),
            facts("Fruit", Pid::of::<8120>()),
        );
        script.ancestor(
            WindowHandle::try_from(window).expect("a window"),
            Ancestor::Root,
            Some(WindowHandle::of::<30>()),
        );
        script.ancestor(
            WindowHandle::try_from(window).expect("a window"),
            Ancestor::RootOwner,
            Some(WindowHandle::of::<30>()),
        );
        script.desktop(Some(DESKTOP));
    };
    // A pane in a child window of the subject's.
    crosses(script, "inner", 40);
    script.ancestor(
        WindowHandle::of::<40>(),
        Ancestor::Parent,
        Some(WindowHandle::of::<34>()),
    );
    // A popup in a window of its own, outside the subject's.
    crosses(script, "popup", 41);
    script.ancestor(WindowHandle::of::<41>(), Ancestor::Parent, Some(DESKTOP));
    script.ancestor(DESKTOP, Ancestor::Parent, None::<WindowHandle>);
    let uia = |window| Verdict {
        window: WindowHandle::try_from(window).expect("a window"),
        backend: Backend::Uia,
    };
    let walk = Op::Descendants(BatchStep::boxed(Descendants {
        subject: Subject::<TextNodeRef>::window(WindowHandle::of::<34>()).into(),
        set: ReadSet::new(),
        walk: DescendantWalk {
            depth: 1,
            view: View::Control,
            matcher: None,
            prune: None,
            descend: None,
            include_subject: false,
            limit: 8,
            nodes: 8,
            windows: Windows::Cross {
                verdicts: vec![uia(40), uia(41)],
            },
        },
    }));
    let outcomes = reader.ask(vec![walk]);
    let walked = descended(&outcomes);
    assert_eq!(windows_of(walked), [WindowHandle::of::<40>()]);
    assert_eq!(walked.probes, []);
    assert!(reader.worker.platform.world().done());
}
