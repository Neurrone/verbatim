//! A reader's shell's neutral half, which the live shell and the replay
//! both run: its main thread's turn, which steps the
//! root once per input in the order the inputs came, its due stepped first
//! once it has passed, and the effects of each step made in order through
//! the shell's [`Link`]. At the end of Core's pipe, an undecodable frame, a
//! failed write or the root's own end, it stops stepping and says why
//! ([`Ending`]), with what it had not stepped or made ([`Left`]), which the
//! main thread never releases. A write that fails because Core closed its
//! pipe decides nothing: the reader stops stepping, and the read alone says
//! how the pipe ended ([`Stopped::PipeClosed`]).
//!
//! Each input is written in the recording by the link where it is taken: a
//! frame of Core's as its `receive` line, a thread's item as its `take`
//! line, a due as its `due` line, and each read of the clock as its `clock`
//! line, so the replay, which takes them from those lines, runs this same
//! half.

use std::fmt::Debug;
use std::io;

use serde::de::DeserializeOwned;
use verbatim_log::{self as log, Category};
use verbatim_model::TraceId;
use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_protocol::peer::{Time, Worked};
use verbatim_windows_calls::api::{ClockApi, Missed};

use crate::arena::Names;
use crate::crew::WorkerId;
use crate::platform::UnopenedElement;
use crate::reader::Effect;
use crate::role::Hears;
use crate::saved::Saves;
use crate::worker::{Job, Outcome};

/// What a root takes besides Core's messages ([`Root::message`]).
#[derive(Debug)]
pub enum ShellInput<E: Debug, S: Hears<E>> {
    /// What a worker's job gave, with the job's figures.
    Completed(WorkerId, Box<Outcome<E, S>>, Worked),
    /// A worker's job panicked: the worker takes nothing more but its end.
    Panicked(WorkerId),
    /// The process's answer to what the root asked of it beyond the
    /// shared effects: a registration made, or a process's exit.
    Answered(S::Answer),
    /// What a callback heard.
    Delivered(S::Delivered),
    /// What the root said is due is.
    Due,
}

/// A reader's root, as its shell steps it.
pub trait Root<E: Debug> {
    /// What it writes Core, which names its part of the shell.
    type Sent: Hears<E>;

    /// What it does at its start, before any input.
    fn start(&mut self) -> Vec<Effect<E, Self::Sent>>;

    /// Takes a frame of Core's, its body `body`, at `now`, decoded by the
    /// root's own state, and says what
    /// to do.
    ///
    /// # Errors
    ///
    /// The frame is no message the root's state takes, which ends the
    /// reader `Malformed`, or the root ends the reader.
    fn message(&mut self, body: &[u8], now: Time) -> Result<Vec<Effect<E, Self::Sent>>, Stop>;

    /// Takes an input at `now`, and says what to do.
    ///
    /// # Errors
    ///
    /// The root ends the reader, with this end.
    fn step(
        &mut self,
        input: ShellInput<E, Self::Sent>,
        now: Time,
    ) -> Result<Vec<Effect<E, Self::Sent>>, ReaderEnd>;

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
    /// Only in the replay: a read of the root's own that the recording does
    /// not hold ([`Ending::Unread`]).
    Unread(Missed),
}

/// A frame whose body did not decode as the message expected: why, quoting
/// none of the body.
#[derive(Debug)]
pub struct Undecoded(pub String);

impl From<Undecoded> for Stop {
    fn from(undecoded: Undecoded) -> Self {
        Self::Undecoded(undecoded)
    }
}

/// The message a frame's body holds, JSON: a frame's decode decides
/// nothing about Windows.
///
/// # Errors
///
/// The body is not the message.
pub fn decode<M: DeserializeOwned>(body: &[u8]) -> Result<M, Undecoded> {
    serde_json::from_slice(body).map_err(|error| Undecoded(log::json_error(&error)))
}

/// What a reader's other threads hand its main thread, in its inbox.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(bound(
    serialize = "Outcome<E, S>: serde::Serialize, S::Answer: serde::Serialize, \
                           S::Delivered: serde::Serialize",
    deserialize = "Outcome<E, S>: serde::de::DeserializeOwned, \
                   S::Answer: serde::de::DeserializeOwned, \
                   S::Delivered: serde::de::DeserializeOwned"
))]
pub enum Item<E: Debug, S: Hears<E>> {
    /// A worker's job ran.
    Completed(WorkerId, Outcome<E, S>, Worked),
    /// A worker's job panicked, its one word for that job, after which it
    /// takes nothing but its end.
    Panicked(WorkerId),
    /// A worker that could not start, with why.
    Unstarted(WorkerId, String),
    /// An item of the registration thread's panicked: the reader ends,
    /// leaving its registrations unclosed.
    RegistrationPanicked,
    /// The process's answer to what the root asked: the registration
    /// thread's to a registration, or a process's exit, told by its wait,
    /// or by the main thread itself for one that had exited.
    Answered(S::Answer),
    /// What a callback heard.
    Delivered(S::Delivered),
}

/// What one wait of the main thread brought.
#[derive(Debug)]
pub enum Woke<P> {
    /// The root's due came.
    Due,
    /// Items other threads posted, in order, not yet taken.
    Items(Vec<P>),
    /// A completion of the pipes'.
    Io(Io),
}

/// A completion of the pipes' (`Woke::Io`).
#[derive(Debug)]
pub enum Io {
    /// A write to Core completed, or failed.
    Written(io::Result<()>),
    /// A read of Core's pipe completed: the frames it gave, in order, then
    /// how the read stands.
    Read {
        /// The frames' bodies.
        frames: Vec<Vec<u8>>,
        /// How the read stands after them.
        then: Reading,
    },
    /// A completion of no pipe of the reader's, with its key: a defect of
    /// the shell's, logged.
    Stray(usize),
}

/// How Core's pipe's read stands after its frames.
#[derive(Debug)]
pub enum Reading {
    /// Another read is under way.
    Going,
    /// The pipe ended: between frames, or with this error.
    Ended(io::Result<()>),
    /// The frame after those given did not decode as a frame.
    Undecoded(String),
}

/// A write to Core that was not made.
#[derive(Debug)]
pub enum Unsent {
    /// It failed.
    Failed(io::Error),
    /// The writer had ended, which only a defect does.
    AfterEnd,
}

/// Something only a defect of the shell's does.
#[derive(Debug)]
pub struct Defect(pub &'static str);

/// What a reader's main thread reaches beside its root: its pipes, its
/// workers, its own threads and its clock. Each method makes one thing and
/// decides nothing.
pub trait Link<E: Debug, S: Hears<E>>: ClockApi {
    /// An item another thread posted, until it is taken.
    type Posted;

    /// Takes `posted` as it is about to be stepped: live, its `take` line
    /// is written, and a process's exit is struck from its waits.
    fn take(&mut self, posted: Self::Posted) -> Item<E, S>;

    /// Takes a frame of Core's, `body`, as it is about to be stepped: live,
    /// its `receive` line is written.
    fn received(&mut self, body: &[u8]);

    /// Tells that the root's due is stepped: live, its `due` line.
    fn due(&mut self);

    /// Writes `message` to Core.
    ///
    /// # Errors
    ///
    /// It was not written.
    fn send(&mut self, message: S) -> Result<(), Unsent>;

    /// Starts worker `worker`.
    fn start(&mut self, worker: WorkerId);

    /// Gives worker `worker` `job`, lent `names`.
    ///
    /// # Errors
    ///
    /// The worker has no channel or has ended, which only a defect does.
    fn job(&mut self, worker: WorkerId, job: Job<E, S>, names: Names<E>) -> Result<(), Defect>;

    /// Ends worker `worker`, which lets go of `outcome` and then of all it
    /// keeps.
    ///
    /// # Errors
    ///
    /// As [`Link::job`].
    fn end(&mut self, worker: WorkerId, outcome: Outcome<E, S>) -> Result<(), Defect>;

    /// Abandons worker `worker` to the call it is in.
    ///
    /// # Errors
    ///
    /// The worker has no channel, which only a defect does.
    fn abandon(&mut self, worker: WorkerId) -> Result<(), Defect>;

    /// Makes what the root asked of the reader's own process, without
    /// waiting: its answer comes as an item.
    fn ask(&mut self, asks: S::Asks);

    /// Has the registration thread release `elements`.
    fn release(&mut self, elements: Vec<UnopenedElement<E>>);

    /// Logs something the root dropped, of `trace`.
    fn logged(&mut self, trace: Option<TraceId>, what: &'static str);

    /// Logs a defect the root dropped, of `trace`.
    fn defect(&mut self, trace: Option<TraceId>, what: &'static str);
}

/// A link that waits for its wakes itself: the live shell's. The replay is
/// woken by its recording, a [`woken`] at a time, and has no wait.
pub trait Waits<E: Debug, S: Hears<E>>: Link<E, S> {
    /// Between two turns, before its wait: the live shell writes the
    /// root's checkpoint when one is due and the root is quiet
    /// (`docs/design/trace.md`, "3. Checkpoints"). The replay never
    /// decides one.
    fn between<R: Saves>(&mut self, root: &R);

    /// Waits for one wake, or for `until`, the root's due.
    ///
    /// # Errors
    ///
    /// The wait failed, which only a defect of the shell's does.
    fn wait(&mut self, until: Option<Time>) -> io::Result<Woke<Self::Posted>>;
}

/// Why the reader ends.
#[derive(Debug)]
pub enum Ending {
    /// Core's pipe ended between frames.
    PipeEnded,
    /// Core's pipe failed, or ended inside a frame.
    PipeFailed(io::Error),
    /// A frame of Core's did not decode.
    Undecoded(String),
    /// A write to Core failed for a reason other than Core's pipe closing.
    WriteFailed(io::Error),
    /// The main thread's wait failed.
    Port(io::Error),
    /// A worker could not start.
    WorkerUnstarted(WorkerId, String),
    /// The root ended the reader.
    Root(ReaderEnd),
    /// A panic was caught on a thread of the reader's that cannot be
    /// trusted after it.
    Panicked(PanickedOn),
    /// A defect of the shell's: the reader ends at once, with no clean end.
    Defect(&'static str),
    /// Only in the replay: a clock read, or a call the root made, that the
    /// recording does not hold, which its source judged, so the root steps
    /// no more. It says nothing of how the recorded reader ended.
    Unread(Missed),
}

/// The thread whose panic ends a reader (containment's design, section
/// 1.3): either way the reader's root is not stepped again, and it ends
/// cleanly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanickedOn {
    /// The main thread, in a turn.
    MainThread,
    /// The registration thread, in an item: the clean end leaves the
    /// registrations unclosed, since that thread is not trusted to close
    /// them.
    Registration,
}

/// Why the root's stepping stopped: the reader's end, or a write that found
/// Core's pipe closed, after which only the read says how the pipe ended.
#[derive(Debug)]
pub enum Stopped {
    /// The reader ends.
    Ends(Ending),
    /// A write failed because Core closed its pipe, "The pipe is being
    /// closed" or a broken pipe, which std gives as `BrokenPipe`: Core
    /// closes its pipe as it quits or replaces the reader, so a write can
    /// meet the close before the read meets the end.
    PipeClosed,
}

impl From<Ending> for Stopped {
    fn from(ending: Ending) -> Self {
        Self::Ends(ending)
    }
}

/// What a failed write stops: a closed pipe leaves its end to the read;
/// any other failure ends the reader at once.
fn write_failed(error: io::Error) -> Stopped {
    if error.kind() == io::ErrorKind::BrokenPipe {
        log::info!(Category::Processes, %error,
            "a write found Core's pipe closed; the reader steps no more and waits for its read's end");
        Stopped::PipeClosed
    } else {
        Stopped::Ends(Ending::WriteFailed(error))
    }
}

/// The input and the inbox's items not stepped, and the root's effects not made, when
/// the reader came to its end, kept unreleased until the process ends:
/// they hold elements, which the main thread does not release.
#[derive(Debug)]
pub struct Left<E: Debug, S: Hears<E>, P> {
    /// The input taken last, where the root was not stepped with it: its
    /// due ended the reader first, or a replayed clock read missed.
    pub input: Option<ShellInput<E, S>>,
    /// The items.
    pub items: Vec<P>,
    /// The effects.
    pub effects: Vec<Effect<E, S>>,
}

impl<E: Debug, S: Hears<E>, P> Default for Left<E, S, P> {
    fn default() -> Self {
        Self {
            input: None,
            items: Vec::new(),
            effects: Vec::new(),
        }
    }
}

/// Serves `root` until its end: its start's effects, then, after
/// [`Waits::between`], a [`woken`] for each wait; after a write that found Core's pipe closed, the read's end
/// ([`read_to_end`]). What is left unstepped and unmade at the end is put
/// in `left`, which the caller holds, so that a panic the caller catches
/// around this drops none of it on this thread.
pub fn serve<E: Debug, R: Root<E> + Saves, L: Waits<E, R::Sent>>(
    root: &mut R,
    link: &mut L,
    left: &mut Left<E, R::Sent, L::Posted>,
) -> Ending {
    let started = root.start();
    let stopped = match make(link, started, left) {
        Err(stopped) => stopped,
        Ok(()) => loop {
            link.between(root);
            let woke = match link.wait(root.next_due()) {
                Ok(woke) => woke,
                Err(error) => break Stopped::Ends(Ending::Port(error)),
            };
            if let Err(stopped) = woken(root, link, woke, left) {
                break stopped;
            }
        },
    };
    match stopped {
        Stopped::Ends(ending) => ending,
        Stopped::PipeClosed => read_to_end(link, left),
    }
}

/// After a write found Core's pipe closed: steps the root no more,
/// since a step could only send, and waits for the read to say how the pipe
/// ended. Core's close of the pipe closes both its ends, its writes to the
/// reader finishing first, so the read comes to the end; a reader that has
/// not exited at Core's shutdown limit is ended by Core. Items posted
/// meanwhile are kept unstepped in `left`, as at any end, and frames Core
/// wrote before its close are dropped unstepped.
fn read_to_end<E: Debug, S: Hears<E>, L: Waits<E, S>>(
    link: &mut L,
    left: &mut Left<E, S, L::Posted>,
) -> Ending {
    loop {
        match link.wait(None) {
            Err(error) => return Ending::Port(error),
            Ok(Woke::Items(items)) => left.items.extend(items),
            // No due is waited for, and the failed writer's completion
            // comes as a stray one: either is a defect of the link's.
            Ok(Woke::Due) => {
                log::defect!(Category::Processes, "a due woke a wait for none");
            }
            Ok(Woke::Io(Io::Written(_))) => {
                log::defect!(
                    Category::Processes,
                    "a write completed after the writer failed"
                );
            }
            Ok(Woke::Io(Io::Stray(key))) => stray(key),
            Ok(Woke::Io(Io::Read { frames, then })) => {
                unstepped(frames.len());
                if let Some(ending) = read_end(then) {
                    return ending;
                }
            }
        }
    }
}

/// Logs `count` frames of Core's read after a write found its pipe closed,
/// which are not stepped.
fn unstepped(count: usize) {
    if count > 0 {
        log::info!(
            Category::Processes,
            count,
            "frames of Core's read after its pipe closed are not stepped"
        );
    }
}

/// How the read stands as an end: none while it goes on.
fn read_end(then: Reading) -> Option<Ending> {
    match then {
        Reading::Going => None,
        Reading::Ended(Ok(())) => Some(Ending::PipeEnded),
        Reading::Ended(Err(error)) => Some(Ending::PipeFailed(error)),
        Reading::Undecoded(error) => Some(Ending::Undecoded(error)),
    }
}

/// Logs a completion for no pipe of the reader's, a defect of the shell's.
fn stray(key: usize) {
    log::defect!(
        Category::Processes,
        key,
        "a completion for no pipe of the reader's"
    );
}

/// Steps the root with what one wait brought.
///
/// # Errors
///
/// The reader ends, or a write found Core's pipe closed.
pub fn woken<E: Debug, R: Root<E>, L: Link<E, R::Sent>>(
    root: &mut R,
    link: &mut L,
    woke: Woke<L::Posted>,
    left: &mut Left<E, R::Sent, L::Posted>,
) -> Result<(), Stopped> {
    match woke {
        Woke::Due => step(root, link, ShellInput::Due, left),
        Woke::Items(items) => {
            let mut items = items.into_iter();
            while let Some(posted) = items.next() {
                let input = match link.take(posted) {
                    Item::Completed(worker, outcome, figures) => {
                        ShellInput::Completed(worker, Box::new(outcome), figures)
                    }
                    Item::Panicked(worker) => ShellInput::Panicked(worker),
                    Item::Unstarted(worker, error) => {
                        left.items.extend(items);
                        return Err(Ending::WorkerUnstarted(worker, error).into());
                    }
                    Item::RegistrationPanicked => {
                        left.items.extend(items);
                        return Err(Ending::Panicked(PanickedOn::Registration).into());
                    }
                    Item::Answered(answer) => ShellInput::Answered(answer),
                    Item::Delivered(delivered) => ShellInput::Delivered(delivered),
                };
                if let Err(stopped) = step(root, link, input, left) {
                    // What is left holds elements, which the main thread
                    // does not release: they are kept, unstepped, until the
                    // process ends, as the root's own are.
                    left.items.extend(items);
                    return Err(stopped);
                }
            }
            Ok(())
        }
        Woke::Io(io) => {
            due_if_passed(root, link, left)?;
            completed(root, link, io, left)
        }
    }
}

/// Takes a completion of the pipes'.
fn completed<E: Debug, R: Root<E>, L: Link<E, R::Sent>>(
    root: &mut R,
    link: &mut L,
    io: Io,
    left: &mut Left<E, R::Sent, L::Posted>,
) -> Result<(), Stopped> {
    match io {
        Io::Written(written) => written.map_err(write_failed),
        Io::Stray(key) => {
            stray(key);
            Ok(())
        }
        Io::Read { frames, then } => {
            // Each frame is decoded as its turn comes, by the root's state
            // then: a message can change what the next may be. The frames
            // before an undecodable one are Core's, in order. A write that
            // finds the pipe closed leaves the pipe's end to the read, which
            // may have come with these frames.
            let mut frames = frames.into_iter();
            while let Some(body) = frames.next() {
                match message(root, link, &body, left) {
                    Ok(()) => {}
                    Err(Stopped::PipeClosed) => {
                        unstepped(frames.len());
                        return Err(read_end(then).map_or(Stopped::PipeClosed, Stopped::Ends));
                    }
                    Err(stopped) => return Err(stopped),
                }
            }
            read_end(then).map_or(Ok(()), |ending| Err(ending.into()))
        }
    }
}

/// Steps `Due` when the root's due has passed, so that no stream of other
/// input holds it back. The time it decides by is read through the link's
/// clock, so the replay decides by the same. No reader's root asks for a
/// due today, and the replay begins no turn at a `due` line: a root that
/// asks for one needs those turns.
///
/// # Errors
///
/// The reader ends, or a write found Core's pipe closed.
pub fn due_if_passed<E: Debug, R: Root<E>, L: Link<E, R::Sent>>(
    root: &mut R,
    link: &mut L,
    left: &mut Left<E, R::Sent, L::Posted>,
) -> Result<(), Stopped> {
    let Some(due) = root.next_due() else {
        return Ok(());
    };
    if due <= read_clock(link)? {
        step(root, link, ShellInput::Due, left)?;
    }
    Ok(())
}

/// Steps the root with a frame of Core's, its body `body`, after its due if
/// that has passed, and makes its effects in order.
///
/// # Errors
///
/// The reader ends, or a write found Core's pipe closed.
pub fn message<E: Debug, R: Root<E>, L: Link<E, R::Sent>>(
    root: &mut R,
    link: &mut L,
    body: &[u8],
    left: &mut Left<E, R::Sent, L::Posted>,
) -> Result<(), Stopped> {
    link.received(body);
    due_if_passed(root, link, left)?;
    let now = read_clock(link)?;
    let effects = root.message(body, now).map_err(|stop| match stop {
        Stop::Undecoded(Undecoded(error)) => Ending::Undecoded(error),
        Stop::Ends(end) => Ending::Root(end),
        Stop::Unread(missed) => Ending::Unread(missed),
    })?;
    make(link, effects, left)
}

/// Steps the root with `input`, after its due if that has passed, and makes
/// its effects in order; an input it is not stepped with is kept in `left`,
/// never dropped on this thread.
///
/// # Errors
///
/// The reader ends, or a write found Core's pipe closed.
pub fn step<E: Debug, R: Root<E>, L: Link<E, R::Sent>>(
    root: &mut R,
    link: &mut L,
    input: ShellInput<E, R::Sent>,
    left: &mut Left<E, R::Sent, L::Posted>,
) -> Result<(), Stopped> {
    let due = if matches!(input, ShellInput::Due) {
        link.due();
        Ok(())
    } else {
        due_if_passed(root, link, left)
    };
    let now = match due.and_then(|()| Ok(read_clock(link)?)) {
        Ok(now) => now,
        Err(stopped) => {
            left.input = Some(input);
            return Err(stopped);
        }
    };
    let effects = root.step(input, now).map_err(Ending::Root)?;
    make(link, effects, left)
}

/// The root's next time.
///
/// # Errors
///
/// Only a replayed read the recording does not hold, which its source
/// lists: the root steps no more.
fn read_clock(link: &mut impl ClockApi) -> Result<Time, Ending> {
    let us = link.now();
    us.map(Time).map_err(|unread| Ending::Unread(unread.into()))
}

/// Makes `effects` in order; at one that ends the reader, the rest are kept
/// unmade in `left`, never dropped on this thread.
///
/// # Errors
///
/// The reader ends, or a write found Core's pipe closed.
pub fn make<E: Debug, S: Hears<E>, L: Link<E, S>>(
    link: &mut L,
    effects: Vec<Effect<E, S>>,
    left: &mut Left<E, S, L::Posted>,
) -> Result<(), Stopped> {
    let mut effects = effects.into_iter();
    while let Some(made) = effects.next() {
        if let Err(stopped) = effect(link, made) {
            left.effects.extend(effects);
            return Err(stopped);
        }
    }
    Ok(())
}

/// Makes one effect through the link.
fn effect<E: Debug, S: Hears<E>, L: Link<E, S>>(
    link: &mut L,
    effect: Effect<E, S>,
) -> Result<(), Stopped> {
    let defect = |Defect(what)| Ending::Defect(what);
    match effect {
        Effect::Send(message) => match link.send(message) {
            Ok(()) => {}
            Err(Unsent::Failed(error)) => return Err(write_failed(error)),
            Err(Unsent::AfterEnd) => {
                return Err(Ending::Defect("a message sent after the writer's end").into());
            }
        },
        Effect::Start(worker) => link.start(worker),
        Effect::Job(posted, job, names) => link.job(posted.worker(), job, names).map_err(defect)?,
        Effect::End(worker, outcome) => link.end(worker, outcome).map_err(defect)?,
        Effect::Abandon(worker) => link.abandon(worker).map_err(defect)?,
        Effect::Own(asks) => link.ask(asks),
        Effect::ReleaseOnRegistration(elements) => link.release(elements),
        Effect::Log(trace, what) => link.logged(trace, what),
        Effect::Defect(trace, what) => link.defect(trace, what),
    }
    Ok(())
}

/// The end of a reader that ends for `ending`, logged with why, whose code
/// is its exit code: `PipeClosed`, 0, only at the end of Core's pipe between
/// frames.
#[must_use]
pub fn exit_code(ending: &Ending) -> ReaderEnd {
    match ending {
        Ending::Root(end) => {
            log::info!(Category::Processes, ?end, "the root ended the reader");
            *end
        }
        Ending::PipeEnded => {
            log::info!(Category::Processes, "Core's pipe ended; the reader ends");
            ReaderEnd::PipeClosed
        }
        Ending::PipeFailed(error) => {
            log::warning!(Category::Processes, %error, "Core's pipe failed; the reader ends");
            ReaderEnd::PipeBroke
        }
        Ending::Undecoded(error) => {
            log::defect!(
                Category::Processes,
                error,
                "a frame of Core's did not decode; the reader ends"
            );
            ReaderEnd::Malformed
        }
        Ending::WriteFailed(error) => {
            log::warning!(Category::Processes, %error, "a write to Core failed; the reader ends");
            ReaderEnd::PipeBroke
        }
        // A wait on the port the main thread made and holds fails only for a
        // defect of the shell's.
        Ending::Port(error) => {
            log::defect!(Category::Processes, %error,
                "the main thread's wait failed; the reader ends");
            ReaderEnd::Defect
        }
        Ending::WorkerUnstarted(worker, error) => {
            log::error!(
                Category::Processes,
                worker = worker.get(),
                error,
                "a worker could not start; the reader ends"
            );
            ReaderEnd::StartFailed
        }
        Ending::Panicked(on) => {
            log::defect!(Category::Processes, ?on, "a panic ends the reader");
            ReaderEnd::Panicked
        }
        Ending::Defect(what) => {
            log::defect!(Category::Processes, what, "the reader ends at a defect");
            ReaderEnd::Defect
        }
        Ending::Unread(_) => ReaderEnd::Defect,
    }
}

#[cfg(test)]
mod tests;
