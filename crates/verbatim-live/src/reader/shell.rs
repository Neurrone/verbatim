//! A reader's shell's live half: the main thread's [`Link`] over Windows,
//! which reads Core's command pipe, writes to Core, starts, feeds, abandons
//! and ends workers, asks the registration thread for registrations, their
//! ends and releases, without waiting.
//! The turn that steps the root and
//! makes its effects is the neutral half's
//! (`verbatim_reader_rules::shell`), which the replay runs too. At the end of Core's pipe, an
//! undecodable frame or a failed write it stops stepping and ends cleanly:
//! every registration closed, every
//! worker ended and waited for, abandoned ones included, its COM call
//! cancelled until it has ended, and the process ended without running
//! DLLs' detach code. An abandoned worker's COM call is cancelled at its
//! abandonment and again every 50 ms until its thread ends, each repeat a
//! timeout of the main thread's wait
//! (`crate::reader::worker::cancel`). A panic in a turn of the main
//! thread is caught, around them all (`verbatim_process::panics::catching`),
//! and ends the reader the same clean way with `ReaderEnd::Panicked`; the
//! root is not stepped again
//! (`books/dev/src/explanation/design/containment.md`, "A panic in a reader").
//!
//! The main thread holds no fact but the root: the worker table holds only
//! each live worker's channel, lease and thread, and an abandoned worker's
//! next cancel.

use std::convert::Infallible;
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use verbatim_log::{Category, SpanKind, under};
use verbatim_model::TraceId;
use verbatim_process::child::end_without_detach;
use verbatim_process::crash::{CrashReason, handshake};
use verbatim_process::link::{PipeWriter, RootPort, Woke as PortWoke, framed};
use verbatim_process::log;
use verbatim_process::overlapped::Wakes as _;
use verbatim_process::panics::catching;
use verbatim_process::port_queue::{Poster, Unposted};
use verbatim_process::recording::start::Own;
use verbatim_process::scheduling::{ThreadPriority, prioritize_role};
use verbatim_process::transport::{PortReader, Reading as PortReading};
use verbatim_protocol::peer::Time;
use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_protocol::peer::recording::ToReader;
use verbatim_protocol::peer::{FromListener, FromOutpost};
use verbatim_reader_rules::crew::WorkerId;
use verbatim_reader_rules::platform::{Runs, UnopenedElement};
use verbatim_reader_rules::registration::{Asked, AskedOf, Registers};
use verbatim_reader_rules::saved::Saves;
use verbatim_reader_rules::shell::workers::{Workers, Works};
use verbatim_reader_rules::shell::{
    self as neutral, Ending, Item, Link, PanickedOn, Reading, Root, SentPlaces, Unsent, Waits, Woke,
};
use verbatim_reader_rules::win_event::HookRefusals;
use verbatim_win32::threads::Mta;
use verbatim_windows_calls::api::{FailedWrite, Frames, Hands, LiveTurns, Sends, Untaken};
use verbatim_windows_calls::json::Body;

use crate::reader::Started;
use crate::reader::begin::StartFault;
use crate::reader::events::{Hearing, Hooks, Registering, forbid_com};
use crate::reader::platform::Element;
use crate::reader::worker::cancel::{self, CancelWake, Cancelling, WorkerThread};
use crate::reader::worker::{self, InTurn, Lease, Posted, ToWorker};
use verbatim_recording::ids::{Dir, PipeId, PipePlace};
use verbatim_recording::recorder::{Carrier, Recorder, Stamped, carrier};

/// A reader whose shell this is: what its root asks and is told crosses its
/// threads, and is written in their lines.
pub trait Served:
    Registers<
        Element,
        Job: Send + serde::Serialize,
        Done: Send + serde::Serialize,
        Asks: Send,
        Answer: Send + serde::Serialize,
        Delivered: Send + serde::Serialize + 'static,
        Registration: Send + serde::Serialize + 'static,
    > + serde::Serialize
    + Sized
    + 'static
{
    /// Sets the desktop's hooks, as its root asked, which refuse `refusals`, waiting
    /// until they are set, which calls no application: `hearing`'s root is handed them.
    ///
    /// # Errors
    ///
    /// Why they could not be set.
    fn set_hooks(
        refusals: Self::Refuses,
        hearing: &Hearing<Self::Delivered>,
    ) -> Result<Hooks, String>;
}

impl Served for FromListener {
    fn set_hooks(
        refusals: HookRefusals,
        hearing: &Hearing<Self::Delivered>,
    ) -> Result<Hooks, String> {
        #[cfg(test)]
        return Ok(crate::reader::events::set_unheard(refusals, hearing));
        #[cfg(not(test))]
        Hooks::start(refusals, hearing)
    }
}

impl Served for FromOutpost {
    fn set_hooks(none: Infallible, _: &Hearing<Self::Delivered>) -> Result<Hooks, String> {
        match none {}
    }
}

/// What a reader's callbacks and registration thread are reached by: the
/// process's hearing, its registrations
/// and the main thread's inbox.
pub struct Process<S: Served> {
    hearing: Hearing<S::Delivered>,
    registering: Registering<S>,
    inbox: Posts<S>,
}

/// The main thread's inbox: each item is written in a `send` line by the
/// thread that sends it, and stamped by that line, which the main thread's
/// `take` names.
struct Posts<S: Served>(Poster<Posting<S>>);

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

/// An item of the main thread's inbox, stamped by its `send` line.
type Posting<S> = Stamped<Item<Element, S>>;

impl<S: Served> Posts<S> {
    /// Sends `item`, stamped by the line `by` writes of it. One whose main
    /// thread has gone is dropped, the process ending.
    ///
    /// One the port refuses, as only a system out of memory has it do, ends the
    /// reader, which Core starts again: the main thread would wait for what is
    /// lost. Not by a panic, since the `WinEvent` procedure, one of the senders,
    /// catches its own and goes on without the event.
    fn send(&self, item: Item<Element, S>, by: &impl Hands) {
        match self.0.send(by.send(item)) {
            Ok(()) | Err(Unposted::Gone(_)) => {}
            Err(Unposted::Refused(_, error)) => {
                verbatim_log::defect!(
                    Category::Processes,
                    %error, "the reader's port refused a post; the reader ends"
                );
                end_for_what_is_lost();
            }
        }
    }
}

/// Ends the reader, which Core starts again: a thread would wait for ever for what
/// another could not be given.
fn end_for_what_is_lost() -> ! {
    handshake(CrashReason::Panicked);
    end_without_detach(ReaderEnd::Panicked.code())
}

/// A worker's channel: each job and end is written in a `send` line by
/// the main thread and stamped by it, which the worker's `take` names; a
/// checkpoint item is unstamped.
struct Jobs<S: Served>(Sender<Posted<S>>);

impl<S: Served> std::fmt::Debug for Jobs<S> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

impl<S: Served> Jobs<S> {
    /// Sends `message`, stamped by the line `by` writes of it.
    fn send(
        &self,
        message: ToWorker<S>,
        by: &impl Hands,
    ) -> Result<(), Box<mpsc::SendError<Posted<S>>>> {
        self.0
            .send(Posted::Stamped(Box::new(by.send(message))))
            .map_err(Box::new)
    }

    /// Posts the checkpoint item of the root part `root`, unstamped.
    fn checkpoint(&self, root: NonZeroU64) -> Result<(), Box<mpsc::SendError<Posted<S>>>> {
        self.0.send(Posted::Checkpoint(root)).map_err(Box::new)
    }
}

/// A live worker, as the main thread reaches it.
struct Live<S: Served> {
    /// Which it is, for a test's fault point.
    #[cfg(test)]
    id: WorkerId,
    jobs: Jobs<S>,
    lease: Leased,
    thread: WorkerThread,
}

/// A live worker's lease: while it is held, the worker's calls are let
/// through.
enum Leased {
    /// Held: the worker's calls are let through. The lease is kept only
    /// for its drop, which abandons the worker.
    Held(#[expect(dead_code, reason = "held for its drop")] Lease),
    /// Dropped when the root abandoned the worker: its calls are refused,
    /// and the call it is in is cancelled until its thread ends.
    Dropped(Cancelling),
}

/// A worker sent its end whose thread has not been joined.
enum Ended {
    /// One the root ended while it held its lease.
    Released(WorkerThread),
    /// One the root abandoned first, whose call is still cancelled until
    /// its thread ends: the release of what it holds may be a call too.
    Abandoned(WorkerThread, Cancelling),
}

impl Ended {
    fn thread(&self) -> &WorkerThread {
        match self {
            Self::Released(thread) | Self::Abandoned(thread, _) => thread,
        }
    }

    fn into_thread(self) -> WorkerThread {
        match self {
            Self::Released(thread) | Self::Abandoned(thread, _) => thread,
        }
    }
}

/// Starts the reader's log, whose lines name it `name`, on standard error, which Core made its log
/// file (ADR 0011, "Logging and latency").
pub(crate) fn start_log(name: &log::ProcessName) {
    log::start(name.clone(), None, log::Chosen::from_env());
}

/// Ends the process as `StartFailed`, for a reader that could not start
/// before its shell runs, such as one given a command line it cannot read.
pub(crate) fn start_failed() -> ! {
    end_without_detach(ReaderEnd::StartFailed.code())
}

/// Runs the root `make` makes on this thread over Core's pipes, `commands`
/// read and `messages` written, both opened for overlapped I/O, until its
/// clean end, which ends the process. Its workers run their steps as `runs`
/// says. Its lines are written
/// through the recorder `started` holds, which the reader's start handed out,
/// and the root is made with it, so that the calls it makes are recorded.
pub fn run<R: Root<Element, Sent: Served> + Saves>(
    make: impl FnOnce(&'static Recorder) -> R,
    started: Started,
    runs: Runs,
) -> ! {
    let shell = start(started, runs);
    let root = make(shell.recorder);
    shell.serve(root)
}

/// The main thread's shell, or the process's end when it cannot start.
fn start<S: Served>(started: Started, runs: Runs) -> Shell<S> {
    prioritize_role(verbatim_recording::threads::MAIN, ThreadPriority::Highest);
    match Shell::new(started, runs) {
        Ok(shell) => shell,
        Err(error) => {
            verbatim_log::error!(Category::Processes, %error, "the reader could not start");
            end_without_detach(ReaderEnd::StartFailed.code());
        }
    }
}

/// The main thread's resources: its [`Link`].
struct Shell<S: Served> {
    port: RootPort<Posting<S>>,
    process: Process<S>,
    /// The listener's hook thread, once its root asked for it.
    hooks: Option<Hooks>,
    reader: PortReader,
    writer: PipeWriter,
    /// The place of Core's next message, counted as each is read.
    received: NonZeroU32,
    /// The pipe of the reader's own messages, while it records.
    to_core: Option<PipeId>,
    /// The places of the reader's own messages, which the shell's neutral
    /// half counts as each is written.
    sent: SentPlaces,
    workers: Workers<Live<S>>,
    /// The threads of workers sent their end and not yet joined.
    ended: Vec<Ended>,
    /// What a worker's channel refused, which only a defect does, kept
    /// unreleased until the process ends.
    unsent: Vec<Posted<S>>,
    /// The process's recorder, handed out by its start.
    recorder: &'static Recorder,
    /// What it keeps of its ring, where it is traced: its copier among it, while
    /// it records.
    own: Option<Own>,
    /// The main thread's membership of the apartment, held for its life.
    _mta: Mta,
    runs: Runs,
    /// A test's start fault, taken at the first turn.
    fault: StartFault,
}

impl<S: Served> Shell<S> {
    fn new(started: Started, runs: Runs) -> std::io::Result<Self> {
        let Started {
            pipes: (commands, messages),
            recorder,
            own,
            origin,
            fault,
        } = started;
        let mta = Mta::join().map_err(std::io::Error::other)?;
        forbid_com();
        let mut port = RootPort::new()?;
        let inbox = Posts(port.inbox());
        let outside = Carrier::<carrier::Inbox>::of(recorder);
        let delivering = inbox.clone();
        let deliver = Arc::new(move |delivered| {
            delivering.send(Item::Delivered(delivered), &outside);
        });
        let hearing = Hearing::new(deliver, origin, recorder);
        // The one registration thread, which makes the reader's
        // registrations and releases what a thread that must stay
        // responsive dropped (`CallbackApis::blocking`), running with its client
        // made before the root, so that its first registration waits for no
        // start.
        verbatim_uia::start_registering_thread().map_err(std::io::Error::other)?;
        let telling = inbox.clone();
        let registering = Registering::start(&hearing, move |item, turn| {
            telling.send(item, turn);
        })?;
        let commands = port.associate(commands)?;
        // The first read starts as a posted wake of the reader's key.
        port.queue().wake(&commands)?;
        let reader = PortReader::new(commands);
        let writer = PipeWriter::new(port.associate(messages)?);
        let to_core = recorder.id().map(|child| PipeId {
            child,
            dir: Dir::ToCore,
        });
        Ok(Self {
            port,
            reader,
            writer,
            received: NonZeroU32::MIN,
            to_core,
            sent: SentPlaces::FIRST,
            workers: Workers::default(),
            ended: Vec::new(),
            unsent: Vec::new(),
            recorder,
            own,
            process: Process {
                hearing,
                registering,
                inbox,
            },
            hooks: None,
            _mta: mta,
            runs,
            fault,
        })
    }

    /// Serves until the clean end.
    fn serve<R: Root<Element, Sent = S> + Saves>(mut self, mut root: R) -> ! {
        // A debug build's start fault, raised at the first turn, once the
        // reader serves its pipes.
        self.fault.raise(|| finish_copying(self.own.as_ref()));
        let mut left = neutral::Left::default();
        let start = Carrier::<carrier::Start>::of(self.recorder);
        let make_turns = |start| {
            LiveTurns::of_thread(crate::System, start)
                .map_err(|_start| Ending::Defect("the main thread's turns are open already"))
        };
        let mut turns = None;
        let served = catching("a reader's main thread", || {
            let kept = (&mut turns, &mut left);
            neutral::serve(&mut root, &mut self, (start, make_turns), kept)
        });
        // After a panic the root is not stepped again: its records are the
        // process's state, and none can be trusted after an unwind.
        let ending = served.unwrap_or_else(|_| Ending::from(verbatim_reader_rules::job::Unwound));
        self.end(&ending, turns, (root, left))
    }

    /// Takes a completion of the port's: the writer's, the reader's, or
    /// another's, which is a defect. A write that completed is settled here,
    /// with no line and no clock read: it changes nothing the root reads.
    /// None for what is settled.
    fn completed(
        &mut self,
        completion: &verbatim_process::overlapped::Completion,
    ) -> Option<Woke<Element, S>> {
        if self.writer.owns(completion) {
            let failed = self.writer.complete(completion).err()?;
            return Some(Woke::Failed(FailedWrite::new(failed)));
        }
        if completion.key != self.reader.key() {
            verbatim_log::defect!(
                Category::Processes,
                key = completion.key,
                "a completion for no pipe of the reader's"
            );
            return None;
        }
        let mut frames = Vec::new();
        let mut undecoded = None;
        let reading = self.reader.take(completion, self.port.queue(), |parts| {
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
        #[cfg(test)]
        for (place, _) in (self.received.get()..).zip(&frames) {
            assert!(
                !verbatim_faults::hit(verbatim_faults::Fault::ReaderMessagePanics, &place),
                "a reader's main thread panics reading a message at its fault point"
            );
        }
        let frames = Frames::read(&mut self.received, frames);
        Some(Woke::Read { frames, then })
    }

    /// Joins each ended worker's thread that has finished, which does not
    /// block, so that the handles kept stay those of threads still ending.
    fn join_finished(&mut self) {
        let ended = std::mem::take(&mut self.ended);
        let (finished, ending): (Vec<_>, Vec<_>) = ended
            .into_iter()
            .partition(|ended| ended.thread().finished());
        self.ended = ending;
        for ended in finished {
            let _ = ended.into_thread().join();
        }
    }

    /// Cancels again, at `now`, the call of each abandoned worker whose
    /// thread has not ended, when one of them is due, and with it every
    /// one due within the interval ([`CancelWake`]), and gives when the
    /// next is due: none once no such worker is left. Read from the
    /// workers as they are now, so the wait it times is acted on.
    fn cancel_due(&mut self, now: Time) -> Option<Time> {
        self.join_finished();
        let wake = CancelWake::at(now, self.cancelling().map(|(cancelling, _)| &*cancelling));
        self.cancelling()
            .map(|(cancelling, thread)| cancelling.at(thread, wake))
            .min()
    }

    /// Each abandoned worker whose thread has not ended, with its cancels.
    fn cancelling(&mut self) -> impl Iterator<Item = (&mut Cancelling, &WorkerThread)> {
        let live = self
            .workers
            .values_mut()
            .filter_map(|live| match &mut live.lease {
                Leased::Dropped(cancelling) if !live.thread.finished() => {
                    Some((cancelling, &live.thread))
                }
                Leased::Dropped(_) | Leased::Held(_) => None,
            });
        let ended = self.ended.iter_mut().filter_map(|ended| match ended {
            Ended::Abandoned(thread, cancelling) => Some((cancelling, &*thread)),
            Ended::Released(_) => None,
        });
        live.chain(ended)
    }

    /// The clean end: every worker's channel closed, at which its loop ends,
    /// with no line, and its thread waited for, abandoned ones included, so that no call is cut off; then every
    /// registration closed, which waits for no running callback, after every
    /// registration asked before, which the registration thread makes in
    /// order, unless that thread panicked, whose registrations are left
    /// as they are; the hooks removed; and the process
    /// ended without detach code, which releases nothing the root holds, nor
    /// what was left unstepped and unmade, `held`. At a defect the process
    /// ends at once, holding everything. The main thread's loop is over first,
    /// its `turns` with it, which it has made none of when a start's effect
    /// panicked.
    fn end<H>(mut self, ending: &Ending, turns: Option<LiveTurns<crate::System>>, held: H) -> ! {
        let end = neutral::exit_code(ending);
        let code = end.code();
        let over = neutral::over(ending, end);
        let _after = match turns {
            Some(turns) => turns.over(&over),
            None => Carrier::<carrier::Start>::of(self.recorder).over(&over),
        };
        #[cfg(test)]
        assert!(
            !verbatim_faults::hit(verbatim_faults::Fault::ReaderEndPanics, &()),
            "a reader's main thread panics in its clean end at its fault point"
        );
        if let Ending::Defect(_) = ending {
            log::finish(verbatim_recording::recorder::quit());
            finish_copying(self.own.as_ref());
            let _held = (held, self);
            end_without_detach(code);
        }
        let mut threads: Vec<WorkerThread> = std::mem::take(&mut self.ended)
            .into_iter()
            .map(Ended::into_thread)
            .collect();
        for live in std::mem::take(&mut self.workers).into_values() {
            let Live {
                jobs,
                lease,
                thread,
                ..
            } = live;
            // The lease first, so that a program its cancel stops makes no
            // further call.
            drop(lease);
            drop(jobs);
            threads.push(thread);
        }
        cancel::end_all(threads);
        if !matches!(ending, Ending::Panicked(PanickedOn::Registration)) {
            self.process.registering.end();
        }
        drop(self.hooks.take());
        log::finish(verbatim_recording::recorder::quit());
        finish_copying(self.own.as_ref());
        let _held = held;
        end_without_detach(code)
    }
}

/// How long a reader waits for its copier's last look: what a stuck disk adds to
/// its end.
const COPIED_WITHIN: Duration = Duration::from_secs(1);

/// Waits until the copier in `own` has copied the reader's last line, since nobody may be
/// left to save it: a reader of a Core that crashed ends after it.
fn finish_copying(own: Option<&Own>) {
    if let Some(copier) = own.and_then(|own| own.copier.as_ref()) {
        // Where it does not finish in time, the reader's parent saves the rest,
        // or the log ends early and says so.
        let _finished = copier.finish(COPIED_WITHIN);
    }
}

impl<S: Served> Works<Element, S> for Live<S> {
    type Unsent = Box<mpsc::SendError<Posted<S>>>;

    fn post(&mut self, message: ToWorker<S>, by: &impl Sends) -> Result<(), Self::Unsent> {
        #[cfg(test)]
        contained::posting(self.id, &self.thread);
        self.jobs.send(message, by)
    }

    /// Its own reading of the clock times its cancels alone, against the
    /// wait's. No root and no rule reads it: the root learns of a cancelled
    /// call only by its worker's recorded answer.
    fn abandon(&mut self) {
        let now = Time(verbatim_process::clock::now_us());
        self.lease = Leased::Dropped(Cancelling::begin(&self.thread, now));
    }
}

impl<S: Served> Link<Element, S> for Shell<S> {
    type Worker = Live<S>;

    /// Writes `send` before the write and, when the write fails as it is
    /// made, its `unwritten` line, so the replay fails the same write.
    fn send(
        &mut self,
        _: S,
        body: &Body,
        place: NonZeroU32,
        by: &impl Sends,
    ) -> Result<(), Unsent> {
        let frame = framed(body).map_err(Unsent::Failed)?;
        let at = self.to_core.map(|pipe| PipePlace { pipe, place });
        if let Some(at) = at {
            by.pipe_send(at);
        }
        self.writer.send(frame).map_err(|unsent| match unsent {
            verbatim_process::link::Unsent::Failed(error) => {
                if let Some(at) = at {
                    by.unwritten(at, &error);
                }
                Unsent::Failed(error)
            }
            verbatim_process::link::Unsent::Ended => Unsent::AfterEnd,
        })
    }

    fn workers(&mut self) -> &mut Workers<Live<S>> {
        &mut self.workers
    }

    fn places(&mut self) -> &mut SentPlaces {
        &mut self.sent
    }

    fn start(&mut self, id: WorkerId) -> Live<S> {
        let (lease, leased) = Lease::new();
        let (jobs, taken) = mpsc::channel();
        let inbox = self.process.inbox.clone();
        let done = move |item, turn: &InTurn<'_>| {
            inbox.send(item, turn);
        };
        let inbox = self.process.inbox.clone();
        let unstarted = move |worker, error, jobs, start: &Carrier<carrier::Start>| {
            // Never closed, so that what the root sends the worker before it
            // takes this word, which ends the reader, is kept unreleased
            // until the process ends, as all the root holds is.
            std::mem::forget(jobs);
            inbox.send(Item::Unstarted(worker, error), start);
        };
        let tells = (done, unstarted);
        match worker::spawn(id, self.runs, leased, taken, tells, self.recorder) {
            Ok(thread) => Live {
                #[cfg(test)]
                id,
                jobs: Jobs(jobs),
                lease: Leased::Held(lease),
                thread,
            },
            Err(error) => {
                verbatim_log::error!(
                    Category::Processes,
                    %error, worker = id.get(), "a worker's thread could not start"
                );
                end_without_detach(ReaderEnd::StartFailed.code());
            }
        }
    }

    fn ended(&mut self, _: WorkerId, sent: Live<S>) {
        self.ended.push(match sent.lease {
            Leased::Held(_) => Ended::Released(sent.thread),
            Leased::Dropped(cancelling) => Ended::Abandoned(sent.thread, cancelling),
        });
        self.join_finished();
    }

    fn keep(&mut self, unsent: Box<mpsc::SendError<Posted<S>>>) {
        self.unsent.push(unsent.0);
    }

    fn ask(&mut self, asks: S::Asks, by: &impl Sends) {
        match S::to_ask(asks) {
            AskedOf::Registration(asked) => self.process.registering.ask(asked, by),
            AskedOf::Hooks(refusals) => match S::set_hooks(refusals, &self.process.hearing) {
                Ok(hooks) => self.hooks = Some(hooks),
                Err(error) => {
                    verbatim_log::error!(
                        Category::Processes,
                        %error, "the reader's hooks could not be installed"
                    );
                    end_without_detach(ReaderEnd::StartFailed.code());
                }
            },
            // Its root asked for its hooks first, which are set as it asks.
            AskedOf::Refusals(refusals) => {
                let hooks = self.hooks.as_ref();
                let sent = hooks.map(|hooks| hooks.change(refusals.into(), by));
                if sent != Some(Ok(())) {
                    verbatim_log::defect!(
                        Category::Processes,
                        ?sent,
                        "the hook thread takes no refusals; the reader ends"
                    );
                    end_for_what_is_lost();
                }
            }
        }
    }

    fn release(&mut self, elements: Vec<UnopenedElement<Element>>, by: &impl Sends) {
        self.process.registering.ask(Asked::release(elements), by);
    }

    /// A copier dropped stops at its next look. A reader that is not traced can
    /// record nothing, and the recording's account says so.
    fn record(&mut self, message: ToReader, by: &impl Sends) {
        let Some(own) = &mut self.own else {
            return;
        };
        own.copier = match message {
            ToReader::StartRecording(folder) => folder.path().and_then(|folder| {
                let post = || self.process.inbox.send(Item::RecordingBegun, by);
                (own.traced).start_in_mid_run(self.recorder, &folder, post)
            }),
            ToReader::StopRecording => None,
        };
    }

    fn logged(&mut self, trace: Option<TraceId>, what: &'static str) {
        under(SpanKind::Effect, trace, || {
            verbatim_log::handled!(Category::Processes, what, "the root dropped something");
        });
    }

    fn defect(&mut self, trace: Option<TraceId>, what: &'static str) {
        under(SpanKind::Effect, trace, || {
            verbatim_log::defect!(Category::Processes, what, "the root dropped a defect");
        });
    }

    fn job_panicked(&mut self) {
        self.defect(None, "a worker's job panicked");
    }
}

impl<S: Served> Waits<Element, S> for Shell<S> {
    fn between<R: Saves>(&mut self, root: &R) {
        self.checkpoint(root);
    }

    /// Waits until `until` or what wakes the port first. While an
    /// abandoned worker's thread has not ended, the wait ends at its next
    /// cancel too, which is made and the wait made again, unseen by the
    /// root, since a cancel changes no fact the root reads: its call's
    /// failure comes as the worker's answer. Its reading of the clock times
    /// the wait and the cancels alone: the due is judged by the turn's.
    fn wait(&mut self, until: Option<Time>) -> Woke<Element, S> {
        loop {
            let now = Time(verbatim_process::clock::now_us());
            let cancel = self.cancel_due(now);
            // The next cancel times the wait only when it comes before the
            // root's due.
            let cancel = cancel.filter(|cancel| until.is_none_or(|due| cancel.0 < due.0));
            // The timeout is the wait's own: the due is judged as its wake is
            // taken.
            let timeout = cancel
                .or(until)
                .map(|at| Duration::from_micros(at.0.saturating_sub(now.0)));
            let woke = match self.port.wait(timeout) {
                Err(error) => Some(Woke::Unwaited(error)),
                Ok(PortWoke::Due) if cancel.is_some() => None,
                Ok(PortWoke::Due) => until.map(|due| Woke::Own(Untaken::due(due.0))),
                Ok(PortWoke::Item(item)) => Some(Woke::Own(Untaken::items([item]))),
                Ok(PortWoke::Io(completion)) => self.completed(&completion),
            };
            if let Some(woke) = woke {
                return woke;
            }
        }
    }
}

mod checkpoint;
#[cfg(test)]
pub(crate) mod contained;
#[cfg(test)]
mod tests;
