//! A reader's shell's live half: the main thread's [`Link`] over Windows,
//! which reads Core's command pipe, writes to Core, starts, feeds, abandons
//! and ends workers, asks the registration thread for registrations, their
//! ends and releases, without waiting.
//! The turn that steps the root and
//! makes its effects is the neutral half's
//! (`verbatim_reader_rules_rewrite::shell`), which the replay runs too. At the end of Core's pipe, an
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
//! root is not stepped again (containment's design, section 1.3).
//!
//! The main thread holds no fact but the root: the worker table holds only
//! each live worker's channel, lease and thread, and an abandoned worker's
//! next cancel.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use verbatim_log::{Category, SpanKind, under};
use verbatim_model::TraceId;
use verbatim_process::child::end_without_detach;
use verbatim_process::link::{Inbox, PipeWriter, RootPort, Unposted, Woke as PortWoke, encode};
use verbatim_process::log;
use verbatim_process::panics::catching;
use verbatim_process::scheduling::{ThreadPriority, prioritize_role};
use verbatim_process::transport::{PortReader, Reading as PortReading};
use verbatim_protocol::peer::Time;
use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_protocol::peer::{FromListener, FromOutpost};
use verbatim_reader_rules_rewrite::arena::Names;
use verbatim_reader_rules_rewrite::crew::WorkerId;
use verbatim_reader_rules_rewrite::platform::{Runs, UnopenedElement};
use verbatim_reader_rules_rewrite::role::{ListenerAsks, OutpostAsks};
use verbatim_reader_rules_rewrite::saved::Saves;
use verbatim_reader_rules_rewrite::shell::{
    self as neutral, Defect, Ending, Io, Item, Link, PanickedOn, Reading, Root, Unsent, Waits, Woke,
};
use verbatim_reader_rules_rewrite::win_event::DesktopHook;
use verbatim_reader_rules_rewrite::worker::{Job, Outcome};
use verbatim_win32::threads::Mta;
use verbatim_windows_calls::api::{ClockApi, Recorded};

use crate::reader::Started;
use crate::reader::begin::StartFault;
use crate::reader::events::{Hearing, Hooks, Registering, Registers, forbid_com};
use crate::reader::platform::Element;
use crate::reader::worker::cancel::{self, CancelWake, Cancelling, WorkerThread};
use crate::reader::worker::{self, Done, Lease, Posted, ToWorker};
use verbatim_recording::ids::{Dir, PipeId, Places};
use verbatim_recording::line::{IoFailure, Json, Unwritten};
use verbatim_recording::recorder::{Recorder, Stamped};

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
    /// Makes what the root asked, without waiting: its answer comes to the
    /// inbox.
    fn ask(process: &mut Process<Self>, asks: Self::Asks);
}

/// What the shell's own part of a reader reaches: the process's hearing
/// and the main thread's inbox.
pub struct Process<S: Served> {
    hearing: Hearing<S::Delivered>,
    registering: Registering<S>,
    inbox: Posts<S>,
}

impl Served for FromListener {
    fn ask(process: &mut Process<Self>, asks: ListenerAsks) {
        match asks {
            ListenerAsks::RegisterDesktop => process.registering.register(()),
        }
    }
}

impl Served for FromOutpost {
    fn ask(process: &mut Process<Self>, asks: OutpostAsks<Element>) {
        match asks {
            OutpostAsks::Register(following) => process.registering.register(following),
            OutpostAsks::Unregister(number) => process.registering.unregister(number),
        }
    }
}

/// The main thread's inbox: each item is written in a `send` line by the
/// thread that sends it, and stamped by that line, which the main thread's
/// `take` names.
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
/// the main thread and stamped by it, which the worker's `take` names; a
/// checkpoint item is unstamped.
struct Jobs<S: Served>(Sender<Posted<S>>, &'static Recorder);

impl<S: Served> std::fmt::Debug for Jobs<S> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

impl<S: Served> Jobs<S> {
    /// Sends `message`, stamped.
    fn send(&self, message: ToWorker<S>) -> Result<(), Box<mpsc::SendError<Posted<S>>>> {
        self.0
            .send(Posted::Stamped(Box::new(self.1.send(message))))
            .map_err(Box::new)
    }

    /// Posts the checkpoint item, unstamped.
    fn checkpoint(&self) -> Result<(), Box<mpsc::SendError<Posted<S>>>> {
        self.0.send(Posted::Checkpoint).map_err(Box::new)
    }
}

/// A live worker, as the main thread reaches it.
struct Live<S: Served> {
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
/// says. It installs no hooks: the outpost's. Its lines are written
/// through the recorder `started` holds, which the reader's start handed out,
/// and the root is made with it, so that the calls it makes are recorded.
pub fn run<R: Root<Element, Sent: Served> + Saves>(
    make: impl FnOnce(&'static Recorder) -> R,
    started: Started,
    runs: Runs,
) -> ! {
    let shell = start(started, runs);
    let root = make(shell.recorder);
    shell.serve(root, None)
}

/// Runs the root `make` makes as [`run`] does, with the listener's hooks
/// over the desktop installed on a hook thread before its start; `make` is
/// given each hook's event and recording id, which the root's part holds.
pub fn run_listener<R: Root<Element, Sent = FromListener> + Saves>(
    make: impl FnOnce(&'static Recorder, Vec<DesktopHook>) -> R,
    started: Started,
    runs: Runs,
) -> ! {
    let shell = start(started, runs);
    let (hooks, set) = match Hooks::start(&shell.process.hearing) {
        Ok(started) => started,
        Err(error) => {
            verbatim_log::error!(
                Category::Processes,
                %error, "the reader's hooks could not be installed"
            );
            end_without_detach(ReaderEnd::StartFailed.code());
        }
    };
    let root = make(shell.recorder, set);
    shell.serve(root, Some(hooks))
}

/// The main thread's shell, or the process's end when it cannot start.
fn start<S: Served>(started: Started, runs: Runs) -> Shell<S> {
    prioritize_role("main", ThreadPriority::Highest);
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
    reader: PortReader,
    writer: PipeWriter,
    /// The places of Core's messages and of the reader's own, while it
    /// records.
    places: Option<PipePlaces>,
    workers: BTreeMap<WorkerId, Live<S>>,
    /// The threads of workers sent their end and not yet joined.
    ended: Vec<Ended>,
    /// What a worker's channel refused, which only a defect does, kept
    /// unreleased until the process ends.
    unsent: Vec<Posted<S>>,
    /// The run's clock, each read recorded.
    clock: Recorded<crate::System>,
    /// The process's recorder, handed out by its start.
    recorder: &'static Recorder,
    /// The main thread's membership of the apartment, held for its life.
    _mta: Mta,
    runs: Runs,
    /// A test's start fault, taken at the first turn.
    fault: StartFault,
}

/// The places of a reader's pipe, counted by its main thread.
struct PipePlaces {
    /// Of Core's messages, as each is read.
    received: Places,
    /// Of the reader's own, as each is written.
    sent: Places,
}

impl<S: Served> Shell<S> {
    fn new(started: Started, runs: Runs) -> std::io::Result<Self> {
        let Started {
            pipes: (commands, messages),
            recorder,
            origin,
            fault,
        } = started;
        let mta = Mta::join().map_err(std::io::Error::other)?;
        forbid_com();
        let mut port = RootPort::new()?;
        let inbox = Posts(port.inbox(), recorder);
        let delivering = inbox.clone();
        let deliver = Arc::new(move |delivered| {
            let _ = delivering.send(Item::Delivered(delivered));
        });
        let hearing = Hearing::new(deliver, origin, recorder);
        // The one registration thread, which makes the reader's
        // registrations and releases what a thread that must stay
        // responsive dropped (`CallbackApis::blocking`), running with its client
        // made before the root, so that its first registration waits for no
        // start.
        verbatim_uia::start_registering_thread().map_err(std::io::Error::other)?;
        let answering = inbox.clone();
        let ending = inbox.clone();
        let registering = Registering::start(
            &hearing,
            move |answer| {
                let _ = answering.send(Item::Answered(answer));
            },
            move || {
                let _ = ending.send(Item::RegistrationPanicked);
            },
        )?;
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
            clock: Recorded::new(crate::System, recorder),
            recorder,
            process: Process {
                hearing,
                registering,
                inbox,
            },
            _mta: mta,
            runs,
            fault,
        })
    }

    /// Serves until the clean end.
    fn serve<R: Root<Element, Sent = S> + Saves>(mut self, mut root: R, hooks: Option<Hooks>) -> ! {
        // A debug build's `listener:crash` or `outpost:crash`, raised at
        // the first turn, once the reader serves its pipes.
        if self.fault == StartFault::Crash {
            verbatim_process::guardian::page::crash::raise_access_violation();
        }
        let mut left = neutral::Left::default();
        let served = catching("a reader's main thread", || {
            neutral::serve(&mut root, &mut self, &mut left)
        });
        // After a panic the root is not stepped again: its records are the
        // process's state, and none can be trusted after an unwind.
        let ending = served.unwrap_or(Ending::Panicked(PanickedOn::MainThread));
        self.end(&ending, hooks, (root, left))
    }

    /// Takes a completion of the port's: the writer's, the reader's, or
    /// another's, which is a defect. A write that failed as it completed is
    /// written as its `unwritten` line, a turn of the replay's.
    fn completed(&mut self, completion: &verbatim_process::overlapped::Completion) -> Io {
        if self.writer.owns(completion) {
            let written = self.writer.complete(completion);
            if let Err(error) = &written {
                let error = IoFailure::of(error);
                self.recorder.unwritten(Unwritten::Completing { error });
            }
            return Io::Written(written);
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

    /// The clean end: every worker sent its end and waited for,
    /// abandoned ones included, so that no call is cut off; then every
    /// registration closed, which waits for running callbacks, after every
    /// registration asked before, which the registration thread makes in
    /// order, unless that thread panicked, whose registrations are left
    /// as they are; the hooks removed; and the process
    /// ended without detach code, which releases nothing the root holds, nor
    /// what was left unstepped and unmade, `held`. At a defect the process
    /// ends at once, holding everything.
    fn end<H>(mut self, ending: &Ending, hooks: Option<Hooks>, held: H) -> ! {
        #[cfg(test)]
        assert!(
            !verbatim_faults::hit(verbatim_faults::Fault::ReaderEndPanics, &()),
            "a reader's main thread panics in its clean end at its fault point"
        );
        let code = neutral::exit_code(ending).code();
        if let Ending::Defect(_) = ending {
            let _held = (held, self);
            log::finish(verbatim_recording::recorder::quit());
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
            } = live;
            // The lease first, so that a program its cancel stops makes no
            // further call.
            drop(lease);
            let _ = jobs.send(ToWorker::End(Outcome::Done));
            threads.push(thread);
        }
        cancel::end_all(threads);
        if !matches!(ending, Ending::Panicked(PanickedOn::Registration)) {
            self.process.registering.end();
        }
        drop(hooks);
        log::finish(verbatim_recording::recorder::quit());
        let _held = held;
        end_without_detach(code)
    }
}

impl<S: Served> ClockApi for Shell<S> {
    type Unread = std::convert::Infallible;

    fn now(&mut self) -> Result<u64, std::convert::Infallible> {
        self.clock.now()
    }
}

impl<S: Served> Link<Element, S> for Shell<S> {
    type Posted = Posting<S>;

    fn take(&mut self, posted: Self::Posted) -> Item<Element, S> {
        self.recorder.take(posted)
    }

    fn received(&mut self, body: &[u8]) {
        let Some(places) = &mut self.places else {
            return;
        };
        // The `receive` line is the root's input, taken on this thread with
        // no hand-off, so its stamp names nothing more. A body that is not
        // JSON, which ends the reader, is kept as text.
        let at = places.received.next_place();
        #[cfg(test)]
        assert!(
            !verbatim_faults::hit(verbatim_faults::Fault::ReaderMessagePanics, &at.place.get()),
            "a reader's main thread panics reading a message at its fault point"
        );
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

    /// Writes `send` before the write and, when the write fails as it is
    /// made, its `unwritten` line, so the replay fails the same write.
    fn send(&mut self, message: S) -> Result<(), Unsent> {
        let frame = encode(&message).map_err(Unsent::Failed)?;
        let at = self.places.as_mut().map(|places| places.sent.next_place());
        if let Some(at) = at {
            self.recorder.pipe_send(at);
        }
        self.writer.send(frame).map_err(|unsent| match unsent {
            verbatim_process::link::Unsent::Failed(error) => {
                if let Some(at) = at {
                    let error = IoFailure::of(&error);
                    self.recorder.unwritten(Unwritten::Sending { at, error });
                }
                Unsent::Failed(error)
            }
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
                Done::Panicked => Item::Panicked(worker),
                Done::Unstarted(error) => Item::Unstarted(worker, error),
            });
        };
        match worker::spawn(id, self.runs, leased, taken, done, self.recorder) {
            Ok(thread) => {
                let lease = Leased::Held(lease);
                let jobs = Jobs(jobs, self.recorder);
                self.workers.insert(
                    id,
                    Live {
                        jobs,
                        lease,
                        thread,
                    },
                );
            }
            Err(error) => {
                verbatim_log::error!(
                    Category::Processes,
                    %error, worker = id.get(), "a worker's thread could not start"
                );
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
        // A worker's thread ends only at its end: after a panic it waits for
        // that end.
        if let Err(unsent) = live.jobs.send(ToWorker::End(outcome)) {
            self.unsent.push(unsent.0);
            return Err(Defect("the end of a worker whose thread has ended"));
        }
        self.ended.push(match live.lease {
            Leased::Held(_) => Ended::Released(live.thread),
            Leased::Dropped(cancelling) => Ended::Abandoned(live.thread, cancelling),
        });
        self.join_finished();
        Ok(())
    }

    fn abandon(&mut self, worker: WorkerId) -> Result<(), Defect> {
        match self.workers.get_mut(&worker) {
            Some(live) => {
                let now = Time(verbatim_process::clock::now_us());
                live.lease = Leased::Dropped(Cancelling::begin(&live.thread, now));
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
}

impl<S: Served> Waits<Element, S> for Shell<S> {
    fn between<R: Saves>(&mut self, root: &R) {
        self.checkpoint(root);
    }

    /// Waits until `until` or what wakes the port first. While an
    /// abandoned worker's thread has not ended, the wait ends at its next
    /// cancel too, which is made and the wait made again, unseen by the
    /// root, since a cancel changes no fact the root reads: its call's
    /// failure comes as the worker's answer.
    fn wait(&mut self, until: Option<Time>) -> std::io::Result<Woke<Self::Posted>> {
        loop {
            let now = Time(verbatim_process::clock::now_us());
            let cancel = self.cancel_due(now);
            // The next cancel times the wait only when it comes before the
            // root's due.
            let cancel = cancel.filter(|cancel| until.is_none_or(|due| cancel.0 < due.0));
            // The timeout is the wait's own: the due is judged by a
            // recorded read after the wake.
            let timeout = cancel
                .or(until)
                .map(|at| Duration::from_micros(at.0.saturating_sub(now.0)));
            return Ok(match self.port.wait(timeout)? {
                PortWoke::Due if cancel.is_some() => continue,
                PortWoke::Due => Woke::Due,
                PortWoke::Inbox(items) => Woke::Items(items),
                PortWoke::Io(completion) => Woke::Io(self.completed(&completion)),
            });
        }
    }
}

mod checkpoint;
#[cfg(test)]
mod contained;
#[cfg(test)]
mod tests;
