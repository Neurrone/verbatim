//! The calls the step executor makes, over a platform whose every call the
//! test scripts with its answer ([`crate::scripted`]): a call not scripted
//! fails the test, as does one scripted and never made. Each test asserts
//! its steps' outcomes whole.

use crate::api_reads::{MsaaRead, msaa};
use crate::event_source::{Source as KindSource, source};
use verbatim_model::ThreadId;
use verbatim_model::objects::{HeldIds, MsaaIds, ProviderAnswer};
use verbatim_model::property::{PROPERTIES, PropertyId};
use verbatim_model::window::ServingProcess;
use verbatim_model::{Pid, WindowHandle};
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::batch::{
    Ancestors, Batch, BatchStep, Candidates, Check, Condition, Done, Earlier, IsOneOf, Known, Op,
    Read, ReadSet, Redirect, Related, Relation, StepHolds, StepOutcome, StepPlace, Subject,
};
use verbatim_protocol::peer::fixtures::focus_subject;
use verbatim_protocol::peer::fixtures::request;
use verbatim_protocol::peer::tell::EVENT_KINDS;
use verbatim_protocol::peer::{
    AppFailure, AppName, FromOutpost, MsaaNodeRef, NodeRef, ProcessKey, ProcessRun, Program, Time,
    UiaProperty,
};
use verbatim_windows_calls::api::uia::UiaPropertyId;

use crate::arena::Names;
use crate::crew::WorkerId;
use crate::event::{uia_cache, uia_heard};
use crate::platform::Ancestor;
use crate::platform::{CallError, Field, ReadsBy, Value, WindowFacts};
use crate::run::Run;
use crate::scripted::{Apis, MayBlock, Script, el, logged, scripted, scripted_reading};
use crate::values::cache_for;
use crate::worker::{Job, Outcome, Worker};
use verbatim_windows_calls::object::ObjectId;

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
    script: &mut Script,
    (window, class, process): (WindowHandle, &str, Pid),
    first: bool,
) {
    let w = window.0;
    script.window(WindowHandle(w), facts(class, process));
    script.ancestor(WindowHandle(w), Ancestor::Root, Some(NOTEPAD_TOP));
    script.ancestor(WindowHandle(w), Ancestor::RootOwner, Some(NOTEPAD_TOP));
    if first {
        let program = if process == NOTEPAD { notepad() } else { None };
        script.program(Pid(process.0), program);
    }
    script.desktop(Some(DESKTOP));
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
    pub(super) worker: Worker<Apis>,
    asked: u64,
}

impl Reader {
    pub(super) fn new() -> Self {
        Self {
            worker: Worker::new(WorkerId::mint(1), scripted(), MayBlock),
            asked: 0,
        }
    }

    /// A reader whose runs of text steps are remote programs, as an
    /// outpost's worker's are by default.
    pub(super) fn running_programs() -> Self {
        Self {
            worker: Worker::new(
                WorkerId::mint(1),
                scripted_reading(ReadsBy::Programs),
                MayBlock,
            ),
            asked: 0,
        }
    }

    pub(super) fn script(&mut self) -> &mut Script {
        self.worker.platform.world()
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
    ) -> Outcome<ObjectId, FromOutpost> {
        self.asked += 1;
        let batch = Batch::new(steps).expect("a well-formed batch");
        let run = Run::new(request(self.asked), deadline, batch);
        let job = Job::<_, FromOutpost>::Steps(run);
        let outcome = self.worker.run(job, Names::new());
        assert!(
            self.worker.platform.world().done(),
            "{:?}",
            self.worker.platform
        );
        outcome
    }

    /// Keeps the tree's window, read with no property, and gives its name.
    pub(super) fn keep_tree(&mut self) -> NodeRef {
        self.script()
            .window(WindowHandle(33), facts("SysTreeView32", NOTEPAD));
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
        script.object(
            MsaaIds {
                window: WindowHandle(33),
                object: -4,
                child: 5,
            },
            Ok::<_, CallError>(el("fruit")),
        );
        script.object_window(el("fruit"), Ok::<_, CallError>(TREE));
        place(script, IN_TREE, first);
    }
}

pub(super) fn node(done: &Done) -> NodeRef {
    let Done::Read(read) = done else {
        panic!("{done:?}");
    };
    read.node.clone()
}

/// The tree's window read through MSAA.
pub(super) fn tree() -> Subject<NodeRef> {
    Subject::<MsaaNodeRef>::window(TREE).into()
}

pub(super) fn fruit() -> Subject<NodeRef> {
    Subject::<MsaaNodeRef>::event(
        MsaaIds {
            window: TREE,
            object: -4,
            child: 5,
        },
        Redirect::No,
    )
    .into()
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "each test writes its read's list in place"
)]
pub(super) fn read(subject: Subject<NodeRef>, set: Vec<PropertyId>) -> Op {
    let set = ReadSet::of(&set);
    Op::Read(BatchStep::boxed(Read { subject, set }))
}

pub(super) fn is_one_of(subject: Subject<NodeRef>, known: NodeRef) -> Op {
    Op::IsOneOf(BatchStep::boxed(IsOneOf {
        subject,
        candidates: Candidates::Equal(known, Vec::new()),
    }))
}

/// A kept window is placed again, with no call into its application, as a
/// step judges it: its process was read already in the answer.
pub(super) fn replaces_tree(script: &mut Script, process: Pid) {
    script.window(WindowHandle(33), facts("SysTreeView32", process));
    script.ancestor(WindowHandle(33), Ancestor::Root, Some(NOTEPAD_TOP));
    script.ancestor(WindowHandle(33), Ancestor::RootOwner, Some(NOTEPAD_TOP));
    script.desktop(Some(DESKTOP));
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
    script.object(
        MsaaIds {
            window: WindowHandle(33),
            object: -4,
            child: 0,
        },
        Ok::<_, CallError>(el("folders")),
    );
    let fruit_ids = HeldIds {
        event: Some(MsaaIds {
            window: TREE,
            object: -4,
            child: 5,
        }),
        held_child: 5,
    };
    script.object_ids(el("fruit"), fruit_ids);
    script.object_ids(el("folders"), CLIENT);
    let outcomes = reader.ask(vec![is_one_of(fruit(), tree)]);
    assert_eq!(format!("{outcomes:?}"), "[Done(IsOneOf(None))]");
}

/// Each node is sent under a reference of its object's API, read off the
/// object the reader keeps, so Core never asks which: a kept window's own
/// object, not fetched, is a plain MSAA node; an MSAA object that answers
/// `IAccessible2` is an `IAccessible2` node; one at a simple child is a
/// plain one.
#[test]
fn a_node_is_sent_under_its_objects_api() {
    let mut reader = Reader::new();
    let tree = reader.keep_tree();
    assert!(
        matches!(tree, NodeRef::Msaa(MsaaNodeRef::Plain(_))),
        "{tree:?}"
    );
    reader.fetches_fruit(true);
    let client = MsaaIds {
        window: TREE,
        object: -4,
        child: 0,
    };
    let script = reader.script();
    script
        .object(client, Ok::<_, CallError>(el("folders")))
        .ia2(el("folders"), Ok(Some(el("folders' ia2"))));
    script.object_window(el("folders"), Ok::<_, CallError>(TREE));
    place(script, IN_TREE, false);
    let folders = Subject::<MsaaNodeRef>::event(client, Redirect::No).into();
    let outcomes = reader.ask(vec![read(fruit(), Vec::new()), read(folders, Vec::new())]);
    let nodes: Vec<NodeRef> = outcomes
        .iter()
        .map(|outcome| {
            let StepOutcome::Done(done) = outcome else {
                panic!("{outcome:?}");
            };
            node(done)
        })
        .collect();
    assert!(
        matches!(
            nodes.as_slice(),
            [
                NodeRef::Msaa(MsaaNodeRef::Plain(_)),
                NodeRef::Msaa(MsaaNodeRef::Ia2(_))
            ]
        ),
        "{nodes:?}"
    );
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
        if error == CallError::Refused {
            // The kept window's fetch follows the fruit's and its window's.
            reader.script().refuse_from(2);
        } else {
            reader.script().object(
                MsaaIds {
                    window: WindowHandle(33),
                    object: -4,
                    child: 0,
                },
                Err::<ObjectId, _>(error),
            );
        }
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
/// and the fetch's error is the step's: gone is not there, and a failure
/// fails it with its kind. No fetch answers a defect.
#[test]
fn a_fetch_for_a_step_on_a_window_kept_in_its_batch_answers_its_error() {
    let cases = [
        (CallError::Gone, "NotThere(Object)"),
        (
            CallError::Failed(AppFailure::Unreadable),
            "Failed(Call(Unreadable))",
        ),
    ];
    for (error, answer) in cases {
        let mut reader = Reader::new();
        let script = reader.script();
        script.window(WindowHandle(33), facts("SysTreeView32", NOTEPAD));
        place(script, IN_TREE, true);
        replaces_tree(script, NOTEPAD);
        script.object(
            MsaaIds {
                window: WindowHandle(33),
                object: -4,
                child: 0,
            },
            Err::<ObjectId, _>(error),
        );
        let first_child = Op::Related(BatchStep::boxed(Related {
            subject: Subject::earlier(Earlier::fixture(StepPlace(0), None)),
            relation: Relation::FirstChild,
            set: ReadSet::new(),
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
    script.object(
        MsaaIds {
            window: WindowHandle(33),
            object: -4,
            child: 0,
        },
        Ok::<_, CallError>(el("folders")),
    );
    script.object_window(el("folders"), Ok::<_, CallError>(TREE));
    place(script, (TREE, "SysTreeView32", REUSER), true);
    replaces_tree(script, REUSER);
    let client = Subject::<MsaaNodeRef>::event(
        MsaaIds {
            window: TREE,
            object: -4,
            child: 0,
        },
        Redirect::No,
    )
    .into();
    let outcomes = reader.ask(vec![is_one_of(client, tree.clone())]);
    assert_eq!(format!("{outcomes:?}"), "[Done(IsOneOf(None))]");
    place(reader.script(), (TREE, "SysTreeView32", REUSER), true);
    let outcomes = reader.ask(vec![read(Subject::node(tree), Vec::new())]);
    assert_eq!(format!("{outcomes:?}"), "[NotThere(Id)]");
}

/// Core's provider ask, with the identity every node read carries, needs
/// no object: the window's object is addressed by the ids it is named at,
/// which a fetched object answers alike.
#[test]
fn a_windows_provider_and_identity_are_read_with_no_object() {
    let mut reader = Reader::new();
    let script = reader.script();
    script.window(WindowHandle(33), facts("SysTreeView32", NOTEPAD));
    place(script, IN_TREE, true);
    script.now(Time(0));
    script.provider(
        WindowHandle(33),
        Ok::<_, CallError>(ProviderAnswer::NoProvider),
    );
    script.window(WindowHandle(33), facts("SysTreeView32", NOTEPAD));
    let set = vec![
        PropertyId::UiaProvider,
        PropertyId::RuntimeId,
        PropertyId::MsaaAddress,
    ];
    let unfetched = reader.ask(vec![read(tree(), set)]);
    let script = reader.script();
    script.window(WindowHandle(33), facts("SysTreeView32", NOTEPAD));
    place(script, IN_TREE, true);
    replaces_tree(script, NOTEPAD);
    script.object(
        MsaaIds {
            window: WindowHandle(33),
            object: -4,
            child: 0,
        },
        Ok::<_, CallError>(el("folders")),
    );
    let name = Value::Text("Folders".to_owned());
    script.field(
        el("folders"),
        Field::Role,
        Ok::<_, CallError>(Value::I4(35)),
    );
    script.field(el("folders"), Field::Name, Ok::<_, CallError>(name));
    script.object_ids(el("folders"), CLIENT);
    let set = vec![PropertyId::Name, PropertyId::MsaaAddress];
    let fetched = reader.ask(vec![read(tree(), set)]);
    let address = "PropertyRead { id: MsaaAddress, value: Ok(Some(MsaaAddress(HeldIds { \
                   event: Some(MsaaIds { window: WindowHandle(33), object: -4, child: 0 }), \
                   held_child: 0 }))) }";
    let probe = "PropertyRead { id: UiaProvider, value: Ok(Some(Probe(Probe { \
                 window: WindowHandle(33), thread: ThreadId(8124), answer: NoProvider, began_us: 0 }))) }";
    let unfetched_values = format!("PropertyReads([{probe}, {address}])");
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
/// `gone` (`verbatim_protocol::matrix::Row::gone_is_step_reads`).
#[test]
fn a_read_of_any_one_property_of_a_node_gone_is_not_there() {
    let mut reader = Reader::new();
    let script = reader.script();
    script.focused(&[UiaPropertyId(30020)], Ok::<_, CallError>(el("document")));
    script.caches("document", UiaPropertyId(30020), &Value::I4(31));
    place(script, IN_EDIT, true);
    let document = Ok::<_, CallError>(el("document"));
    script.refresh(el("document"), &[UiaPropertyId(30020)], document);
    reader.fetches_fruit(false);
    let kept = reader.ask(vec![
        read(focus_subject(), Vec::new()),
        read(fruit(), Vec::new()),
    ]);
    let [StepOutcome::Done(document), StepOutcome::Done(fruit)] = kept.as_slice() else {
        panic!("{kept:?}");
    };
    let (document, fruit) = (node(document), node(fruit));
    let mut asked = 0;
    for entry in PROPERTIES {
        if entry.apis.uia {
            let property = UiaProperty::of(entry.id).expect("read by UI Automation");
            let cache = cache_for(&[property]);
            let gone = Err::<ObjectId, _>(CallError::Gone);
            reader.script().refresh(el("document"), &cache, gone);
            let outcomes = reader.ask(vec![read(Subject::from(&document), vec![entry.id])]);
            assert_eq!(
                format!("{outcomes:?}"),
                "[NotThere(Object)]",
                "{:?}",
                entry.id
            );
            asked += 1;
        }
        if msaa(entry.id).is_some_and(MsaaRead::calls_the_object) {
            place(reader.script(), IN_TREE, true);
            // A name or a value reads the role first, judged beside it.
            if matches!(msaa(entry.id), Some(MsaaRead::Name | MsaaRead::Value)) {
                let role = Ok::<_, CallError>(Value::I4(10));
                reader.script().field(el("fruit"), Field::Role, role);
            }
            let gone = Err::<Value, _>(CallError::Gone);
            reader
                .script()
                .field(el("fruit"), first_field(msaa(entry.id)), gone);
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
        script.focused(&[UiaPropertyId(30020)], Ok::<_, CallError>(el("document")));
        script.caches("document", UiaPropertyId(30020), &Value::I4(31));
        place(script, IN_EDIT, true);
        let document = Ok::<_, CallError>(el("document"));
        script.refresh(el("document"), &[UiaPropertyId(30020)], document);
        let kept = reader.ask(vec![read(focus_subject(), Vec::new())]);
        let [StepOutcome::Done(document)] = kept.as_slice() else {
            panic!("{kept:?}");
        };
        let document = node(document);
        let set = vec![PropertyId::RuntimeId, PropertyId::Name];
        let cache = cache_for(&ReadSet::<NodeRef>::of(&set).of_uia());
        let script = reader.script();
        let refreshed = Ok::<_, CallError>(el("document"));
        script.refresh(el("document"), &cache, refreshed);
        script.runtime_id(
            el("document"),
            Err::<verbatim_model::objects::ElementKey, _>(error),
        );
        script.caches(
            "document",
            UiaPropertyId(30005),
            &Value::Text("fruit".to_owned()),
        );
        let (outcomes, lines) = logged(|| reader.ask(vec![read(Subject::from(&document), set)]));
        let [StepOutcome::Done(Done::Read(read))] = outcomes.as_slice() else {
            panic!("{outcomes:?}");
        };
        assert_eq!(
            format!("{:?}", read.values),
            r#"PropertyReads([PropertyRead { id: Name, value: Ok(Some(Text("fruit"))) }, PropertyRead { id: RuntimeId, value: Ok(None) }])"#,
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
/// here, and each kind's event is heard. A notification, whose handler
/// is not added yet, and a property's change, which comes with its change,
/// are heard by no handler without what they carry.
#[test]
fn no_event_kind_reads_its_sender_by_a_call() {
    let uia = EVENT_KINDS
        .iter()
        .filter(|kind| matches!(source(**kind), KindSource::Uia(_)))
        .filter(|kind| {
            !matches!(
                kind,
                EventKind::UiaNotification | EventKind::UiaPropertyChanged
            )
        });
    for kind in uia.copied() {
        let mut script = scripted();
        for property in uia_cache(kind, None) {
            script.world().caches("sender", property, &Value::Absent);
        }
        script
            .world()
            .caches("sender", UiaPropertyId(30002), &Value::I4(8120));
        script
            .world()
            .caches("sender", UiaPropertyId(30020), &Value::I4(31));
        let runtime_id =
            Ok::<_, CallError>(verbatim_protocol::peer::fixtures::element_key(&[42, 1]));
        script.world().runtime_id(el("sender"), runtime_id);
        script.world().program(Pid(8120), notepad());
        script.world().hung(WindowHandle(31), false);
        script.world().now(Time(0));
        let heard = uia_heard(&mut script, kind, (el("sender"), None), None);
        assert!(heard.is_ok(), "{kind:?}: {heard:?}");
        assert!(script.world().done(), "{kind:?}: {script:?}");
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
    script.object(
        MsaaIds {
            window: WindowHandle(33),
            object: -4,
            child: 0,
        },
        Ok::<_, CallError>(el("folders")),
    );
    script.object_window(el("folders"), Ok::<_, CallError>(TREE));
    place(script, IN_TREE, true);
    let client = Subject::<MsaaNodeRef>::event(
        MsaaIds {
            window: TREE,
            object: -4,
            child: 0,
        },
        Redirect::No,
    )
    .into();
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
    script.object_ids(el("fruit"), held);
    script.object_child(el("fruit"), 0, el("parent"));
    replaces_tree(script, NOTEPAD);
    let unaddressed = HeldIds {
        event: None,
        held_child: 0,
    };
    script.object_ids(el("parent"), unaddressed);
    script.object_ids(el("folders"), CLIENT);
    script.same_object(el("parent"), el("folders"), false);
    script.object_window(el("parent"), Ok::<_, CallError>(TREE));
    script.object_window(el("folders"), Ok::<_, CallError>(TREE));
    script.object_identity(el("parent"), None::<Vec<u8>>);
    script.object_identity(el("folders"), None::<Vec<u8>>);
    let fields = [
        (Field::Location, Value::I4s(vec![1, 2, 3, 4])),
        (Field::Role, Value::I4(35)),
        (Field::Name, Value::Text("Folders".to_owned())),
    ];
    for (field, value) in fields {
        for object in ["parent", "folders"] {
            script.field(el(object), field, Ok::<_, CallError>(value.clone()));
        }
    }
    let walk = Ancestors {
        subject: fruit(),
        set: ReadSet::new(),
        until: vec![Known::Node(client), Known::Node(tree)],
        depth: 8,
        include_subject: false,
        verdicts: Vec::new(),
    };
    // A walk that met a node Core knows found it, with no node read, so a
    // later step whose condition is that it found none is skipped.
    let unless_met = Op::from(BatchStep {
        step: Read {
            subject: super::calls_tests::tree(),
            set: ReadSet::new(),
        },
        when: Some(Condition {
            test: StepHolds {
                on: StepPlace(0),
                check: Check::Found,
            },
            negated: true,
        }),
    });
    let outcomes = reader.ask(vec![Op::Ancestors(BatchStep::boxed(walk)), unless_met]);
    let ended = "[Done(Ancestors(Ancestry { ancestors: [], end: Met(0), probes: [] })), Skipped]";
    assert_eq!(format!("{outcomes:?}"), ended);
}

/// A walk that includes its subject compares the subject first: a client
/// object that is the kept one, by NVDA's equality of their COM objects,
/// is met at once, with nothing walked.
#[test]
fn a_walk_whose_subject_is_a_known_node_meets_it_with_nothing_walked() {
    let mut reader = Reader::new();
    let client_ids = MsaaIds {
        window: TREE,
        object: -4,
        child: 0,
    };
    let client = || Subject::<MsaaNodeRef>::event(client_ids, Redirect::No).into();
    let script = reader.script();
    script.object(client_ids, Ok::<_, CallError>(el("folders")));
    script.object_window(el("folders"), Ok::<_, CallError>(TREE));
    place(script, IN_TREE, true);
    let outcomes = reader.ask(vec![read(client(), Vec::new())]);
    let [StepOutcome::Done(kept)] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let kept = node(kept);
    let script = reader.script();
    script.object(client_ids, Ok::<_, CallError>(el("folders again")));
    script.object_window(el("folders again"), Ok::<_, CallError>(TREE));
    place(script, IN_TREE, false);
    script.object_ids(el("folders again"), CLIENT);
    script.object_ids(el("folders"), CLIENT);
    script.same_object(el("folders again"), el("folders"), true);
    let walk = Ancestors {
        subject: client(),
        set: ReadSet::new(),
        until: vec![Known::Node(kept)],
        depth: 8,
        include_subject: true,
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
    script.field(el("fruit"), Field::Role, Ok::<_, CallError>(Value::I4(36)));
    if name == Err(CallError::Refused) {
        // The name's read follows the object's, its window's and its role's.
        script.refuse_from(3);
    } else {
        script.field(el("fruit"), Field::Name, name);
    }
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
    reader
        .script()
        .field(el("fruit"), Field::Description, described);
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
/// refused call stops the run, which no step answers. No MSAA call answers
/// a defect.
#[test]
fn a_read_gone_refused_or_broken_fails_whole() {
    let mut reader = Reader::new();
    let steps = reads_fruit(&mut reader, Err(CallError::Gone));
    let (outcomes, lines) = logged(|| reader.ask(steps));
    assert_eq!(format!("{outcomes:?}"), "[NotThere(Object)]");
    assert_eq!(lines, []);
    let mut reader = Reader::new();
    let steps = reads_fruit(&mut reader, Err(CallError::Refused));
    let (outcome, lines) = logged(|| reader.outcome(steps, None));
    assert!(matches!(outcome, Outcome::Abandoned(_)), "{outcome:?}");
    assert_eq!(lines, []);
}

/// An MSAA object's identity read is two calls into the application, as
/// NVDA's is (`nvda/source/IAccessibleHandler/__init__.py` 1110 to 1112):
/// the query for `IAccIdentity`, which crosses the first time its proxy is
/// asked, and the string; an object with no interface is the query alone.
#[test]
fn an_identity_read_counts_its_query_and_its_string() {
    let event = Some(MsaaIds {
        window: WindowHandle(1),
        object: -4,
        child: 0,
    });
    let held = HeldIds {
        event,
        held_child: 0,
    };
    let mut platform = scripted();
    platform
        .world()
        .object_identity(el("named"), Some(b"named".to_vec()));
    let named = crate::platform::MsaaObject::held(el("named"), held);
    assert_eq!(platform.object_identity(&named), Some(b"named".to_vec()));
    assert_eq!(platform.take_counts().msaa, 2);
    let none = crate::platform::MsaaObject::held(el("none"), held);
    assert_eq!(platform.object_identity(&none), None);
    assert_eq!(platform.take_counts().msaa, 1);
}

/// An MSAA object an event names at its own child id is asked for its
/// `IAccessible2`, one call into the application, as NVDA's
/// `normalizeIAccessible` asks at child 0, and is `IAccessible2` when it
/// has one; one at a simple child is never asked (#2558,
/// `nvda/source/IAccessibleHandler/__init__.py` 335 to 337).
#[test]
fn only_an_object_at_its_own_child_id_is_asked_for_ia2() {
    let ids = |child| MsaaIds {
        window: WindowHandle(1),
        object: -4,
        child,
    };
    let mut platform = scripted();
    platform
        .world()
        .object(ids(0), Ok(el("document")))
        .ia2(el("document"), Ok(Some(el("document's ia2"))))
        .object(ids(3), Ok(el("item")));
    let document = platform.object(ids(0)).expect("the document");
    assert!(document.is_ia2(), "{document:?}");
    assert_eq!(platform.take_counts().msaa, 2);
    let item = platform.object(ids(3)).expect("the item");
    assert!(!item.is_ia2(), "{item:?}");
    assert_eq!(item.child().get(), 3);
    assert_eq!(platform.take_counts().msaa, 1);
}

/// An `IAccessible2` ask that fails, or answers a null pointer, makes a
/// plain object, as NVDA takes any failure of its `QueryService`, and a
/// null answer, as no `IAccessible2`
/// (`nvda/source/IAccessibleHandler/__init__.py` 340 to 346); the failure
/// is logged where it is taken.
#[test]
fn a_failed_or_null_ia2_ask_is_a_plain_object() {
    let ids = |object| MsaaIds {
        window: WindowHandle(1),
        object,
        child: 0,
    };
    let mut platform = scripted();
    platform
        .world()
        .object(ids(-4), Ok(el("failed")))
        .ia2(el("failed"), Err(CallError::Failed(AppFailure::TimedOut)))
        .object(ids(-5), Ok(el("null")))
        .ia2(el("null"), Ok(None));
    let (failed, lines) = logged(|| platform.object(ids(-4)).expect("the object"));
    assert!(!failed.is_ia2(), "{failed:?}");
    assert_eq!(lines.len(), 1, "{lines:?}");
    let null = platform.object(ids(-5)).expect("the object");
    assert!(!null.is_ia2(), "{null:?}");
}

/// Each of an MSAA object's reads of its children counts every call into
/// the application it makes, as NVDA's reads make them
/// (`nvda/source/IAccessibleHandler/__init__.py`, `accessibleChildren`;
/// `nvda/source/NVDAObjects/IAccessible/__init__.py`, `_get_lastChild`):
/// the first child is one `AccessibleChildren`; the last child and the
/// children are `accChildCount` and then `AccessibleChildren`; a count of
/// none asks for no child, and a last child's failed count is none.
#[test]
fn each_read_of_an_objects_children_counts_every_call_it_makes() {
    use crate::platform::{MsaaObject, Step, Stepped};
    let held = HeldIds {
        event: Some(MsaaIds {
            window: WindowHandle(1),
            object: -4,
            child: 0,
        }),
        held_child: 0,
    };
    let list = MsaaObject::held(el("list"), held);
    let mut platform = scripted();
    platform
        .world()
        .object_step(el("list"), Step::FirstOfChildren, Ok(Stepped::Child(1)))
        .object_step(el("list"), Step::LastOfChildren, Ok(Stepped::Child(3)))
        .object_children(el("list"), Ok(Vec::new()));
    let first = platform.object_step(&list, Step::FirstOfChildren);
    assert!(matches!(first, Ok(Stepped::Child(1))), "{first:?}");
    assert_eq!(platform.take_counts().msaa, 1);
    let final_child = platform.object_step(&list, Step::LastOfChildren);
    assert!(
        matches!(final_child, Ok(Stepped::Child(3))),
        "{final_child:?}"
    );
    assert_eq!(platform.take_counts().msaa, 2);
    let children = platform.object_children(&list);
    assert!(
        matches!(&children, Ok(children) if children.is_empty()),
        "{children:?}"
    );
    assert_eq!(platform.take_counts().msaa, 1);
    platform
        .world()
        .object_child_count(el("list"), Err(CallError::Failed(AppFailure::TimedOut)));
    let failed = platform.object_step(&list, Step::LastOfChildren);
    assert!(matches!(failed, Ok(Stepped::Nothing)), "{failed:?}");
    assert_eq!(platform.take_counts().msaa, 1);
    // NVDA's `_get_children` takes a failed count as no children too.
    platform
        .world()
        .object_child_count(el("list"), Err(CallError::Failed(AppFailure::TimedOut)));
    let none = platform.object_children(&list);
    assert!(
        matches!(&none, Ok(children) if children.is_empty()),
        "{none:?}"
    );
    assert_eq!(platform.take_counts().msaa, 1);
}

/// A window message is one call into the application; a send that failed
/// is the window's end only when `IsWindow`, a call to Windows alone, then
/// says the window is gone, and the application's failure otherwise.
#[test]
fn a_failed_message_is_gone_only_when_its_window_is() {
    use verbatim_windows_calls::api::msaa::IntegerMessage::ListViewItemCount;
    let window = WindowHandle(256);
    let failure = AppFailure::of_code(0x8000_4005_u32.cast_signed());
    let mut platform = scripted();
    platform
        .world()
        .message(window, ListViewItemCount, 0, 0, Err(CallError::Gone))
        .message(
            window,
            ListViewItemCount,
            0,
            0,
            Err(CallError::Failed(failure)),
        )
        .message(window, ListViewItemCount, 0, 0, Ok(3));
    let sent = |platform: &mut crate::scripted::Scripted| {
        platform.message(window, ListViewItemCount, 0, 0)
    };
    assert_eq!(sent(&mut platform), Err(CallError::Gone));
    assert_eq!(sent(&mut platform), Err(CallError::Failed(failure)));
    assert_eq!(sent(&mut platform), Ok(3));
    assert_eq!(platform.take_counts().window_messages, 3);
}
