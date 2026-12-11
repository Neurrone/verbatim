//! The calls the step executor makes, over a platform whose every call the
//! test scripts with its answer ([`crate::scripted`]): a call not scripted
//! fails the test, as does one scripted and never made. Each test asserts
//! its steps' outcomes whole.

use verbatim_model::event_kind::{EVENT_KINDS, Source as KindSource};
use verbatim_model::peer::batch::{
    Ancestors, Batch, BatchStep, Candidates, Done, IsOneOf, Known, Op, Read, Redirect, Related,
    Relation, Sealed, StepOutcome, StepPlace, Subject, WindowOf,
};
use verbatim_model::peer::fixtures::request;
use verbatim_model::peer::window::ServingProcess;
use verbatim_model::peer::{
    AppFailure, AppName, FromOutpost, IdRef, Node as NodeKind, ProcessKey, ProcessRun, Program,
    ThreadId, Time,
};
use verbatim_model::peer::{HeldIds, MsaaIds, ProviderAnswer};
use verbatim_model::property::{MsaaRead, PROPERTIES, PropertyId};
use verbatim_model::{Backend, Pid, WindowHandle};

use crate::arena::Names;
use crate::crew::WorkerId;
use crate::event::{uia_cache, uia_heard};
use crate::platform::{CallError, Field, Value, WindowFacts};
use crate::run::Run;
use crate::scripted::{MayBlock, Named, Scripted, logged};
use crate::values::cache_for;
use crate::worker::{Job, Outcome, Worker};

/// A `SysTreeView32` window of Notepad's, read through MSAA.
pub(super) const TREE: WindowHandle = WindowHandle(33);
/// Notepad's document window.
pub(super) const EDIT: WindowHandle = WindowHandle(31);
/// Notepad's top-level window.
pub(super) const NOTEPAD_TOP: WindowHandle = WindowHandle(30);
pub(super) const DESKTOP: WindowHandle = WindowHandle(10);
pub(super) const NOTEPAD: Pid = Pid(8120);
/// The process Windows gave the tree's handle to once the tree had gone.
pub(super) const REUSER: Pid = Pid(8121);

#[expect(clippy::unnecessary_wraps, reason = "the platform's answer")]
pub(super) fn facts(class: &str, process: Pid) -> Option<WindowFacts> {
    Some(WindowFacts {
        class: class.to_owned(),
        process: ServingProcess::Process(process),
        program: process,
        thread: ThreadId::new(8124).expect("a thread"),
        visible: true,
        topmost: false,
        style: crate::platform::Style(0),
    })
}

#[expect(clippy::unnecessary_wraps, reason = "the platform's answer")]
pub(super) fn notepad() -> Option<Program> {
    Some(Program {
        key: ProcessKey::Run(ProcessRun {
            pid: NOTEPAD,
            created: 1,
        }),
        name: AppName::of("notepad"),
    })
}

/// Scripts the calls that place a node in `window`, of `class`, served by
/// `process`: its facts, its top-level and root owner windows, its
/// process's program the first time an answer names it, and the desktop.
pub(super) fn place(
    script: &mut Scripted,
    (window, class, process): (WindowHandle, &str, Pid),
    first: bool,
) {
    let w = window.0;
    script.then(format!("window({w})"), facts(class, process));
    script.then(format!("ancestor({w}, Root)"), Some(NOTEPAD_TOP));
    script.then(format!("ancestor({w}, RootOwner)"), Some(NOTEPAD_TOP));
    if first {
        let program = if process == NOTEPAD { notepad() } else { None };
        script.then(format!("program({})", process.0), program);
    }
    script.then("desktop()", Some(DESKTOP));
}

pub(super) const IN_TREE: (WindowHandle, &str, Pid) = (TREE, "SysTreeView32", NOTEPAD);
pub(super) const IN_EDIT: (WindowHandle, &str, Pid) = (EDIT, "RichEditD2DPT", NOTEPAD);

/// The tree's client object, at its window's event ids.
pub(super) const CLIENT: HeldIds = HeldIds {
    event: Some(MsaaIds {
        window: TREE,
        object: -4,
        child: 0,
    }),
    held_child: 0,
};

pub(super) struct Reader {
    pub(super) worker: Worker<Scripted>,
    asked: u64,
}

impl Reader {
    pub(super) fn new() -> Self {
        Self {
            worker: Worker::new(WorkerId::mint(1), Scripted::new(), MayBlock),
            asked: 0,
        }
    }

    pub(super) fn script(&mut self) -> &mut Scripted {
        &mut self.worker.platform
    }

    /// Runs `steps` as one batch: every call scripted for it is made.
    #[track_caller]
    pub(super) fn ask(&mut self, steps: Vec<Op>) -> Vec<StepOutcome> {
        self.ask_due(steps, None)
    }

    /// Runs `steps` as one batch due by `deadline`: every call scripted for
    /// it is made.
    #[track_caller]
    pub(super) fn ask_due(&mut self, steps: Vec<Op>, deadline: Option<Time>) -> Vec<StepOutcome> {
        let Outcome::Ran(run) = self.outcome(steps, deadline) else {
            panic!("the steps ran");
        };
        run.finish()
    }

    /// Runs `steps` as one batch due by `deadline`, and gives the worker's
    /// outcome: every call scripted for it is made.
    #[track_caller]
    pub(super) fn outcome(
        &mut self,
        steps: Vec<Op>,
        deadline: Option<Time>,
    ) -> Outcome<Named, FromOutpost> {
        self.asked += 1;
        let batch = Batch::new(steps).expect("a well-formed batch");
        let run = Run::new(request(self.asked), deadline, batch);
        let job = Job::<_, FromOutpost>::Steps(run);
        let outcome = self.worker.run(job, Names::new());
        assert!(self.worker.platform.done(), "{:?}", self.worker.platform);
        outcome
    }

    /// Keeps the tree's window, read with no property, and gives its name.
    pub(super) fn keep_tree(&mut self) -> IdRef<NodeKind> {
        self.script()
            .then("window(33)", facts("SysTreeView32", NOTEPAD));
        place(self.script(), IN_TREE, true);
        let outcomes = self.ask(vec![read(tree(), Vec::new())]);
        let [StepOutcome::Done(done)] = outcomes.as_slice() else {
            panic!("{outcomes:?}");
        };
        node(done)
    }

    /// Scripts the fetch of "Fruit", child 5 of the tree's client, and its
    /// placing, `first` of its answer to name Notepad.
    pub(super) fn fetches_fruit(&mut self, first: bool) {
        let script = self.script();
        script.then("object(33, -4, 5)", Ok::<_, CallError>(Named("fruit")));
        script.then("object_window(fruit)", Ok::<_, CallError>(TREE));
        place(script, IN_TREE, first);
    }
}

pub(super) fn node(done: &Done) -> IdRef<NodeKind> {
    let Done::Read(read) = done else {
        panic!("{done:?}");
    };
    read.node.clone()
}

/// The tree's window read through MSAA.
pub(super) const fn tree() -> Subject {
    Subject::Window {
        which: WindowOf::Handle(TREE),
        backend: Backend::Msaa,
        visible: false,
    }
}

pub(super) const fn fruit() -> Subject {
    Subject::Msaa {
        ids: MsaaIds {
            window: TREE,
            object: -4,
            child: 5,
        },
        redirect: Redirect::No,
    }
}

pub(super) fn read(subject: Subject, set: Vec<PropertyId>) -> Op {
    Op::Read(BatchStep::boxed(Read { subject, set }))
}

pub(super) fn is_one_of(subject: Subject, known: IdRef<NodeKind>) -> Op {
    Op::IsOneOf(BatchStep::boxed(IsOneOf {
        subject,
        candidates: Candidates::Equal(known, Vec::new()),
    }))
}

/// A kept window is placed again, with no call into its application, as a
/// step judges it: its process was read already in the answer.
pub(super) fn replaces_tree(script: &mut Scripted, process: Pid) {
    script.then("window(33)", facts("SysTreeView32", process));
    script.then("ancestor(33, Root)", Some(NOTEPAD_TOP));
    script.then("ancestor(33, RootOwner)", Some(NOTEPAD_TOP));
    script.then("desktop()", Some(DESKTOP));
}

/// A window kept with an empty read makes no call into its application:
/// its client object is fetched only by a step that compares it, and an
/// answer reads its process's program once however many of its windows it
/// places (`docs/design/protocol.md`, change 19).
#[test]
fn a_kept_window_is_fetched_only_by_a_step_that_needs_its_object() {
    let mut reader = Reader::new();
    let tree = reader.keep_tree();
    reader.fetches_fruit(true);
    replaces_tree(reader.script(), NOTEPAD);
    let script = reader.script();
    script.then("object(33, -4, 0)", Ok::<_, CallError>(Named("folders")));
    let fruit_ids = HeldIds {
        event: Some(MsaaIds {
            window: TREE,
            object: -4,
            child: 5,
        }),
        held_child: 5,
    };
    script.then("object_ids(fruit)", fruit_ids);
    script.then("object_ids(folders)", CLIENT);
    let outcomes = reader.ask(vec![is_one_of(fruit(), tree)]);
    assert_eq!(format!("{outcomes:?}"), "[Done(IsOneOf(None))]");
}

/// A kept window's client object that is gone is not the subject; one
/// whose fetch failed compared nothing, so it fails the step, with the
/// failure's kind, rather than answering "not that one"; one refused stops
/// the run, which no step answers.
#[test]
fn a_kept_windows_fetch_error_is_its_steps() {
    let cases = [
        (CallError::Gone, Some("[Done(IsOneOf(None))]")),
        (
            CallError::Failed(AppFailure::TimedOut),
            Some("[Failed(Call(TimedOut))]"),
        ),
        (CallError::Refused, None),
    ];
    for (error, answer) in cases {
        let mut reader = Reader::new();
        let tree = reader.keep_tree();
        reader.fetches_fruit(true);
        replaces_tree(reader.script(), NOTEPAD);
        reader
            .script()
            .then("object(33, -4, 0)", Err::<Named, _>(error));
        match (reader.outcome(vec![is_one_of(fruit(), tree)], None), answer) {
            (Outcome::Ran(run), Some(answer)) => {
                assert_eq!(format!("{:?}", run.finish()), answer, "{error:?}");
            }
            (Outcome::Abandoned(_), None) => {}
            (outcome, answer) => panic!("{error:?}: {outcome:?}, not {answer:?}"),
        }
    }
}

/// A step on a window kept in its own batch fetches the window's object,
/// and the fetch's error is the step's: gone is not there, a failure fails
/// it with its kind, and a defect fails it as one.
#[test]
fn a_fetch_for_a_step_on_a_window_kept_in_its_batch_answers_its_error() {
    let cases = [
        (CallError::Gone, "NotThere(Object)"),
        (
            CallError::Failed(AppFailure::Unreadable),
            "Failed(Call(Unreadable))",
        ),
        (CallError::Defect, "Failed(Defect)"),
    ];
    for (error, answer) in cases {
        let mut reader = Reader::new();
        let script = reader.script();
        script.then("window(33)", facts("SysTreeView32", NOTEPAD));
        place(script, IN_TREE, true);
        replaces_tree(script, NOTEPAD);
        script.then("object(33, -4, 0)", Err::<Named, _>(error));
        let first_child = Op::Related(BatchStep::boxed(Related {
            subject: Subject::Result(StepPlace(0)),
            relation: Relation::FirstChild,
            set: Vec::new(),
        }));
        let outcomes = reader.ask(vec![read(tree(), Vec::new()), first_child]);
        let [StepOutcome::Done(_), child] = outcomes.as_slice() else {
            panic!("{error:?}: {outcomes:?}");
        };
        assert_eq!(format!("{child:?}"), answer, "{error:?}");
    }
}

/// A kept window whose handle Windows gave to a window of another process
/// is not the subject, with no fetch, though the client object at its
/// handle would compare equal; named again, it is gone by its id.
#[test]
fn a_kept_window_whose_handle_was_reused_is_gone_with_no_fetch() {
    let mut reader = Reader::new();
    let tree = reader.keep_tree();
    let script = reader.script();
    script.then("object(33, -4, 0)", Ok::<_, CallError>(Named("folders")));
    script.then("object_window(folders)", Ok::<_, CallError>(TREE));
    place(script, (TREE, "SysTreeView32", REUSER), true);
    replaces_tree(script, REUSER);
    let client = Subject::Msaa {
        ids: MsaaIds {
            window: TREE,
            object: -4,
            child: 0,
        },
        redirect: Redirect::No,
    };
    let outcomes = reader.ask(vec![is_one_of(client, tree.clone())]);
    assert_eq!(format!("{outcomes:?}"), "[Done(IsOneOf(None))]");
    place(reader.script(), (TREE, "SysTreeView32", REUSER), true);
    let outcomes = reader.ask(vec![read(Subject::Node(tree), Vec::new())]);
    assert_eq!(format!("{outcomes:?}"), "[NotThere(Id)]");
}

/// Core's provider ask, with the identity every node read carries, needs
/// no object: the window's object is addressed by the ids it is named at,
/// which a fetched object answers alike.
#[test]
fn a_windows_provider_and_identity_are_read_with_no_object() {
    let mut reader = Reader::new();
    let script = reader.script();
    script.then("window(33)", facts("SysTreeView32", NOTEPAD));
    place(script, IN_TREE, true);
    script.then("now()", Time(0));
    script.then(
        "provider(33)",
        Ok::<_, CallError>(ProviderAnswer::NoProvider),
    );
    script.then("window(33)", facts("SysTreeView32", NOTEPAD));
    let set = vec![
        PropertyId::UiaProvider,
        PropertyId::RuntimeId,
        PropertyId::MsaaAddress,
    ];
    let unfetched = reader.ask(vec![read(tree(), set)]);
    let script = reader.script();
    script.then("window(33)", facts("SysTreeView32", NOTEPAD));
    place(script, IN_TREE, true);
    replaces_tree(script, NOTEPAD);
    script.then("object(33, -4, 0)", Ok::<_, CallError>(Named("folders")));
    let name = Value::Text("Folders".to_owned());
    script.then("field(folders, Role)", Ok::<_, CallError>(Value::I4(35)));
    script.then("field(folders, Name)", Ok::<_, CallError>(name));
    script.then("object_ids(folders)", CLIENT);
    let set = vec![PropertyId::Name, PropertyId::MsaaAddress];
    let fetched = reader.ask(vec![read(tree(), set)]);
    let address = "PropertyRead { id: MsaaAddress, value: Ok(Some(MsaaAddress(HeldIds { \
                   event: Some(MsaaIds { window: WindowHandle(33), object: -4, child: 0 }), \
                   held_child: 0 }))) }";
    let probe = "PropertyRead { id: UiaProvider, value: Ok(Some(Probe(Probe { \
                 window: WindowHandle(33), thread: ThreadId(8124), answer: NoProvider, began_us: 0 }))) }";
    let unfetched_values = format!(
        "PropertyReads([{probe}, PropertyRead {{ id: RuntimeId, value: Ok(None) }}, {address}])"
    );
    assert_eq!(values(&unfetched), unfetched_values);
    let name = "PropertyRead { id: Name, value: Ok(Some(Text(\"Folders\"))) }";
    assert_eq!(
        values(&fetched),
        format!("PropertyReads([{name}, {address}])")
    );
}

/// The values a batch of one read answered, as text.
pub(super) fn values(outcomes: &[StepOutcome]) -> String {
    let [StepOutcome::Done(Done::Read(read))] = outcomes else {
        panic!("{outcomes:?}");
    };
    format!("{:?}", read.values)
}

/// A read of any one property of a node that has gone is not there:
/// through UI Automation the read's one call, which fills the element's
/// cache, fails whatever property it names, and through MSAA each read
/// that calls the object fails (`MsaaRead::calls_the_object`). This is the
/// mapping of a node gone to the step's outcome that each read cell of the
/// real-API matrix would repeat, which the matrix leaves to `step_read`'s
/// `gone` (`verbatim_model::matrix::Row::gone_is_step_reads`).
#[test]
fn a_read_of_any_one_property_of_a_node_gone_is_not_there() {
    let mut reader = Reader::new();
    let script = reader.script();
    script.then("focused([30020])", Ok::<_, CallError>(Named("document")));
    script.caches("document", 30020, Value::I4(31));
    place(script, IN_EDIT, true);
    let document = Ok::<_, CallError>(Named("document"));
    script.then("refresh(document, [30020])", document);
    reader.fetches_fruit(false);
    let kept = reader.ask(vec![
        read(Subject::Focus(Sealed::fixture()), Vec::new()),
        read(fruit(), Vec::new()),
    ]);
    let [StepOutcome::Done(document), StepOutcome::Done(fruit)] = kept.as_slice() else {
        panic!("{kept:?}");
    };
    let (document, fruit) = (node(document), node(fruit));
    let mut asked = 0;
    for entry in PROPERTIES {
        if entry.uia.is_some() {
            let cache = cache_for(&[entry.id]);
            let call = format!("refresh(document, {cache:?})");
            reader.script().then(call, Err::<Named, _>(CallError::Gone));
            let outcomes = reader.ask(vec![read(Subject::from(&document), vec![entry.id])]);
            assert_eq!(
                format!("{outcomes:?}"),
                "[NotThere(Object)]",
                "{:?}",
                entry.id
            );
            asked += 1;
        }
        if entry.msaa.is_some_and(MsaaRead::calls_the_object) {
            place(reader.script(), IN_TREE, true);
            // A name or a value reads the role first, judged beside it.
            if matches!(entry.msaa, Some(MsaaRead::Name | MsaaRead::Value)) {
                let role = Ok::<_, CallError>(Value::I4(10));
                reader.script().then("field(fruit, Role)", role);
            }
            let call = format!("field(fruit, {:?})", first_field(entry.msaa));
            reader.script().then(call, Err::<Value, _>(CallError::Gone));
            let outcomes = reader.ask(vec![read(Subject::from(&fruit), vec![entry.id])]);
            assert_eq!(
                format!("{outcomes:?}"),
                "[NotThere(Object)]",
                "{:?}",
                entry.id
            );
            asked += 1;
        }
    }
    assert!(asked > 0);
}

/// A runtime id is read by a call of its own, which UI Automation answers
/// live: one that failed, or whose element has gone, is no identity, the
/// rest of the read as read, and a failure is logged once, at debug.
#[test]
fn a_runtime_id_whose_call_failed_is_no_identity() {
    let cases = [
        (CallError::Failed(AppFailure::TimedOut), 1),
        (CallError::Gone, 0),
    ];
    for (error, lines_logged) in cases {
        let mut reader = Reader::new();
        let script = reader.script();
        script.then("focused([30020])", Ok::<_, CallError>(Named("document")));
        script.caches("document", 30020, Value::I4(31));
        place(script, IN_EDIT, true);
        let document = Ok::<_, CallError>(Named("document"));
        script.then("refresh(document, [30020])", document);
        let kept = reader.ask(vec![read(Subject::Focus(Sealed::fixture()), Vec::new())]);
        let [StepOutcome::Done(document)] = kept.as_slice() else {
            panic!("{kept:?}");
        };
        let document = node(document);
        let set = vec![PropertyId::RuntimeId, PropertyId::Name];
        let cache = cache_for(&set);
        let script = reader.script();
        let refreshed = Ok::<_, CallError>(Named("document"));
        script.then(format!("refresh(document, {cache:?})"), refreshed);
        script.then(
            "runtime_id(document)",
            Err::<verbatim_model::peer::ElementKey, _>(error),
        );
        script.caches("document", 30005, Value::Text("fruit".to_owned()));
        let (outcomes, lines) = logged(|| reader.ask(vec![read(Subject::from(&document), set)]));
        let [StepOutcome::Done(Done::Read(read))] = outcomes.as_slice() else {
            panic!("{outcomes:?}");
        };
        assert_eq!(
            format!("{:?}", read.values),
            r#"PropertyReads([PropertyRead { id: RuntimeId, value: Ok(None) }, PropertyRead { id: Name, value: Ok(Some(Text("fruit"))) }])"#,
            "{error:?}"
        );
        assert_eq!(lines.len(), lines_logged, "{error:?}: {lines:?}");
    }
}

/// The field an MSAA read of a property calls first.
fn first_field(read: Option<MsaaRead>) -> Field {
    match read {
        Some(MsaaRead::Name) => Field::Name,
        Some(MsaaRead::Value) => Field::Value,
        Some(MsaaRead::Description) => Field::Description,
        Some(MsaaRead::KeyboardShortcut) => Field::Shortcut,
        Some(MsaaRead::Location) => Field::Location,
        Some(
            MsaaRead::Role
            | MsaaRead::Place(_)
            | MsaaRead::ListShortcut
            | MsaaRead::ClientChildCount,
        ) => Field::Role,
        Some(MsaaRead::State | MsaaRead::FocusedWithin) => Field::State,
        other @ (None
        | Some(
            MsaaRead::OfWindow(_)
            | MsaaRead::TextSummary
            | MsaaRead::TreeViewChildCount
            | MsaaRead::Address,
        )) => panic!("{other:?} calls no field"),
    }
}

/// Every UI Automation event kind's sender is read from its cache alone,
/// with no call into the application but its runtime id, so its read is
/// never gone nor refused: the platform answers only the calls scripted
/// here, and each kind's event is heard.
#[test]
fn no_event_kind_reads_its_sender_by_a_call() {
    let uia = EVENT_KINDS
        .iter()
        .filter(|entry| matches!(entry.source, KindSource::Uia(_)));
    for kind in uia.map(|entry| entry.kind) {
        let mut script = Scripted::new();
        for property in uia_cache(kind, None) {
            script.caches("sender", property, Value::Absent);
        }
        script.caches("sender", 30002, Value::I4(8120));
        script.caches("sender", 30020, Value::I4(31));
        let runtime_id = Ok::<_, CallError>(verbatim_model::peer::fixtures::element_key(&[42, 1]));
        script.then("runtime_id(sender)", runtime_id);
        script.then("program(8120)", notepad());
        script.then("hung(31)", false);
        script.then("now()", Time(0));
        let heard = uia_heard(&mut script, kind, (Named("sender"), None), None);
        assert!(heard.is_ok(), "{kind:?}: {heard:?}");
        assert!(script.done(), "{kind:?}: {script:?}");
    }
}

/// A walk that meets an earlier stop before it would compare a kept
/// window fetches no object for the window: from "Fruit", its parent is
/// met as the kept client object by NVDA's equality of MSAA objects, the
/// same window, identity, location, role and name
/// (`nvda/source/NVDAObjects/IAccessible/__init__.py`, `_isEqual`).
#[test]
fn a_walk_that_meets_an_earlier_stop_fetches_no_kept_window() {
    let mut reader = Reader::new();
    let tree = reader.keep_tree();
    let script = reader.script();
    script.then("object(33, -4, 0)", Ok::<_, CallError>(Named("folders")));
    script.then("object_window(folders)", Ok::<_, CallError>(TREE));
    place(script, IN_TREE, true);
    let client = Subject::Msaa {
        ids: MsaaIds {
            window: TREE,
            object: -4,
            child: 0,
        },
        redirect: Redirect::No,
    };
    let outcomes = reader.ask(vec![read(client, Vec::new())]);
    let [StepOutcome::Done(client)] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let client = node(client);
    reader.fetches_fruit(true);
    let script = reader.script();
    let at = Some(MsaaIds {
        window: TREE,
        object: -4,
        child: 5,
    });
    let held = HeldIds {
        event: at,
        held_child: 5,
    };
    // A simple child's parent is its object at child 0, with no call.
    script.then("object_ids(fruit)", held);
    script.then("object_child(fruit, 0)", Named("parent"));
    replaces_tree(script, NOTEPAD);
    let unaddressed = HeldIds {
        event: None,
        held_child: 0,
    };
    script.then("object_ids(parent)", unaddressed);
    script.then("object_ids(folders)", CLIENT);
    script.then("same_object(parent, folders)", false);
    script.then("object_window(parent)", Ok::<_, CallError>(TREE));
    script.then("object_window(folders)", Ok::<_, CallError>(TREE));
    script.then("object_identity(parent)", None::<Vec<u8>>);
    script.then("object_identity(folders)", None::<Vec<u8>>);
    let fields = [
        ("Location", Value::I4s(vec![1, 2, 3, 4])),
        ("Role", Value::I4(35)),
        ("Name", Value::Text("Folders".to_owned())),
    ];
    for (field, value) in fields {
        for object in ["parent", "folders"] {
            let call = format!("field({object}, {field})");
            script.then(call, Ok::<_, CallError>(value.clone()));
        }
    }
    let walk = Ancestors {
        subject: fruit(),
        set: Vec::new(),
        until: vec![Known::Node(client), Known::Node(tree)],
        depth: 8,
        include_subject: false,
        verdicts: Vec::new(),
    };
    let outcomes = reader.ask(vec![Op::Ancestors(BatchStep::boxed(walk))]);
    let ended = "[Done(Ancestors(Ancestry { ancestors: [], end: Met(0), probes: [] }))]";
    assert_eq!(format!("{outcomes:?}"), ended);
}

/// Scripts the read of "Fruit"'s name and description, its name's call
/// answered `name`.
fn reads_fruit(reader: &mut Reader, name: Result<Value, CallError>) -> Vec<Op> {
    reader.fetches_fruit(true);
    let script = reader.script();
    script.then("field(fruit, Role)", Ok::<_, CallError>(Value::I4(36)));
    script.then("field(fruit, Name)", name);
    vec![read(
        fruit(),
        vec![PropertyId::Name, PropertyId::Description],
    )]
}

/// A property whose call failed is sent as failed, with its kind, logged
/// once at debug where the read takes it; the rest of the read is sent as
/// read.
#[test]
fn a_failed_property_is_sent_failed_and_logged_once() {
    let mut reader = Reader::new();
    let steps = reads_fruit(&mut reader, Err(CallError::Failed(AppFailure::TimedOut)));
    let described = Ok::<_, CallError>(Value::Text("ripe".to_owned()));
    reader.script().then("field(fruit, Description)", described);
    let (outcomes, lines) = logged(|| reader.ask(steps));
    let [StepOutcome::Done(Done::Read(read))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert_eq!(
        format!("{:?}", read.values),
        r#"PropertyReads([PropertyRead { id: Name, value: Err(TimedOut) }, PropertyRead { id: Description, value: Ok(Some(Text("ripe"))) }])"#
    );
    assert_eq!(lines, [(false, tracing::Level::DEBUG)]);
}

/// A gone object fails the whole read as not there, logging nothing; a
/// defect fails the step, logged by its maker, not here; a refused call
/// stops the run, which no step answers.
#[test]
fn a_read_gone_refused_or_broken_fails_whole() {
    let mut reader = Reader::new();
    let steps = reads_fruit(&mut reader, Err(CallError::Gone));
    let (outcomes, lines) = logged(|| reader.ask(steps));
    assert_eq!(format!("{outcomes:?}"), "[NotThere(Object)]");
    assert_eq!(lines, []);
    let mut reader = Reader::new();
    let steps = reads_fruit(&mut reader, Err(CallError::Defect));
    let (outcomes, lines) = logged(|| reader.ask(steps));
    assert_eq!(format!("{outcomes:?}"), "[Failed(Defect)]");
    assert_eq!(lines, []);
    let mut reader = Reader::new();
    let steps = reads_fruit(&mut reader, Err(CallError::Refused));
    let (outcome, lines) = logged(|| reader.outcome(steps, None));
    assert!(matches!(outcome, Outcome::Abandoned(_)), "{outcome:?}");
    assert_eq!(lines, []);
}
