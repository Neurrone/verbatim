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
//! Each input is opened through the thread's [`Turns`], which writes its
//! line: a frame of Core's as its `receive` line, a thread's item or the
//! root's due as its `take` line, a write that failed as it completed as its
//! `unwritten` line. The input's step is made at that line's time, and only a
//! later step of the same turn reads the clock (`docs/design/replay-by-types.md`,
//! "The turn"). The replay, whose [`Turns`] gives those lines back, runs this
//! same half.

use std::fmt::Debug;
use std::io;
use std::num::NonZeroU32;

use serde::de::DeserializeOwned;
use verbatim_log::{self as log, Category};
use verbatim_model::TraceId;
use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_protocol::peer::recording::ToReader;
use verbatim_protocol::peer::{Time, Worked};
use verbatim_windows_calls::api::{
    FailedWrite, Frames, Halt, Missed, Opened, Over, Sends, Turn, Turns, Untaken,
};
use verbatim_windows_calls::json::Body;

use crate::crew::WorkerId;
use crate::job::ToWorker;
use crate::platform::UnopenedElement;
use crate::reader::Effect;
use crate::role::Hears;
use crate::saved::Saves;
use crate::worker::Outcome;

pub mod workers;

use workers::{Workers, Works};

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

    /// Takes a frame of Core's, its body `body`, at the turn's next time,
    /// decoded by the root's own state, and says what to do.
    ///
    /// # Errors
    ///
    /// The frame is no message the root's state takes, which ends the
    /// reader `Malformed`, or the root ends the reader; or a replayed clock
    /// read missed.
    fn message<T: Turns>(
        &mut self,
        body: &[u8],
        turn: &mut Turn<'_, T>,
    ) -> Result<Vec<Effect<E, Self::Sent>>, Stop>;

    /// Takes an input at the turn's next time ([`timed`]), and says what to
    /// do.
    ///
    /// # Errors
    ///
    /// The root ends the reader, or a replayed clock read missed.
    fn step<T: Turns>(
        &mut self,
        input: ShellInput<E, Self::Sent>,
        turn: &mut Turn<'_, T>,
    ) -> Stepped<E, Self::Sent>;

    /// When it is next to be stepped with no other input.
    fn next_due(&self) -> Option<Time>;
}

/// Why a root stops at an input.
#[derive(Debug)]
pub enum Unstepped<E: Debug, S: Hears<E>> {
    /// It ends the reader, with this end.
    Ends(ReaderEnd),
    /// Only in the replay: the step's clock read missed, so the root was not
    /// stepped with the input, given back since it may hold elements, which
    /// the main thread does not release.
    Unread(Missed, Box<ShellInput<E, S>>),
}

impl<E: Debug, S: Hears<E>> From<ReaderEnd> for Unstepped<E, S> {
    fn from(end: ReaderEnd) -> Self {
        Self::Ends(end)
    }
}

/// What a root's step gives: what to do, in order.
pub type Stepped<E, S> = Result<Vec<Effect<E, S>>, Unstepped<E, S>>;

/// `input` with the time of its step, the next of `turn`: what each root's
/// [`Root::step`] begins with.
///
/// # Errors
///
/// Only a replayed clock read that missed, with the input.
pub fn timed<E: Debug, S: Hears<E>, T: Turns>(
    input: ShellInput<E, S>,
    turn: &mut Turn<'_, T>,
) -> Result<(ShellInput<E, S>, Time), Unstepped<E, S>> {
    match turn.next_time() {
        Ok(now) => Ok((input, Time(now))),
        Err(miss) => Err(Unstepped::Unread(miss.into(), Box::new(input))),
    }
}

/// The time of the step of a frame of Core's, the next of `turn`: what each
/// root's [`Root::message`] begins with.
///
/// # Errors
///
/// Only a replayed clock read that missed.
pub fn message_time<T: Turns>(turn: &mut Turn<'_, T>) -> Result<Time, Stop> {
    turn.next_time()
        .map(Time)
        .map_err(|miss| Stop::Unread(miss.into()))
}

/// Why a root stops at a frame of Core's.
#[derive(Debug)]
pub enum Stop {
    /// The frame is no message its state takes.
    Undecoded(Undecoded),
    /// The root ends the reader, with this end.
    Ends(ReaderEnd),
    /// Only in the replay: a clock read, or a read of the root's own, that the
    /// recording does not hold ([`Ending::Unread`]).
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
    /// The reader's copying began in this run: posted by its main thread to
    /// itself behind all that waits, and taking it makes the first checkpoint
    /// due.
    RecordingBegun,
}

/// Each kind of item by the thread that hands it on.
impl<E: Debug, S: Hears<E>> verbatim_windows_calls::api::HandOff for Item<E, S>
where
    Self: serde::Serialize,
{
    fn route(&self) -> verbatim_windows_calls::api::route::Route {
        match self {
            Self::Completed(..) | Self::Panicked(_) => {
                verbatim_windows_calls::api::route::Route::WorkerToRoot
            }
            Self::Unstarted(..) => verbatim_windows_calls::api::route::Route::UnstartedWorker,
            Self::RegistrationPanicked | Self::Answered(_) => {
                verbatim_windows_calls::api::route::Route::RegistrationToRoot
            }
            Self::Delivered(_) => verbatim_windows_calls::api::route::Route::CallbackToRoot,
            Self::RecordingBegun => verbatim_windows_calls::api::route::Route::ReaderRecording,
        }
    }
}

/// What one wait of the main thread brought, not yet taken. A write that
/// completed, and a completion of no pipe of the reader's, are settled in the
/// wait: the root never learns of them.
#[derive(Debug)]
pub enum Woke<E: Debug, S: Hears<E>> {
    /// Items other threads posted, in order, or the root's due.
    Own(Untaken<Item<E, S>>),
    /// A write to Core failed as it completed.
    Failed(FailedWrite),
    /// A read of Core's pipe completed.
    Read {
        /// The frames it gave, in order.
        frames: Frames,
        /// How the read stands after them.
        then: Reading,
    },
    /// The wait failed, which only a defect of the shell's does.
    Unwaited(io::Error),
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

/// The place of a reader's next message on its pipe to Core: one count, held
/// by the link and stepped by [`make`] alone as it sends, live and replayed,
/// so a replay that sends one message more or fewer than the live reader
/// numbers every later one otherwise, and its place, not its line, shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SentPlaces(NonZeroU32);

impl SentPlaces {
    /// The count before a reader's first message.
    pub const FIRST: Self = Self(NonZeroU32::MIN);

    /// The count whose next message takes the place `next`, as a root part
    /// saved it.
    #[must_use]
    pub const fn from_next(next: NonZeroU32) -> Self {
        Self(next)
    }

    /// The place the next message takes.
    #[must_use]
    pub const fn next(self) -> NonZeroU32 {
        self.0
    }

    /// The next message's place, counted.
    const fn take(&mut self) -> NonZeroU32 {
        let at = self.0;
        self.0 = at.saturating_add(1);
        at
    }
}

/// A new reader's count, before its first message.
impl Default for SentPlaces {
    fn default() -> Self {
        Self::FIRST
    }
}

/// Something only a defect of the shell's does.
#[derive(Debug)]
pub struct Defect(pub &'static str);

/// What a reader's main thread reaches beside its root: its pipes, its
/// workers and its own threads. Each method makes one thing and
/// decides nothing. Each that sends takes what lets it write its line: the
/// turn whose step asked for it, or, for the root's start, the thread's
/// [`Start`](verbatim_windows_calls::api::carrier::Start). So a wait, which has neither, sends nothing:
///
/// ```compile_fail,E0061
/// use verbatim_protocol::peer::FromListener;
/// use verbatim_reader_rules_rewrite::shell::Link;
/// fn waited<E: std::fmt::Debug>(
///     link: &mut impl Link<E, FromListener>,
///     message: FromListener,
///     body: &verbatim_windows_calls::json::Body,
///     at: std::num::NonZeroU32,
/// ) where
///     FromListener: verbatim_reader_rules_rewrite::role::Hears<E>,
/// {
///     let _ = link.send(message, body, at);
/// }
/// ```
pub trait Link<E: Debug, S: Hears<E>> {
    /// A worker, as it reaches one.
    type Worker: Works<E, S>;

    /// Writes `message`, whose frame's body is `body`, to Core, at the place
    /// `at` on its pipe, which [`make`] counted ([`SentPlaces`]).
    ///
    /// # Errors
    ///
    /// It was not written.
    fn send(
        &mut self,
        message: S,
        body: &Body,
        at: NonZeroU32,
        by: &impl Sends,
    ) -> Result<(), Unsent>;

    /// The places of its messages to Core, which [`make`] alone steps.
    fn places(&mut self) -> &mut SentPlaces;

    /// Its workers, which [`workers`]' rules alone look up for an effect.
    fn workers(&mut self) -> &mut Workers<Self::Worker>;

    /// Starts worker `worker`.
    fn start(&mut self, worker: WorkerId) -> Self::Worker;

    /// Worker `worker` was sent its end.
    fn ended(&mut self, worker: WorkerId, sent: Self::Worker);

    /// Keeps, unreleased, a message a worker's ended thread could not take.
    fn keep(&mut self, unsent: <Self::Worker as Works<E, S>>::Unsent);

    /// Makes what the root asked of the reader's own process, without
    /// waiting: its answer comes as an item.
    fn ask(&mut self, asks: S::Asks, by: &impl Sends);

    /// Has the registration thread release `elements`.
    fn release(&mut self, elements: Vec<UnopenedElement<E>>, by: &impl Sends);

    /// Starts or stops copying the reader's log into a recording. A start
    /// posts [`Item::RecordingBegun`] by `by`.
    fn record(&mut self, message: ToReader, by: &impl Sends);

    /// Logs something the root dropped, of `trace`.
    fn logged(&mut self, trace: Option<TraceId>, what: &'static str);

    /// Logs a defect the root dropped, of `trace`.
    fn defect(&mut self, trace: Option<TraceId>, what: &'static str);
}

/// A link that waits for its wakes itself: the live shell's. The replay is
/// woken by its recording, a [`turn`] at a time, and has no wait.
pub trait Waits<E: Debug, S: Hears<E>>: Link<E, S> {
    /// Between two turns, before its wait: the live shell writes the
    /// root's checkpoint when one is due and the root is quiet
    /// (`docs/design/trace.md`, "3. Checkpoints"). The replay never
    /// decides one.
    fn between<R: Saves>(&mut self, root: &R);

    /// Waits for one wake, or for `until`, the root's due.
    fn wait(&mut self, until: Option<Time>) -> Woke<E, S>;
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
pub struct Left<E: Debug, S: Hears<E>> {
    /// The input taken last, where the root was not stepped with it: its
    /// due ended the reader first, or a replayed clock read missed.
    pub input: Option<ShellInput<E, S>>,
    /// The items, not taken.
    pub items: Vec<Untaken<Item<E, S>>>,
    /// The effects.
    pub effects: Vec<Effect<E, S>>,
}

impl<E: Debug, S: Hears<E>> Left<E, S> {
    /// How many items were not taken.
    #[must_use]
    pub fn untaken(&self) -> usize {
        self.items.iter().map(Untaken::left).sum()
    }
}

impl<E: Debug, S: Hears<E>> Default for Left<E, S> {
    fn default() -> Self {
        Self {
            input: None,
            items: Vec::new(),
            effects: Vec::new(),
        }
    }
}

/// Starts `root`: makes its start's effects in order, their lines written
/// by `by`, before the thread's first turn.
///
/// # Errors
///
/// As [`make`].
pub fn begin<E: Debug, R: Root<E>, L: Link<E, R::Sent>>(
    root: &mut R,
    link: &mut L,
    by: &impl Sends,
    left: &mut Left<E, R::Sent>,
) -> Result<(), Stopped> {
    let started = root.start();
    make(link, started, by, left)
}

/// Serves `root` until its end: its start's effects, whose lines `start`
/// writes, then, after [`Waits::between`], a [`turn`] for each wait, its
/// inputs opened through the turns `make_turns` makes of `start`, which it gives
/// up; after a write that found Core's pipe closed, the read's end
/// ([`read_to_end`]). What is left unstepped and unmade at the end is put
/// in `left`, and the turns in `turns`, both of which the caller holds, so
/// that a panic the caller catches around this drops none of it on this
/// thread, and the caller ends the turns, with why.
pub fn serve<E: Debug, R: Root<E> + Saves, L: Waits<E, R::Sent>, B: Sends, T: Turns>(
    root: &mut R,
    link: &mut L,
    (start, make_turns): (B, impl FnOnce(B) -> Result<T, Ending>),
    (turns, left): (&mut Option<T>, &mut Left<E, R::Sent>),
) -> Ending
where
    Item<E, R::Sent>: serde::Serialize,
{
    let made = begin(root, link, &start, left);
    let turns = match make_turns(start) {
        Ok(made) => turns.insert(made),
        Err(ending) => return ending,
    };
    let stopped = match made {
        Err(stopped) => stopped,
        Ok(()) => loop {
            link.between(root);
            let woke = link.wait(root.next_due());
            if let Err(stopped) = turn(root, link, turns, woke, left) {
                break stopped;
            }
        },
    };
    match stopped {
        Stopped::Ends(ending) => ending,
        Stopped::PipeClosed => read_to_end(link, turns, left),
    }
}

/// After a write found Core's pipe closed: steps the root no more,
/// since a step could only send, and waits for the read to say how the pipe
/// ended. Core's close of the pipe closes both its ends, its writes to the
/// reader finishing first, so the read comes to the end; a reader that has
/// not exited at Core's shutdown limit is ended by Core. Items posted
/// meanwhile are kept unstepped in `left`, as at any end, and frames Core
/// wrote before its close are dropped unstepped.
fn read_to_end<E: Debug, S: Hears<E>, L: Waits<E, S>, T: Turns>(
    link: &mut L,
    turns: &mut T,
    left: &mut Left<E, S>,
) -> Ending {
    loop {
        match link.wait(None) {
            Woke::Unwaited(error) => return unwaited(error, turns),
            Woke::Own(items) => left.items.push(items),
            // The failed writer's completion comes as a stray one, so
            // another failure is a defect of the link's.
            Woke::Failed(_) => {
                log::defect!(
                    Category::Processes,
                    "a write completed after the writer failed"
                );
            }
            Woke::Read { frames, then } => {
                unstepped(frames.left());
                if let Some(ending) = read_end(then, turns) {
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

/// How the read stands as an end, taken through `turns`: none while it goes
/// on.
fn read_end(then: Reading, turns: &mut impl Turns) -> Option<Ending> {
    let halt = match &then {
        Reading::Going => return None,
        Reading::Ended(Ok(())) => Halt::PipeEnded,
        Reading::Ended(Err(error)) => Halt::PipeFailed(error),
        Reading::Undecoded(why) => Halt::Unframed(why),
    };
    if let Err(miss) = halt.open(turns) {
        return Some(Ending::Unread(miss.into()));
    }
    match then {
        Reading::Going => None,
        Reading::Ended(Ok(())) => Some(Ending::PipeEnded),
        Reading::Ended(Err(error)) => Some(Ending::PipeFailed(error)),
        Reading::Undecoded(error) => Some(Ending::Undecoded(error)),
    }
}

/// The end at a wait that failed with `error`, taken through `turns`.
fn unwaited(error: io::Error, turns: &mut impl Turns) -> Ending {
    match Halt::Wait(&error).open(turns) {
        Ok(()) => Ending::Port(error),
        Err(miss) => Ending::Unread(miss.into()),
    }
}

/// What the item `item` gives the root, if anything; or the reader's end, for
/// one after which the root is not stepped again.
fn input_of<E: Debug, S: Hears<E>>(item: Item<E, S>) -> Result<Option<ShellInput<E, S>>, Ending> {
    Ok(Some(match item {
        Item::Completed(worker, outcome, figures) => {
            ShellInput::Completed(worker, Box::new(outcome), figures)
        }
        Item::Panicked(worker) => ShellInput::Panicked(worker),
        Item::Unstarted(worker, error) => return Err(Ending::WorkerUnstarted(worker, error)),
        Item::RegistrationPanicked => return Err(Ending::Panicked(PanickedOn::Registration)),
        Item::Answered(answer) => ShellInput::Answered(answer),
        Item::Delivered(delivered) => ShellInput::Delivered(delivered),
        Item::RecordingBegun => return Ok(None),
    }))
}

/// Takes and steps what one wait brought, one input at a time: each is
/// opened through `turns` only once the one before it was stepped, and the
/// root's due is stepped first when it had come by the time its input was
/// taken, so that no stream of other input holds it back. A wake for the due
/// alone steps it, and nothing when it came early.
///
/// # Errors
///
/// The reader ends, or a write found Core's pipe closed.
pub fn turn<E: Debug, R: Root<E>, L: Link<E, R::Sent>, T: Turns>(
    root: &mut R,
    link: &mut L,
    turns: &mut T,
    woke: Woke<E, R::Sent>,
    left: &mut Left<E, R::Sent>,
) -> Result<(), Stopped>
where
    Item<E, R::Sent>: serde::Serialize,
{
    match woke {
        Woke::Own(mut items) => {
            let stopped = loop {
                match own(root, link, turns, &mut items, left) {
                    Ok(true) => {}
                    Ok(false) => return Ok(()),
                    Err(stopped) => break stopped,
                }
            };
            // What is left holds elements, which the main thread does not
            // release: they are kept, untaken, until the process ends, as
            // the root's own are.
            left.items.push(items);
            Err(stopped)
        }
        Woke::Failed(failed) => Err(write_failed(failed.open(turns).map_err(unread)?)),
        Woke::Read { mut frames, then } => {
            // Each frame is decoded as its turn comes, by the root's state
            // then: a message can change what the next may be. The frames
            // before an undecodable one are Core's, in order. A write that
            // finds the pipe closed leaves the pipe's end to the read, which
            // may have come with these frames.
            while let Some((body, mut turn)) = frames.open(turns).map_err(unread)? {
                match message(root, link, &mut turn, &body, left) {
                    Ok(()) => {}
                    Err(Stopped::PipeClosed) => {
                        unstepped(frames.left());
                        let ended = read_end(then, turns);
                        return Err(ended.map_or(Stopped::PipeClosed, Stopped::Ends));
                    }
                    Err(stopped) => return Err(stopped),
                }
            }
            read_end(then, turns).map_or(Ok(()), |ending| Err(ending.into()))
        }
        Woke::Unwaited(error) => Err(unwaited(error, turns).into()),
    }
}

/// Takes and steps the next of `items`; false when nothing is left, or the
/// due it is has not come.
fn own<E: Debug, R: Root<E>, L: Link<E, R::Sent>, T: Turns>(
    root: &mut R,
    link: &mut L,
    turns: &mut T,
    items: &mut Untaken<Item<E, R::Sent>>,
    left: &mut Left<E, R::Sent>,
) -> Result<bool, Stopped>
where
    Item<E, R::Sent>: serde::Serialize,
{
    match items.open(turns).map_err(unread)? {
        None => return Ok(false),
        Some(Opened::Timer(mut turn)) => step(root, link, &mut turn, ShellInput::Due, left)?,
        Some(Opened::Item(item, mut turn)) => {
            let Some(input) = input_of(item)? else {
                return Ok(true);
            };
            if let Err(stopped) = due_first(root, link, &mut turn, left) {
                left.input = Some(input);
                return Err(stopped);
            }
            step(root, link, &mut turn, input, left)?;
        }
    }
    Ok(true)
}

/// A miss of a replayed input or clock read, which its source lists: the
/// root steps no more.
fn unread(miss: impl Into<Missed>) -> Stopped {
    Ending::Unread(miss.into()).into()
}

/// Steps the root's due when it had come as `turn`'s input was taken.
fn due_first<E: Debug, R: Root<E>, L: Link<E, R::Sent>, T: Turns>(
    root: &mut R,
    link: &mut L,
    turn: &mut Turn<'_, T>,
    left: &mut Left<E, R::Sent>,
) -> Result<(), Stopped> {
    let due = root.next_due().map(|due| due.0);
    if turn.came(due).map_err(unread)? {
        step(root, link, turn, ShellInput::Due, left)?;
    }
    Ok(())
}

/// Steps the root with a frame of Core's, its body `body`, after its due if
/// that had come, and makes its effects in order.
fn message<E: Debug, R: Root<E>, L: Link<E, R::Sent>, T: Turns>(
    root: &mut R,
    link: &mut L,
    turn: &mut Turn<'_, T>,
    body: &[u8],
    left: &mut Left<E, R::Sent>,
) -> Result<(), Stopped> {
    due_first(root, link, turn, left)?;
    let effects = root.message(body, turn).map_err(|stop| match stop {
        Stop::Undecoded(Undecoded(error)) => Ending::Undecoded(error),
        Stop::Ends(end) => Ending::Root(end),
        Stop::Unread(missed) => Ending::Unread(missed),
    })?;
    make(link, effects, turn, left)
}

/// Steps the root with `input` and makes its effects in order; an input it
/// is not stepped with is kept in `left`, never dropped on this thread.
fn step<E: Debug, R: Root<E>, L: Link<E, R::Sent>, T: Turns>(
    root: &mut R,
    link: &mut L,
    turn: &mut Turn<'_, T>,
    input: ShellInput<E, R::Sent>,
    left: &mut Left<E, R::Sent>,
) -> Result<(), Stopped> {
    let effects = match root.step(input, turn) {
        Ok(effects) => effects,
        Err(Unstepped::Ends(end)) => return Err(Ending::Root(end).into()),
        Err(Unstepped::Unread(missed, input)) => {
            left.input = Some(*input);
            return Err(Ending::Unread(missed).into());
        }
    };
    make(link, effects, turn, left)
}

/// Makes `effects` in order, their lines written by `by`; at one that ends the reader, the rest are kept
/// unmade in `left`, never dropped on this thread.
///
/// # Errors
///
/// The reader ends, or a write found Core's pipe closed.
pub fn make<E: Debug, S: Hears<E>, L: Link<E, S>>(
    link: &mut L,
    effects: Vec<Effect<E, S>>,
    by: &impl Sends,
    left: &mut Left<E, S>,
) -> Result<(), Stopped> {
    let mut effects = effects.into_iter();
    while let Some(made) = effects.next() {
        if let Err(stopped) = effect(link, made, by) {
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
    by: &impl Sends,
) -> Result<(), Stopped> {
    let defect = |Defect(what)| Ending::Defect(what);
    match effect {
        Effect::Send(message) => {
            let at = link.places().take();
            let sent = Body::of(&message)
                .map_err(Unsent::Failed)
                .and_then(|body| link.send(message, &body, at, by));
            match sent {
                Ok(()) => {}
                Err(Unsent::Failed(error)) => return Err(write_failed(error)),
                Err(Unsent::AfterEnd) => {
                    return Err(Ending::Defect("a message sent after the writer's end").into());
                }
            }
        }
        Effect::Start(id) => {
            let worker = link.start(id);
            link.workers().hold(id, worker);
        }
        Effect::Job(posted, job, names) => {
            let job = ToWorker::job(posted.worker(), job, names);
            workers::job(link, job, by).map_err(defect)?;
        }
        Effect::End(worker, outcome) => {
            workers::end(link, ToWorker::end(worker, outcome), by).map_err(defect)?;
        }
        Effect::Abandon(worker) => workers::abandon(link, worker).map_err(defect)?,
        Effect::Own(asks) => link.ask(asks, by),
        Effect::ReleaseOnRegistration(elements) => link.release(elements, by),
        Effect::Recording(message) => link.record(message, by),
        Effect::Log(trace, what) => link.logged(trace, what),
        Effect::Defect(trace, what) => link.defect(trace, what),
    }
    Ok(())
}

/// The end of a reader whose main thread's catch caught a panic, live and
/// replayed: its root is not stepped again, since nothing it holds can be
/// trusted after an unwind.
impl From<crate::job::Unwound> for Ending {
    fn from(_: crate::job::Unwound) -> Self {
        Self::Panicked(PanickedOn::MainThread)
    }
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

/// What the `over` line of the main thread says of a reader that ends for
/// `ending`, with `end`: the same for the live one and for the one a replay ends
/// by the lines it wrote, so an I/O error by its text, which its line keeps.
#[must_use]
pub fn over(ending: &Ending, end: ReaderEnd) -> Over {
    let why = match ending {
        Ending::PipeFailed(error) => format!("PipeFailed({error})"),
        Ending::WriteFailed(error) => format!("WriteFailed({error})"),
        Ending::Port(error) => format!("Port({error})"),
        Ending::Root(_)
        | Ending::PipeEnded
        | Ending::Undecoded(_)
        | Ending::WorkerUnstarted(..)
        | Ending::Panicked(_)
        | Ending::Defect(_)
        | Ending::Unread(_) => format!("{ending:?}"),
    };
    Over::Reader {
        code: end.code(),
        why,
    }
}

#[cfg(test)]
mod tests;
