//! What the matrix's tests share: mockapp started over the matrix's
//! fixture, a worker on a thread of its own the test hands jobs to, and a
//! product's worker on a thread of its own for a test that abandons it
//! while its call is held.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{ChildStdin, Command, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError, mpsc};
use std::time::Duration;

use verbatim_live::reader::events::{self, Hearing, Registering};
use verbatim_live::reader::platform::{Element, WinApis, WinPlatform, end, worker};
use verbatim_live::reader::worker::{Done, Lease, ToWorker, spawn};
use verbatim_model::WindowHandle;
use verbatim_model::objects::{FollowGroup, MsaaIds};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, State, StateSet, TextDetails, TextUnit};
use verbatim_protocol::peer::Follow;
use verbatim_protocol::peer::batch::{
    Ancestors, Batch, Caret, ComparePoints, Done as StepDone, Earlier, Op, Point, PointOf, Read,
    ReadSet, ReadText, Redirect, Related, Relation, SelectionEdge, StepOutcome, StepPlace, Subject,
    WalkEnd,
};
use verbatim_protocol::peer::fixtures::request;
use verbatim_protocol::peer::ids::{
    BaselineRef, MsaaNodeRef, NamesIds, NodeRef, TextNodeRef, UiaNodeRef,
};
use verbatim_protocol::peer::{FromOutpost, PropertyRead, RequestNumber};
use verbatim_reader_rules_rewrite::arena::Names;
use verbatim_reader_rules_rewrite::crew::WorkerId;
use verbatim_reader_rules_rewrite::execute::Segment;
use verbatim_reader_rules_rewrite::platform::{Abandoned, ReadsBy, Runs};
use verbatim_reader_rules_rewrite::registration::FollowHeard;
use verbatim_reader_rules_rewrite::registration::Following;
use verbatim_reader_rules_rewrite::role::FollowRegistered;
use verbatim_reader_rules_rewrite::run::{Opened, Run};
use verbatim_reader_rules_rewrite::worker::{OpenedFollow, Opening, OutpostJob, Worker};
use verbatim_uia_rops::counting;
use verbatim_win32::threads::{MayBlock, Mta};

/// A job of an outpost's worker, the only reader the matrix runs.
pub type Job = verbatim_reader_rules_rewrite::worker::Job<Element, FromOutpost>;

/// What an outpost's worker's job gave.
pub type Outcome = verbatim_reader_rules_rewrite::worker::Outcome<Element, FromOutpost>;

/// Where an outpost's callbacks hand what they heard.
pub type Deliver = events::Deliver<FollowHeard<Element>>;

/// The longest a test waits for mockapp to answer.
pub const WAIT: Duration = Duration::from_secs(10);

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
        Self::start_over(api, "focus.json")
    }

    /// The same over the fixture of real Win32 controls
    /// (`fixtures/native.json`): a list view of three items and a tree
    /// view whose first item is expanded, read by MSAA through comctl32's
    /// own implementation and the controls' messages.
    pub fn start_native() -> Self {
        Self::start_over(Api::Msaa, "native.json")
    }

    /// The same over a host whose client area answers MSAA's client role
    /// and has no children (`fixtures/client.json`), as a generic client
    /// such as a hidden frame does (`docs/design/live-focus.md`, section
    /// 13.7).
    pub fn start_client() -> Self {
        Self::start_over(Api::Msaa, "client.json")
    }

    fn start_over(api: Api, fixture: &str) -> Self {
        let turn = turn();
        let exe = mockapp_exe();
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join(fixture);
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

    /// The child window of the class `class` in its window, among its
    /// children from the top of their order.
    pub fn native(&self, class: &str) -> WindowHandle {
        use verbatim_win32::window::{related, window_class_name};
        use windows::Win32::UI::WindowsAndMessaging::{GW_CHILD, GW_HWNDNEXT};
        let mut child = related(isize::from(self.window), GW_CHILD);
        while let Some(window) = child {
            if window_class_name(window) == class {
                return WindowHandle::from(window);
            }
            child = related(window, GW_HWNDNEXT);
        }
        panic!("mockapp made no {class} window");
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

    /// Has mockapp make a hidden top-level window of the system's `STATIC`
    /// class on a thread of its own, which UI Automation reads through its
    /// own proxy for the class, not through mockapp's provider, and gives
    /// its handle.
    pub fn thread_window(&mut self) -> isize {
        self.write("thread-window");
        let line = self.line();
        line.strip_prefix("thread-window ")
            .and_then(|handle| handle.parse().ok())
            .unwrap_or_else(|| panic!("mockapp said {line:?}, not its thread's window"))
    }

    /// Destroys `window`, one [`Self::thread_window`] made, as its close
    /// button does, once mockapp says it is gone.
    pub fn close(&mut self, window: isize) {
        self.apply(&format!("close-thread-window {window}"));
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

/// A job given to an [`OnWorker`], with the way what it gave comes back.
enum Given {
    /// A job whose outcome and the count of objects kept after come back.
    Kept(Job, mpsc::Sender<(Outcome, usize)>),
    /// A batch's steps, each segment answered by its driver in place of
    /// the platform's choice, with the worker's thread counting the
    /// instructions of each program it runs (`verbatim_uia_rops::counting`,
    /// which counts per thread): its outcome and those counts come back.
    Driven(Run, Driver, mpsc::Sender<(Outcome, Vec<Option<u32>>)>),
}

/// What answers each segment of a driven batch ([`OnWorker::run_driven`]).
pub type Driver =
    Box<dyn for<'a> FnMut(&mut WinPlatform, Segment<'a, WinApis>) -> Result<(), Abandoned> + Send>;

/// A worker on a thread of its own where blocking is allowed, in the
/// multithreaded apartment, as a reader's are: the test's thread hands it
/// each job and waits for what it gave, and how many objects it keeps
/// after.
pub struct OnWorker {
    jobs: Option<mpsc::Sender<Given>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl OnWorker {
    /// A worker that keeps nothing yet, running its steps by plain calls,
    /// as an outpost's worker does under `--classic-uia`, its calls
    /// written to `recorder`.
    ///
    /// # Panics
    ///
    /// When its thread cannot start or join the apartment.
    pub fn start(recorder: &'static verbatim_recording::recorder::Recorder) -> Self {
        let (jobs, received) = mpsc::channel::<Given>();
        let thread = MayBlock::spawn("verbatim-matrix-worker", move |may_block| {
            let mta = Mta::join().expect("the thread joins the apartment");
            // Held for the thread's life, so its calls are always made.
            let (_lease, leased) = Lease::new();
            let platform =
                worker(mta, Runs::Outpost(ReadsBy::Calls), leased, recorder).expect("a platform");
            let mut worker = Worker::new(WorkerId::mint(1), platform, may_block.clone());
            while let Ok(given) = received.recv() {
                match given {
                    Given::Kept(job, answer) => {
                        let outcome = worker.run(job, Names::new());
                        let _ = answer.send((outcome, worker.kept()));
                    }
                    Given::Driven(run, mut drive, answer) => {
                        counting::start();
                        let outcome = worker.steps_by(run, Names::new(), |platform, segment| {
                            drive(platform, segment)
                        });
                        let _ = answer.send((outcome, counting::stop()));
                    }
                }
            }
            end(worker.end()).leave();
        });
        Self {
            jobs: Some(jobs),
            thread: Some(thread.expect("the worker's thread")),
        }
    }

    /// Runs `job` on the worker, and says what it gave and how many
    /// objects the worker keeps after.
    ///
    /// # Panics
    ///
    /// When the worker's thread has ended.
    pub fn run(&self, job: Job) -> (Outcome, usize) {
        let (answer, answered) = mpsc::channel();
        let jobs = self.jobs.as_ref().expect("held until dropped");
        jobs.send(Given::Kept(job, answer))
            .expect("the worker runs");
        answered.recv().expect("the worker answers")
    }

    /// Runs `run`'s steps on the worker, each segment answered by `drive`,
    /// with its thread counting the instructions of each program the job
    /// runs, and says what it gave and, in order, each program's count
    /// (`verbatim_uia_rops::counting::stop`).
    ///
    /// # Panics
    ///
    /// When the worker's thread has ended.
    pub fn run_driven(&self, run: Run, drive: Driver) -> (Outcome, Vec<Option<u32>>) {
        let (answer, answered) = mpsc::channel();
        let jobs = self.jobs.as_ref().expect("held until dropped");
        jobs.send(Given::Driven(run, drive, answer))
            .expect("the worker runs");
        answered.recv().expect("the worker answers")
    }
}

impl Drop for OnWorker {
    fn drop(&mut self) {
        drop(self.jobs.take());
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
            && !std::thread::panicking()
        {
            panic!("the worker's thread panicked");
        }
    }
}

/// A worker on a thread of its own ([`OnWorker`]), which runs each batch
/// as one job and then releases everything its answer named, so that each
/// test ends with the worker's arena empty; and the process's registration
/// thread, whose registrations' callbacks share its hearing, made on the
/// test's thread, in the apartment.
pub struct Reader {
    worker: OnWorker,
    hearing: Option<Hearing<FollowHeard<Element>>>,
    registering: Option<Registering<FromOutpost>>,
    answers: mpsc::Receiver<FollowRegistered>,
    mta: Option<Mta>,
}

impl Reader {
    /// A worker that keeps nothing yet, and registers nothing.
    pub fn new() -> Self {
        Self::hearing(quiet)
    }

    /// A worker that keeps nothing yet, whose registrations' callbacks hand
    /// what they heard to `deliver`.
    pub fn delivering(deliver: Deliver) -> Self {
        Self::hearing(|mta| {
            Hearing::new(mta, deliver, verbatim_recording::recorder::unrecorded())
                .expect("a shared client")
        })
    }

    fn hearing(hearing: impl FnOnce(&Mta) -> Hearing<FollowHeard<Element>>) -> Self {
        let mta = Mta::join().expect("the thread joins the apartment");
        let hearing = hearing(&mta);
        let (answered, answers) = mpsc::channel();
        let registering = Registering::start(&hearing, move |registered| {
            // The test may have stopped waiting.
            let _ = answered.send(registered);
        })
        .expect("the registration thread starts");
        Self {
            worker: OnWorker::start(verbatim_recording::recorder::unrecorded()),
            hearing: Some(hearing),
            registering: Some(registering),
            answers,
            mta: Some(mta),
        }
    }

    /// Has the registration thread register what a follow's job found, as
    /// the shell does; its one answer comes to [`Self::answers`].
    pub fn registers(&self, opened: Outcome) {
        self.registering().register(registering(opened));
    }

    /// The registration thread's answers, in the order asked.
    pub const fn answers(&self) -> &mpsc::Receiver<FollowRegistered> {
        &self.answers
    }

    /// The same, waiting for its answer.
    pub fn register(&self, opened: Outcome) -> FollowRegistered {
        self.registers(opened);
        self.answers
            .recv_timeout(WAIT)
            .expect("the registration thread answers")
    }

    /// Has the registration thread remove the follow `number`'s
    /// registrations.
    pub fn unregister(&self, number: RequestNumber) {
        self.registering().unregister(number);
    }

    fn registering(&self) -> &Registering<FromOutpost> {
        self.registering.as_ref().expect("held until dropped")
    }

    /// Runs `job` on the worker.
    pub fn run(&mut self, job: Job) -> Outcome {
        self.worker.run(job).0
    }

    /// Runs `steps` as one batch, keeping what their answers name until
    /// [`Self::release`].
    pub fn keep(&mut self, steps: Vec<Op>) -> Vec<StepOutcome> {
        let job = Job::Steps(Run::new(request(1), None, batch(steps)));
        match self.worker.run(job).0 {
            Outcome::Ran(run) => run.finish(),
            outcome @ (Outcome::Own(_) | Outcome::Done | Outcome::Abandoned(_)) => {
                panic!("a batch's job gave {outcome:?}")
            }
        }
    }

    /// Releases what `outcomes` name, and checks that the worker keeps
    /// nothing after.
    pub fn release(&mut self, outcomes: &mut Vec<StepOutcome>) {
        self.release_all(&mut [outcomes]);
    }

    /// Releases what each of `sets` names, and checks that the worker
    /// keeps nothing after.
    pub fn release_all(&mut self, sets: &mut [&mut Vec<StepOutcome>]) {
        let mut ids = Vec::new();
        for outcomes in sets.iter_mut() {
            outcomes.names_ids(&mut |named| ids.push(named.id()));
        }
        let (_, kept) = self.worker.run(Job::Release(ids, Vec::new()));
        assert_eq!(kept, 0, "the worker's arena after the test");
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        if let Some(registering) = self.registering.take() {
            registering.end();
        }
        drop(self.hearing.take());
        if let Some(mta) = self.mta.take() {
            mta.leave();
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
    /// `window`'s own object through this API.
    fn window(self, window: WindowHandle) -> Subject<NodeRef> {
        match self {
            Self::Uia => Subject::<UiaNodeRef>::window(window).into(),
            Self::Msaa => Subject::<MsaaNodeRef>::window(window).into(),
        }
    }
}

/// How a step names a child the matrix reached: under UI Automation the
/// first node an earlier list step answered, or the element the worker
/// keeps; under MSAA the object by its ids. Each makes a new subject per
/// step, of any node, a text's or an act's; a text step is asked only of
/// an element.
#[derive(Clone, Debug)]
pub enum Reached {
    /// The first node of the answer of the step at this place.
    Item(StepPlace),
    /// An element the worker keeps.
    Element(UiaNodeRef),
    /// An MSAA object, by its ids.
    Object(MsaaIds),
}

impl Reached {
    /// A subject naming it as an element, for a text step or an act.
    ///
    /// # Panics
    ///
    /// When it is an MSAA object, which has no text a step reads.
    #[must_use]
    pub fn text(&self) -> Subject<TextNodeRef> {
        match self {
            Self::Item(place) => Subject::earlier(Earlier::fixture(*place, Some(0))),
            Self::Element(node) => Subject::from(node),
            Self::Object(ids) => panic!("a text step of the MSAA object {ids:?}"),
        }
    }
}

impl From<Reached> for Subject<NodeRef> {
    fn from(reached: Reached) -> Self {
        match reached {
            Reached::Item(place) => Self::earlier(Earlier::fixture(place, Some(0))),
            Reached::Element(node) => Subject::<UiaNodeRef>::from(&node).into(),
            Reached::Object(ids) => Subject::<MsaaNodeRef>::event(ids, Redirect::No).into(),
        }
    }
}

impl From<Reached> for Subject<TextNodeRef> {
    fn from(reached: Reached) -> Self {
        reached.text()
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
    pub const fn id(self) -> &'static str {
        match self {
            Self::Notes => "notes",
            Self::Level => "level",
            Self::Bare => "bare",
        }
    }

    /// Its MSAA child id, and how many siblings UI Automation's title bar
    /// element and the fixture's earlier children put before it.
    pub const fn place(self) -> (i32, u8) {
        match self {
            Self::Notes => (1, 1),
            Self::Level => (2, 2),
            Self::Bare => (3, 3),
        }
    }
}

/// A shared client whose callbacks hand their events to no one, for a
/// worker that registers nothing.
fn quiet(mta: &Mta) -> Hearing<FollowHeard<Element>> {
    Hearing::new(
        mta,
        std::sync::Arc::new(|_| {}),
        verbatim_recording::recorder::unrecorded(),
    )
    .expect("a shared client")
}

/// `steps` as a batch, each run when the ones it names are done.
pub fn batch(steps: Vec<Op>) -> Batch {
    Batch::new(steps).expect("a batch the model accepts")
}

/// The steps that reach `child`, and how a step names it after them:
/// under UI Automation the window's first child, then its next siblings;
/// under MSAA the client area's child id, with no step.
pub fn reach(app: &MockApp, child: Child) -> (Vec<Op>, Reached) {
    let (child_id, siblings) = child.place();
    match app.api {
        Api::Msaa => (
            Vec::new(),
            Reached::Object(MsaaIds {
                window: app.window(),
                object: CLIENT,
                child: child_id,
            }),
        ),
        Api::Uia => {
            let first = Op::from(Related {
                subject: window(app),
                relation: Relation::FirstChild,
                set: ReadSet::new(),
            });
            let mut steps = vec![first];
            for of in 0..siblings {
                steps.push(Op::from(Related {
                    subject: Reached::Item(StepPlace(of)).into(),
                    relation: Relation::NextSibling,
                    set: ReadSet::new(),
                }));
            }
            (steps, Reached::Item(StepPlace(siblings)))
        }
    }
}

/// The window's own object, through its API.
pub fn window(app: &MockApp) -> Subject<NodeRef> {
    app.api.window(app.window())
}

/// A read of `subject`'s `set`.
pub fn read(subject: impl Into<Subject<NodeRef>>, set: &[PropertyId]) -> Op {
    Op::from(Read {
        subject: subject.into(),
        set: ReadSet::of(set),
    })
}

/// The step to `subject`'s `relation`, reading each node's name.
pub fn related(subject: impl Into<Subject<NodeRef>>, relation: Relation) -> Op {
    Op::from(Related {
        subject: subject.into(),
        relation,
        set: ReadSet::of(&[PropertyId::Name]),
    })
}

/// The names of the nodes a relation's step answered.
///
/// # Panics
///
/// When the step did not answer a relation, or a name's read failed.
pub fn related_names(outcome: &StepOutcome) -> Vec<Option<PropertyValue>> {
    match outcome {
        StepOutcome::Done(StepDone::Related(nodes)) => nodes
            .iter()
            .flat_map(|node| node.values.0.iter().map(read_value))
            .collect(),
        other @ (StepOutcome::Done(_)
        | StepOutcome::Refused(_)
        | StepOutcome::NotThere(_)
        | StepOutcome::Failed(_)
        | StepOutcome::Skipped) => panic!("not a relation's answer: {other:?}"),
    }
}

/// What `op` answers on its own, the worker's arena empty after.
pub fn answer_alone(op: Op) -> StepOutcome {
    let mut reader = Reader::new();
    let mut outcomes = reader.keep(vec![op]);
    reader.release(&mut outcomes);
    outcomes.pop().expect("the step's outcome")
}

/// A walk up from `subject` to the top, reading each ancestor's name and
/// role.
pub fn ancestors(subject: impl Into<Subject<NodeRef>>) -> Op {
    Op::from(Ancestors {
        subject: subject.into(),
        until: Vec::new(),
        depth: 4,
        include_subject: false,
        verdicts: Vec::new(),
        set: ReadSet::of(&[PropertyId::Name, PropertyId::Role]),
    })
}

/// What `calls` answers on a platform of its own, made on a thread of its
/// own in the apartment where blocking is allowed, as a worker's is: the
/// cells that check how one call's error is decoded make the call
/// directly, with no step between it and the test. Every object `calls`
/// makes is released on that thread before it ends.
///
/// # Panics
///
/// When the thread cannot start, join the apartment or make a client, or
/// `calls` panics.
pub fn on_platform<T: Send + 'static>(
    calls: impl FnOnce(&mut WinPlatform) -> T + Send + 'static,
) -> T {
    let thread = MayBlock::spawn("verbatim-matrix-platform", move |_| {
        let mta = Mta::join().expect("the thread joins the apartment");
        let (lease, leased) = Lease::new();
        let mut platform = worker(
            mta,
            Runs::Outpost(ReadsBy::Calls),
            leased,
            verbatim_recording::recorder::unrecorded(),
        )
        .expect("a platform");
        let answer = calls(&mut platform);
        end(platform).leave();
        drop(lease);
        answer
    })
    .expect("the platform's thread");
    thread.join().expect("the platform's thread ends")
}

/// What `op` answers for `child`, reached by [`reach`], the worker's
/// arena empty after.
pub fn answer(app: &MockApp, child: Child, op: impl FnOnce(Reached) -> Op) -> StepOutcome {
    let mut reader = Reader::new();
    let (mut steps, subject) = reach(app, child);
    steps.push(op(subject));
    let mut outcomes = reader.keep(steps);
    reader.release(&mut outcomes);
    outcomes.pop().expect("the step's outcome")
}

/// The value `child`'s read of `id` gives; a failed read is no value
/// the matrix expects, so it panics.
pub fn property(app: &MockApp, child: Child, id: PropertyId) -> Option<PropertyValue> {
    let (steps, subject) = reach(app, child);
    property_after(steps, subject, id)
}

/// The MSAA object of child id `child` of `window`'s client area.
pub const fn msaa_child(window: WindowHandle, child: i32) -> Reached {
    Reached::Object(MsaaIds {
        window,
        object: CLIENT,
        child,
    })
}

/// The value the read of `id` of `subject` gives, after `steps`.
pub fn property_after(
    mut steps: Vec<Op>,
    subject: impl Into<Subject<NodeRef>>,
    id: PropertyId,
) -> Option<PropertyValue> {
    let mut reader = Reader::new();
    steps.push(read(subject, &[id]));
    let mut outcomes = reader.keep(steps);
    let node = match outcomes.last() {
        Some(StepOutcome::Done(StepDone::Read(node))) => node,
        other => panic!("not a read's answer: {other:?}"),
    };
    let answer = node.values.answer(id);
    let value = answer
        .unwrap_or_else(|| panic!("the read named no {id:?}: {node:?}"))
        .value
        .clone();
    reader.release(&mut outcomes);
    value.unwrap_or_else(|why| panic!("the read of {id:?} failed: {why:?}"))
}

/// The node `child` is, reached by [`reach`] in a job before, under UI
/// Automation; its MSAA ids under MSAA, which name it with no job.
/// Gives the job's outcomes too, which name what the worker keeps.
pub fn reached(
    app: &MockApp,
    child: Child,
    run: impl FnOnce(Vec<Op>) -> Vec<StepOutcome>,
) -> (Reached, Vec<StepOutcome>) {
    let (steps, subject) = reach(app, child);
    if steps.is_empty() {
        return (subject, Vec::new());
    }
    let outcomes = run(steps);
    let subject = match outcomes.last() {
        Some(StepOutcome::Done(StepDone::Related(nodes))) => match nodes.as_slice() {
            [node] => match &node.node {
                NodeRef::Uia(element) => Reached::Element(element.clone()),
                other @ (NodeRef::Msaa(_) | NodeRef::Window(_)) => {
                    panic!("{child:?} was reached as {other:?}, not an element")
                }
            },
            nodes => panic!("{child:?} was reached as {nodes:?}"),
        },
        other => panic!("{child:?} was not reached: {other:?}"),
    };
    (subject, outcomes)
}

/// What `op` answers for `child` once it has gone where it stands: its
/// parent still lists it, and every call on it fails as on an object
/// that is gone. The worker's arena is empty after.
pub fn after_gone(app: &mut MockApp, child: Child, op: impl FnOnce(Reached) -> Op) -> StepOutcome {
    let mut reader = Reader::new();
    let (subject, mut kept) = reached(app, child, |steps| reader.keep(steps));
    app.apply(&format!("disconnect {}", child.id()));
    let mut outcomes = reader.keep(vec![op(subject)]);
    reader.release_all(&mut [&mut kept, &mut outcomes]);
    outcomes.pop().expect("the step's outcome")
}

/// What a job of ten steps answers on a worker on a thread of its own when
/// the root lets go of its lease while mockapp holds the first provider
/// call of its second step, as a hung application holds it: the provider
/// method held, and the second step's outcome. Its first step reads the
/// desktop window's client object, which makes no call into mockapp; the
/// second is `op` on `child`, and so are the eight after it. The first call
/// after the held one is refused by the gate, which stops the run there,
/// with no answer for the refusal
/// (`books/dev/src/reference/crates/verbatim-reader-windows.md`, "Workers"):
/// the held
/// step's outcome is `None` when that call was its own, and its answer
/// when the held call was its last.
pub fn hung(
    app: &mut MockApp,
    child: Child,
    op: impl Fn(Reached) -> Op,
) -> (String, Option<StepOutcome>) {
    let (held, outcome) = abandoned(app, child, |_, subject| {
        let mut steps = vec![read(desktop_client(), &[PropertyId::Name])];
        steps.extend((0..9).map(|_| op(subject.clone())));
        Job::Steps(Run::new(request(2), None, batch(steps)))
    });
    let Outcome::Abandoned(run) = outcome else {
        panic!("a batch's job gave {outcome:?}, not a stop at a refused call");
    };
    let mut outcomes = run.finish().into_iter();
    let first = outcomes.next().expect("the first step's outcome");
    assert!(
        matches!(first, StepOutcome::Done(StepDone::Read(_))),
        "the first step, before the hold: {first:?}"
    );
    let second = outcomes.next();
    let after: Vec<StepOutcome> = outcomes.collect();
    assert!(
        after.is_empty(),
        "no step after the held one is answered: {after:?}"
    );
    (held, second)
}

/// What `job` gives on a worker on a thread of its own when the root lets
/// go of its lease while mockapp holds the job's first provider call: the
/// provider method held, and the job's outcome. `job` is made once
/// `child` is reached, given a way to run jobs before it on the worker.
pub fn abandoned(
    app: &mut MockApp,
    child: Child,
    job: impl FnOnce(&dyn Fn(Job) -> Outcome, Reached) -> Job,
) -> (String, Outcome) {
    let (lease, leased) = Lease::new();
    let (to, jobs) = mpsc::channel();
    let (answers, answered) = mpsc::channel();
    let send = move |_: WorkerId, done: Done<FromOutpost>| match done {
        Done::Ran(outcome, _) => answers.send(outcome).expect("the test waits"),
        Done::Unstarted(error) => panic!("the worker did not start: {error}"),
    };
    let thread = spawn(
        WorkerId::mint(2),
        Runs::Outpost(ReadsBy::Calls),
        leased,
        jobs,
        send,
        verbatim_recording::recorder::unrecorded(),
    )
    .expect("a worker thread");
    let run = |job: Job| {
        to.send(verbatim_recording::recorder::unrecorded().send(ToWorker::Job(job, Names::new())))
            .expect("the worker waits");
        answered.recv_timeout(WAIT).expect("the worker answers")
    };
    let steps = |steps: Vec<Op>| match run(Job::Steps(Run::new(request(1), None, batch(steps)))) {
        Outcome::Ran(run) => run.finish(),
        other @ (Outcome::Own(_) | Outcome::Done | Outcome::Abandoned(_)) => {
            panic!("a batch's job gave {other:?}")
        }
    };
    let (subject, _reached) = reached(app, child, steps);
    let job = job(&run, subject);
    app.hold();
    to.send(verbatim_recording::recorder::unrecorded().send(ToWorker::Job(job, Names::new())))
        .expect("the worker waits");
    let held = app.held();
    drop(lease);
    app.release();
    let outcome = answered.recv_timeout(WAIT).expect("the worker answers");
    to.send(verbatim_recording::recorder::unrecorded().send(ToWorker::End(Outcome::Done)))
        .expect("the worker waits");
    thread.join().expect("the worker ends");
    (held, outcome)
}

/// The desktop window's client object, which a read makes no call into
/// mockapp for.
fn desktop_client() -> Reached {
    Reached::Object(MsaaIds {
        window: WindowHandle::from(verbatim_win32::window::desktop_window()),
        object: CLIENT,
        child: 0,
    })
}

/// One pass of a caret key's wait on `subject`'s text, as Core's caret job
/// asks it: the caret, then where the selection's start and end lie against
/// the selection `from` held before the key, then the caret's line.
pub fn caret_pass(subject: &dyn Fn() -> Subject<TextNodeRef>, from: &BaselineRef) -> Vec<Op> {
    let caret_at = |of| Point::Of(StepPlace(0), of);
    let compared = |of, end| {
        Op::from(ComparePoints {
            subject: subject(),
            point: caret_at(of),
            than: Point::Baseline {
                baseline: from.clone(),
                end,
            },
        })
    };
    vec![
        caret(subject()),
        compared(PointOf::SelectionStart, SelectionEdge::Start),
        compared(PointOf::SelectionEnd, SelectionEdge::End),
        Op::from(ReadText {
            subject: subject(),
            at: caret_at(PointOf::Caret),
            movement: None,
            unit: TextUnit::Line,
            count: 1,
            details: TextDetails::NONE,
            whole: false,
            trim: false,
            char_offset: false,
        }),
    ]
}

/// The baseline a caret step's answer holds.
pub fn baseline(outcome: &StepOutcome) -> BaselineRef {
    let StepOutcome::Done(StepDone::Caret(at)) = outcome else {
        panic!("not a caret's answer: {outcome:?}");
    };
    at.held.clone()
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
    #[expect(unsafe_code, reason = "FindWindowW takes a raw class name")]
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
    pub fn subject(&self, api: Api) -> Subject<NodeRef> {
        api.window(self.window)
    }
}

/// The caret of `subject`'s text, with its character offset.
pub fn caret(subject: impl Into<Subject<TextNodeRef>>) -> Op {
    Op::from(Caret {
        subject: subject.into(),
        char_offset: true,
    })
}

/// The first two lines of `subject`'s text.
pub fn lines(subject: impl Into<Subject<TextNodeRef>>) -> Op {
    Op::from(ReadText {
        subject: subject.into(),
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

/// A property's value as read, failing the test for a read that failed in
/// the application, which no matrix case expects.
fn read_value(read: &PropertyRead) -> Option<PropertyValue> {
    match &read.value {
        Ok(value) => value.clone(),
        Err(why) => panic!("{:?}'s read failed: {why:?}", read.id),
    }
}

/// The values a read answered, in its set's order.
///
/// # Panics
///
/// When the step did not answer a read, or a property's read failed.
pub fn values(outcome: &StepOutcome) -> Vec<Option<PropertyValue>> {
    match outcome {
        StepOutcome::Done(StepDone::Read(node)) => node.values.0.iter().map(read_value).collect(),
        other @ (StepOutcome::Done(_)
        | StepOutcome::Refused(_)
        | StepOutcome::NotThere(_)
        | StepOutcome::Failed(_)
        | StepOutcome::Skipped) => panic!("not a read's answer: {other:?}"),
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
        StepOutcome::Done(StepDone::Ancestors(ancestry)) => (
            ancestry
                .ancestors
                .iter()
                .map(|node| node.values.0.iter().map(read_value).collect())
                .collect(),
            ancestry.end,
        ),
        other @ (StepOutcome::Done(_)
        | StepOutcome::Refused(_)
        | StepOutcome::NotThere(_)
        | StepOutcome::Failed(_)
        | StepOutcome::Skipped) => panic!("not a walk's answer: {other:?}"),
    }
}

/// A count's value.
#[expect(
    clippy::unnecessary_wraps,
    reason = "compared with a read's answer, which may be none"
)]
pub const fn count(count: u32) -> Option<PropertyValue> {
    Some(PropertyValue::Count(count))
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

/// The request number of a follow's job and its registration.
pub const FOLLOW: u64 = 5;

/// The node `subject` names, as a job run by `run` reads it under MSAA,
/// with the job's outcomes, which name what the worker keeps; under UI
/// Automation [`reached`] names a node already.
pub fn node_of(
    run: &mut dyn FnMut(Vec<Op>) -> Vec<StepOutcome>,
    subject: &Reached,
) -> (NodeRef, Vec<StepOutcome>) {
    if let Reached::Element(node) = subject {
        return (node.clone().into(), Vec::new());
    }
    let outcomes = run(vec![read(subject.clone(), &[PropertyId::Name])]);
    let node = match outcomes.last() {
        Some(StepOutcome::Done(StepDone::Read(read))) => read.node.clone(),
        other => panic!("{subject:?} was not read: {other:?}"),
    };
    (node, outcomes)
}

/// The job that finds what a follow of `node`, an element, for the base
/// group's events registers on.
pub fn follow(node: &NodeRef) -> Job {
    let NodeRef::Uia(element) = node else {
        panic!("a follow names an element, not {node:?}");
    };
    let follow = Follow::of(element, FollowGroup::Base);
    Job::Own(OutpostJob::Open(Opening::new(request(FOLLOW), follow)))
}

/// The registration of what a follow's job found.
pub fn registering(outcome: Outcome) -> Following<Element> {
    let Outcome::Own(OpenedFollow {
        number,
        opened: Ok(Opened { elements, group }),
    }) = outcome
    else {
        panic!("the follow's job gave {outcome:?}");
    };
    Following {
        number,
        elements,
        group,
    }
}
