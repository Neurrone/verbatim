//! The recorder a process appends its lines through,
//! and the stamps
//! its hand-offs carry.
//!
//! A process's recorder is fixed at its start: [`install_off`]'s, which
//! writes nothing and costs no lock, or [`Recorder::start`], which writes
//! the header and the `process` line before it returns, so no line or
//! hand-off of the process comes before them. A recording recorder is one
//! lock over its log's [`Sink`]: a line's text is made on the thread
//! that writes it before it takes the lock, all but its time, which is read
//! under the lock as the line is copied, so a process's lines are in time order
//! as well as lock order. Only a rare line's text is made under it: a thread's
//! first, a `gap`, a root part and a `stopped` line.
//! The lock takes a poisoned lock as it is, as `CheckedLock` does, so a
//! panic inside an append does not end recording.
//!
//! Its life is `Recording`, then `Stopped` only when its sink fails, a
//! line cannot be encoded, a count runs out, or its process quits, never
//! left; every stop writes a `stopped` line with why, as the log's last.
//! Every line, written or lost, takes the next number. Lines lost are
//! counted, and a `gap` line with their count is
//! written before the next line that is taken; a lost `gap` line is counted
//! too, and the line it came before is then counted lost without being
//! offered, so that no line is written whose number the loader could not
//! work out. A recording ends at a `gap` line, by its loader's rule.
//!
//! Threads are numbered in the order they first record. A thread names its
//! role with [`Recorder::thread`] before it records; one that records
//! without, such as a thread of UI Automation's releasing an object, is
//! written as unnamed at its first line, so every thread's first line is
//! its `thread` line. A line written by a thread whose thread-local values
//! are being destroyed, which has no number to write it under, is counted
//! lost.
//!
//! The log keeps each numbered thread's `thread` line and counts the bytes
//! its sink reports it took since the last root part, which a shell loads
//! with no lock to decide a checkpoint ([`Parts::due`])
//! against its sink's [`Window`]; the root part's line
//! ([`DueCheckpoint::write`]) holds that thread table and the writing
//! thread's minted ids, and starts the count again, as a failed attempt
//! does, and a stop ends it (`books/dev/src/explanation/design/dumps.md`,
//! "Checkpoints").

mod carrying;
mod log;
mod sink;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};

use crate::ids::{Dir, LogId, ObjectId, PipeId, PipePlace, RefId, ThreadNo};
use crate::line::{
    Apartment, Backtrace, Clock, Copied, Delivered, Due, Ended, Halt, Header, IoFailure, Json,
    Kind, Over, Panic, PanicCatch, PartName, ProcessStart, Receive, Refusal, Refused, Release,
    Released, Returned, Sent, StopWhy, Take, ThreadRole, ThreadStart, Typed, Unwritten,
    header_text,
};
pub use verbatim_windows_calls::api::ObjectRef;
use verbatim_windows_calls::api::route::Route;
use verbatim_windows_calls::api::{self, Call as ApiCall, Callback as ApiCallback, Only, Writes};
use verbatim_windows_calls::blob::{BlobRef, Hash};

pub use carrying::{Carrier, GuardianLines, KeyLines, Observed, Parts, SpeechLines};
pub use log::{Checkpoints, DueCheckpoint, Log};
use log::{Minted, Naming, Own, SERIALS, State, Writing};
pub use sink::{Appended, InputLine, NumberedLine, Offered, Placed, Role, Sink, Store, Window};

/// The hash a blob is stored under: SHA-256, which a collision is not
/// considered for, by accident or by design. The thread that stores the blob
/// works it out (Dickson, 2026-12-23): large text is in the lines, so only the
/// few small files that Verbatim loads get one.
#[must_use]
pub fn hash_of(bytes: &[u8]) -> Hash {
    use sha2::Digest as _;
    Hash::new(sha2::Sha256::digest(bytes).into())
}

/// Stores `bytes` in `store`, and gives its hash with the bytes the log's
/// sink took for it ([`Store::put`]).
fn put(store: &dyn Store, bytes: &[u8]) -> Result<(Hash, u64), String> {
    let hash = hash_of(bytes);
    let took = store.put(hash, bytes)?;
    Ok((hash, took))
}

/// The run's shared clock, read under the recorder's lock.
pub type ClockFn = Box<dyn Fn() -> u64 + Send + Sync>;

/// Reads the calling thread's apartment, called under the recorder's lock for
/// the first line of a thread that did not say its own.
pub type ApartmentFn = fn() -> Apartment;

pub use verbatim_windows_calls::api::{HandOff, Hands, Sends, Stamp, Stamped, carrier, route};

/// Whether [`Recorder::thread`] numbered the thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Registered {
    /// It did, and wrote its `thread` line.
    Now,
    /// The thread had recorded already, so its `thread` line was written
    /// before; nothing was written now.
    Before,
    /// The thread's thread-local values are being destroyed, so it can
    /// hold no number; its lines are counted lost.
    ThreadEnding,
    /// The process does not record, or its recording stopped.
    NotRecording,
}

/// A process's recorder. It writes a hand-off, an input or an observation
/// only for a turn or a [`Carrier`] (`books/dev/src/explanation/design/replay.md`, "What only the live run has"), so nothing else that holds it, such as a
/// thread's wait, writes one. A kind of carrier writes no other kind's lines.
#[derive(Clone)]
pub enum Recorder {
    /// The process does not record. Only this crate makes one, so that no caller can
    /// hand a call a recorder that writes nothing.
    #[non_exhaustive]
    Off,
    /// The process records.
    On(Arc<Log>),
}

impl std::fmt::Debug for Recorder {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Off => formatter.write_str("Recorder::Off"),
            Self::On(log) => write!(formatter, "Recorder::On({})", log.id),
        }
    }
}

/// The recorder writes the input lines of a recorded API
/// ([`verbatim_windows_calls::api::Recorded`]), of a thread's turns and of
/// a [`Carrier`], which alone can call these methods.
impl Writes for Recorder {
    fn typed(&self, call: &mut dyn FnMut() -> Option<ApiCall>, _: Only) -> Option<NonZeroU64> {
        let Self::On(log) = self else {
            return None;
        };
        log.calling(&Kind::Typed(Typed(call()?)))
    }

    fn returned(&self, call: NonZeroU64, answer: Result<Json, serde_json::Error>, _: Only) {
        let Self::On(log) = self else {
            return;
        };
        log.answered(call);
        match answer {
            Ok(answer) => {
                log.write(&Kind::Returned(Returned { call, answer }));
            }
            Err(error) => log.stop(StopWhy::Failed(format!(
                "a typed call's answer could not be written: {error}"
            ))),
        }
    }

    fn mint(&self, _: Only) -> ObjectRef {
        Self::mint(self)
    }

    fn copy(&self, of: ObjectRef, _: Only) -> ObjectRef {
        Self::copy(self, of)
    }

    fn release(&self, held: ObjectRef, _: Only) -> Option<NonZeroU64> {
        Self::release(self, held)
    }

    fn released(&self, release: NonZeroU64, _: Only) {
        if let Self::On(log) = self
            && !std::thread::panicking()
        {
            log.write(&Kind::Released(Released(release)));
        }
    }

    fn send(
        &self,
        route: Route,
        item: &mut dyn FnMut() -> Result<Json, serde_json::Error>,
        _: Only,
    ) -> Stamp {
        self.write_send(route, item)
    }

    fn pipe_send(&self, at: PipePlace, _: Only) {
        self.write_pipe_send(at);
    }

    fn unwritten(&self, at: PipePlace, error: &std::io::Error, _: Only) {
        self.write_unwritten(at, error);
    }

    fn receive(
        &self,
        at: PipePlace,
        item: &mut dyn FnMut() -> Result<Json, serde_json::Error>,
        _: Only,
    ) -> Stamp {
        self.write_receive(at, item)
    }

    fn take(
        &self,
        stamp: Stamp,
        item: &mut dyn FnMut() -> Result<Json, serde_json::Error>,
        _: Only,
    ) -> Option<u64> {
        self.write_take(stamp, item)
    }

    fn timer(&self, due: u64, _: Only) -> Option<u64> {
        let Self::On(log) = self else {
            return None;
        };
        log.write_at(&Kind::Take(Take::Timer { due }))
            .map(|(_, t)| t)
    }

    fn due(&self, due: u64, _: Only) {
        if let Self::On(log) = self {
            log.write(&Kind::Due(Due { at: due }));
        }
    }

    fn halt(&self, halt: api::Halt<'_>, _: Only) {
        if let Self::On(log) = self {
            log.write(&Kind::Halt(match halt {
                api::Halt::PipeEnded => Halt::PipeEnded,
                api::Halt::PipeFailed(error) => Halt::PipeFailed(IoFailure::of(error)),
                api::Halt::Unframed(why) => Halt::Unframed(why.to_owned()),
                api::Halt::Wait(error) => Halt::Wait(IoFailure::of(error)),
            }));
        }
    }

    fn over(&self, why: &Over, _: Only) {
        if let Self::On(log) = self
            && !std::thread::panicking()
        {
            log.write(&Kind::Over(why.clone()));
        }
    }

    fn frame(&self, place: NonZeroU32, body: &[u8], _: Only) -> Option<u64> {
        let Self::On(log) = self else {
            return None;
        };
        let line = if let Ok(item) = Json::parse(body) {
            let pipe = PipeId {
                child: log.id,
                dir: Dir::ToChild,
            };
            let at = PipePlace { pipe, place };
            Kind::Receive(Receive { at, item })
        } else {
            // Why it is none is not kept: whoever reads its bytes learns it.
            Kind::Halt(Halt::NotJson {
                place,
                body: body.to_vec(),
            })
        };
        log.write_at(&line).map(|(_, t)| t)
    }

    fn failed(&self, error: &std::io::Error, _: Only) {
        if let Self::On(log) = self {
            let error = Box::new(IoFailure::of(error));
            log.write(&Kind::Unwritten(Unwritten::Completing { error }));
        }
    }

    fn clock(&self, us: u64, _: Only) {
        self.write_clock(us);
    }

    fn delivered(
        &self,
        to: ObjectRef,
        callback: &mut dyn FnMut() -> ApiCallback,
        trace: NonZeroU64,
        _: Only,
    ) -> Option<NonZeroU64> {
        let (Self::On(log), ObjectRef::Id { object: to, .. }) = (self, to) else {
            return None;
        };
        log.entered(|inside| Delivered {
            to,
            trace,
            callback: callback(),
            inside,
        })
    }

    fn left(&self, delivered: NonZeroU64, _: Only) {
        if let Self::On(log) = self
            && log.left(delivered)
            && !std::thread::panicking()
        {
            log.write(&Kind::Ended(Ended { delivered }));
        }
    }

    fn refused(&self, why: Refusal, _: Only) {
        if let Self::On(log) = self {
            log.write(&Kind::Refused(Refused { why }));
        }
    }

    fn store(&self, bytes: &[u8], _: Only) -> BlobRef {
        match self {
            Self::Off => BlobRef::Off,
            Self::On(log) => log.store(bytes),
        }
    }
}

/// A recording being begun in mid-run ([`Recorder::begin`]); dropped, none was.
#[must_use = "dropped, nothing makes its first checkpoint due"]
pub struct Begun<'a>(Option<(&'a Log, NonZeroU64)>);

impl Begun<'_> {
    /// The copying of its ring has just begun, so that its file holds every line
    /// from the next one on. No replay can start before the take of a line it
    /// lacks. So the take of the item posted since [`Recorder::begin`] makes a
    /// checkpoint due, and from then on that of any older line does: one more at
    /// most for each thread that wrote such a line and posted it only after the
    /// item.
    pub fn copied(self) {
        if let Some((log, first)) = self.0 {
            log.copied(first);
        }
    }
}

impl Recorder {
    /// The log it writes, while it records.
    #[must_use]
    pub fn id(&self) -> Option<LogId> {
        match self {
            Self::Off => None,
            Self::On(log) => Some(log.id),
        }
    }

    /// A recorder writing `id`'s log into `sink` and its blobs into
    /// `store`, with `header`, the `process` line and the starting thread's
    /// line, `starting`, written before it returns, its times read from
    /// `clock`. The calling thread is the process's first. The blobs
    /// `process` holds, the settings file's bytes, are stored before its
    /// line is encoded, so that the line names only what the store holds.
    ///
    /// # Errors
    ///
    /// The header or a first line could not be written: the sink's failure
    /// or its loss of the line, the header's encoding, a blob the store
    /// could not keep, or the calling thread's thread-local values being
    /// destroyed.
    pub fn start(
        sink: Box<dyn Sink>,
        store: Box<dyn Store>,
        id: LogId,
        header: &Header,
        process: ProcessStart<Vec<u8>>,
        starting: ThreadStart,
        clock: ClockFn,
    ) -> Result<Self, String> {
        let reads: (ClockFn, ApartmentFn) = (clock, || Apartment::None);
        Self::start_reading(sink, store, id, header, process, starting, reads)
    }

    /// [`Recorder::start`], where `apartment` reads the apartment of a thread that
    /// did not say its own, which is otherwise written as in none.
    ///
    /// # Errors
    ///
    /// As [`Recorder::start`].
    pub fn start_reading(
        mut sink: Box<dyn Sink>,
        store: Box<dyn Store>,
        id: LogId,
        header: &Header,
        process: ProcessStart<Vec<u8>>,
        starting: ThreadStart,
        (clock, apartment): (ClockFn, ApartmentFn),
    ) -> Result<Self, String> {
        let ProcessStart {
            pid,
            image,
            created,
            start,
        } = process;
        // Stored before the log's start is in, which no checkpoint counts.
        let stored = start.try_map(|bytes| put(&*store, &bytes).map(|(hash, _)| hash));
        // Every line is encoded before the sink is written, so that only
        // the sink's own failure or the thread's end can stop the start
        // once it has written.
        let encoded = stored.and_then(|start| {
            let header = header_text(header).map_err(|error| error.to_string())?;
            let process = Kind::Process(Box::new(ProcessStart {
                pid,
                image,
                created,
                start,
            }))
            .content()
            .map_err(|error| error.to_string())?;
            let thread = Kind::Thread(starting.clone())
                .content()
                .map_err(|error| error.to_string())?;
            Ok((header, process, thread))
        });
        let (header, process, thread) = match encoded {
            Ok(encoded) => encoded,
            Err(why) => {
                sink.abandon();
                return Err(why);
            }
        };
        match sink.append(Offered::Header(header.as_bytes())) {
            Appended::Written { .. } => {}
            Appended::Lost => {
                sink.abandon();
                return Err("the header's line was lost".to_owned());
            }
            Appended::Failed(why) => {
                sink.abandon();
                return Err(why);
            }
        }
        let log = Log::new(
            (SERIALS.fetch_add(1, Ordering::Relaxed), id),
            (clock, apartment),
            store,
            State::Recording(Writing {
                sink,
                next: NonZeroU64::MIN,
                lost: 0,
                written_at: None,
                threads: Vec::new(),
                checkpoints: None,
                uncopied: NonZeroU64::MIN..NonZeroU64::MIN,
            }),
        );
        match log.first_lines(&process, (&thread, starting)) {
            Ok(()) => Ok(Self::On(Arc::new(log))),
            Err(why) => {
                if let State::Recording(mut writing) = log.into_state() {
                    writing.sink.abandon();
                }
                Err(why)
            }
        }
    }

    /// Numbers the calling thread with its `name`, `role` and `apartment`,
    /// writing its `thread` line, before it records anything else.
    pub fn thread(&self, name: &str, role: &str, apartment: Apartment) -> Registered {
        let Self::On(log) = self else {
            return Registered::NotRecording;
        };
        let mut state = log.lock();
        let State::Recording(writing) = &mut *state else {
            return Registered::NotRecording;
        };
        let start = ThreadStart {
            name: Some(name.to_owned()),
            role: ThreadRole::Named(role.to_owned()),
            apartment,
        };
        let outcome = match log.own() {
            Own::Numbered { .. } => return Registered::Before,
            Own::Ending => return Registered::ThreadEnding,
            Own::New => log.number_thread(writing, &Naming::Named(start)),
        };
        match outcome {
            Ok(Some(_)) => Registered::Now,
            Ok(None) => Registered::ThreadEnding,
            Err(why) => {
                log.halt(&mut state, why);
                Registered::NotRecording
            }
        }
    }

    /// The next recording id of an object the calling thread received.
    #[must_use]
    pub(crate) fn mint(&self) -> ObjectRef {
        match self.count() {
            Some((thread, n)) => ObjectRef::first(ObjectId { thread, n }),
            None => ObjectRef::Off,
        }
    }

    /// The calling thread, numbered first if it is new, and the next of its
    /// count of the ids and reference numbers it gives; none when nothing
    /// more is recorded for it.
    fn count(&self) -> Option<(ThreadNo, NonZeroU32)> {
        let Self::On(log) = self else {
            return None;
        };
        match log.own() {
            Own::Numbered { .. } => {}
            Own::Ending => return None,
            Own::New => {
                let mut state = log.lock();
                let State::Recording(writing) = &mut *state else {
                    return None;
                };
                match log.number_thread(writing, &Naming::Unnamed) {
                    Ok(Some(_)) => {}
                    Ok(None) => return None,
                    Err(why) => {
                        log.halt(&mut state, why);
                        return None;
                    }
                }
            }
        }
        match log.next_object() {
            Minted::Next(thread, n) => Some((thread, n)),
            Minted::Unnumbered => None,
            Minted::Full => {
                log.stop(StopWhy::Failed(
                    "a thread received more objects than its ids can count".to_owned(),
                ));
                None
            }
        }
    }

    /// A new reference to the object `of` names, on whatever thread clones
    /// it, its number the next of that thread's count, written as a `copy`
    /// line.
    #[must_use]
    fn copy(&self, of: ObjectRef) -> ObjectRef {
        let (Self::On(log), ObjectRef::Id { object, .. }) = (self, of) else {
            return ObjectRef::Off;
        };
        let Some((thread, n)) = self.count() else {
            return ObjectRef::Off;
        };
        let reference = RefId::copied(thread, n);
        log.write(&Kind::Copy(Copied { reference, object }));
        ObjectRef::Id { object, reference }
    }

    /// Writes that the release of the reference `held` begins, on whatever
    /// thread releases it, and gives the line's number, but nothing on one that unwinds: a second panic, inside a
    /// drop, would end the process there, and Core's before it had sent its
    /// unsent keys. Nothing that reads a log needs the line.
    pub(crate) fn release(&self, held: ObjectRef) -> Option<NonZeroU64> {
        if let (Self::On(log), ObjectRef::Id { object, reference }) = (self, held)
            && !std::thread::panicking()
        {
            log.write(&Kind::Release(Release { reference, object }))
        } else {
            None
        }
    }

    /// Writes the line `line` gives, built only when the process records;
    /// content that cannot be written stops recording, as a hand-off's does.
    fn observed(&self, line: impl FnOnce() -> Result<Kind, serde_json::Error>) {
        if let Self::On(log) = self {
            match line() {
                Ok(line) => {
                    log.write(&line);
                }
                Err(error) => log.stop(StopWhy::Failed(format!(
                    "an observation cannot be written as JSON: {error}"
                ))),
            }
        }
    }

    /// Takes `count` records lost before they reached the recorder, which
    /// a thread that may not wait dropped while its ring was full: the next
    /// line written follows a `gap` that counts them, as for lines the sink
    /// lost.
    pub(crate) fn lost(&self, count: NonZeroU64) {
        if let Self::On(log) = self {
            log.lost(count);
        }
    }

    /// Writes a clock read `us` given to a reducer.
    fn write_clock(&self, us: u64) {
        if let Self::On(log) = self {
            log.write(&Kind::Clock(Clock { us }));
        }
    }

    /// Writes the content `item` gives of a hand-off on `route`, as its
    /// own `Serialize` writes it ([`Json`]), in a `send` line, and gives its
    /// stamp, that line's number.
    fn write_send(
        &self,
        route: Route,
        item: &mut dyn FnMut() -> Result<Json, serde_json::Error>,
    ) -> Stamp {
        let Self::On(log) = self else {
            return Stamp::Off;
        };
        match item() {
            Ok(item) => log
                .write(&Kind::Send(Sent::Hand { route, item }))
                .map_or(Stamp::Off, Stamp::Line),
            Err(error) => {
                log.stop(StopWhy::Failed(format!(
                    "a hand-off's item cannot be written as JSON: {error}"
                )));
                Stamp::Off
            }
        }
    }

    /// Writes a `take` line of a hand-off of `stamp`: by its stamp, or with
    /// its content when no line holds it; and gives the line's time.
    fn write_take(
        &self,
        stamp: Stamp,
        item: &mut dyn FnMut() -> Result<Json, serde_json::Error>,
    ) -> Option<u64> {
        let Self::On(log) = self else {
            return None;
        };
        let take = match stamp {
            Stamp::Line(n) => Ok(Take::Line(n)),
            Stamp::Key { seq, place } => item().map(|item| Take::Key { seq, place, item }),
            Stamp::Off => item().map(|item| Take::Off { item }),
        };
        match take {
            Ok(take) => log.write_at(&Kind::Take(take)).map(|(_, t)| t),
            Err(error) => {
                log.stop(StopWhy::Failed(format!(
                    "a taken item cannot be written as JSON: {error}"
                )));
                None
            }
        }
    }

    /// Begins a recording in mid-run, before the process posts itself the item
    /// whose take makes the first checkpoint due, and before its copying begins.
    pub fn begin(&self) -> Begun<'_> {
        Begun(match self {
            Self::On(log) => log.next().map(|first| (&**log, first)),
            Self::Off => None,
        })
    }

    /// How many times by now its log broke where a recording of it ends: at a
    /// `gap` line that counts lines lost, or as its recorder failed or stopped.
    /// One load, with no lock, so that Core can look between turns.
    #[must_use]
    pub fn broken(&self) -> u64 {
        match self {
            Self::On(log) => log.broken(),
            Self::Off => 0,
        }
    }

    /// Writes that the message at `at` is about to be written to its pipe.
    fn write_pipe_send(&self, at: PipePlace) {
        if let Self::On(log) = self {
            log.write(&Kind::Send(Sent::Pipe(at)));
        }
    }

    /// Writes that the write of the message at `at` failed as it was made,
    /// with `error`.
    fn write_unwritten(&self, at: PipePlace, error: &std::io::Error) {
        if let Self::On(log) = self {
            let error = Box::new(IoFailure::of(error));
            log.write(&Kind::Unwritten(Unwritten::Sending { at, error }));
        }
    }

    /// Writes the message read at `at`, whose content `item` gives, and
    /// gives its stamp for its reducer, that line's number.
    fn write_receive(
        &self,
        at: PipePlace,
        item: &mut dyn FnMut() -> Result<Json, serde_json::Error>,
    ) -> Stamp {
        let Self::On(log) = self else {
            return Stamp::Off;
        };
        match item() {
            Ok(item) => log
                .write(&Kind::Receive(Receive { at, item }))
                .map_or(Stamp::Off, Stamp::Line),
            Err(error) => {
                log.stop(StopWhy::Failed(format!(
                    "a pipe message cannot be written as JSON: {error}"
                )));
                Stamp::Off
            }
        }
    }

    /// Writes a panic from the panic hook, waiting for the lock as `waits`
    /// says, its backtrace captured by `backtrace` and its text made before
    /// the lock is taken. On a thread that holds the lock
    /// itself, the panic came from inside its locked section, so nothing is
    /// written: waiting would never end. A lock poisoned by an earlier panic
    /// is taken as it is.
    pub fn panic(
        &self,
        (message, location): (&str, &str),
        catch: PanicCatch,
        backtrace: impl FnOnce() -> Backtrace,
        waits: Waits,
    ) {
        let Self::On(log) = self else {
            return;
        };
        if log::holding() {
            return;
        }
        log.unwinding();
        // Captured before the lock is taken, so no recording thread waits
        // on its symbolization (Claude, 2026-12-20).
        let backtrace = backtrace();
        // The thread's last input line, the one its unfinished turn began
        // at, which a ring copies into a panic slot.
        let input = log.last_input();
        let kind = Kind::Panic(Box::new(Panic {
            message: message.to_owned(),
            location: location.to_owned(),
            catch,
            backtrace,
            input: input.map(|line| line.n),
        }));
        let mut line = log.ready(&kind);
        let held = match waits {
            Waits::ForTheLock => Some(log.lock()),
            Waits::Never => log.try_lock(),
        };
        let Some(mut state) = held else {
            return;
        };
        let State::Recording(writing) = &mut *state else {
            return;
        };
        let written = log.append(writing, &Naming::Unnamed, &mut line, Role::Panic(input));
        if let Err(why) = written {
            log.halt(&mut state, why);
        }
    }

    /// Whether a checkpoint is due: the sink took half its window or more
    /// since the last root part or failed attempt
    /// (`books/dev/src/explanation/design/dumps.md`, "Checkpoints"). A load of
    /// one count, with no lock; [`Checkpoints::Never`] while the process does
    /// not record, once its recording stopped, and for a sink that keeps every
    /// line.
    #[must_use]
    pub(crate) fn checkpoint_due(&self) -> Checkpoints<'_> {
        match self {
            Self::Off => Checkpoints::Never,
            Self::On(log) => log.checkpoint_due(),
        }
    }

    /// Writes the part `name`, holding `state`, which the root part numbered
    /// `root` named:
    /// a reader's worker's or registration thread's, on that thread, at its
    /// `Checkpoint` item. Its number; none while the process does not
    /// record, once its recording stopped, or when the line was lost.
    #[must_use]
    pub(crate) fn part(&self, name: PartName, root: NonZeroU64, state: Json) -> Option<NonZeroU64> {
        match self {
            Self::Off => None,
            Self::On(log) => log.named_part(name, root, state),
        }
    }

    /// Ends recording at a normal quit, with a `stopped` line; outside
    /// this crate only [`quit`] calls it, on the installed recorder.
    pub(crate) fn quit(&self) {
        if let Self::On(log) = self {
            log.stop(StopWhy::Quit);
        }
    }

    /// Why recording stopped, if it did.
    #[must_use]
    pub fn stopped(&self) -> Option<StopWhy> {
        match self {
            Self::Off => None,
            Self::On(log) => match &*log.lock() {
                State::Recording(_) => None,
                State::Stopped(why) => Some(why.clone()),
            },
        }
    }
}

/// The process's one recorder, set once by its start ([`install`]).
static INSTALLED: OnceLock<Recorder> = OnceLock::new();

/// The recorder of a process that installed none, which records nothing.
static NOT_INSTALLED: Recorder = Recorder::Off;

/// Installs `recorder` as the process's one recorder, and hands it out:
/// the process's start (`verbatim_live::Live::start`) installs it before
/// any thread but its log writer and its copier, and passes it to
/// every writer, `Recorded` and the shells' neutral halves. Only [`quit`],
/// at the process's
/// deliberate end, [`panicked`], from its panic hook, and [`so_far`] read it without
/// being handed it.
///
/// # Errors
///
/// A recorder was installed before, a defect: the first stays and is
/// given, with `recorder` given back.
pub fn install(recorder: Recorder) -> Result<&'static Recorder, (&'static Recorder, Recorder)> {
    match INSTALLED.set(recorder) {
        Ok(()) => Ok(get()),
        Err(refused) => Err((get(), refused)),
    }
}

/// Installs the recorder of a process that does not record, as [`install`] does.
///
/// # Errors
///
/// As [`install`]'s.
pub fn install_off() -> Result<&'static Recorder, (&'static Recorder, Recorder)> {
    install(Recorder::Off)
}

/// The process's recorder as it is now, for a call that no recorder is handed to: one
/// made before the process's start installs any, or in a process that never does, writes
/// no line, and one made later writes its line all the same. It is asked for at each
/// call: what keeps one given before the start writes nothing for its life.
#[must_use]
pub fn so_far() -> &'static Recorder {
    get()
}

/// The recorder of a test or a tool, which writes nothing.
#[cfg(any(test, feature = "test-support"))]
#[must_use]
pub fn unrecorded() -> &'static Recorder {
    &NOT_INSTALLED
}

/// The process's recorder: the one installed, or [`Recorder::Off`] in a
/// process that installed none.
#[must_use]
pub(crate) fn get() -> &'static Recorder {
    INSTALLED.get().unwrap_or(&NOT_INSTALLED)
}

/// Whether the panic hook's write of a `panic` line waits for the
/// recorder's lock while another thread holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waits {
    /// It waits, so the line is written: every thread but the keyboard
    /// hook's.
    ForTheLock,
    /// It never waits, and writes nothing while another thread holds the
    /// lock: the keyboard hook's thread, where a wait would hold every key
    /// system-wide.
    Never,
}

/// Writes the installed recorder's `panic` line, from the process's panic
/// hook (`verbatim_process::panics`) alone, the one other reader of the
/// installed recorder besides [`quit`], waiting for the lock as `waits`
/// says. `backtrace` is called only while the process records, before the
/// lock is taken, so a process that does not record captures none. The
/// line is written on every thread but one inside the recorder's locked
/// section, or one that does not wait while another holds the lock.
pub fn panicked(
    (message, location): (&str, &str),
    catch: PanicCatch,
    backtrace: impl FnOnce() -> Backtrace,
    waits: Waits,
) {
    let recorder = get();
    if let Recorder::On(_) = recorder {
        recorder.panic((message, location), catch, backtrace, waits);
    }
}

/// The token a deliberate end hands `verbatim_process::log::finish`, made
/// only by [`quit`] once the installed recorder has stopped with its
/// `stopped` line, so that the line is written before the log's end.
#[derive(Debug)]
#[must_use]
pub struct Quit(());

/// Stops the installed recorder at a deliberate end, writing its `stopped`
/// line, or nothing when the process does not record, and gives the token
/// the log's end takes.
pub fn quit() -> Quit {
    get().quit();
    Quit(())
}

#[cfg(test)]
mod tests;
