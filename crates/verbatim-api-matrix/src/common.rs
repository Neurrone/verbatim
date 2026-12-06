//! What the matrix's tests share: mockapp started over the matrix's
//! fixture, a worker on the test's own thread, and a worker on a thread of
//! its own for a test that abandons it while its call is held.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{ChildStdin, Command, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError, mpsc};
use std::time::Duration;

use verbatim_model::WindowHandle;
use verbatim_model::batch::WindowOf;
use verbatim_model::peer::Bound;
use verbatim_model::peer::batch::{
    Ancestors, Batch, BatchStep, Caret, Done, Op, Point, Read, ReadText, Redirect, Related,
    Relation, StepOutcome, StepPlace, Subject, WalkEnd,
};
use verbatim_model::peer::fixtures::request;
use verbatim_model::peer::ids::NamesIds;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::request::MsaaIds;
use verbatim_model::{Backend, Role, State, StateSet, TextDetails, TextUnit};
use verbatim_reader_rules_rewrite::arena::Names;
use verbatim_reader_rules_rewrite::crew::WorkerId;
use verbatim_reader_rules_rewrite::run::Run;
use verbatim_reader_rules_rewrite::worker::{Job, Outcome, Worker};
use verbatim_reader_windows::events::Hearing;
use verbatim_reader_windows::platform::{CallsOnly, Element, WinPlatform};
use verbatim_reader_windows::worker::{Lease, ToWorker, spawn};
use verbatim_uia::Mta;

/// The longest a test waits for mockapp to answer.
const WAIT: Duration = Duration::from_secs(10);

/// The class of mockapp's host window.
const HOST_CLASS: &str = "VerbatimMockAppWindow";

/// The client area's object id, `OBJID_CLIENT`.
pub const CLIENT: i32 = -4;

/// Held by each test for its whole run, so that the tests run one at a
/// time: a process whose threads connect to UI Automation providers at
/// once can hang or crash as it exits (`books/dev/src/reference/uia-bugs.md`,
/// "A process that used UIA can hang or crash as it exits"), and mockapp's
/// `hold` holds the next call of any client, which another test's would be.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// The matrix's turn, for the length of one test.
fn turn() -> MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A mockapp over the matrix's fixture (`fixtures/focus.json`), its window
/// hidden: ended when dropped, so a failed test leaves no window behind.
pub struct MockApp {
    child: std::process::Child,
    stdin: ChildStdin,
    lines: mpsc::Receiver<String>,
    window: WindowHandle,
    api: Api,
    _turn: MutexGuard<'static, ()>,
}

impl MockApp {
    /// Starts mockapp's provider for `api`, and waits until it answers.
    /// It holds the matrix's turn until dropped.
    ///
    /// # Panics
    ///
    /// When mockapp is not built beside this test, or does not start.
    pub fn start(api: Api) -> Self {
        let turn = turn();
        let exe = mockapp_exe();
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/focus.json");
        let mut child = Command::new(&exe)
            .arg("--fixture")
            .arg(fixture)
            .arg("--backend")
            .arg(match api {
                Api::Uia => "uia",
                Api::Msaa => "msaa",
            })
            .arg("--title")
            .arg("Matrix Window")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap_or_else(|error| panic!("mockapp ({}) did not start: {error}", exe.display()));
        let stdin = child.stdin.take().expect("mockapp's stdin is piped");
        let stdout = child.stdout.take().expect("mockapp's stdout is piped");
        let (lines, read) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { return };
                if lines.send(line.trim().to_owned()).is_err() {
                    return;
                }
            }
        });
        let mut app = Self {
            child,
            stdin,
            lines: read,
            window: WindowHandle(0),
            api,
            _turn: turn,
        };
        app.expect("ready");
        let windows = verbatim_win32::window::top_level_windows(app.child.id());
        let hosts: Vec<isize> = windows
            .iter()
            .copied()
            .filter(|window| verbatim_win32::window::window_class_name(*window) == HOST_CLASS)
            .collect();
        let [window] = hosts.as_slice() else {
            panic!("mockapp has the host windows {hosts:?} among {windows:?}, not one");
        };
        app.window = WindowHandle::from(*window);
        if api == Api::Msaa {
            // The client area answers as Windows' own does, with the
            // window object as its parent, as every real one does.
            app.apply("client-identity");
        }
        app
    }

    /// Its window.
    pub const fn window(&self) -> WindowHandle {
        self.window
    }

    /// Applies a stdin command, which mockapp must acknowledge as applied.
    pub fn apply(&mut self, command: &str) {
        self.write(command);
        self.expect("applied");
    }

    /// Holds the next provider call made to mockapp until [`Self::release`].
    pub fn hold(&mut self) {
        self.apply("hold");
    }

    /// Waits for the call [`Self::hold`] holds to begin: the evidence that
    /// a client is in it. Returns the provider method held.
    pub fn held(&self) -> String {
        let line = self.line();
        line.strip_prefix("held ").map_or_else(
            || panic!("mockapp said {line:?}, not a held call"),
            str::to_owned,
        )
    }

    /// Lets the held call go on.
    pub fn release(&mut self) {
        self.apply("release");
    }

    fn write(&mut self, line: &str) {
        writeln!(self.stdin, "{line}")
            .and_then(|()| self.stdin.flush())
            .unwrap_or_else(|error| panic!("mockapp did not take {line:?}: {error}"));
    }

    fn line(&self) -> String {
        self.lines
            .recv_timeout(WAIT)
            .unwrap_or_else(|error| panic!("mockapp said nothing within {WAIT:?}: {error}"))
    }

    fn expect(&self, expected: &str) {
        let line = self.line();
        assert_eq!(line, expected, "mockapp's line");
    }
}

impl Drop for MockApp {
    fn drop(&mut self) {
        let killed = self.child.kill();
        let ended = self.child.wait();
        if !std::thread::panicking() {
            killed.unwrap_or_else(|error| panic!("mockapp could not be ended: {error}"));
            ended.unwrap_or_else(|error| panic!("mockapp could not be reaped: {error}"));
        }
    }
}

/// mockapp's executable, in the nearest folder above this test's own that
/// holds one: the profile's folder, where `cargo build -p mockapp` builds
/// it.
fn mockapp_exe() -> PathBuf {
    let test = std::env::current_exe().expect("the test's own path");
    test.ancestors()
        .map(|folder| folder.join("mockapp.exe"))
        .find(|exe| exe.is_file())
        .unwrap_or_else(|| {
            panic!(
                "no mockapp.exe above {}: run `cargo build -p mockapp` first",
                test.display()
            )
        })
}

/// A worker on the test's thread, in the multithreaded apartment, which
/// runs each batch as one job and then releases everything its answer
/// named, so that each test ends with the worker's arena empty.
pub struct Reader {
    worker: Option<Worker<WinPlatform<CallsOnly>>>,
}

impl Reader {
    /// A worker that keeps nothing yet.
    pub fn new() -> Self {
        let mta = Mta::join().expect("the thread joins the apartment");
        let hearing = quiet(&mta);
        let platform = WinPlatform::new(mta, CallsOnly, hearing).expect("a platform");
        Self {
            worker: Some(Worker::new(WorkerId(1), platform)),
        }
    }

    fn worker(&mut self) -> &mut Worker<WinPlatform<CallsOnly>> {
        self.worker.as_mut().expect("held until dropped")
    }

    /// Runs `steps` as one batch, keeping what their answers name until
    /// [`Self::release`].
    pub fn keep(&mut self, steps: Vec<Op>) -> Vec<StepOutcome> {
        let job = Job::Steps(Run::new(request(1), Bound::Open, batch(steps)));
        match self.worker().run(job, Names::new()) {
            Outcome::Ran(run) => run.finish(),
            outcome => panic!("a batch's job gave {outcome:?}"),
        }
    }

    /// Releases what `outcomes` name, and checks that the worker keeps
    /// nothing after.
    pub fn release(&mut self, outcomes: &mut Vec<StepOutcome>) {
        let mut ids = Vec::new();
        outcomes.names_ids(&mut |named| ids.push(named.id()));
        self.worker()
            .run(Job::Release(ids, Vec::new()), Names::new());
        assert_eq!(self.worker().kept(), 0, "the worker's arena after the test");
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            worker.end().end().leave();
        }
    }
}

/// The provider API a test calls through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Api {
    /// UI Automation.
    Uia,
    /// MSAA.
    Msaa,
}

impl Api {
    const fn backend(self) -> Backend {
        match self {
            Self::Uia => Backend::Uia,
            Self::Msaa => Backend::Msaa,
        }
    }
}

/// A child of the fixture's window, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Child {
    /// The text field, named, described, with two lines of text.
    Notes,
    /// The slider, valued.
    Level,
    /// The group, with no name, value, description or state.
    Bare,
}

impl Child {
    /// Its id in the fixture.
    const fn id(self) -> &'static str {
        match self {
            Self::Notes => "notes",
            Self::Level => "level",
            Self::Bare => "bare",
        }
    }

    /// Its MSAA child id, and how many siblings UI Automation's title bar
    /// element and the fixture's earlier children put before it.
    const fn place(self) -> (i32, u8) {
        match self {
            Self::Notes => (1, 1),
            Self::Level => (2, 2),
            Self::Bare => (3, 3),
        }
    }
}

/// `steps` as a batch, each run when the ones it names are done.
/// A shared client whose callbacks hand their events to no one, for a
/// worker that registers nothing.
fn quiet(mta: &Mta) -> Hearing {
    Hearing::new(mta, std::sync::Arc::new(|_| {})).expect("a shared client")
}

fn batch(steps: Vec<Op>) -> Batch {
    let steps = steps
        .into_iter()
        .map(|op| BatchStep { op, when: None })
        .collect();
    Batch::new(steps).expect("a batch the model accepts")
}

/// The steps that reach `child`, and the subject that names it after them:
/// under UI Automation the window's first child, then its next siblings;
/// under MSAA the client area's child id, with no step.
pub fn reach(app: &MockApp, child: Child) -> (Vec<Op>, Subject) {
    let (child_id, siblings) = child.place();
    match app.api {
        Api::Msaa => (
            Vec::new(),
            Subject::Msaa {
                ids: MsaaIds {
                    window: app.window(),
                    object: CLIENT,
                    child: child_id,
                },
                redirect: Redirect::No,
            },
        ),
        Api::Uia => {
            let first = Op::from(Related {
                subject: window(app),
                relation: Relation::FirstChild,
                set: Vec::new(),
            });
            let mut steps = vec![first];
            for of in 0..siblings {
                steps.push(Op::from(Related {
                    subject: item(of),
                    relation: Relation::NextSibling,
                    set: Vec::new(),
                }));
            }
            (steps, item(siblings))
        }
    }
}

/// The node a list step at `place` answered first.
const fn item(place: u8) -> Subject {
    Subject::Item {
        of: StepPlace(place),
        index: 0,
    }
}

/// The window's own object, hidden as it is.
pub const fn window(app: &MockApp) -> Subject {
    Subject::Window {
        which: WindowOf::Handle(app.window()),
        backend: app.api.backend(),
        visible: false,
    }
}

/// A read of `subject`'s `set`.
pub fn read(subject: Subject, set: &[PropertyId]) -> Op {
    Op::from(Read {
        subject,
        set: set.to_vec(),
    })
}

/// A walk up from `subject` to the top, reading each ancestor's name and
/// role.
pub fn ancestors(subject: Subject) -> Op {
    Op::from(Ancestors {
        subject,
        until: Vec::new(),
        depth: 4,
        include_subject: false,
        verdicts: Vec::new(),
        set: vec![PropertyId::Name, PropertyId::Role],
    })
}

/// What `op` answers for `child`, reached by [`reach`], the worker's
/// arena empty after.
pub fn answer(app: &MockApp, child: Child, op: impl FnOnce(Subject) -> Op) -> StepOutcome {
    let mut reader = Reader::new();
    let (mut steps, subject) = reach(app, child);
    steps.push(op(subject));
    let mut outcomes = reader.keep(steps);
    reader.release(&mut outcomes);
    outcomes.pop().expect("the step's outcome")
}

/// The value `child`'s read of `id` gives.
pub fn property(app: &MockApp, child: Child, id: PropertyId) -> Option<PropertyValue> {
    let mut reader = Reader::new();
    let (mut steps, subject) = reach(app, child);
    steps.push(read(subject, &[id]));
    let mut outcomes = reader.keep(steps);
    let node = match outcomes.last() {
        Some(StepOutcome::Done(Done::Read(node))) => node,
        other => panic!("not a read's answer: {other:?}"),
    };
    let answer = node.values.answer(id);
    let value = answer
        .unwrap_or_else(|| panic!("the read named no {id:?}: {node:?}"))
        .value
        .clone();
    reader.release(&mut outcomes);
    value
}

/// The node `child` is, reached by [`reach`] in a job before, under UI
/// Automation; its MSAA ids under MSAA, which name it with no job.
/// Gives the job's outcomes too, which name what the worker keeps.
fn reached(
    app: &MockApp,
    child: Child,
    run: impl FnOnce(Vec<Op>) -> Vec<StepOutcome>,
) -> (Subject, Vec<StepOutcome>) {
    let (steps, subject) = reach(app, child);
    if steps.is_empty() {
        return (subject, Vec::new());
    }
    let outcomes = run(steps);
    let subject = match outcomes.last() {
        Some(StepOutcome::Done(Done::Related(nodes))) => match nodes.as_slice() {
            [node] => Subject::Node(node.node.clone()),
            nodes => panic!("{child:?} was reached as {nodes:?}"),
        },
        other => panic!("{child:?} was not reached: {other:?}"),
    };
    (subject, outcomes)
}

/// What `op` answers for `child` once it has gone where it stands: its
/// parent still lists it, and every call on it fails as on an object
/// that is gone. The worker's arena is empty after.
pub fn after_gone(app: &mut MockApp, child: Child, op: impl FnOnce(Subject) -> Op) -> StepOutcome {
    let mut reader = Reader::new();
    let (subject, mut kept) = reached(app, child, |steps| reader.keep(steps));
    app.apply(&format!("disconnect {}", child.id()));
    let mut outcomes = reader.keep(vec![op(subject)]);
    reader.release(&mut kept);
    reader.release(&mut outcomes);
    outcomes.pop().expect("the step's outcome")
}

/// What a worker on a thread of its own answers for `op` on `child` when
/// the root lets go of its lease while mockapp holds the first provider
/// call `op` makes, as a hung application holds it: the provider method
/// held, and the step's outcome.
pub fn hung(
    app: &mut MockApp,
    child: Child,
    op: impl FnOnce(Subject) -> Op,
) -> (String, StepOutcome) {
    let (lease, leased) = Lease::new();
    let (to, jobs) = mpsc::channel();
    let (answers, answered) = mpsc::channel();
    let send = move |_: WorkerId, outcome: Outcome<Element>| {
        answers.send(outcome).expect("the test waits");
    };
    let hearing = quiet(&Mta::join().expect("the apartment"));
    let platform = (CallsOnly, hearing);
    let thread = spawn(WorkerId(2), platform, leased, jobs, send).expect("a worker thread");
    let run = |steps: Vec<Op>| {
        let job = Job::Steps(Run::new(request(1), Bound::Open, batch(steps)));
        to.send(ToWorker::Job(job, Names::new()))
            .expect("the worker waits");
        match answered.recv_timeout(WAIT).expect("the worker answers") {
            Outcome::Ran(run) => run.finish(),
            other => panic!("a batch's job gave {other:?}"),
        }
    };
    let (subject, _reached) = reached(app, child, run);
    app.hold();
    let job = Job::Steps(Run::new(request(2), Bound::Open, batch(vec![op(subject)])));
    to.send(ToWorker::Job(job, Names::new()))
        .expect("the worker waits");
    let held = app.held();
    drop(lease);
    app.release();
    let outcome = match answered.recv_timeout(WAIT).expect("the worker answers") {
        Outcome::Ran(run) => run.finish().pop().expect("the step's outcome"),
        other => panic!("a batch's job gave {other:?}"),
    };
    to.send(ToWorker::End(Outcome::Done))
        .expect("the worker waits");
    thread.join().expect("the worker ends");
    (held, outcome)
}

/// The shell's taskbar (`Shell_TrayWnd`), a real application's window:
/// it holds the matrix's turn while kept.
pub struct Taskbar {
    window: WindowHandle,
    _turn: MutexGuard<'static, ()>,
}

impl Taskbar {
    /// The taskbar of this desktop.
    ///
    /// # Panics
    ///
    /// When the desktop has none.
    pub fn find() -> Self {
        let turn = turn();
        let class: Vec<u16> = "Shell_TrayWnd".encode_utf16().chain([0]).collect();
        // SAFETY: a null-terminated class name, which outlives the call,
        // and no title.
        let found = unsafe {
            windows::Win32::UI::WindowsAndMessaging::FindWindowW(
                windows::core::PCWSTR(class.as_ptr()),
                windows::core::PCWSTR::null(),
            )
        };
        let window = found.expect("the desktop has a taskbar");
        Self {
            window: WindowHandle::from(window.0 as isize),
            _turn: turn,
        }
    }

    /// Its window's own object through `api`.
    pub const fn subject(&self, api: Api) -> Subject {
        Subject::Window {
            which: WindowOf::Handle(self.window),
            backend: api.backend(),
            visible: true,
        }
    }
}

/// The caret of `subject`'s text, with its character offset.
pub fn caret(subject: Subject) -> Op {
    Op::from(Caret {
        subject,
        adopt: None,
        char_offset: true,
    })
}

/// The first two lines of `subject`'s text.
pub fn lines(subject: Subject) -> Op {
    Op::from(ReadText {
        subject,
        at: Point::Start,
        movement: None,
        unit: TextUnit::Line,
        count: 2,
        details: TextDetails::NONE,
        whole: false,
        trim: false,
        char_offset: false,
    })
}

/// The values a read answered, in its set's order.
///
/// # Panics
///
/// When the step did not answer a read.
pub fn values(outcome: &StepOutcome) -> Vec<Option<PropertyValue>> {
    match outcome {
        StepOutcome::Done(Done::Read(node)) => node
            .values
            .0
            .iter()
            .map(|answer| answer.value.clone())
            .collect(),
        other => panic!("not a read's answer: {other:?}"),
    }
}

/// The values of each ancestor a walk answered, nearest first, and where
/// it ended.
///
/// # Panics
///
/// When the step did not answer a walk.
pub fn ancestry(outcome: &StepOutcome) -> (Vec<Vec<Option<PropertyValue>>>, WalkEnd) {
    match outcome {
        StepOutcome::Done(Done::Ancestors(ancestry)) => (
            ancestry
                .ancestors
                .iter()
                .map(|node| {
                    node.values
                        .0
                        .iter()
                        .map(|answer| answer.value.clone())
                        .collect()
                })
                .collect(),
            ancestry.end,
        ),
        other => panic!("not a walk's answer: {other:?}"),
    }
}

/// A string's value.
#[expect(
    clippy::unnecessary_wraps,
    reason = "compared with a read's answer, which may be none"
)]
pub fn text(text: &str) -> Option<PropertyValue> {
    Some(PropertyValue::Text(text.to_owned()))
}

/// A role's value.
#[expect(
    clippy::unnecessary_wraps,
    reason = "compared with a read's answer, which may be none"
)]
pub const fn role(role: Role) -> Option<PropertyValue> {
    Some(PropertyValue::Role(role))
}

/// The value of a set of `states`.
#[expect(
    clippy::unnecessary_wraps,
    reason = "compared with a read's answer, which may be none"
)]
pub fn states(states: &[State]) -> Option<PropertyValue> {
    let set = states
        .iter()
        .fold(StateSet::new(), |set, state| set.with(*state));
    Some(PropertyValue::States(set))
}
