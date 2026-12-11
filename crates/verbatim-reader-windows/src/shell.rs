//! A reader's shell: the main thread that reads Core's command pipe, steps
//! the root once per input in the order the inputs came, and makes its
//! effects, in order: writing to Core, starting, feeding, abandoning and
//! ending workers, asking the registration thread for registrations, their
//! ends and releases, without waiting, and waiting for processes
//! (`books/dev/src/reference/crates/verbatim-reader-windows.md`,
//! "The shell and the executables"). At the end of Core's pipe, an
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
use verbatim_model::peer::{ProcessRun, Time, Worked};
use verbatim_process::child::end_without_detach;
use verbatim_process::link::{
    Inbox, PipeWriter, RootPort, Undecoded, Unposted, Unsent, Woke, encode,
};
use verbatim_process::log;
use verbatim_process::overlapped::Completion;
use verbatim_process::scheduling::{ThreadPriority, prioritize_role};
use verbatim_process::transport::{Parts, PortReader, Reading};
use verbatim_reader_rules_rewrite::crew::WorkerId;
use verbatim_reader_rules_rewrite::event::Heard;
use verbatim_reader_rules_rewrite::reader::Effect;
use verbatim_reader_rules_rewrite::role::{ListenerAnswer, ListenerAsks, OutpostAsks, Role};
use verbatim_reader_rules_rewrite::worker::Outcome;
use verbatim_uia::Registration;
use verbatim_win32::process::{ExitWait, Opened, open_to_wait};
use verbatim_win32::threads::Mta;

use crate::events::{self, FollowHeard, Hearing, Hooks, refuse_calls};
use crate::platform::{CallsOnly, Element, Programs, WinPlatform};
use crate::worker::{self, Done, Lease, ToWorker};
use verbatim_process::recording::args::ChildRecording;
use verbatim_process::recording::start::{Build, Starting};
use verbatim_recording::ids::{Dir, LogId, PipeId, Places, ReaderRole};
use verbatim_recording::line::{Apartment, Json};
use verbatim_recording::recorder::Stamped;

/// What a root takes besides Core's messages ([`Root::message`]).
#[derive(Debug)]
pub enum ShellInput<S: Served> {
    /// What a worker's job gave, with the job's figures.
    Completed(WorkerId, Outcome<Element, S>, Worked),
    /// The process's answer to what the root asked of it beyond the
    /// shared effects: a registration made, or a process's exit.
    Answered(S::Answer),
    /// What a callback heard.
    Delivered(S::Heard),
    /// What the root said is due is.
    Due,
}

/// A reader's own part of the shell, named by what it writes Core: what
/// its callbacks hand the root, and how the process makes what only that
/// reader asks ([`Role::Asks`]).
pub trait Served:
    Role<
        Element,
        Job: Send + serde::Serialize,
        Done: Send + serde::Serialize,
        Asks: Send,
        Answer: Send + serde::Serialize,
    > + serde::Serialize
    + Sized
    + 'static
{
    /// What a callback hands the root.
    type Heard: std::fmt::Debug + Send + serde::Serialize + 'static;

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
    hearing: Hearing<S::Heard>,
    inbox: Posts<S>,
    waits: S::Waits,
}

impl<S: Served> Process<S> {
    /// Hands an answer to the root by the inbox, from whichever thread
    /// makes it; the main thread may have ended, which steps nothing more.
    fn answering(&self) -> impl Fn(S::Answer) + Send + 'static {
        let inbox = self.inbox.clone();
        move |answer| {
            let _ = inbox.send(Item::Answered(answer));
        }
    }
}

impl Process<FromListener> {
    /// Tells the root when `run`'s process exits: at once for one that has,
    /// or whose id names a later process now; otherwise by a wait on
    /// Windows' thread pool, which posts the exit to the inbox.
    fn await_exit(&mut self, run: ProcessRun) {
        let exiting = match open_to_wait(run) {
            Opened::Running(exiting) => exiting,
            Opened::Exited => {
                let _ = self.inbox.send(Item::Answered(ListenerAnswer::Exited(run)));
                return;
            }
            // It may run, so its exit is not told: the root watches it no
            // more, as an `Unopenable` program is never watched
            // (`docs/design/protocol.md`, change 4).
            Opened::Refused => {
                tracing::debug!(
                    pid = run.pid.0,
                    "a process to wait for cannot be opened now"
                );
                let _ = self
                    .inbox
                    .send(Item::Answered(ListenerAnswer::Unopenable(run)));
                return;
            }
            Opened::Failed(error) => {
                tracing::warn!(pid = run.pid.0, %error,
                    "a process to wait for could not be opened");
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
    type Heard = Heard<Element>;
    /// The wait on each process whose exit the root awaits, until it is
    /// told; its drop cancels it.
    type Waits = BTreeMap<ProcessRun, ExitWait>;

    fn ask(process: &mut Process<Self>, asks: ListenerAsks) {
        match asks {
            ListenerAsks::RegisterDesktop => {
                let answer = process.answering();
                events::register_desktop(&process.hearing, move |made| {
                    answer(ListenerAnswer::Registered(made));
                });
            }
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
    type Heard = FollowHeard;
    type Waits = ();

    fn ask(process: &mut Process<Self>, asks: OutpostAsks<Element>) {
        match asks {
            OutpostAsks::Register(following) => {
                events::register_follow(&process.hearing, following, process.answering());
            }
            OutpostAsks::Unregister(number) => events::unregister(number),
        }
    }
}

/// A reader's root, as its executable adapts it.
pub trait Root {
    /// What it writes Core, which names its part of the shell.
    type Sent: Served;

    /// What it does at its start, before any input: none by default.
    fn start(&mut self) -> Vec<Effect<Element, Self::Sent>> {
        Vec::new()
    }

    /// Takes a frame of Core's at `now`, decoded by the root's own state
    /// (`docs/design/protocol.md`, change 3), and says what to do.
    ///
    /// # Errors
    ///
    /// The frame is no message the root's state takes, which ends the
    /// reader `Malformed`, or the root ends the reader.
    fn message(
        &mut self,
        parts: Parts<'_>,
        now: Time,
        platform: &mut WinPlatform<CallsOnly>,
    ) -> Result<Vec<Effect<Element, Self::Sent>>, Stop>;

    /// Takes an input at `now`, and says what to do; `platform` is the
    /// main thread's, which makes window functions only, such as what is
    /// in front for the listener's due.
    ///
    /// # Errors
    ///
    /// The root ends the reader, with this end.
    fn step(
        &mut self,
        input: ShellInput<Self::Sent>,
        now: Time,
        platform: &mut WinPlatform<CallsOnly>,
    ) -> Result<Vec<Effect<Element, Self::Sent>>, ReaderEnd>;

    /// When it is next to be stepped with no other input.
    fn next_due(&self) -> Option<Time>;
}

/// Why a root stops at a frame of Core's.
#[derive(Debug)]
pub enum Stop {
    /// The frame is no message its state takes.
    Undecoded(Undecoded),
    /// The root ends the reader, with this end.
    Ends(ReaderEnd),
}

impl From<Undecoded> for Stop {
    fn from(undecoded: Undecoded) -> Self {
        Self::Undecoded(undecoded)
    }
}

/// What other threads send the main thread, each stamped by the `send`
/// line its sender writes ([`Posts`]).
#[derive(Debug, serde::Serialize)]
#[serde(bound = "")]
enum Item<S: Served> {
    Completed(WorkerId, Outcome<Element, S>, Worked),
    /// A worker that could not start, with why.
    Unstarted(WorkerId, String),
    /// The process's answer to what the root asked: the registration
    /// thread's to a registration, or a process's exit, told by its wait,
    /// or by the main thread itself for one that had exited.
    Answered(S::Answer),
    Delivered(S::Heard),
}

/// The main thread's inbox: each item is written in a `send` line by the
/// thread that sends it, and stamped by that line, which the main thread's
/// `take` names (`docs/design/recording.md`, section 3.3).
struct Posts<S: Served>(Inbox<Stamped<Item<S>>>);

impl<S: Served> Clone for Posts<S> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<S: Served> std::fmt::Debug for Posts<S> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

impl<S: Served> Posts<S> {
    /// Sends `item`, stamped.
    fn send(&self, item: Item<S>) -> Result<(), Box<Unposted<Stamped<Item<S>>>>> {
        self.0
            .send(verbatim_recording::recorder::get().send(item))
            .map_err(Box::new)
    }
}

/// A worker's channel: each job and end is written in a `send` line by
/// the main thread and stamped by it, which the worker's `take` names.
struct Jobs<S: Served>(Sender<Stamped<ToWorker<S>>>);

impl<S: Served> std::fmt::Debug for Jobs<S> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

impl<S: Served> Jobs<S> {
    /// Sends `message`, stamped.
    fn send(&self, message: ToWorker<S>) -> Result<(), Box<mpsc::SendError<Stamped<ToWorker<S>>>>> {
        self.0
            .send(verbatim_recording::recorder::get().send(message))
            .map_err(Box::new)
    }
}

/// Why the reader ends.
#[derive(Debug)]
enum Ending {
    /// Core's pipe ended between frames.
    PipeEnded,
    /// Core's pipe failed, or ended inside a frame.
    PipeFailed(std::io::Error),
    /// A frame of Core's did not decode.
    Undecoded(String),
    /// A write to Core failed.
    WriteFailed(std::io::Error),
    /// The port's wait failed.
    Port(std::io::Error),
    /// A worker could not start.
    WorkerUnstarted(WorkerId, String),
    /// The root ended the reader.
    Root(ReaderEnd),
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
/// writer, each named `verbatim-…`), writing the panic line straight to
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

/// Ends the process for a defect as [`defect`] does, with `held`, which
/// holds elements, kept unreleased: the process ends without dropping it.
fn defect_holding<T>(held: T, what: &str) -> ! {
    let _held = held;
    defect(what)
}

/// Ends the process for a defect, logged first, rather than release what
/// the root holds on the main thread.
fn defect(what: &str) -> ! {
    tracing::error!(target: DEFECT_TARGET, what, "the reader ends at a defect");
    log::finish(verbatim_recording::recorder::quit());
    end_without_detach(ReaderEnd::Defect.code())
}

/// Runs `root` on this thread over Core's pipes, `commands` read and
/// `messages` written, both opened for overlapped I/O, until its clean
/// end, which ends the process. Its workers' platforms answer remote
/// programs as `programs` makes them. It installs no hooks: the outpost's.
pub fn run<R: Root, M: Programs + Send + 'static>(
    root: R,
    pipes: (OwnedHandle, OwnedHandle),
    log: &ReaderLog,
    programs: impl Fn() -> M,
) -> ! {
    start(pipes, log, programs).serve(root, |_| Ok(None))
}

/// Runs the root `make` makes as [`run`] does, with the listener's hooks
/// over the desktop installed on a hook thread before its start. The root
/// is made once the reader records, so that what it reads of its command
/// line is a recorded input (`docs/design/recording.md`, section 3.1).
pub fn run_listener<R: Root<Sent = FromListener>, M: Programs + Send + 'static>(
    make: impl FnOnce() -> R,
    pipes: (OwnedHandle, OwnedHandle),
    log: &ReaderLog,
    programs: impl Fn() -> M,
) -> ! {
    let shell = start(pipes, log, programs);
    shell.serve(make(), |hearing| Hooks::start(hearing).map(Some))
}

/// Whether a reader records, and as which role: its log's name is made of
/// them with its process id (`docs/design/recording.md`, section 6.1).
#[derive(Clone, Debug)]
pub struct ReaderLog {
    /// The reader's role.
    pub role: ReaderRole,
    /// Its recording, from its command line.
    pub recording: ChildRecording,
}

/// Starts the reader's recorder, on its main thread once it has joined
/// the MTA and before any other thread starts (`recording.md` 3.10).
fn start_recorder(log: &ReaderLog) {
    let ChildRecording::On {
        folder,
        generation,
        peer,
    } = &log.recording
    else {
        return;
    };
    let Some(pid) = std::num::NonZeroU32::new(std::process::id()) else {
        tracing::error!(target: verbatim_model::DEFECT_TARGET, "this process's id reads as 0; it runs unrecorded");
        return;
    };
    verbatim_process::recording::start::start(
        folder,
        LogId::Reader {
            role: log.role,
            pid,
            generation: *generation,
            peer: *peer,
        },
        Build {
            commit: env!("VERBATIM_COMMIT"),
            profile: Build::profile(),
        },
        Starting {
            role: "reader main",
            apartment: Apartment::Mta,
        },
    );
}

/// The main thread's shell, or the process's end when it cannot start.
fn start<S: Served, M: Programs + Send + 'static, F: Fn() -> M>(
    (commands, messages): (OwnedHandle, OwnedHandle),
    log: &ReaderLog,
    programs: F,
) -> Shell<S, M, F> {
    prioritize_role("main", ThreadPriority::Highest);
    match Shell::new((commands, messages), log, programs) {
        Ok(shell) => shell,
        Err(error) => {
            tracing::error!(%error, "the reader could not start");
            end_without_detach(ReaderEnd::StartFailed.code());
        }
    }
}

/// The main thread's resources.
struct Shell<S: Served, M, F> {
    port: RootPort<Stamped<Item<S>>>,
    process: Process<S>,
    reader: PortReader,
    writer: PipeWriter,
    /// The places of Core's messages and of the reader's own, while it
    /// records (`docs/design/recording.md`, section 3.12).
    places: Option<PipePlaces>,
    workers: BTreeMap<WorkerId, Live<S>>,
    /// The threads of workers sent their end and not yet joined.
    ended: Vec<JoinHandle<()>>,
    left: Left<S>,
    platform: WinPlatform<CallsOnly>,
    programs: F,
    _programs: std::marker::PhantomData<fn() -> M>,
}

/// The places of a reader's pipe, counted by its main thread.
struct PipePlaces {
    /// Of Core's messages, as each is read.
    received: Places,
    /// Of the reader's own, as each is written.
    sent: Places,
}

/// The inbox's items not stepped, and the root's effects not made, when
/// the reader came to its end, kept unreleased until the process ends:
/// they hold elements, which the main thread does not release.
struct Left<S: Served> {
    items: Vec<Stamped<Item<S>>>,
    effects: Vec<Effect<Element, S>>,
}

impl<S: Served, M: Programs + Send + 'static, F: Fn() -> M> Shell<S, M, F> {
    fn new(
        (commands, messages): (OwnedHandle, OwnedHandle),
        log: &ReaderLog,
        programs: F,
    ) -> std::io::Result<Self> {
        let mta = Mta::join().map_err(std::io::Error::other)?;
        refuse_calls();
        start_recorder(log);
        let mut port = RootPort::new()?;
        let inbox = Posts(port.inbox());
        let delivering = inbox.clone();
        let deliver = Arc::new(move |delivered| {
            let _ = delivering.send(Item::Delivered(delivered));
        });
        let hearing = Hearing::new(&mta, deliver).map_err(std::io::Error::other)?;
        // Running before the root, so that its first registration waits
        // for no start (`docs/design/protocol.md`, change 10).
        verbatim_uia::start_registering_thread().map_err(std::io::Error::other)?;
        let reader = PortReader::new(port.associate(commands)?);
        // The first read starts as a posted wake of the reader's key.
        port.port().post(reader.key())?;
        let writer = PipeWriter::new(port.associate(messages)?);
        let platform = WinPlatform::shared(mta, &hearing, CallsOnly);
        let places = verbatim_recording::recorder::get()
            .id()
            .map(|child| PipePlaces {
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
            left: Left {
                items: Vec::new(),
                effects: Vec::new(),
            },
            process: Process {
                hearing,
                inbox,
                waits: S::Waits::default(),
            },
            platform,
            programs,
            _programs: std::marker::PhantomData,
        })
    }

    /// Serves until the clean end.
    fn serve<R: Root<Sent = S>>(
        mut self,
        mut root: R,
        install: impl FnOnce(&Hearing<S::Heard>) -> Result<Option<Hooks>, String>,
    ) -> ! {
        let hooks = match install(&self.process.hearing) {
            Ok(hooks) => hooks,
            Err(error) => {
                tracing::error!(%error, "the reader's hooks could not be installed");
                end_without_detach(ReaderEnd::StartFailed.code());
            }
        };
        let started = root.start();
        let ending = match self.make(started) {
            Err(ending) => ending,
            Ok(()) => loop {
                if let Err(ending) = self.turn(&mut root) {
                    break ending;
                }
            },
        };
        self.end(&ending, hooks)
    }

    /// Waits for one wake, and steps the root with what it brought.
    fn turn<R: Root<Sent = S>>(&mut self, root: &mut R) -> Result<(), Ending> {
        let now = verbatim_process::clock::now_us();
        let timeout = root
            .next_due()
            .map(|due| Duration::from_micros(due.0.saturating_sub(now)));
        match self.port.wait(timeout).map_err(Ending::Port)? {
            Woke::Due => self.step(root, ShellInput::Due),
            Woke::Inbox(items) => {
                let mut items = items.into_iter();
                while let Some(item) = items.next() {
                    let input = match verbatim_recording::recorder::get().take(item) {
                        Item::Completed(worker, outcome, figures) => {
                            ShellInput::Completed(worker, outcome, figures)
                        }
                        Item::Unstarted(worker, error) => {
                            self.left.items.extend(items);
                            return Err(Ending::WorkerUnstarted(worker, error));
                        }
                        Item::Answered(answer) => {
                            S::arrived(&mut self.process, &answer);
                            ShellInput::Answered(answer)
                        }
                        Item::Delivered(delivered) => ShellInput::Delivered(delivered),
                    };
                    if let Err(ending) = self.step(root, input) {
                        // What is left holds elements, which the root
                        // thread does not release: they are kept, unstepped,
                        // until the process ends, as the root's own are.
                        self.left.items.extend(items);
                        return Err(ending);
                    }
                }
                Ok(())
            }
            Woke::Io(completion) => {
                self.due_if_passed(root)?;
                self.io(root, &completion)
            }
        }
    }

    /// Steps `Due` when the root's due has passed, so that no stream of
    /// other input holds it back: the replay steps a reader at its due in
    /// time order. The time it decides by is written as a `clock` line, so
    /// the replay decides by the same.
    fn due_if_passed<R: Root<Sent = S>>(&mut self, root: &mut R) -> Result<(), Ending> {
        let Some(due) = root.next_due() else {
            return Ok(());
        };
        if passed(
            due,
            verbatim_recording::recorder::get(),
            verbatim_process::clock::now_us,
        ) {
            self.step(root, ShellInput::Due)?;
        }
        Ok(())
    }

    /// Takes a completion of the writer's or the reader's.
    fn io<R: Root<Sent = S>>(
        &mut self,
        root: &mut R,
        completion: &Completion,
    ) -> Result<(), Ending> {
        if self.writer.owns(completion) {
            return self
                .writer
                .complete(completion)
                .map_err(Ending::WriteFailed);
        }
        if completion.key != self.reader.key() {
            tracing::error!(target: DEFECT_TARGET, key = completion.key,
                "a completion for no pipe of the reader's");
            return Ok(());
        }
        // Each frame is decoded as its turn comes, by the root's state
        // then: a message can change what the next may be.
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
        // The frames before an undecodable one are Core's, in order.
        for body in frames {
            self.message(root, &body)?;
        }
        if let Some(error) = undecoded {
            return Err(Ending::Undecoded(error));
        }
        match reading {
            Reading::Waiting | Reading::Yielded => Ok(()),
            Reading::Ended(Ok(())) => Err(Ending::PipeEnded),
            Reading::Ended(Err(error)) => Err(Ending::PipeFailed(error)),
        }
    }

    /// Steps the root with a frame of Core's, after its due if that has
    /// passed, and makes its effects in order.
    fn message<R: Root<Sent = S>>(&mut self, root: &mut R, body: &[u8]) -> Result<(), Ending> {
        if let Some(places) = &mut self.places {
            // The `receive` line is the root's input, taken on this thread
            // with no hand-off, so its stamp names nothing more. A body
            // that is not JSON, which ends the reader, is kept as text.
            let at = places.received.next_place();
            let recorder = verbatim_recording::recorder::get();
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
        self.due_if_passed(root)?;
        let now = Time(verbatim_recording::recorder::get().now(verbatim_process::clock::now_us));
        let parts = Parts { body, raw: None };
        let effects = root
            .message(parts, now, &mut self.platform)
            .map_err(|stop| match stop {
                Stop::Undecoded(Undecoded(error)) => Ending::Undecoded(error),
                Stop::Ends(end) => Ending::Root(end),
            })?;
        self.make(effects)
    }

    /// Steps the root with `input`, after its due if that has passed, and
    /// makes its effects in order.
    fn step<R: Root<Sent = S>>(
        &mut self,
        root: &mut R,
        input: ShellInput<S>,
    ) -> Result<(), Ending> {
        if matches!(input, ShellInput::Due) {
            verbatim_recording::recorder::get().due();
        } else {
            self.due_if_passed(root)?;
        }
        let now = Time(verbatim_recording::recorder::get().now(verbatim_process::clock::now_us));
        let effects = root
            .step(input, now, &mut self.platform)
            .map_err(Ending::Root)?;
        self.make(effects)
    }

    /// Makes `effects` in order; at one that ends the reader, the rest are
    /// kept unmade, never dropped on this thread.
    fn make(&mut self, effects: Vec<Effect<Element, S>>) -> Result<(), Ending> {
        let mut effects = effects.into_iter();
        while let Some(effect) = effects.next() {
            if let Err(ending) = self.effect(effect) {
                self.left.effects.extend(effects);
                return Err(ending);
            }
        }
        Ok(())
    }

    fn effect(&mut self, effect: Effect<Element, S>) -> Result<(), Ending> {
        match effect {
            Effect::Send(answer) => {
                let frame = encode(&answer).map_err(Ending::WriteFailed)?;
                if let Some(places) = &mut self.places {
                    verbatim_recording::recorder::get().pipe_send(places.sent.next_place());
                }
                match self.writer.send(frame) {
                    Ok(()) => {}
                    Err(Unsent::Failed(error)) => return Err(Ending::WriteFailed(error)),
                    Err(Unsent::Ended) => defect("a message sent after the writer's end"),
                }
            }
            Effect::Start(id) => self.start(id),
            Effect::Job(posted, job, names) => {
                let Some(live) = self.workers.get(&posted.worker()) else {
                    defect("a job for a worker the shell has no channel for");
                };
                if let Err(unsent) = live.jobs.send(ToWorker::Job(job, names)) {
                    defect_holding(unsent, "a job for a worker whose thread has ended");
                }
            }
            Effect::End(id, outcome) => {
                let Some(live) = self.workers.remove(&id) else {
                    defect("the end of a worker the shell has no channel for");
                };
                // A worker's thread ends only at its end, or at a panic,
                // which ends the process.
                if let Err(unsent) = live.jobs.send(ToWorker::End(outcome)) {
                    defect_holding(unsent, "the end of a worker whose thread has ended");
                }
                self.ended.push(live.join);
                self.join_finished();
            }
            Effect::Abandon(id) => match self.workers.get_mut(&id) {
                Some(live) => live.lease = Leased::Dropped,
                None => defect("the abandonment of a worker the shell has no channel for"),
            },
            Effect::Own(asks) => S::ask(&mut self.process, asks),
            Effect::ReleaseOnRegistration(elements) => events::release(elements),
            Effect::Log(what) => tracing::debug!(what, "the root dropped something"),
            Effect::Defect(what) => {
                tracing::error!(target: DEFECT_TARGET, what, "the root dropped a defect");
            }
        }
        Ok(())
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

    /// Starts worker `id`, with its lease held.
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
        let platform = (self.programs)();
        match worker::spawn(id, platform, leased, taken, done) {
            Ok(join) => {
                let lease = Leased::Held(lease);
                let jobs = Jobs(jobs);
                self.workers.insert(id, Live { jobs, lease, join });
            }
            Err(error) => {
                tracing::error!(%error, worker = id.get(), "a worker's thread could not start");
                end_without_detach(ReaderEnd::StartFailed.code());
            }
        }
    }

    /// The clean end: every worker sent its end and waited for,
    /// abandoned ones included, so that no call is cut off; then every
    /// registration closed, which waits for running callbacks, after every
    /// registration asked before, which the registration thread makes in
    /// order; the hooks removed; the exit waits cancelled; and the process
    /// ended without detach code, which releases nothing the root holds, nor
    /// the inbox's items left.
    fn end(mut self, ending: &Ending, hooks: Option<Hooks>) -> ! {
        let code = exit_code(ending).code();
        for live in std::mem::take(&mut self.workers).into_values() {
            let _ = live.jobs.send(ToWorker::End(Outcome::Done));
            self.ended.push(live.join);
        }
        for join in std::mem::take(&mut self.ended) {
            let _ = join.join();
        }
        Registration::close_every_key();
        drop(hooks);
        drop(std::mem::take(&mut self.process.waits));
        log::finish(verbatim_recording::recorder::quit());
        end_without_detach(code)
    }
}

/// The end of a reader that ends for `ending`, logged with why, whose code
/// is its exit code: `PipeClosed`, 0, only at the end of Core's pipe between
/// frames.
fn exit_code(ending: &Ending) -> ReaderEnd {
    match ending {
        Ending::Root(end) => {
            tracing::warn!(?end, "the root ended the reader");
            *end
        }
        Ending::PipeEnded => {
            tracing::info!("Core's pipe ended; the reader ends");
            ReaderEnd::PipeClosed
        }
        Ending::PipeFailed(error) => {
            tracing::warn!(%error, "Core's pipe failed; the reader ends");
            ReaderEnd::PipeBroke
        }
        Ending::Undecoded(error) => {
            tracing::error!(target: DEFECT_TARGET, error,
                "a frame of Core's did not decode; the reader ends");
            ReaderEnd::Malformed
        }
        Ending::WriteFailed(error) => {
            tracing::warn!(%error, "a write to Core failed; the reader ends");
            ReaderEnd::PipeBroke
        }
        // A wait on the port the main thread made and holds fails only for a
        // defect of the shell's.
        Ending::Port(error) => {
            tracing::error!(target: DEFECT_TARGET, %error,
                "the main thread's wait failed; the reader ends");
            ReaderEnd::Defect
        }
        Ending::WorkerUnstarted(worker, error) => {
            tracing::error!(
                worker = worker.get(),
                error,
                "a worker could not start; the reader ends"
            );
            ReaderEnd::StartFailed
        }
    }
}

/// Whether `due` has passed by the clock `read` gives, the reading
/// written through `recorder` as a `clock` line, so that the replay
/// decides by the same time.
fn passed(
    due: verbatim_model::peer::Time,
    recorder: &verbatim_recording::recorder::Recorder,
    read: impl FnOnce() -> u64,
) -> bool {
    due.0 <= recorder.now(read)
}

#[cfg(test)]
mod tests {
    /// A root's due is judged by a clock reading the log holds.
    #[test]
    fn a_due_is_judged_by_a_recorded_clock_read() {
        let memory =
            verbatim_recording::memory::Memory::start(verbatim_recording::ids::LogId::Core {
                pid: std::num::NonZeroU32::MIN,
                generation: std::num::NonZeroU32::MIN,
            })
            .expect("a memory recorder");
        let due = verbatim_model::peer::Time(100);
        assert!(!super::passed(due, memory.recorder, || 99));
        assert!(super::passed(due, memory.recorder, || 100));
        assert_eq!(
            memory.written().expect("the log"),
            [
                ("clock", r#"{"us":99}"#.to_owned()),
                ("clock", r#"{"us":100}"#.to_owned()),
            ]
        );
    }

    use std::io::Write as _;
    use verbatim_model::Pid;
    use verbatim_model::peer::{ProcessRun, Time};

    /// A reader that does not record.
    fn unrecorded() -> super::ReaderLog {
        super::ReaderLog {
            role: verbatim_recording::ids::ReaderRole::Outpost,
            recording: verbatim_process::recording::args::ChildRecording::Off,
        }
    }

    use verbatim_process::overlapped::{End, Flow, pipe};
    use verbatim_process::transport::{BlockingWriter, put_frame};
    use verbatim_reader_rules_rewrite::reader::Effect;

    use verbatim_model::peer::end::ReaderEnd;

    use super::{Ending, Item, Parts, Root, Shell, ShellInput, Stop, Undecoded, exit_code};
    use crate::platform::{CallsOnly, Element, WinPlatform};
    use verbatim_model::peer::FromListener;
    use verbatim_reader_rules_rewrite::crew::WorkerId;
    use verbatim_reader_rules_rewrite::role::ListenerAnswer;

    /// A root whose due has passed until it is stepped with `Due`, which
    /// writes down each input's kind.
    #[derive(Default)]
    struct Overdue {
        stepped: Vec<&'static str>,
    }

    impl Root for Overdue {
        type Sent = FromListener;

        fn message(
            &mut self,
            _: Parts<'_>,
            _: Time,
            _: &mut WinPlatform<CallsOnly>,
        ) -> Result<Vec<Effect<Element, FromListener>>, Stop> {
            self.stepped.push("other");
            Ok(Vec::new())
        }

        fn step(
            &mut self,
            input: ShellInput<FromListener>,
            _: Time,
            _: &mut WinPlatform<CallsOnly>,
        ) -> Result<Vec<Effect<Element, FromListener>>, ReaderEnd> {
            self.stepped.push(match input {
                ShellInput::Due => "due",
                ShellInput::Answered(ListenerAnswer::Exited(_)) => "exited",
                ShellInput::Completed(..)
                | ShellInput::Answered(
                    ListenerAnswer::Registered(_) | ListenerAnswer::Unopenable(_),
                )
                | ShellInput::Delivered(_) => "other",
            });
            Ok(Vec::new())
        }

        fn next_due(&self) -> Option<Time> {
            (!self.stepped.contains(&"due")).then_some(Time(0))
        }
    }

    /// A due that has passed is stepped before input queued behind it,
    /// though the port's wait returns that input first.
    #[test]
    fn a_passed_due_is_stepped_before_queued_input() {
        let stepped = std::thread::spawn(|| {
            let (_core_writes, commands) =
                pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
            let (_core_reads, messages) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
            let mut shell =
                Shell::new((commands, messages), &unrecorded(), || CallsOnly).expect("a shell");
            let run = ProcessRun {
                pid: Pid(4),
                created: 1,
            };
            shell
                .process
                .inbox
                .send(Item::Answered(ListenerAnswer::Exited(run)))
                .expect("queued");
            let mut root = Overdue::default();
            while !root.stepped.contains(&"exited") {
                shell.turn(&mut root).expect("a turn");
            }
            root.stepped
        })
        .join()
        .expect("the shell's thread");
        assert_eq!(stepped, ["due", "exited"]);
    }

    /// A root that is never due, which writes down how many inputs it took.
    #[derive(Default)]
    struct Counting {
        stepped: usize,
    }

    impl Root for Counting {
        type Sent = FromListener;

        /// Takes only the frame `ok`.
        fn message(
            &mut self,
            parts: Parts<'_>,
            _: Time,
            _: &mut WinPlatform<CallsOnly>,
        ) -> Result<Vec<Effect<Element, FromListener>>, Stop> {
            if parts.body != b"ok" {
                return Err(Stop::Undecoded(Undecoded("not ok".to_owned())));
            }
            self.stepped += 1;
            Ok(Vec::new())
        }

        fn step(
            &mut self,
            _: ShellInput<FromListener>,
            _: Time,
            _: &mut WinPlatform<CallsOnly>,
        ) -> Result<Vec<Effect<Element, FromListener>>, ReaderEnd> {
            self.stepped += 1;
            Ok(Vec::new())
        }

        fn next_due(&self) -> Option<Time> {
            None
        }
    }

    /// A frame of Core's that does not decode ends the reader as `Malformed`,
    /// its root never stepped with it: the reader cannot tell which request
    /// it was. The frame before it, read with it, is stepped.
    #[test]
    fn an_undecodable_frame_ends_the_reader() {
        let (ending, stepped) = std::thread::spawn(|| {
            let (core_writes, commands) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
            let (_core_reads, messages) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
            let mut shell =
                Shell::new((commands, messages), &unrecorded(), || CallsOnly).expect("a shell");
            let mut frame = Vec::new();
            for message in [&b"ok"[..], b"not a message"] {
                put_frame(&mut frame, |body| {
                    body.extend_from_slice(message);
                    Ok(())
                })
                .expect("framed");
            }
            let mut core = BlockingWriter::new(core_writes).expect("a writer");
            core.write_all(&frame).expect("written");
            // Core's end closes, so a shell that read past the frame would
            // end at the pipe's end, with another ending, rather than wait.
            drop(core);
            let mut root = Counting::default();
            let ending = loop {
                if let Err(ending) = shell.turn(&mut root) {
                    break ending;
                }
            };
            (ending, root.stepped)
        })
        .join()
        .expect("the shell's thread");
        assert!(matches!(ending, Ending::Undecoded(_)), "{ending:?}");
        assert_eq!(stepped, 1);
        assert_eq!(exit_code(&ending), ReaderEnd::Malformed);
    }

    /// A worker that could not start ends the reader as `StartFailed`
    /// before its root is stepped with what is queued behind it, which is
    /// kept for the shutdown to release.
    #[test]
    fn a_worker_that_could_not_start_ends_the_reader_as_start_failed() {
        let (ending, stepped, left) = std::thread::spawn(|| {
            let (_core_writes, commands) =
                pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
            let (_core_reads, messages) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
            let mut shell =
                Shell::new((commands, messages), &unrecorded(), || CallsOnly).expect("a shell");
            let unstarted = Item::Unstarted(WorkerId::mint(3), "no apartment".to_owned());
            shell.process.inbox.send(unstarted).expect("queued");
            let run = ProcessRun {
                pid: Pid(4),
                created: 1,
            };
            shell
                .process
                .inbox
                .send(Item::Answered(ListenerAnswer::Exited(run)))
                .expect("queued");
            let mut root = Counting::default();
            let ending = loop {
                if let Err(ending) = shell.turn(&mut root) {
                    break ending;
                }
            };
            (ending, root.stepped, shell.left.items.len())
        })
        .join()
        .expect("the shell's thread");
        assert!(
            matches!(&ending, Ending::WorkerUnstarted(worker, error) if *worker == WorkerId::mint(3) && error == "no apartment"),
            "{ending:?}"
        );
        assert_eq!((stepped, left), (0, 1));
        assert_eq!(exit_code(&ending), ReaderEnd::StartFailed);
    }

    /// Each ending exits with its deliberate end's code.
    #[test]
    fn each_ending_exits_with_its_code() {
        let error = || std::io::Error::other("failed");
        let cases = [
            (Ending::PipeEnded, ReaderEnd::PipeClosed),
            (Ending::PipeFailed(error()), ReaderEnd::PipeBroke),
            (Ending::Undecoded("bad".to_owned()), ReaderEnd::Malformed),
            (Ending::WriteFailed(error()), ReaderEnd::PipeBroke),
            (Ending::Port(error()), ReaderEnd::Defect),
            (
                Ending::WorkerUnstarted(WorkerId::mint(1), "no apartment".to_owned()),
                ReaderEnd::StartFailed,
            ),
        ];
        for (ending, end) in cases {
            assert_eq!(exit_code(&ending), end, "{ending:?}");
        }
    }
}
