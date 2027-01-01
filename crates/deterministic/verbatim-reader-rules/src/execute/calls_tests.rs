//! The calls the step executor makes, over a platform whose every call the
//! test scripts with its answer ([`crate::scripted`]): a call not scripted
//! fails the test, as does one scripted and never made. Each test asserts
//! its steps' outcomes whole.

mod kept_windows;
mod objects;

use crate::api_reads::{MsaaRead, msaa};
use crate::facts::ObjectRule;
use crate::values::uia;
use verbatim_model::objects::{HeldIds, MsaaIds, objid};
use verbatim_model::property::{PROPERTIES, PropertyId};
use verbatim_model::window::ServingProcess;
use verbatim_model::{Pid, WindowHandle};
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::batch::{
    Batch, BatchStep, Candidates, Done, IsOneOf, Op, Read, ReadSet, Redirect, StepOutcome, Subject,
    Verdict,
};
use verbatim_protocol::peer::fixtures::focus_subject;
use verbatim_protocol::peer::fixtures::raw_window;
use verbatim_protocol::peer::tell::EVENT_KINDS;
use verbatim_protocol::peer::tell::event_source::{Source as KindSource, source};
use verbatim_protocol::peer::{
    AppName, FromOutpost, MsaaNodeRef, NodeRef, ProcessKey, ProcessRun, Program, ReaderNodeRef,
    Time, UiaProperty,
};
use verbatim_windows_calls::api::msaa::numbers::role;
use verbatim_windows_calls::property_rows::MsaaRow;

use crate::arena::Names;
use crate::crew::WorkerId;
use crate::event::{Brought, uia_cache, uia_heard};
use crate::platform::Ancestor;
use crate::platform::{CallError, Field, GoneBy, ReadsBy, TextField, Value};
use crate::run::Run;
use crate::scripted::{Apis, MayBlock, Script, el, scripted, scripted_reading, window_now};
use crate::values::cache_for;
use crate::worker::{Job, Outcome, Worker};
use verbatim_window_facts::WindowNow;
use verbatim_windows_calls::object::ObjectId;

/// A `SysTreeView32` window of Notepad's, read through MSAA.
pub(super) const TREE: WindowHandle = WindowHandle::of::<33>();
/// Notepad's document window.
pub(super) const EDIT: WindowHandle = WindowHandle::of::<31>();
/// Notepad's top-level window.
pub(super) const NOTEPAD_TOP: WindowHandle = WindowHandle::of::<30>();
pub(super) const DESKTOP: WindowHandle = WindowHandle::of::<10>();
pub(super) const NOTEPAD: Pid = Pid::of::<8120>();
/// The process Windows gave the tree's handle to once the tree had gone.
pub(super) const REUSER: Pid = Pid::of::<8121>();

#[expect(clippy::unnecessary_wraps, reason = "the platform's answer")]
pub(super) fn facts(class: &str, process: Pid) -> Option<WindowNow> {
    Some(WindowNow {
        raw: raw_window(class),
        process: ServingProcess::Process(process),
        program: process,
        ..window_now()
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
    script.window(window, facts(class, process));
    script.ancestor(window, Ancestor::Root, Some(NOTEPAD_TOP));
    script.ancestor(window, Ancestor::RootOwner, Some(NOTEPAD_TOP));
    if first {
        let program = if process == NOTEPAD { notepad() } else { None };
        script.program(process, program);
    }
    script.desktop(Some(DESKTOP));
}

pub(super) const IN_TREE: (WindowHandle, &str, Pid) = (TREE, "SysTreeView32", NOTEPAD);
pub(super) const IN_EDIT: (WindowHandle, &str, Pid) = (EDIT, "RichEditD2DPT", NOTEPAD);

/// The tree's client object, at its window's event ids.
pub(super) const CLIENT: HeldIds = HeldIds {
    event: Some(
        MsaaIds {
            window: TREE,
            object: objid::CLIENT,
            child: 0,
        }
        .event_ids(),
    ),
    held_child: 0,
};

pub(in crate::execute) struct Reader {
    pub(in crate::execute) worker: Worker<Apis>,
    asked: u64,
}

impl Reader {
    pub(in crate::execute) fn new() -> Self {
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

    pub(in crate::execute) fn script(&mut self) -> &mut Script {
        self.worker.platform.world()
    }

    /// Runs `steps` as one batch: every call scripted for it is made.
    #[track_caller]
    pub(in crate::execute) fn ask(&mut self, steps: Vec<Op>) -> Vec<StepOutcome> {
        self.ask_due(steps, None)
    }

    /// Runs `steps` as one batch of several a test scripts together: a call
    /// scripted for a later one may be unmade.
    #[track_caller]
    pub(super) fn ask_partly(&mut self, steps: Vec<Op>) -> Vec<StepOutcome> {
        let batch = Batch::new(steps, Vec::new()).expect("a well-formed batch");
        let Outcome::Ran(run) = self.run(batch, None) else {
            panic!("the steps ran");
        };
        run.finish()
    }

    /// Runs `steps` as one batch that brings Core's `verdicts`: every call
    /// scripted for it is made.
    #[track_caller]
    pub(super) fn ask_judged(
        &mut self,
        steps: Vec<Op>,
        verdicts: Vec<Verdict>,
    ) -> Vec<StepOutcome> {
        let batch = Batch::new(steps, verdicts).expect("a well-formed batch");
        let Outcome::Ran(run) = self.ran(batch, None) else {
            panic!("the steps ran");
        };
        run.finish()
    }

    /// Runs `steps` as one batch due by `deadline`: every call scripted for
    /// it is made.
    #[track_caller]
    pub(in crate::execute) fn ask_due(
        &mut self,
        steps: Vec<Op>,
        deadline: Option<Time>,
    ) -> Vec<StepOutcome> {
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
        let batch = Batch::new(steps, Vec::new()).expect("a well-formed batch");
        self.ran(batch, deadline)
    }

    /// Runs `batch`, due by `deadline`: every call scripted for it is made.
    #[track_caller]
    fn ran(&mut self, batch: Batch, deadline: Option<Time>) -> Outcome<ObjectId, FromOutpost> {
        let outcome = self.run(batch, deadline);
        assert!(
            self.worker.platform.world().done(),
            "{:?}",
            self.worker.platform
        );
        outcome
    }

    /// Runs `batch`, due by `deadline`.
    fn run(&mut self, batch: Batch, deadline: Option<Time>) -> Outcome<ObjectId, FromOutpost> {
        self.asked += 1;
        let run = Run::of_test(self.asked, batch)
            .due(deadline)
            .by_rules(crate::scripted::rules::rules());
        let job = Job::<_, FromOutpost>::Steps(run);
        self.worker.run(job, Names::new())
    }

    /// Keeps the tree's window, read with no property, and gives its name.
    pub(super) fn keep_tree(&mut self) -> ReaderNodeRef {
        self.script()
            .window(WindowHandle::of::<33>(), facts("SysTreeView32", NOTEPAD));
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
                window: WindowHandle::of::<33>(),
                object: objid::CLIENT,
                child: 5,
            },
            Ok::<_, CallError>(el("fruit")),
        );
        script.object_window(el("fruit"), Ok::<_, CallError>(TREE));
        place(script, IN_TREE, first);
    }
}

pub(super) fn node(done: &Done) -> ReaderNodeRef {
    let Done::Read(read) = done else {
        panic!("{done:?}");
    };
    read.node.clone()
}

/// The tree's window read through MSAA.
pub(super) fn tree() -> Subject<NodeRef> {
    Subject::<MsaaNodeRef>::window(TREE).into()
}

/// "Fruit", child 5 of the tree's client, for a step of any sort of subject.
pub(super) fn fruit<S: From<Subject<MsaaNodeRef>>>() -> S {
    Subject::<MsaaNodeRef>::event(
        MsaaIds {
            window: TREE,
            object: objid::CLIENT,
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

pub(super) fn is_one_of(subject: Subject<NodeRef>, known: ReaderNodeRef) -> Op {
    Op::IsOneOf(BatchStep::boxed(IsOneOf {
        subject,
        candidates: Candidates::Equal(known, Vec::new()),
    }))
}

/// A kept window is placed again, with no call into its application, as a
/// step judges it: its process was read already in the answer.
pub(super) fn replaces_tree(script: &mut Script, process: Pid) {
    script.window(WindowHandle::of::<33>(), facts("SysTreeView32", process));
    script.ancestor(WindowHandle::of::<33>(), Ancestor::Root, Some(NOTEPAD_TOP));
    script.ancestor(
        WindowHandle::of::<33>(),
        Ancestor::RootOwner,
        Some(NOTEPAD_TOP),
    );
    script.desktop(Some(DESKTOP));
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
    script.focused(&[uia::NATIVE_WINDOW], Ok::<_, CallError>(el("document")));
    script.caches("document", uia::NATIVE_WINDOW, &Value::I4(31));
    place(script, IN_EDIT, true);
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
        if entry.apis.uia.is_some() {
            let property = UiaProperty::of(entry.id).expect("read by UI Automation");
            let cache = cache_for(&[property]);
            let gone = Err::<ObjectId, _>(CallError::Gone(GoneBy::Check));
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
        // Fruit is a simple child, which is not asked what is inside it; an
        // object that is asked and gone is in `facts/focus_inside/tests.rs`.
        if msaa(entry.id).is_some_and(|read| {
            read.calls_the_object() && read != MsaaRead::Rule(ObjectRule::FocusInside)
        }) {
            place(reader.script(), IN_TREE, true);
            // A name or a value reads the role first, judged beside it.
            if matches!(
                msaa(entry.id),
                Some(MsaaRead::Rule(ObjectRule::Name | ObjectRule::Value))
            ) {
                let role = Ok::<_, CallError>(Value::I4(role::CLIENT));
                reader.script().field(el("fruit"), Field::Role, role);
            }
            let gone = Err::<Value, _>(CallError::Gone(GoneBy::Check));
            reader
                .script()
                .field(el("fruit"), first_field(msaa(entry.id)), gone);
            let outcomes = reader.ask(vec![read(Subject::from(&fruit), vec![entry.id])]);
            asked += 1;
            // The states, and a place by its role, take a failed call as 0, as
            // NVDA does (`NVDAObjects/IAccessible/__init__.py` 1044 to 1061 and
            // 1081 to 1086), so the object has none.
            if matches!(
                msaa(entry.id),
                Some(MsaaRead::Rule(
                    ObjectRule::States
                        | ObjectRule::PositionInSet
                        | ObjectRule::SetSize
                        | ObjectRule::Level
                ))
            ) {
                let [StepOutcome::Done(Done::Read(read))] = outcomes.as_slice() else {
                    panic!("{:?}: {outcomes:?}", entry.id);
                };
                let none = (entry.id == PropertyId::States).then(|| {
                    verbatim_model::property::PropertyValue::States(verbatim_model::StateSet::new())
                });
                let values = read.values.0.iter().map(|read| &read.value);
                assert_eq!(values.collect::<Vec<_>>(), [&Ok(none)], "{:?}", entry.id);
                continue;
            }
            assert_eq!(
                format!("{outcomes:?}"),
                "[NotThere(Object)]",
                "{:?}",
                entry.id
            );
        }
    }
    assert!(asked > 0);
}

/// The field an MSAA read of a property calls first: the role, for a rule that names
/// no other here.
fn first_field(read: Option<MsaaRead>) -> Field {
    match read {
        Some(MsaaRead::Rule(ObjectRule::Name)) => Field::Text(TextField::Name),
        Some(MsaaRead::Rule(ObjectRule::Value)) => Field::Text(TextField::Value),
        Some(MsaaRead::Rule(ObjectRule::States)) => Field::State,
        Some(MsaaRead::Row(MsaaRow::Text(field))) => Field::Text(field),
        Some(MsaaRead::Row(MsaaRow::Location)) => Field::Location,
        Some(MsaaRead::Rule(rule)) if rule.about().calls_the_object => Field::Role,
        other @ (None
        | Some(
            MsaaRead::Row(MsaaRow::OfWindow(_) | MsaaRow::Address) | MsaaRead::Rule(_),
        )) => {
            panic!("{other:?} calls no field")
        }
    }
}

/// Every UI Automation event kind's sender is read from its cache alone,
/// its runtime id with it, with no call into the application, so its read
/// is never gone nor refused: the platform answers only the calls scripted
/// here, and each kind's event is heard as that kind, so that one no arm of
/// [`uia_heard`]'s takes fails here. A followed property's change, which
/// is heard by no handler without its change, has tests of its own.
#[test]
fn no_event_kind_reads_its_sender_by_a_call() {
    let uia = EVENT_KINDS
        .iter()
        .filter(|kind| {
            matches!(
                source(**kind),
                KindSource::Uia(_)
                    | KindSource::UiaPropertyOf(_)
                    | KindSource::UiaNotification
                    | KindSource::UiaActiveTextPosition
            )
        })
        .filter(|kind| **kind != EventKind::UiaPropertyChanged);
    for kind in uia.copied() {
        let mut script = scripted();
        for property in uia_cache(kind) {
            script.world().caches("sender", property, &Value::Absent);
        }
        script
            .world()
            .caches("sender", uia::PROCESS_ID, &Value::I4(8120));
        script
            .world()
            .caches("sender", uia::NATIVE_WINDOW, &Value::I4(31));
        script
            .world()
            .caches("sender", uia::RUNTIME_ID, &Value::I4s(vec![42, 1]));
        // A progress bar's change is heard of one with a range value.
        if kind == EventKind::UiaProgress {
            let world = script.world();
            world.caches(
                "sender",
                uia::CONTROL_TYPE,
                &Value::I4(uia::control_type::PROGRESS_BAR),
            );
            world.caches("sender", uia::RANGE_VALUE, &Value::R8(1.0));
        }
        script.world().program(Pid::of::<8120>(), notepad());
        script.world().hung(WindowHandle::of::<31>(), false);
        script.world().now(Time(0));
        let brought = if kind == EventKind::UiaNotification {
            Brought::Notification {
                text: "Saved".to_owned(),
                kind: 2,
                processing: 1,
                activity: "save".to_owned(),
            }
        } else {
            Brought::Nothing
        };
        let heard = uia_heard(
            script.api(),
            kind,
            (el("sender"), None),
            brought,
            verbatim_protocol::peer::fixtures::TRACE,
        );
        assert_eq!(heard.map(|heard| heard.about.kind()), Ok(kind));
        assert!(script.world().done(), "{kind:?}: {script:?}");
    }
}
