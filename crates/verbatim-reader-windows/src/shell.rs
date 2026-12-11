//! A reader's shell's live half: the main thread's [`Link`] over Windows,
//! which reads Core's command pipe, writes to Core, starts, feeds, abandons
//! and ends workers, asks the registration thread for registrations, their
//! ends and releases, without waiting, and waits for processes
//! (`books/dev/src/reference/crates/verbatim-reader-windows.md`,
//! "The shell and the executables"). The turn that steps the root and
//! makes its effects is the neutral half's
//! (`verbatim_reader_rules_rewrite::shell`), which the replay runs too. At the end of Core's pipe, an
//! undecodable frame or a failed write it stops stepping and ends cleanly:
//! every registration closed, every
//! worker ended and waited for, abandoned ones included, and the process
//! ended without running DLLs' detach code.
//!
//! The main thread holds no fact but the root: the worker table holds only
//! each live worker's channel, lease and thread, and the exit waits only
//! the processes the root asked to wait on, each a wait on Windows' thread
//! pool that posts the exit to the main thread's inbox
//! (`docs/design/protocol.md`, change 17).

use std::collections::BTreeMap;
use std::os::windows::io::OwnedHandle;
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

use verbatim_model::DEFECT_TARGET;
use verbatim_model::peer::end::ReaderEnd;
use verbatim_model::peer::{FromListener, FromOutpost};
use verbatim_model::peer::{ProcessRun, Time};
use verbatim_process::child::end_without_detach;
use verbatim_process::link::{Inbox, PipeWriter, RootPort, Unposted, Woke as PortWoke, encode};
use verbatim_process::log;
use verbatim_process::scheduling::{ThreadPriority, prioritize_role};
use verbatim_process::transport::{PortReader, Reading as PortReading};
use verbatim_reader_rules_rewrite::answers::windows::RunState;
use verbatim_reader_rules_rewrite::arena::Names;
use verbatim_reader_rules_rewrite::crew::WorkerId;
use verbatim_reader_rules_rewrite::platform::{Runs, UnopenedElement};
use verbatim_reader_rules_rewrite::role::{ListenerAnswer, ListenerAsks, OutpostAsks};
use verbatim_reader_rules_rewrite::shell::{
    self as neutral, Defect, Ending, Io, Item, Link, Reading, Root, Unsent, Waits, Woke,
};
use verbatim_reader_rules_rewrite::worker::{Job, Outcome};
use verbatim_recording::api::{ClockApi, Recorded};
use verbatim_win32::process::{ExitWait, Exiting, run_state};
use verbatim_win32::threads::Mta;

use crate::events::{Hearing, Hooks, Registering, Registers, forbid_com};
use crate::platform::Element;
use crate::worker::{self, Done, Lease, ToWorker};
use verbatim_live::Recording;
use verbatim_process::recording::args::ChildRecording;
use verbatim_process::recording::start::{Build, Starting};
use verbatim_recording::ids::{Dir, LogId, PipeId, Places, ReaderRole};
use verbatim_recording::line::{Apartment, Json};
use verbatim_recording::recorder::{Recorder, Stamped};
use verbatim_recording::start::Start;

/// A reader's own part of the shell, named by what it writes Core: what
/// its callbacks hand the root, and how the process makes what only that
/// reader asks ([`Role::Asks`]).
pub trait Served:
    Registers<
        Job: Send + serde::Serialize,
        Done: Send + serde::Serialize,
        Asks: Send,
        Answer: Send + serde::Serialize,
    > + serde::Serialize
    + Sized
    + 'static
{
    /// What the process waits on for it, dropped at the reader's end.
    type Waits: Default;

    /// Makes what the root asked, without waiting: its answer comes to the
    /// inbox.
    fn ask(process: &mut Process<Self>, asks: Self::Asks);

    /// Takes an answer as it comes from the inbox, before the root does:
    /// nothing by default.
    fn arrived(_: &mut Process<Self>, _: &Self::Answer) {}
}

/// What the shell's own part of a reader reaches: the process's hearing,
/// the main thread's inbox, and the reader's own waits.
pub struct Process<S: Served> {
    hearing: Hearing<S::Delivered>,
    registering: Registering<S>,
    inbox: Posts<S>,
    waits: S::Waits,
}

impl Process<FromListener> {
    /// Tells the root when `run`'s process exits: at once for one that has
    /// ended by the one rule for "ended"; otherwise by a wait on Windows'
    /// thread pool on the same process, which posts the exit to the inbox.
    /// What it tells reaches the root through the inbox's recorded hand-off.
    fn await_exit(&mut self, run: ProcessRun) {
        let exiting = match run_state(run) {
            RunState::Runs(process) => Exiting::from(process),
            RunState::Ended => {
                let _ = self.inbox.send(Item::Answered(ListenerAnswer::Exited(run)));
                return;
            }
            // It may run, so its exit is not told: the root watches it no
            // more, as an `Unopenable` program is never watched
            // (`docs/design/protocol.md`, change 4).
            RunState::Refused => {
                tracing::debug!(
                    pid = run.pid.0,
                    "a process to wait for cannot be opened now"
                );
                let _ = self
                    .inbox
                    .send(Item::Answered(ListenerAnswer::Unopenable(run)));
                return;
            }
            RunState::Failed(code) => {
                tracing::warn!(
                    pid = run.pid.0,
                    code,
                    "a process to wait for could not be opened"
                );
                let _ = self
                    .inbox
                    .send(Item::Answered(ListenerAnswer::Unopenable(run)));
                return;
            }
        };
        let inbox = self.inbox.clone();
        match ExitWait::start(exiting, move || {
            let _ = inbox.send(Item::Answered(ListenerAnswer::Exited(run)));
        }) {
            Ok(wait) => {
                // The root awaits each run once, while it is watched, so a
                // run already waited on is a defect of the root's.
                if self.waits.insert(run, wait).is_some() {
                    tracing::error!(target: DEFECT_TARGET, pid = run.pid.0,
                        "a run already waited on was awaited again");
                }
            }
            // A failure of Windows' pool, such as no memory, outside
            // Verbatim's code. The listener ends, and Core's relaunch has the
            // next one watch every run from Core's records
            // (`docs/design/protocol.md`, sequence 9).
            Err(error) => {
                tracing::error!(pid = run.pid.0, %error,
                    "a process's exit cannot be waited for");
                defect("a process's exit wait could not start");
            }
        }
    }
}

impl Served for FromListener {
    /// The wait on each process whose exit the root awaits, until it is
    /// told; its drop cancels it.
    type Waits = BTreeMap<ProcessRun, ExitWait>;

    fn ask(process: &mut Process<Self>, asks: ListenerAsks) {
        match asks {
            ListenerAsks::RegisterDesktop => process.registering.register(()),
            ListenerAsks::Await(run) => process.await_exit(run),
        }
    }

    fn arrived(process: &mut Process<Self>, answer: &ListenerAnswer) {
        if let ListenerAnswer::Exited(run) = answer {
            // Its wait has called back, so its drop waits on no more than
            // that call's return.
            drop(process.waits.remove(run));
        }
    }
}

impl Served for FromOutpost {
    type Waits = ();

    fn ask(process: &mut Process<Self>, asks: OutpostAsks<Element>) {
        match asks {
            OutpostAsks::Register(following) => process.registering.register(following),
            OutpostAsks::Unregister(number) => process.registering.unregister(number),
        }
    }
}

/// The main thread's inbox: each item is written in a `send` line by the
/// thread that sends it, and stamped by that line, which the main thread's
/// `take` names (`docs/design/recording.md`, section 3.3).
struct Posts<S: Served>(Inbox<Posting<S>>, &'static Recorder);

impl<S: Served> Clone for Posts<S> {
    fn clone(&self) -> Self {
        Self(self.0.clone(), self.1)
    }
}

impl<S: Served> std::fmt::Debug for Posts<S> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

/// An item of the main thread's inbox, stamped by its `send` line.
type Posting<S> = Stamped<Item<Element, S>>;

impl<S: Served> Posts<S> {
    /// Sends `item`, stamped.
    fn send(&self, item: Item<Element, S>) -> Result<(), Box<Unposted<Posting<S>>>> {
        self.0.send(self.1.send(item)).map_err(Box::new)
    }
}

/// A worker's channel: each job and end is written in a `send` line by
/// the main thread and stamped by it, which the worker's `take` names.
struct Jobs<S: Served>(Sender<Stamped<ToWorker<S>>>, &'static Recorder);

impl<S: Served> std::fmt::Debug for Jobs<S> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

impl<S: Served> Jobs<S> {
    /// Sends `message`, stamped.
    fn send(&self, message: ToWorker<S>) -> Result<(), Box<mpsc::SendError<Stamped<ToWorker<S>>>>> {
        self.0.send(self.1.send(message)).map_err(Box::new)
    }
}

/// A live worker, as the main thread reaches it.
struct Live<S: Served> {
    jobs: Jobs<S>,
    lease: Leased,
    join: JoinHandle<()>,
}

/// A live worker's lease: while it is held, the worker's calls are let
/// through (`books/dev/src/reference/crates/verbatim-reader-windows.md`,
/// "Workers").
enum Leased {
    /// Held: the worker's calls are let through. The lease is kept only
    /// for its drop, which abandons the worker.
    Held(#[expect(dead_code, reason = "held for its drop")] Lease),
    /// Dropped when the root abandoned the worker: its calls are refused.
    Dropped,
}

/// Ends the process at a panic on one of the reader's own threads (its main
/// thread, which runs the root, and its workers, hook thread and log
/// writer, each named `verbatim-â€¦`), writing the panic line straight to
/// standard error first, never waiting for the writer, which may be the
/// thread that panicked, and before any unwinding, so
/// that no object the root holds is released on the main thread. A panic on one of
/// UI Automation's threads goes on to the default hook and is caught by the
/// handler's guard, which drops the event, as a callback's thread is UI
/// Automation's to keep.
pub fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("");
        if name == "main" || name.starts_with("verbatim-") {
            log::write_panic_line(info);
            end_without_detach(ReaderEnd::Panicked.code());
        }
        default(info);
    }));
}

/// Starts the reader's log, on standard error, which Core made its log
/// file (`docs/design/logging-latency.md`, section 3.1); a log that cannot
/// start ends the process as `StartFailed`.
pub fn start_log() {
    if let Err(error) = log::start(None, log::Chosen::from_env(None)) {
        verbatim_process::report_error!("the reader's log cannot start: {error}");
        start_failed();
    }
}

/// Ends the process as `StartFailed`, for a reader that could not start
/// before its shell runs, such as one given a command line it cannot read.
pub fn start_failed() -> ! {
    end_without_detach(ReaderEnd::StartFailed.code())
}

/// Ends the process for a defect, logged first, rather than release what
/// the root holds on the main thread.
fn defect(what: &str) -> ! {
    tracing::error!(target: DEFECT_TARGET, what, "the reader ends at a defect");
    log::finish(verbatim_recording::recorder::quit());
    end_without_detach(ReaderEnd::Defect.code())
}

/// Runs the root `make` makes on this thread over Core's pipes, `commands`
/// read and `messages` written, both opened for overlapped I/O, until its
/// clean end, which ends the process. Its workers run their steps as `runs`
/// says. It installs no hooks: the outpost's. The root is made once the
/// reader records, so that the calls it makes are recorded
/// (`docs/design/recording.md`, section 3.1).
pub fn run<R: Root<Element, Sent: Served>>(
    make: impl FnOnce(&'static Recorder) -> R,
    pipes: (OwnedHandle, OwnedHandle),
    log: &ReaderLog,
    runs: Runs,
) -> ! {
    let shell = start(pipes, log, runs);
    let root = make(shell.recorder);
    shell.serve(root, |_| Ok(None))
}

/// Runs the root `make` makes as [`run`] does, with the listener's hooks
/// over the desktop installed on a hook thread before its start. The root
/// is made once the reader records, so that what it reads of its command
/// line is a recorded input (`docs/design/recording.md`, section 3.1).
pub fn run_listener<R: Root<Element, Sent = FromListener>>(
    make: impl FnOnce(&'static Recorder) -> R,
    pipes: (OwnedHandle, OwnedHandle),
    log: &ReaderLog,
    runs: Runs,
) -> ! {
    let shell = start(pipes, log, runs);
    let root = make(shell.recorder);
    shell.serve(root, |hearing| Hooks::start(hearing).map(Some))
}

/// Whether a reader records, and as which role: its log's name is made of
/// them with its process id (`docs/design/recording.md`, section 6.1).
#[derive(Clone, Debug)]
pub struct ReaderLog {
    /// The reader's role.
    pub role: ReaderRole,
    /// Its recording, from its command line.
    pub recording: ChildRecording,
    /// What it parsed of its command line, which its log's `process` line
    /// holds.
    pub start: Start,
}

/// Starts the reader's recorder through `verbatim_live::Live::start`, on
/// its main thread once it has joined the MTA and before any other thread
/// starts (`recording.md` 3.10), and hands it out.
fn start_recorder(log: &ReaderLog) -> &'static Recorder {
    let recording = if let ChildRecording::On {
        folder,
        generation,
        peer,
    } = &log.recording
    {
        if let Some(pid) = std::num::NonZeroU32::new(std::process::id()) {
            Recording::On {
                folder,
                id: LogId::Reader {
                    role: log.role,
                    pid,
                    generation: *generation,
                    peer: *peer,
                },
            }
        } else {
            tracing::error!(target: verbatim_model::DEFECT_TARGET, "this process's id reads as 0; it runs unrecorded");
            Recording::Off
        }
    } else {
        Recording::Off
    };
    verbatim_live::Live::start(
        recording,
        Build {
            commit: env!("VERBATIM_COMMIT"),
            profile: Build::profile(),
        },
        Starting {
            role: "reader main",
            apartment: Apartment::Mta,
            start: log.start.clone(),
        },
    )
}

/// The main thread's shell, or the process's end when it cannot start.
fn start<S: Served>(
    (commands, messages): (OwnedHandle, OwnedHandle),
    log: &ReaderLog,
    runs: Runs,
) -> Shell<S> {
    prioritize_role("main", ThreadPriority::Highest);
    match Shell::new((commands, messages), log, runs) {
        Ok(shell) => shell,
        Err(error) => {
            tracing::error!(%error, "the reader could not start");
            end_without_detach(ReaderEnd::StartFailed.code());
        }
    }
}

/// The main thread's resources: its [`Link`].
struct Shell<S: Served> {
    port: RootPort<Posting<S>>,
    process: Process<S>,
    reader: PortReader,
    writer: PipeWriter,
    /// The places of Core's messages and of the reader's own, while it
    /// records (`docs/design/recording.md`, section 3.12).
    places: Option<PipePlaces>,
    workers: BTreeMap<WorkerId, Live<S>>,
    /// The threads of workers sent their end and not yet joined.
    ended: Vec<JoinHandle<()>>,
    /// What a worker's channel refused, which only a defect does, kept
    /// unreleased until the process ends.
    unsent: Vec<Stamped<ToWorker<S>>>,
    /// The run's clock, each read recorded.
    clock: Recorded<verbatim_live::System>,
    /// The process's recorder, handed out by its start.
    recorder: &'static Recorder,
    /// The main thread's membership of the apartment, held for its life.
    _mta: Mta,
    runs: Runs,
}

/// The places of a reader's pipe, counted by its main thread.
struct PipePlaces {
    /// Of Core's messages, as each is read.
    received: Places,
    /// Of the reader's own, as each is written.
    sent: Places,
}

impl<S: Served> Shell<S> {
    fn new(
        (commands, messages): (OwnedHandle, OwnedHandle),
        log: &ReaderLog,
        runs: Runs,
    ) -> std::io::Result<Self> {
        let mta = Mta::join().map_err(std::io::Error::other)?;
        forbid_com();
        let recorder = start_recorder(log);
        let mut port = RootPort::new()?;
        let inbox = Posts(port.inbox(), recorder);
        let delivering = inbox.clone();
        let deliver = Arc::new(move |delivered| {
            let _ = delivering.send(Item::Delivered(delivered));
        });
        let hearing = Hearing::new(&mta, deliver, recorder).map_err(std::io::Error::other)?;
        // The one registration thread, which makes the reader's
        // registrations and releases what a thread that must stay
        // responsive dropped (`Apis::blocking`), running with its client
        // made before the root, so that its first registration waits for no
        // start (`docs/design/protocol.md`, change 10).
        verbatim_uia::start_registering_thread().map_err(std::io::Error::other)?;
        let answering = inbox.clone();
        let registering = Registering::start(&hearing, move |answer| {
            let _ = answering.send(Item::Answered(answer));
        })?;
        let reader = PortReader::new(port.associate(commands)?);
        // The first read starts as a posted wake of the reader's key.
        port.port().post(reader.key())?;
        let writer = PipeWriter::new(port.associate(messages)?);
        let places = recorder.id().map(|child| PipePlaces {
            received: Places::new(PipeId {
                child,
                dir: Dir::ToChild,
            }),
            sent: Places::new(PipeId {
                child,
                dir: Dir::ToCore,
            }),
        });
        Ok(Self {
            port,
            reader,
            writer,
            places,
            workers: BTreeMap::new(),
            ended: Vec::new(),
            unsent: Vec::new(),
            clock: Recorded::new(verbatim_live::System, recorder),
            recorder,
            process: Process {
                hearing,
                registering,
                inbox,
                waits: S::Waits::default(),
            },
            _mta: mta,
            runs,
        })
    }

    /// Serves until the clean end.
    fn serve<R: Root<Element, Sent = S>>(
        mut self,
        mut root: R,
        install: impl FnOnce(&Hearing<S::Delivered>) -> Result<Option<Hooks>, String>,
    ) -> ! {
        let hooks = match install(&self.process.hearing) {
            Ok(hooks) => hooks,
            Err(error) => {
                tracing::error!(%error, "the reader's hooks could not be installed");
                end_without_detach(ReaderEnd::StartFailed.code());
            }
        };
        let (ending, left) = neutral::serve(&mut root, &mut self);
        self.end(&ending, hooks, (root, left))
    }

    /// Takes a completion of the port's: the writer's, the reader's, or
    /// another's, which is a defect.
    fn completed(&mut self, completion: &verbatim_process::overlapped::Completion) -> Io {
        if self.writer.owns(completion) {
            return Io::Written(self.writer.complete(completion));
        }
        if completion.key != self.reader.key() {
            return Io::Stray(completion.key);
        }
        let mut frames = Vec::new();
        let mut undecoded = None;
        let reading = self.reader.take(completion, self.port.port(), |parts| {
            match parts.without_raw() {
                Ok(body) => {
                    frames.push(body.to_vec());
                    Ok(())
                }
                Err(error) => {
                    undecoded = Some(error.to_string());
                    Err(error)
                }
            }
        });
        let then = match (undecoded, reading) {
            (Some(error), _) => Reading::Undecoded(error),
            (None, PortReading::Waiting | PortReading::Yielded) => Reading::Going,
            (None, PortReading::Ended(ended)) => Reading::Ended(ended),
        };
        Io::Read { frames, then }
    }

    /// Joins each ended worker's thread that has finished, which does not
    /// block, so that the handles kept stay those of threads still ending.
    fn join_finished(&mut self) {
        let ended = std::mem::take(&mut self.ended);
        let (finished, ending): (Vec<_>, Vec<_>) =
            ended.into_iter().partition(JoinHandle::is_finished);
        self.ended = ending;
        for join in finished {
            let _ = join.join();
        }
    }

    /// The clean end: every worker sent its end and waited for,
    /// abandoned ones included, so that no call is cut off; then every
    /// registration closed, which waits for running callbacks, after every
    /// registration asked before, which the registration thread makes in
    /// order; the hooks removed; the exit waits cancelled; and the process
    /// ended without detach code, which releases nothing the root holds, nor
    /// what was left unstepped and unmade, `held`. At a defect the process
    /// ends at once, holding everything.
    fn end<H>(mut self, ending: &Ending, hooks: Option<Hooks>, held: H) -> ! {
        let code = neutral::exit_code(ending).code();
        if let Ending::Defect(_) = ending {
            let _held = (held, self);
            log::finish(verbatim_recording::recorder::quit());
            end_without_detach(code);
        }
        for live in std::mem::take(&mut self.workers).into_values() {
            let _ = live.jobs.send(ToWorker::End(Outcome::Done));
            self.ended.push(live.join);
        }
        for join in std::mem::take(&mut self.ended) {
            let _ = join.join();
        }
        self.process.registering.end();
        drop(hooks);
        drop(std::mem::take(&mut self.process.waits));
        log::finish(verbatim_recording::recorder::quit());
        let _held = held;
        end_without_detach(code)
    }
}

impl<S: Served> ClockApi for Shell<S> {
    fn now(&mut self) -> u64 {
        self.clock.now()
    }
}

impl<S: Served> Link<Element, S> for Shell<S> {
    type Posted = Posting<S>;

    fn take(&mut self, posted: Self::Posted) -> Item<Element, S> {
        let item = self.recorder.take(posted);
        if let Item::Answered(answer) = &item {
            S::arrived(&mut self.process, answer);
        }
        item
    }

    fn received(&mut self, body: &[u8]) {
        let Some(places) = &mut self.places else {
            return;
        };
        // The `receive` line is the root's input, taken on this thread with
        // no hand-off, so its stamp names nothing more. A body that is not
        // JSON, which ends the reader, is kept as text.
        let at = places.received.next_place();
        let recorder = self.recorder;
        match Json::parse(body) {
            Ok(content) => drop(recorder.receive(at, content)),
            Err(error) => drop(recorder.receive(
                at,
                serde_json::json!({
                    "undecoded": String::from_utf8_lossy(body),
                    "error": error.to_string(),
                }),
            )),
        }
    }

    fn due(&mut self) {
        self.recorder.due();
    }

    fn send(&mut self, message: S) -> Result<(), Unsent> {
        let frame = encode(&message).map_err(Unsent::Failed)?;
        if let Some(places) = &mut self.places {
            self.recorder.pipe_send(places.sent.next_place());
        }
        self.writer.send(frame).map_err(|unsent| match unsent {
            verbatim_process::link::Unsent::Failed(error) => Unsent::Failed(error),
            verbatim_process::link::Unsent::Ended => Unsent::AfterEnd,
        })
    }

    fn start(&mut self, id: WorkerId) {
        let (lease, leased) = Lease::new();
        let (jobs, taken) = mpsc::channel();
        let inbox = self.process.inbox.clone();
        let done = move |worker, done| {
            let _ = inbox.send(match done {
                Done::Ran(outcome, worked) => Item::Completed(worker, outcome, worked),
                Done::Unstarted(error) => Item::Unstarted(worker, error),
            });
        };
        match worker::spawn(id, self.runs, leased, taken, done, self.recorder) {
            Ok(join) => {
                let lease = Leased::Held(lease);
                let jobs = Jobs(jobs, self.recorder);
                self.workers.insert(id, Live { jobs, lease, join });
            }
            Err(error) => {
                tracing::error!(%error, worker = id.get(), "a worker's thread could not start");
                end_without_detach(ReaderEnd::StartFailed.code());
            }
        }
    }

    fn job(
        &mut self,
        worker: WorkerId,
        job: Job<Element, S>,
        names: Names<Element>,
    ) -> Result<(), Defect> {
        let Some(live) = self.workers.get(&worker) else {
            return Err(Defect("a job for a worker the shell has no channel for"));
        };
        live.jobs.send(ToWorker::Job(job, names)).map_err(|unsent| {
            self.unsent.push(unsent.0);
            Defect("a job for a worker whose thread has ended")
        })
    }

    fn end(&mut self, worker: WorkerId, outcome: Outcome<Element, S>) -> Result<(), Defect> {
        let Some(live) = self.workers.remove(&worker) else {
            return Err(Defect("the end of a worker the shell has no channel for"));
        };
        // A worker's thread ends only at its end, or at a panic, which ends
        // the process.
        if let Err(unsent) = live.jobs.send(ToWorker::End(outcome)) {
            self.unsent.push(unsent.0);
            return Err(Defect("the end of a worker whose thread has ended"));
        }
        self.ended.push(live.join);
        self.join_finished();
        Ok(())
    }

    fn abandon(&mut self, worker: WorkerId) -> Result<(), Defect> {
        match self.workers.get_mut(&worker) {
            Some(live) => {
                live.lease = Leased::Dropped;
                Ok(())
            }
            None => Err(Defect(
                "the abandonment of a worker the shell has no channel for",
            )),
        }
    }

    fn ask(&mut self, asks: S::Asks) {
        S::ask(&mut self.process, asks);
    }

    fn release(&mut self, elements: Vec<UnopenedElement<Element>>) {
        self.process.registering.release(elements);
    }

    fn logged(&mut self, what: &'static str) {
        tracing::debug!(what, "the root dropped something");
    }

    fn defect(&mut self, what: &'static str) {
        tracing::error!(target: DEFECT_TARGET, what, "the root dropped a defect");
    }
}

impl<S: Served> Waits<Element, S> for Shell<S> {
    fn wait(&mut self, until: Option<Time>) -> std::io::Result<Woke<Self::Posted>> {
        // The timeout is the wait's own: the due is judged by a recorded
        // read after the wake.
        let timeout = until.map(|due| {
            let now = verbatim_process::clock::now_us();
            Duration::from_micros(due.0.saturating_sub(now))
        });
        Ok(match self.port.wait(timeout)? {
            PortWoke::Due => Woke::Due,
            PortWoke::Inbox(items) => Woke::Items(items),
            PortWoke::Io(completion) => Woke::Io(self.completed(&completion)),
        })
    }
}

#[cfg(test)]
mod tests;
