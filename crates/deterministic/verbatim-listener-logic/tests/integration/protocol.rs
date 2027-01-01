//! The protocol's rules for the listener, as reducer tests: each test plays
//! Core, the callbacks, the registration thread and the workers, feeding the
//! listener their messages and asserting every effect whole.
//! No call is made and no world is read: what a worker's
//! calls find is the answer the test gives its job.

mod barriers;
mod keeping;
mod rig;
mod rig_checks;
mod rules;
mod telling;
mod workers;

use verbatim_model::class::Class;
use verbatim_model::objects::ElementKey;
use verbatim_model::objects::WindowRelation;
use verbatim_model::objects::{Probe, ProviderAnswer};
use verbatim_model::{Pid, WindowHandle};
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::batch::{
    BatchStep, Done, Op, Read, ReadSet, Results, StepOutcome, Subject, Vitals,
};
use verbatim_protocol::peer::fixtures::{self, request};
use verbatim_protocol::peer::walk_answers::ReaderNodeAnswer;
use verbatim_protocol::peer::window::{Active, Facet, InFront, TellWindow, Topmost, WindowFacts};
use verbatim_protocol::peer::{
    Answer, AppName, Cached, EventStamp, FromListener, Id, Keeper, ListenerResult, ListenerTell,
    NodeWindow, Outcome, ProcessKey, ProcessRun, Program, ProgramOf, PropertyReads, ReaderChecked,
    ReaderKept, ReaderNodeRef, ReaderRef, ReaderTold, ReaderUiaFocusTell, ReaderUiaTell, ServedBy,
    Spent, Token, Worked, WorkerId,
};
use verbatim_reader_process::rig::{Element, Given, unopened};
use verbatim_reading::event::{About, FoundEvent, PlacedElement, Said};
use verbatim_reading::run::Run;
use verbatim_rule_types::RulesGeneration;

use rig::{Listening, running};

type Did = verbatim_reader_process::rig::Did<FromListener>;

/// The plain slot's worker, opened at the start.
const PLAIN: u64 = 0;
/// The first application's workers.
const CHECK: u64 = 1;
const READING: u64 = 2;
/// The first to replace one.
const NEXT: u64 = 3;

const NOTEPAD: WindowHandle = WindowHandle::of::<30>();
/// Notepad's document, a child of its window.
const EDIT: WindowHandle = WindowHandle::of::<31>();
const TERMINAL: WindowHandle = WindowHandle::of::<40>();
const PROCESS: Pid = Pid::of::<8120>();
const RUN: ProcessRun = ProcessRun {
    pid: PROCESS,
    created: 1,
};
const KEY: ProcessKey = ProcessKey::Run(RUN);

/// A console's host, whose events name its client's windows.
const HOST: ProcessKey = ProcessKey::Run(ProcessRun {
    pid: Pid::of::<9000>(),
    created: 1,
});

/// The runtime id of the elements the tests' events name, unless one says
/// otherwise.
fn runtime_id() -> ElementKey {
    verbatim_protocol::peer::fixtures::element_key(&[42, 31])
}

/// The facts of `window`, whose root and root owner is `root`, a top-level
/// window in front with no owner. `window` stands as `window_is` says to
/// `root`, which is the foreground window and the active one.
fn facts(window: WindowHandle, root: WindowHandle, window_is: WindowRelation) -> Box<WindowFacts> {
    let process = verbatim_model::window::ServingProcess::Process(PROCESS);
    let facet = |handle: WindowHandle| Facet {
        handle,
        raw: fixtures::raw_window("Window"),
        process,
        thread: verbatim_model::ThreadId::new(8124).unwrap(),
    };
    Box::new(WindowFacts {
        window: facet(window),
        parent: None,
        root: facet(root),
        root_owner: facet(root),
        topmost: Topmost::Neither,
        foreground: Some(InFront {
            window: root,
            class: Class::of("Window"),
            process,
            window_is,
            root_owner_is: WindowRelation::Equal,
            same_root_owner: true,
        }),
        active: Some(Active {
            window: root,
            window_is,
        }),
        desktop: false,
    })
}

/// Top-level window `window` of the test's process, in front.
fn in_front(window: WindowHandle) -> Box<WindowFacts> {
    facts(window, window, WindowRelation::Equal)
}

/// The facts of Notepad's document, with Notepad in front, as a check finds
/// them.
fn edit_facts() -> Box<WindowFacts> {
    facts(EDIT, NOTEPAD, WindowRelation::Under)
}

/// Window `handle`, a child of Notepad's, as a check places an element in
/// it.
fn node_window(handle: WindowHandle) -> NodeWindow {
    NodeWindow {
        handle,
        top_level: NOTEPAD,
        root_owner: NOTEPAD,
        process: ServedBy::Process(KEY),
        program: ProgramOf::Owner(running(1)),
        thread: fixtures::thread(8124),
    }
}

/// The probe of `window` begun at `began_us`.
const fn probe(window: WindowHandle, began_us: u64) -> Probe {
    Probe {
        window,
        thread: verbatim_model::ThreadId::new(8124).unwrap(),
        answer: ProviderAnswer::Provider,
        began_us,
    }
}

/// The element the root keeps `n`th.
fn root(n: u64) -> Id {
    Id::mint(Keeper::Root, n)
}

/// The object `n` that worker `worker` keeps.
fn kept_by(worker: u64, n: u64) -> Id {
    Id::mint(Keeper::Worker(WorkerId::mint(worker)), n)
}

/// The element the root keeps `n`th, in `window`, as a message names it.
fn token_in(n: u64, window: WindowHandle) -> ReaderRef<Token> {
    ReaderRef::sent(root(n), Some(node_window(window)))
}

/// The same in Notepad's document.
fn token(n: u64) -> ReaderRef<Token> {
    token_in(n, EDIT)
}

/// `element` in the window `facts` are of, which Notepad serves and owns.
fn placed(element: &'static str, facts: Box<WindowFacts>) -> PlacedElement<Element> {
    let programs = (Some(named(KEY)), Some(named(KEY)));
    PlacedElement::of_test(unopened(element), facts, programs)
}

/// What a focus's check finds of the element `element` in Notepad's
/// document: its window and owner, the probe of its window begun at 0, that
/// it has the keyboard focus, and no element kept with its runtime id.
fn focus_found(about: &About, element: &'static str) -> FoundEvent<Element> {
    FoundEvent {
        rules: RulesGeneration::FIRST,
        about: about.clone(),
        runtime_id: runtime_id(),
        element: placed(element, edit_facts()),
        probe: Some(probe(EDIT, 0)),
        keyboard_focus: Some(Ok(true)),
        kept: Vec::new(),
    }
}

/// What a test expects told of a UI Automation event: the listener's tell
/// of it, by what it says.
struct Expected {
    said: Said,
    element: ReaderTold,
    cached: Cached,
    window: TellWindow,
    checked: ReaderChecked,
    process: ProcessKey,
    stamp: EventStamp,
}

impl From<Expected> for ListenerTell {
    fn from(expected: Expected) -> Self {
        let Expected {
            said,
            element,
            cached,
            window,
            checked,
            process,
            stamp,
        } = expected;
        match said {
            Said::Focus => {
                let ReaderTold::Element { token, runtime_id } = element else {
                    panic!("a focus whose element is not kept is not told");
                };
                Self::UiaFocus(ReaderUiaFocusTell {
                    token,
                    runtime_id,
                    cached,
                    window: window.expect("a focus's window").expect("a focus's window"),
                    checked,
                    process,
                    stamp,
                })
            }
            Said::Uia(event) => {
                let tell = ReaderUiaTell {
                    event,
                    element,
                    cached,
                    window,
                    process,
                    stamp,
                };
                Self::Uia { tell, checked }
            }
            Said::Terminal => unreachable!("the listener tells no terminal's change"),
        }
    }
}

/// The event `about` told of the program `process`, on the element kept
/// `n`th, as [`focus_found`] found it, with `kept`.
fn focus_told(about: &About, process: ProcessKey, n: u64, kept: ReaderKept) -> Expected {
    Expected {
        said: about.said.clone(),
        element: ReaderTold::Element {
            token: token(n),
            runtime_id: runtime_id(),
        },
        cached: Cached::default(),
        window: Ok(Some(edit_facts())),
        checked: ReaderChecked {
            probe: Some(probe(EDIT, 0)),
            keyboard_focus: Some(Ok(true)),
            kept,
            worked: job_worked(),
        },
        process,
        stamp: about.stamp(),
    }
}

/// No element kept with an event's runtime id.
fn none_kept() -> ReaderKept {
    ReaderKept::from_iter([])
}

fn event(tell: impl Into<ListenerTell>) -> Did {
    Did::Sent(FromListener::Event {
        rules: RulesGeneration::FIRST,
        tell: Box::new(tell.into()),
    })
}

/// The program `key`, by the name its reader read with it.
fn named(key: ProcessKey) -> Program {
    let name = match key {
        ProcessKey::Run(run) if run.pid == PROCESS => "notepad",
        HOST => "conhost",
        ProcessKey::Run(_) => "other",
        ProcessKey::Unopenable(_) => "",
    };
    Program {
        key,
        name: AppName::of(name),
    }
}

fn process(key: ProcessKey) -> Did {
    Did::Sent(FromListener::Process(key))
}

/// Every worker job's figures, as the tests' workers give them.
fn job_worked() -> Worked {
    fixtures::worked(1, 2, 3)
}

/// An answer no worker job gave.
fn answer(number: u64, result: ListenerResult) -> Did {
    answer_spent(number, result, Spent::NoWorker)
}

fn answer_spent(number: u64, result: ListenerResult, spent: Spent) -> Did {
    let outcome = Outcome::Result(result);
    let number = request(number);
    Did::Sent(FromListener::Answer(Answer {
        number,
        outcome,
        spent,
    }))
}

/// A request of steps ended as `outcome`.
fn ended(number: u64, outcome: Outcome<Results>) -> Did {
    Did::Sent(fixtures::listener(fixtures::ended(
        request(number),
        outcome,
    )))
}

/// A request of steps answered with `steps`, by a worker's job.
fn results(number: u64, steps: Vec<StepOutcome>) -> Did {
    let steps = ListenerResult::Steps(Results { steps });
    answer_spent(number, steps, Spent::Worker(job_worked()))
}

fn pong(number: u64, abandoned: u32) -> Did {
    let vitals = Vitals { abandoned };
    answer(number, ListenerResult::Pong(vitals))
}

fn idle(number: u64) -> Did {
    answer(number, ListenerResult::Idle)
}

/// What the first event of Notepad's process brings: the application's two
/// workers start, the process is told, and the event's calls are given.
fn first_event(key: ProcessKey) -> [Did; 4] {
    [
        Did::Started(CHECK),
        Did::Started(READING),
        process(key),
        Did::Gave(CHECK, Given::Check),
    ]
}

/// A read of `token`.
fn read(token: &ReaderRef<Token>) -> Op {
    Op::Read(BatchStep::boxed(Read {
        subject:
            Subject::<verbatim_protocol::peer::CoreRef<verbatim_protocol::peer::UiaNode>>::from(
                token.clone(),
            )
            .into(),
        set: ReadSet::new(),
    }))
}

/// A worker's read of the object it keeps as `id`, in Notepad's document,
/// which reads no property.
fn node_read(id: Id) -> Done {
    Done::Read(ReaderNodeAnswer {
        node: ReaderNodeRef::Uia(ReaderRef::sent(id, Some(node_window(EDIT)))),
        values: PropertyReads::default(),
    })
}

/// Answers a read on worker `worker` with its object `n`, kept for it.
fn read_by(run: &mut Run, worker: u64, n: u64) -> StepOutcome {
    let id = kept_by(worker, n);
    run.answer_kept(StepOutcome::Done(node_read(id)), &[id], true);
    StepOutcome::Done(node_read(id))
}

/// One focus event of Notepad, checked and told, kept as the root's first
/// element.
fn focused() -> Listening {
    let mut listening = Listening::started(&[]);
    let about = listening.uia(EventKind::UiaFocus, "focus");
    assert_eq!(listening.did(), first_event(KEY));
    listening.check(CHECK, (&about, "focus"), &[], &[]);
    listening.checked(CHECK, focus_found(&about, "focus"));
    let told = focus_told(&about, KEY, 0, none_kept());
    assert_eq!(listening.did(), [event(told)]);
    listening
}
