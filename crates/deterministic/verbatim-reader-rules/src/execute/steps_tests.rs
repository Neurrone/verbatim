//! What the step executor's steps answer, over a platform whose every call
//! the test scripts with its answer ([`crate::scripted`]), as
//! `calls_tests` does, with a file for each sort of step.

mod ancestors;
mod conditions;
mod edits;
mod focus_text;
mod group_boxes;
mod identity;
mod listener;
mod paths;
mod reads;
mod subtree;
mod subtree_windows;
mod texts;
mod unread_parents;
mod windows;

use super::calls_tests::{DESKTOP, IN_EDIT, NOTEPAD, Reader, facts, node, place, read};
use crate::platform::Ancestor;
use crate::platform::{CallError, Value};
use crate::scripted::{Script, el};
use crate::values::uia::NATIVE_WINDOW;
use verbatim_model::objects::{HeldIds, MsaaIds};
use verbatim_model::property::PropertyId;
use verbatim_model::{Backend, Pid, WindowHandle};
use verbatim_protocol::peer::batch::{
    BatchStep, Caret, Earlier, Op, Point, ReadSet, StepOutcome, StepPlace, Subject, Verdict,
};
use verbatim_protocol::peer::fixtures::focus_subject;
use verbatim_protocol::peer::walk::{
    Ancestors, NodeReads, PathFrom, RawPath, Relation, StepMove, UpBy, WalkStop,
};
use verbatim_protocol::peer::walk_answers::ReaderNodeAnswer;
use verbatim_protocol::peer::{NodeRef, NodeWindow};
use verbatim_protocol::peer::{ReaderNodeRef, TextNodeRef};
use verbatim_windows_calls::api::uia::UiaPropertyId;

/// A matcher that holds of no node a test walks: none is in window 1.
fn holds_of_none() -> verbatim_protocol::peer::Matcher {
    verbatim_protocol::peer::Matcher::is::<verbatim_model::property::props::NativeWindow>(
        WindowHandle::of::<1>(),
    )
}

/// The element `node` names, which a test read through UI Automation.
pub(super) fn element(node: &ReaderNodeRef) -> Subject<TextNodeRef> {
    match node {
        ReaderNodeRef::Uia(element) => Subject::from(element),
        ReaderNodeRef::Msaa(_) | ReaderNodeRef::Window(_) => panic!("{node:?} is not an element"),
    }
}

/// The focus read with nothing asked of it.
pub(super) fn focus() -> Op {
    read(focus_subject(), Vec::new())
}

/// Scripts the read of the focus, Notepad's document, fetched with `cache`,
/// or with its own window alone when that is empty, and `first` of its answer
/// to name Notepad.
pub(super) fn focuses_document(script: &mut Script, first: bool, cache: &[UiaPropertyId]) {
    let cache = if cache.is_empty() { OWN } else { cache };
    script.focused(cache, Ok::<_, CallError>(el("document")));
    script.caches("document", NATIVE_WINDOW, &Value::I4(31));
    place(script, IN_EDIT, first);
}

/// A reader of Notepad's document, whose text is `text`, with the focus read.
pub(super) fn reads(text: &str) -> (Reader, ReaderNodeRef) {
    let mut reader = Reader::new();
    focuses_document(reader.script(), true, &[]);
    let asked = reader.ask(vec![focus()]);
    let [StepOutcome::Done(focused)] = asked.as_slice() else {
        panic!("{asked:?}");
    };
    let node = node(focused);
    reader.script().document_of(el("document"), text);
    (reader, node)
}

/// The place, as text, of a node of Notepad's in `window`.
fn notepad_window(window: u64) -> String {
    format!(
        "NodeWindow {{ handle: WindowHandle({window}), top_level: WindowHandle(30), \
         root_owner: WindowHandle(30), process: Process(Run(ProcessRun {{ pid: Pid(8120), \
         created: 1 }})), program: Owner(Program {{ key: Run(ProcessRun {{ pid: Pid(8120), \
         created: 1 }}), name: Read(ProgramName(NonEmptyString(\"notepad\"))) }}), thread: ThreadId(8124) }}"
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
        "ReaderNodeAnswer {{ node: Uia({}), values: PropertyReads([]) }}",
        kept(number, window)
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

/// Where a node read is.
fn at(read: &ReaderNodeAnswer<NodeRef>) -> NodeWindow {
    read.node.window().expect("a node's window")
}

/// `set` read of every node a walk reaches.
fn always(set: &[PropertyId]) -> NodeReads<NodeRef> {
    NodeReads::always(ReadSet::of(set))
}

/// The node one relation from `start`, `set` read of it.
fn moved(start: Subject<NodeRef>, step: StepMove, set: &[PropertyId]) -> Op {
    along(start, Relation::Move(step), set)
}

/// The node `relation` from `start`, `set` read of it.
fn along(start: Subject<NodeRef>, relation: Relation, set: &[PropertyId]) -> Op {
    Op::PathFrom(BatchStep::boxed(PathFrom::Raw {
        start,
        path: RawPath::of([relation]),
        reads: always(set),
    }))
}

/// A walk up from `start` until `stop`, `set` read of each node.
fn up_from(start: Subject<NodeRef>, stop: WalkStop, set: &[PropertyId]) -> Op {
    Op::Ancestors(BatchStep::boxed(Ancestors::Raw {
        start,
        up: UpBy::Parent,
        include_start: false,
        stop,
        reads: always(set),
    }))
}

/// The start a walk takes from the read in the batch's first step.
fn read_first() -> Subject<NodeRef> {
    Subject::earlier(Earlier::fixture(StepPlace(0), None))
}

/// The text of a string as a platform answers it.
fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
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

/// A caret read of `subject`.
fn caret(subject: Subject<TextNodeRef>) -> Op {
    Op::Caret(BatchStep::boxed(Caret {
        subject,
        char_offset: true,
    }))
}

/// Each of `names` has its own runtime id, which a walk down reads to stop
/// at a node it has visited.
fn identified(script: &mut Script, names: &[&'static str]) {
    for (n, name) in (1..).zip(names) {
        let key = verbatim_protocol::peer::fixtures::element_key(&[42, n]);
        script.runtime_id(el(name), Ok::<_, CallError>(key));
    }
}

pub(super) fn read_text(subject: Subject<TextNodeRef>, at: Point) -> Op {
    use verbatim_model::TextUnit;
    use verbatim_protocol::peer::batch::ReadText;
    Op::ReadText(BatchStep::boxed(ReadText {
        subject,
        at,
        movement: None,
        unit: TextUnit::Line,
        count: 1,
        whole: false,
        trim: false,
        char_offset: false,
    }))
}

/// Core's verdict that `window` is read through MSAA.
fn msaa_verdict(window: u64) -> Verdict {
    Verdict {
        window: WindowHandle::try_from(window).expect("a window"),
        backend: Backend::Msaa,
    }
}

/// The cache of an element's own window alone.
pub(super) const OWN: &[UiaPropertyId] = &[NATIVE_WINDOW];
