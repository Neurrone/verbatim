//! How a worker's MSAA call held in the application ends when it is
//! cancelled through COM (`verbatim_live::reader::worker::cancel`): at its
//! abandonment, again every 50 ms after, and at the reader's clean end,
//! each through the cancel functions and through the real reader shell;
//! and what enabling cancellation costs each call.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use verbatim_live::reader::worker::cancel::{CancelWake, Cancelling, WorkerThread, end_all};
use verbatim_live::reader::worker::{InTurn, Lease, Posted, ToWorker, spawn};
use verbatim_model::property::PropertyId;
use verbatim_protocol::peer::fixtures::{TRACE, request};
use verbatim_protocol::peer::{FromOutpost, Time};
use verbatim_reader_rules_rewrite::arena::Names;
use verbatim_reader_rules_rewrite::crew::WorkerId;
use verbatim_reader_rules_rewrite::platform::{ReadsBy, Runs};
use verbatim_reader_rules_rewrite::run::Run;
use verbatim_reader_rules_rewrite::shell::Item;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::unrecorded;

use crate::common::{
    Api, CLIENT, Child, Job, MockApp, Outcome, WAIT, batch, msaa_child, never_unstarted, read,
};
use crate::messages::object;

/// How soon a cancelled call's job answers: a cancel ends a call through
/// a proxy within a millisecond, and a call needing a second cancel within
/// one interval of re-cancels more (`RECANCEL`).
const ENDS_WITHIN: Duration = Duration::from_millis(100);

/// How long a test waits for a call no cancel has ended, which shows it is
/// still held: four times [`ENDS_WITHIN`].
const STILL_HELD: Duration = Duration::from_millis(400);

/// How long a worker whose held call was released may take to end, so that
/// one that never does fails its test inside a test's 10 seconds.
const ENDED_WITHIN: Duration = Duration::from_secs(5);

/// A product worker on a thread of its own whose job's call mockapp holds:
/// the job reads the name of mockapp's text field, an object the worker
/// kept from a job before.
struct HeldCall {
    app: MockApp,
    thread: WorkerThread,
    lease: Lease,
    jobs: mpsc::Sender<Posted<FromOutpost>>,
    /// Each job's outcome, and when it was answered.
    answered: mpsc::Receiver<(Instant, Outcome)>,
    /// The provider method held.
    method: String,
}

impl HeldCall {
    /// The worker, its job's call held. The job before reads the text
    /// field's `set`: with none, the object's proxy is still unused when
    /// the held call is made.
    fn start(set: &[PropertyId]) -> Self {
        let mut app = MockApp::start(Api::Msaa);
        let (lease, leased) = Lease::new();
        let (jobs, taken) = mpsc::channel();
        let (answers, answered) = mpsc::channel();
        let done = move |told: verbatim_reader_rules_rewrite::shell::Item<
            verbatim_live::reader::platform::Element,
            FromOutpost,
        >,
                         _: &InTurn<'_>| {
            // A panic is logged as a defect; no answer comes, which fails the
            // wait.
            if let Item::Completed(_, outcome, _) = told {
                let _ = answers.send((Instant::now(), outcome));
            }
        };
        let runs = Runs::Outpost(ReadsBy::Calls);
        let thread = spawn(
            WorkerId::mint(2),
            runs,
            leased,
            taken,
            (done, never_unstarted),
            unrecorded(),
        )
        .expect("a worker thread");
        let notes = msaa_child(app.window(), Child::Notes.place().0);
        let send = |job: Job| {
            jobs.send(Posted::Stamped(Box::new(unrecorded().send(
                verbatim_recording::recorder::route::Route::RootToWorker(1),
                ToWorker::job(WorkerId::mint(1), job, Names::new()),
            ))))
            .expect("the worker waits");
        };
        send(Job::Steps(Run::new(
            request(1),
            None,
            batch(vec![read(notes, set)]),
            TRACE,
        )));
        let (_, Outcome::Ran(first)) = answered.recv_timeout(WAIT).expect("the worker answers")
        else {
            panic!("the text field was not read");
        };
        let kept = object(first.finish().first().expect("the read's outcome"));
        app.hold();
        let name = read(&kept, &[PropertyId::Name]);
        send(Job::Steps(Run::new(
            request(2),
            None,
            batch(vec![name]),
            TRACE,
        )));
        let method = app.held();
        Self {
            app,
            thread,
            lease,
            jobs,
            answered,
            method,
        }
    }

    /// The root abandons the worker: its lease dropped and its call
    /// cancelled at once, then, when `again`, every `RECANCEL` after, as
    /// the reader's main thread cancels it. Gives how long after the first
    /// cancel the job answered, or none within [`STILL_HELD`].
    fn abandoned(&mut self, again: bool) -> Option<Duration> {
        let origin = Instant::now();
        let now = || Time(u64::try_from(origin.elapsed().as_micros()).expect("a short test"));
        drop(std::mem::replace(&mut self.lease, Lease::new().0));
        let mut cancelling = Cancelling::begin(&self.thread, now());
        loop {
            let left = STILL_HELD.checked_sub(origin.elapsed())?;
            let wait = if again {
                let wake = CancelWake::at(now(), [&cancelling]);
                let due = cancelling.at(&self.thread, wake);
                Duration::from_micros(due.0.saturating_sub(now().0)).min(left)
            } else {
                left
            };
            match self.answered.recv_timeout(wait) {
                Ok((at, _)) => return Some(at.duration_since(origin)),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => panic!("the worker ended unanswered"),
            }
        }
    }

    /// Lets mockapp's held call go, and ends the worker.
    fn end(self) {
        let Self {
            mut app,
            thread,
            lease,
            jobs,
            answered,
            ..
        } = self;
        app.release();
        drop(lease);
        // As a reader's clean end ends it.
        drop(jobs);
        // The worker holds the answers' only sender, so they end with its
        // thread, whether or not its job had answered before.
        let ended = loop {
            if let Err(ended) = answered.recv_timeout(ENDED_WITHIN) {
                break ended;
            }
        };
        assert_eq!(
            ended,
            mpsc::RecvTimeoutError::Disconnected,
            "the released worker did not end within {ENDED_WITHIN:?}"
        );
        thread.join().expect("the worker ends, not unwound");
    }
}

/// An abandoned worker's call through a proxy already used is ended by
/// the cancel made at its abandonment, and its job answers within
/// [`ENDS_WITHIN`]; with no cancel it is still held after [`STILL_HELD`].
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn an_abandoned_workers_call_ends_at_its_cancel() {
    let mut held = HeldCall::start(&[PropertyId::Name]);
    // A read's first call is the role, which every read makes.
    assert_eq!(held.method, "AccRole");
    let ended = held.abandoned(false);
    held.end();
    let ended = ended.expect("the job answered");
    println!("RESULT answered {ended:?} after the cancel");
    assert!(ended < ENDS_WITHIN, "answered {ended:?} after the cancel");
}

/// A proxy's first call is two COM calls, `accParent` then the one asked
/// for, and the first cancel ends only the first: with no cancel after it
/// the call is still held after [`STILL_HELD`], and cancelled again every
/// `RECANCEL` it ends within [`ENDS_WITHIN`].
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_call_the_first_cancel_does_not_end_ends_at_the_next() {
    let mut once = HeldCall::start(&[]);
    assert_eq!(once.method, "AccParent");
    let after_one = once.abandoned(false);
    once.end();
    assert_eq!(after_one, None, "one cancel ended the call");
    let mut again = HeldCall::start(&[]);
    assert_eq!(again.method, "AccParent");
    let ended = again.abandoned(true);
    again.end();
    let ended = ended.expect("the job answered");
    println!("RESULT answered {ended:?} after the first of the cancels");
    assert!(
        ended < ENDS_WITHIN,
        "answered {ended:?} after the first cancel"
    );
}

/// At the reader's clean end every worker's lease is dropped and its
/// channel closed, and its call cancelled until its thread ends: the held call's job
/// answers within [`ENDS_WITHIN`], and the thread ends too, though the
/// release of the object it kept is a call the held application answers
/// only once cancelled.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn at_the_clean_end_a_workers_held_call_ends() {
    for set in [&[PropertyId::Name][..], &[]] {
        let held = HeldCall::start(set);
        let HeldCall {
            mut app,
            thread,
            lease,
            jobs,
            answered,
            method,
        } = held;
        drop(lease);
        // As a reader's clean end ends it.
        drop(jobs);
        let origin = Instant::now();
        // On a thread of its own, so that a call no cancel ends fails the
        // test within a bound rather than holding it.
        let (ending, ended) = mpsc::channel();
        let _ending = std::thread::spawn(move || {
            end_all(vec![thread]);
            let _ = ending.send(origin.elapsed());
        });
        let joined = ended.recv_timeout(STILL_HELD);
        app.release();
        let joined = joined.unwrap_or_else(|_| panic!("{method}: the thread was still running"));
        let (at, _) = answered
            .try_recv()
            .expect("the job answered before the end");
        let ended = at.duration_since(origin);
        println!("RESULT {method}: answered {ended:?}, the thread ended {joined:?}");
        assert!(
            ended < ENDS_WITHIN,
            "{method}: answered {ended:?} after the end began"
        );
        assert!(
            joined < ENDS_WITHIN * 2,
            "{method}: the thread ended {joined:?} after"
        );
    }
}

/// What enabling cancellation costs each MSAA call through a proxy: 1,000
/// `accName` reads of mockapp's window's client object on a thread that
/// enabled it and on one that did not, in turn, six rounds each. Each
/// thread reads through its own proxy. Run in a release build:
/// `cargo test --release -p verbatim-api-matrix -- --ignored msaa::facts::enabling`.
/// Measured on the x64 development machine in three release runs (Claude,
/// 2026-12-20): medians of 99 to 106 ms without and 117 to 128 ms with,
/// 18 to 26 microseconds a call, about a fifth; pinned below half again.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn enabling_cancellation_costs_each_call_little() {
    let app = MockApp::start(Api::Msaa);
    let window = isize::from(app.window());
    let (without, with) = with_and_without(move || {
        let object = verbatim_ia2::Accessible::of_event(window, CLIENT, 0).expect("the object");
        move || {
            let _ = object
                .text_field(verbatim_ia2::TextField::Name)
                .expect("its name");
        }
    });
    drop(app);
    assert!(
        with < without * 3 / 2,
        "enabled cancellation took {with:?} against {without:?}"
    );
}

/// What enabling cancellation costs each UI Automation read, as
/// [`enabling_cancellation_costs_each_call_little`] measures an MSAA call:
/// 1,000 reads of the name of mockapp's window's element through UI
/// Automation's client, each thread with a client of its own. Measured on
/// the x64 development machine in three release runs (Claude,
/// 2026-12-20): medians of 85 to 92 ms without and 88 to 90 ms with, no
/// cost beyond the runs' noise of a few microseconds a read; pinned below
/// half again.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn enabling_cancellation_costs_each_ui_automation_read_little() {
    let app = MockApp::start(Api::Uia);
    let window = isize::from(app.window());
    let (without, with) = with_and_without(move || {
        let uia = verbatim_uia::Uia::new().expect("a client");
        let handle = windows::Win32::Foundation::HWND(std::ptr::with_exposed_provenance_mut(
            window.cast_unsigned(),
        ));
        #[expect(unsafe_code, reason = "UI Automation's client is called directly")]
        // SAFETY: a live client and the window's handle.
        let element = unsafe { uia.client().ElementFromHandle(handle) }.expect("the element");
        move || {
            let _ = &uia;
            #[expect(unsafe_code, reason = "UI Automation's element is called directly")]
            // SAFETY: a live element of the client's.
            let _ = unsafe { element.CurrentName() }.expect("its name");
        }
    });
    drop(app);
    assert!(
        with < without * 3 / 2,
        "enabled cancellation took {with:?} against {without:?}"
    );
}

/// The medians of six rounds of 1,000 reads each on a thread that did not
/// enable cancellation and on one that did, in turn, each thread in the
/// apartment making its reader with `make` and reading once before the
/// count; printed with the cost per read.
fn with_and_without<R: FnMut()>(
    make: impl Fn() -> R + Copy + Send + 'static,
) -> (Duration, Duration) {
    let reads = |enabled: bool| {
        std::thread::spawn(move || {
            let mta = verbatim_win32::threads::Mta::join().expect("the apartment");
            if enabled {
                verbatim_win32::cancel::enable_call_cancellation().expect("enabled");
            }
            let mut read = make();
            read();
            let begun = Instant::now();
            for _ in 0..1_000 {
                read();
            }
            let took = begun.elapsed();
            drop(read);
            mta.leave();
            took
        })
        .join()
        .expect("the reads")
    };
    let mut disabled = Vec::new();
    let mut enabled = Vec::new();
    for _ in 0..6 {
        disabled.push(reads(false));
        enabled.push(reads(true));
    }
    disabled.sort();
    enabled.sort();
    let median = |taken: &[Duration]| (taken[2] + taken[3]) / 2;
    let (without, with) = (median(&disabled), median(&enabled));
    println!(
        "RESULT 1,000 reads: without {disabled:?}, median {without:?}; with {enabled:?}, median {with:?}"
    );
    let per_call = with.saturating_sub(without) / 1_000;
    println!("RESULT the cost per read: {per_call:?}");
    (without, with)
}

/// The argument that runs a shell test as its own child, the shell's
/// process: `shell-child:<pipe in>:<pipe out>:<mockapp's window>`.
const SHELL_CHILD: &str = "shell-child:";

/// How long a reader's clean end takes, a held call cancelled until its
/// worker's thread ends, before its process ends.
const CLEAN_END_WITHIN: Duration = Duration::from_millis(200);

/// A root that drives one worker as an outpost's does, every effect but
/// its messages made by the real `Reader` and its crew: the worker reads
/// mockapp's text field, keeping it, with no property, so its proxy is
/// still unused; at Core's `next` it reads the field's name, the call the
/// test holds, whose proxy's first call is two COM calls, `accParent` then
/// `accName`; at Core's `stop` a foreground stop abandons it. It writes
/// Core each answer, and, the test's own word, a request 2 `Ended` as an
/// abandoned worker's answer comes, which a real root only logs.
struct HeldByShell {
    reader: verbatim_reader_rules_rewrite::reader::Reader<
        verbatim_live::reader::platform::Element,
        FromOutpost,
    >,
    slot: verbatim_reader_rules_rewrite::crew::Slot,
    window: verbatim_model::WindowHandle,
    kept: Option<verbatim_protocol::peer::ReaderRef<verbatim_protocol::peer::PlainMsaaNode>>,
}

/// What the root gives the shell.
type Effects = Vec<
    verbatim_reader_rules_rewrite::reader::Effect<
        verbatim_live::reader::platform::Element,
        FromOutpost,
    >,
>;

impl HeldByShell {
    fn new(window: verbatim_model::WindowHandle) -> Self {
        let mut reader = verbatim_reader_rules_rewrite::reader::Reader::default();
        let slot = reader.crew.open();
        Self {
            reader,
            slot,
            window,
            kept: None,
        }
    }

    fn give(&mut self, number: u64, op: verbatim_protocol::peer::batch::Op) {
        let run = Run::new(request(number), None, batch(vec![op]), TRACE);
        self.reader.crew.give(self.slot, Job::Steps(run));
    }
}

/// It holds no part: the test's process records nothing, so no checkpoint
/// falls due.
impl verbatim_reader_rules_rewrite::saved::Saves for HeldByShell {
    fn saved(
        &self,
    ) -> Result<
        Result<
            verbatim_reader_rules_rewrite::saved::Saved,
            verbatim_reader_rules_rewrite::saved::Unsaved,
        >,
        verbatim_reader_rules_rewrite::saved::NotQuiet,
    > {
        Err(verbatim_reader_rules_rewrite::saved::NotQuiet::Job)
    }
}

impl verbatim_reader_rules_rewrite::shell::Root<verbatim_live::reader::platform::Element>
    for HeldByShell
{
    type Sent = FromOutpost;

    fn start(&mut self) -> Effects {
        let notes = msaa_child(self.window, Child::Notes.place().0);
        self.give(1, read(notes, &[]));
        self.reader.finish()
    }

    fn message<T: verbatim_windows_calls::api::Turns>(
        &mut self,
        body: &[u8],
        _: &mut verbatim_windows_calls::api::Turn<'_, T>,
    ) -> Result<Effects, verbatim_reader_rules_rewrite::shell::Stop> {
        use verbatim_reader_rules_rewrite::shell::{Stop, Undecoded};
        match body {
            b"next" => {
                let kept = self.kept.clone().ok_or_else(|| {
                    Stop::Undecoded(Undecoded("next before the field was read".to_owned()))
                })?;
                self.give(2, read(&kept, &[PropertyId::Name]));
            }
            b"stop" => self.reader.cancel(
                request(2),
                verbatim_protocol::peer::message::CancelReason::ForegroundStop,
            ),
            _ => return Err(Stop::Undecoded(Undecoded("not the test's".to_owned()))),
        }
        Ok(self.reader.finish())
    }

    fn step<T: verbatim_windows_calls::api::Turns>(
        &mut self,
        input: verbatim_reader_rules_rewrite::shell::ShellInput<
            verbatim_live::reader::platform::Element,
            FromOutpost,
        >,
        _: &mut verbatim_windows_calls::api::Turn<'_, T>,
    ) -> Result<
        Effects,
        verbatim_reader_rules_rewrite::shell::Unstepped<
            verbatim_live::reader::platform::Element,
            FromOutpost,
        >,
    > {
        use verbatim_protocol::peer::{Answer, Outcome as Ending, Spent};
        use verbatim_reader_rules_rewrite::worker::Completed;
        if let verbatim_reader_rules_rewrite::shell::ShellInput::Completed(worker, outcome, _) =
            input
        {
            match self.reader.crew.completed(worker, *outcome) {
                Some((_, Completed::Ran(run))) => {
                    let number = run.number;
                    let steps = run.finish();
                    if number == request(1) {
                        self.kept = steps.first().map(object);
                    }
                    let results = verbatim_protocol::peer::batch::Results { steps };
                    let answer =
                        verbatim_protocol::peer::fixtures::ended(number, Ending::Result(results));
                    self.reader
                        .send(verbatim_protocol::peer::fixtures::outpost(answer));
                }
                Some(_) => {}
                None => self.reader.send(FromOutpost::Answer(Answer {
                    number: request(2),
                    outcome: Ending::Ended,
                    spent: Spent::NoWorker,
                })),
            }
        }
        Ok(self.reader.finish())
    }

    fn next_due(&self) -> Option<Time> {
        None
    }
}

/// The shell's process, this test binary run again as its child, serving
/// [`HeldByShell`] over pipes whose other ends the test holds as Core.
struct ShellChild {
    app: MockApp,
    child: verbatim_process::Contained,
    commands: Option<verbatim_process::transport::BlockingWriter>,
    /// Each message the child writes, decoded, with when it was read.
    messages: mpsc::Receiver<(Instant, FromOutpost)>,
}

impl ShellChild {
    /// Starts mockapp and the child, which runs the test `test`, and waits
    /// for the first job's answer.
    fn start(test: &str) -> Self {
        use verbatim_process::overlapped::{End, Flow, pipe};
        let app = MockApp::start(Api::Msaa);
        let (commands, theirs_in) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
        let (messages, theirs_out) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
        let window = isize::from(app.window());
        let test = test.to_owned();
        let arguments = move |pipe_in: usize, pipe_out: usize| {
            std::ffi::OsString::from(format!(
                "{test} --exact --include-ignored --nocapture --test-threads=1 \
                 {SHELL_CHILD}{pipe_in}:{pipe_out}:{window}"
            ))
        };
        let exe = std::env::current_exe().expect("this test binary");
        let log_name = verbatim_process::log::ProcessName::outpost(std::num::NonZeroU64::MIN);
        let spec = verbatim_process::ChildSpec {
            exe: &exe,
            arguments: &arguments,
            log_name: &log_name,
        };
        let ends = verbatim_process::ChildEnds {
            commands: theirs_in,
            messages: theirs_out,
        };
        let child = verbatim_process::launch_with_ends(&spec, ends).expect("the child starts");
        let (read, messages_read) = mpsc::channel();
        let reader = verbatim_process::transport::BlockingReader::new(messages).expect("a reader");
        std::thread::spawn(move || {
            let mut reader = std::io::BufReader::new(reader);
            while let Ok(Some(frame)) = verbatim_process::transport::read_frame(&mut reader) {
                let message = verbatim_process::link::decode(frame.parts()).expect("a message");
                if read.send((Instant::now(), message)).is_err() {
                    return;
                }
            }
        });
        let commands =
            verbatim_process::transport::BlockingWriter::new(commands).expect("a writer");
        let started = Self {
            app,
            child,
            commands: Some(commands),
            messages: messages_read,
        };
        let first = started
            .answer(WAIT)
            .expect("the text field's read answered");
        assert_eq!(first, request(1));
        started
    }

    /// The number of the next answer the child writes within `within`.
    fn answer(&self, within: Duration) -> Option<verbatim_protocol::peer::RequestNumber> {
        match self.messages.recv_timeout(within) {
            Ok((_, FromOutpost::Answer(answer))) => Some(answer.number),
            Ok((_, other)) => panic!("not an answer: {other:?}"),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => panic!("the child's pipe ended"),
        }
    }

    /// Writes the child `body`, one frame.
    fn send(&mut self, body: &[u8]) {
        use std::io::Write as _;
        let mut frame = Vec::new();
        verbatim_process::transport::put_frame(&mut frame, |framed| {
            framed.extend_from_slice(body);
            Ok(())
        })
        .expect("framed");
        let commands = self.commands.as_mut().expect("Core's pipe is open");
        commands.write_all(&frame).expect("written");
    }

    /// Has mockapp hold the next call, and the child read the field's name:
    /// gives the method held.
    fn held(&mut self) -> String {
        self.app.hold();
        self.send(b"next");
        self.app.held()
    }

    /// Closes Core's pipe, and gives how long the child took to end, or
    /// none within `within`.
    fn closed(&mut self, within: Duration) -> Option<Duration> {
        let closed = Instant::now();
        drop(self.commands.take());
        self.child.wait_for_exit(within).then(|| closed.elapsed())
    }

    /// Lets mockapp's held call go and ends the child, which then ends
    /// at its pipe's end as a reader does, `PipeClosed`.
    fn end(mut self) {
        self.app.release();
        drop(self.commands.take());
        assert!(self.child.wait_for_exit(WAIT), "the child ends");
        let verbatim_process::ExitRead::Exited(code) = self.child.exit() else {
            panic!("the child's exit cannot be read");
        };
        assert_eq!(
            code,
            verbatim_protocol::peer::end::ReaderEnd::PipeClosed.code(),
            "the child's exit: {code:#x}, its output in {:?}",
            verbatim_process::log::launch_folder(
                std::env::current_exe()
                    .expect("this test binary")
                    .parent()
                    .expect("its folder")
            )
        );
    }
}

/// In the shell's child, the run of [`HeldByShell`] over the pipes its
/// command line names: the process ends with the shell.
fn serve_as_child() {
    let Some(named) =
        std::env::args().find_map(|arg| arg.strip_prefix(SHELL_CHILD).map(str::to_owned))
    else {
        return;
    };
    let [pipe_in, pipe_out, window]: [&str; 3] = named
        .split(':')
        .collect::<Vec<_>>()
        .try_into()
        .expect("two pipes and a window");
    verbatim_process::panics::install(verbatim_process::panics::Policy::Ends);
    verbatim_process::clock::start().expect("the run's clock");
    let line = [
        "--pipe-in",
        pipe_in,
        "--pipe-out",
        pipe_out,
        "--generation",
        "1.1",
    ]
    .map(std::ffi::OsString::from)
    .to_vec();
    let (inherited, _) =
        verbatim_process::arguments::rewrite::OutpostLine::parse(line).expect("a reader's pipes");
    let pipes = verbatim_process::take_inherited_pipes(inherited.pipes).expect("the pipes");
    let window = verbatim_model::WindowHandle::new(window.parse().expect("a window's handle"))
        .expect("a window");
    let started = verbatim_live::reader::Started::unrecorded(pipes, TRACE.origin());
    verbatim_live::reader::shell::run(
        |_| HeldByShell::new(window),
        started,
        Runs::Outpost(ReadsBy::Calls),
    )
}

/// Through the real shell, an abandoned worker's call that the cancel at
/// its abandonment does not end, a proxy's first, ends at the cancel the
/// main thread's wait makes 50 ms later: the root takes the job's answer
/// within [`ENDS_WITHIN`] of Core's foreground stop. The test runs itself
/// as its child, which serves the root.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn through_the_shell_an_abandoned_workers_call_ends_at_its_recancel() {
    serve_as_child();
    let mut child = ShellChild::start(
        "msaa::facts::through_the_shell_an_abandoned_workers_call_ends_at_its_recancel",
    );
    assert_eq!(child.held(), "AccParent");
    let stopped = Instant::now();
    child.send(b"stop");
    let answered = child
        .answer(ENDS_WITHIN)
        .map(|number| (number, stopped.elapsed()));
    child.end();
    let (number, took) = answered.expect("the abandoned job's answer");
    println!("RESULT answered {took:?} after the foreground stop");
    assert_eq!(number, request(2));
    assert!(took < ENDS_WITHIN, "answered {took:?} after the stop");
}

/// Through the real shell, Core's pipe closed while a worker's call is
/// held, a proxy's first, which one cancel does not end: the reader's
/// clean end cancels it until its worker's thread ends, and the process
/// ends within [`CLEAN_END_WITHIN`]. The test runs itself as its child.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn through_the_shell_a_held_call_ends_at_the_clean_end() {
    serve_as_child();
    let mut child =
        ShellChild::start("msaa::facts::through_the_shell_a_held_call_ends_at_the_clean_end");
    assert_eq!(child.held(), "AccParent");
    let ended = child.closed(CLEAN_END_WITHIN);
    child.end();
    let took = ended.expect("the child ended");
    println!("RESULT the child ended {took:?} after Core's pipe closed");
}
