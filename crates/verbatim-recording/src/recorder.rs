//! The recorder a process appends its lines through
//! (`docs/design/recording.md`, sections 3.3, 3.9 and 8.1), and the stamps
//! its hand-offs carry.
//!
//! A process's recorder is fixed at its start: [`Recorder::off`], which
//! writes nothing and costs no lock, or [`Recorder::start`], which writes
//! the header and the `process` line before it returns, so no line or
//! hand-off of the process comes before them. A recording recorder is one
//! lock over its log's [`Sink`]: a line's content is encoded on the thread
//! that writes it, and under the lock its time is read and the line
//! copied, so a process's lines are in time order as well as lock order.
//! The lock takes a poisoned lock as it is, as `CheckedLock` does, so a
//! panic inside an append does not end recording.
//!
//! Its life is `Recording`, then `Stopped` only when its sink fails, a
//! line cannot be encoded, a count runs out, or its process quits, never
//! left; every stop writes a `stopped` line with why, as the log's last
//! (section 8.2). Every line, written or lost, takes the next number. Lines
//! a sink could not take while its next segment was not ready are lost and
//! counted, and a `gap` line with their count is written before the next
//! line that is taken; a lost `gap` line is counted too, and the line it
//! came before is then counted lost without being offered, so that no line
//! is written whose number the loader could not work out.
//!
//! Threads are numbered in the order they first record. A thread names its
//! role with [`Recorder::thread`] before it records; one that records
//! without, such as a thread of UI Automation's releasing an object, is
//! written as unnamed at its first line, so every thread's first line is
//! its `thread` line. A line written by a thread whose thread-local values
//! are being destroyed, which has no number to write it under, is counted
//! lost.

use std::cell::RefCell;
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, TryLockError};
use std::thread::AccessError;

use serde::Serialize;

use crate::blob::{BlobRef, Hash};
use crate::ids::{LogId, ObjectId, PipePlace, ThreadNo};
use crate::line::{
    Apartment, Backtrace, Clock, Copied, Delivered, ExitLine, Gap, GenerationLine, Header, Json,
    KeyRecord, Kind, Origin, Panic, Pass, ProcessStart, Receive, Recorded, Refused, Release,
    Returned, Sent, StopWhy, Stopped, Synth, Take, ThreadRole, ThreadStart, Typed, assemble,
    header_text,
};

/// The bytes a [`Sink`] keeps free, after any failure, for the log's last
/// lines: a `gap` line and the `stopped` line, whose failure text is cut
/// to [`WHY_LIMIT`] bytes before it is escaped.
pub const STOPPED_ROOM: usize = 2048;

/// The most bytes of a failure's text a `stopped` line holds.
pub const WHY_LIMIT: usize = 256;

/// Where a log's lines go: the Windows side's memory-mapped segments, or a
/// test's buffer.
pub trait Sink: Send {
    /// Appends one whole line, newline included.
    fn append(&mut self, line: &[u8]) -> Appended;

    /// Appends the log's last lines, the `stopped` line with a `gap` line
    /// before it where lines were lost, at most [`STOPPED_ROOM`] bytes,
    /// into the room the sink keeps for them, so that they are written
    /// after a failure too. Nothing is appended after them.
    fn append_last(&mut self, lines: &[u8]) -> Appended;

    /// Marks what the sink holds as abandoned, since its recorder could
    /// not start: its drop deletes it, so that no log is left without its
    /// first lines.
    fn abandon(&mut self);
}

/// Where a log's blobs go (section 6.6): the recording's `blobs` folder,
/// or a test's map. It is called on the writing thread with no lock held,
/// so a store blocks no other thread.
pub trait Store: Send + Sync {
    /// Keeps `bytes` under `hash`, unless the store holds that name
    /// already, written first under `part`, a name no other writer uses,
    /// so that the name `hash` appears only over whole bytes.
    ///
    /// # Errors
    ///
    /// Why the bytes could not be kept: a full disk, or access denied.
    fn put(&self, hash: Hash, part: &str, bytes: &[u8]) -> Result<(), String>;
}

/// The hash a blob is stored under: SHA-256, which a collision is not
/// considered for, by accident or by design.
#[must_use]
pub fn hash_of(bytes: &[u8]) -> Hash {
    use sha2::Digest as _;
    Hash::new(sha2::Sha256::digest(bytes).into())
}

/// Stores `bytes` of `log`'s in `store`, its `n`th store, and gives its
/// hash.
fn put(store: &dyn Store, log: LogId, n: u64, bytes: &[u8]) -> Result<Hash, String> {
    let hash = hash_of(bytes);
    store.put(hash, &format!("{hash}.{log}.{n}.part"), bytes)?;
    Ok(hash)
}

/// What became of a line given to a [`Sink`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Appended {
    /// It is in the log.
    Written,
    /// The next segment was not ready: the line is lost, and later lines
    /// may be written.
    Lost,
    /// The log can take no more lines, with the error: a full disk or a
    /// segment that could not be made.
    Failed(String),
}

/// The run's shared clock, read under the recorder's lock.
pub type ClockFn = Box<dyn Fn() -> u64 + Send + Sync>;

/// A hand-off's stamp (section 3.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stamp {
    /// Its process does not record.
    Off,
    /// The line number of the `send` or `receive` line that holds its
    /// content.
    Line(NonZeroU64),
    /// Posted by the keyboard hook, which writes no line: the key's number
    /// and the item's place among that key's posts.
    Key {
        /// The key's number.
        seq: u64,
        /// The item's place among the key's posts.
        place: u32,
    },
    /// Given by the audio thread, which writes no line: its pass's number.
    Pass(u64),
}

/// An item crossing between threads with its stamp. Only this crate makes
/// one, by writing the line that holds its content or by the numbering of
/// the one thread that mints it, so no item crosses unrecorded.
#[derive(Debug, PartialEq, Eq)]
pub struct Stamped<T> {
    /// Its stamp.
    stamp: Stamp,
    /// The item.
    item: T,
}

impl<T> Stamped<T> {
    /// An item the keyboard hook posts, numbered by its key.
    #[must_use]
    pub fn key(seq: u64, place: u32, item: T) -> Self {
        Self {
            stamp: Stamp::Key { seq, place },
            item,
        }
    }

    /// An item the audio thread gives, numbered by its pass.
    #[must_use]
    pub fn pass(n: u64, item: T) -> Self {
        Self {
            stamp: Stamp::Pass(n),
            item,
        }
    }

    /// Its stamp.
    #[must_use]
    pub fn stamp(&self) -> Stamp {
        self.stamp
    }

    /// The item, for reading before it is taken.
    #[must_use]
    pub fn item(&self) -> &T {
        &self.item
    }

    /// The item a channel refused, given back to its sender: its `send`
    /// line stays, and no `take` ever names it.
    #[must_use]
    pub fn refused(self) -> T {
        self.item
    }
}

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

/// A process's recorder.
#[derive(Clone)]
pub enum Recorder {
    /// The process does not record.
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

/// An object's recording id, or none when its process does not record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectRef {
    /// Its process does not record, its recording stopped, or the calling
    /// thread has no number for it.
    Off,
    /// Its id.
    Id(ObjectId),
}

/// The capability to write a recorder's input lines: the `typed`,
/// `returned`, `delivered`, `refused`, `copy` and `release` lines and the
/// blobs their answers name, and the ids of the objects they hand out.
///
/// [`Recorder::start`] makes one beside its recorder, and nothing else
/// makes one that writes; it is neither `Clone` nor `Copy`, so that the
/// one value is moved to the one writer of input lines, the protocol's
/// recorded API (`verbatim_protocol::api::InputWriter`), and code holding only
/// the recorder cannot write a typed line:
///
/// ```compile_fail
/// fn write(recorder: &verbatim_recording::recorder::Recorder, call: verbatim_recording::line::Json) {
///     recorder.typed(|| Some(Ok(call)));
/// }
/// ```
///
/// ```
/// fn write(lines: &verbatim_recording::recorder::InputLines, call: verbatim_recording::line::Json) {
///     lines.typed(|| Some(Ok(call)));
/// }
/// ```
#[derive(Debug)]
pub struct InputLines(Recorder);

impl InputLines {
    /// The capability of a process or a test that does not record, which
    /// writes nothing.
    #[must_use]
    pub const fn off() -> Self {
        Self(Recorder::Off)
    }

    /// Writes a `typed` line with the call `call` gives, asked only when
    /// the process records, and gives its line number. Gives none for a
    /// call `call` cannot name, an object in it having no id, and none when
    /// the call could not be written, which ends the recording, failed.
    pub fn typed(
        &self,
        call: impl FnOnce() -> Option<Result<Json, serde_json::Error>>,
    ) -> Option<NonZeroU64> {
        let Recorder::On(log) = &self.0 else {
            return None;
        };
        match call()? {
            Ok(call) => log.write(&Kind::Typed(Typed(call))),
            Err(error) => {
                log.stop(StopWhy::Failed(format!(
                    "a typed call could not be written: {error}"
                )));
                None
            }
        }
    }

    /// Writes the `returned` line of the call whose `typed` line is `call`;
    /// an answer that could not be written ends the recording, failed.
    pub fn returned(&self, call: NonZeroU64, answer: Result<Json, serde_json::Error>) {
        let Recorder::On(log) = &self.0 else {
            return;
        };
        match answer {
            Ok(answer) => {
                log.write(&Kind::Returned(Returned { call, answer }));
            }
            Err(error) => log.stop(StopWhy::Failed(format!(
                "a typed call's answer could not be written: {error}"
            ))),
        }
    }

    /// A new id for an object just received.
    #[must_use]
    pub fn mint(&self) -> ObjectRef {
        self.0.mint()
    }

    /// A new id for a new reference to the object `of` names, written as a
    /// `copy` line.
    #[must_use]
    pub fn copy(&self, of: ObjectRef) -> ObjectRef {
        self.0.copy(of)
    }

    /// Writes a reference's `release` line.
    pub fn release(&self, object: ObjectRef) {
        self.0.release(object);
    }

    /// Writes a `delivered` line: the callback `callback` gives, delivered
    /// to the registration `to`. Writes nothing, with `callback` not asked,
    /// when nothing is recorded or the registration has no id; ends the
    /// recording, failed, when the callback could not be written.
    pub fn delivered(
        &self,
        to: ObjectRef,
        callback: impl FnOnce() -> Result<Json, serde_json::Error>,
    ) {
        let (Recorder::On(log), ObjectRef::Id(to)) = (&self.0, to) else {
            return;
        };
        match callback() {
            Ok(callback) => {
                log.write(&Kind::Delivered(Delivered { to, callback }));
            }
            Err(error) => log.stop(StopWhy::Failed(format!(
                "a delivered callback could not be written: {error}"
            ))),
        }
    }

    /// Writes a read of the clock, `us`, as a `clock` line.
    pub fn clock(&self, us: u64) {
        self.0.clock(us);
    }

    /// Writes a `refused` line: the gate refused a counted call, since its
    /// worker was abandoned.
    pub fn refused(&self) {
        if let Recorder::On(log) = &self.0 {
            log.write(&Kind::Refused(Refused {}));
        }
    }

    /// Stores `bytes` once in the recording's blob store, on the calling
    /// thread, and gives what it made of them: [`BlobRef::Off`] when
    /// nothing is recorded or the store failed, which stops recording, so
    /// that no line names a blob not stored.
    pub fn store(&self, bytes: &[u8]) -> BlobRef {
        match &self.0 {
            Recorder::Off => BlobRef::Off,
            Recorder::On(log) => log.store(bytes),
        }
    }
}

/// A recording process's log.
pub struct Log {
    /// This log's own number among every log this process made, so that
    /// a thread's number for one log is never taken for another's.
    serial: u64,
    /// The process's log.
    id: LogId,
    /// The run's shared clock.
    clock: ClockFn,
    /// Where its blobs go, outside the lock.
    store: Box<dyn Store>,
    /// The log's state, under its lock.
    state: Mutex<State>,
}

/// A log's state.
enum State {
    /// Lines are written.
    Recording(Writing),
    /// Recording stopped, and why.
    Stopped(StopWhy),
}

/// A recording log's writing state.
struct Writing {
    /// Where lines go.
    sink: Box<dyn Sink>,
    /// The next line's number.
    next: NonZeroU64,
    /// Lines lost since the last line written.
    lost: u64,
    /// Threads numbered.
    threads: u32,
    /// The next store's number, which names its part file; the start's
    /// one blob, Core's settings, is stored as 0.
    stores: u64,
}

/// A thread's numbering for one log.
struct ThreadEntry {
    /// The log's serial.
    serial: u64,
    /// The thread's number.
    number: ThreadNo,
    /// Objects this thread received so far.
    objects: u32,
}

thread_local! {
    /// This thread's numbers, one per log it recorded to.
    static THREADS: RefCell<Vec<ThreadEntry>> = const { RefCell::new(Vec::new()) };
}

/// The next log's serial.
static SERIALS: AtomicU64 = AtomicU64::new(0);

/// How a write names its thread when the thread has not recorded before.
#[derive(Clone)]
enum Naming {
    /// As [`ThreadRole::Unnamed`], by the system's name for it.
    Unnamed,
    /// As the thread said.
    Named(ThreadStart),
}

/// The calling thread's standing in one log.
enum Own {
    /// It has this number.
    Numbered(ThreadNo),
    /// It has recorded nothing yet.
    New,
    /// Its thread-local values are being destroyed: it has no number and
    /// can be given none.
    Ending,
}

/// What became of one numbered line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Given {
    /// Written, with its number.
    Written(NonZeroU64),
    /// Lost and counted, with the number it took.
    Lost(NonZeroU64),
}

impl Given {
    /// The number the line took.
    fn number(self) -> NonZeroU64 {
        match self {
            Self::Written(number) | Self::Lost(number) => number,
        }
    }
}

/// The calling thread's next object id for a log.
enum Minted {
    /// The id.
    Id(ObjectId),
    /// The thread has no number for the log.
    Unnumbered,
    /// The thread has given every id there is.
    Full,
}

impl Recorder {
    /// A recorder that writes nothing.
    #[must_use]
    pub fn off() -> Self {
        Self::Off
    }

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
    /// Its input lines' capability ([`InputLines`]) is given beside it.
    ///
    /// # Errors
    ///
    /// The header or a first line could not be written: the sink's failure
    /// or its loss of the line, the header's encoding, a blob the store
    /// could not keep, or the calling thread's thread-local values being
    /// destroyed.
    pub fn start(
        mut sink: Box<dyn Sink>,
        store: Box<dyn Store>,
        id: LogId,
        header: &Header,
        process: ProcessStart<Vec<u8>>,
        starting: ThreadStart,
        clock: ClockFn,
    ) -> Result<(Self, InputLines), String> {
        let ProcessStart {
            pid,
            image,
            created,
            start,
        } = process;
        let stored = start.try_map(|bytes| put(&*store, id, 0, &bytes));
        // Every line is encoded before the sink is written, so that only
        // the sink's own failure or the thread's end can stop the start
        // once it has written.
        let encoded = stored.and_then(|start| {
            let header = header_text(header).map_err(|error| error.to_string())?;
            let process = Kind::Process(ProcessStart {
                pid,
                image,
                created,
                start,
            })
            .content()
            .map_err(|error| error.to_string())?;
            let thread = Kind::Thread(starting)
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
        match sink.append(header.as_bytes()) {
            Appended::Written => {}
            Appended::Lost => {
                sink.abandon();
                return Err("the header's line was lost".to_owned());
            }
            Appended::Failed(why) => {
                sink.abandon();
                return Err(why);
            }
        }
        let log = Log {
            serial: SERIALS.fetch_add(1, Ordering::Relaxed),
            id,
            clock,
            store,
            state: Mutex::new(State::Recording(Writing {
                sink,
                next: NonZeroU64::MIN,
                lost: 0,
                threads: 0,
                stores: 1,
            })),
        };
        match log.first_lines(&process, &thread) {
            Ok(()) => {
                let log = Arc::new(log);
                Ok((Self::On(Arc::clone(&log)), InputLines(Self::On(log))))
            }
            Err(why) => {
                let state = log
                    .state
                    .into_inner()
                    .unwrap_or_else(PoisonError::into_inner);
                if let State::Recording(mut writing) = state {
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
            Own::Numbered(_) => return Registered::Before,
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

    /// Makes a call through `make`, writing a `call` line with `kind` and
    /// the arguments `args` gives before it, and an `answer` line with the
    /// raw answer `raw` reads from its result after it. The arguments and
    /// the answer are read only when the process records.
    #[cfg(test)]
    pub(crate) fn call<R>(
        &self,
        kind: &str,
        args: impl FnOnce() -> Vec<crate::raw::Raw>,
        make: impl FnOnce() -> R,
        raw: impl FnOnce(&R) -> crate::raw::Raw,
    ) -> R {
        use crate::line::{Answer, Call};
        let Self::On(log) = self else {
            return make();
        };
        let number = log.write(&Kind::Call(Call {
            kind: kind.to_owned(),
            args: args(),
        }));
        let result = make();
        if let Some(call) = number {
            log.write(&Kind::Answer(Answer {
                call,
                result: raw(&result),
            }));
        }
        result
    }

    /// The next recording id of an object the calling thread received.
    #[must_use]
    pub(crate) fn mint(&self) -> ObjectRef {
        let Self::On(log) = self else {
            return ObjectRef::Off;
        };
        match log.own() {
            Own::Numbered(_) => {}
            Own::Ending => return ObjectRef::Off,
            Own::New => {
                let mut state = log.lock();
                let State::Recording(writing) = &mut *state else {
                    return ObjectRef::Off;
                };
                match log.number_thread(writing, &Naming::Unnamed) {
                    Ok(Some(_)) => {}
                    Ok(None) => return ObjectRef::Off,
                    Err(why) => {
                        log.halt(&mut state, why);
                        return ObjectRef::Off;
                    }
                }
            }
        }
        match log.next_object() {
            Minted::Id(id) => ObjectRef::Id(id),
            Minted::Unnumbered => ObjectRef::Off,
            Minted::Full => {
                log.stop(StopWhy::Failed(
                    "a thread received more objects than its ids can count".to_owned(),
                ));
                ObjectRef::Off
            }
        }
    }

    /// A new id for a new reference to the object `of` names, written as a
    /// `copy` line.
    #[must_use]
    fn copy(&self, of: ObjectRef) -> ObjectRef {
        let ObjectRef::Id(of) = of else {
            return ObjectRef::Off;
        };
        let minted = self.mint();
        if let (Self::On(log), ObjectRef::Id(object)) = (self, minted) {
            log.write(&Kind::Copy(Copied { object, of }));
        }
        minted
    }

    /// Writes the release of a reference to `object`, on whatever thread
    /// releases it.
    pub(crate) fn release(&self, object: ObjectRef) {
        if let (Self::On(log), ObjectRef::Id(object)) = (self, object) {
            log.write(&Kind::Release(Release { object }));
        }
    }

    /// Writes an observation, built only when the process records: a
    /// key, a speech, synthesizer link, device or pass line, or the
    /// guardian's `generation` and `exit` lines (sections 3.4, 3.6 and
    /// 6.2).
    pub fn observe(&self, line: impl FnOnce() -> Observed) {
        if let Self::On(log) = self {
            log.write(&line().into_kind());
        }
    }

    /// Writes an observation whose content is written by its own
    /// `Serialize`, built only when the process records; content that
    /// cannot be written stops recording, as a hand-off's does.
    pub fn observe_json(&self, line: impl FnOnce() -> Result<Observed, serde_json::Error>) {
        if let Self::On(log) = self {
            match line() {
                Ok(line) => {
                    log.write(&line.into_kind());
                }
                Err(error) => log.stop(StopWhy::Failed(format!(
                    "an observation cannot be written as JSON: {error}"
                ))),
            }
        }
    }

    /// Counts `count` lines lost before they reached the recorder, such as
    /// the records a thread that may not block dropped when their ring
    /// was full: the next line written follows a `gap` that counts them,
    /// as for lines the sink lost.
    pub fn lost(&self, count: NonZeroU64) {
        if let Self::On(log) = self {
            log.lost(count);
        }
    }

    /// Writes a clock read `us` given to a reducer.
    pub fn clock(&self, us: u64) {
        if let Self::On(log) = self {
            log.write(&Kind::Clock(Clock { us }));
        }
    }

    /// Writes a `due` line: the reducer's own timer step about to be
    /// stepped (section 3.5).
    pub fn due(&self) {
        if let Self::On(log) = self {
            log.write(&Kind::Due(crate::line::Due {}));
        }
    }

    /// Reads the clock with `read` for a reducer's time, writing the
    /// reading as a `clock` line (section 3.1), and gives it.
    pub fn now(&self, read: impl FnOnce() -> u64) -> u64 {
        let us = read();
        self.clock(us);
        us
    }

    /// Gives `item` to another thread, writing its content, as its own
    /// `Serialize` writes it ([`Json`]), in a `send` line whose number
    /// stamps it.
    pub fn send<T: Serialize>(&self, item: T) -> Stamped<T> {
        let Self::On(log) = self else {
            return Stamped {
                stamp: Stamp::Off,
                item,
            };
        };
        let stamp = match Json::of(&item) {
            Ok(content) => log
                .write(&Kind::Send(Sent::Hand(content)))
                .map_or(Stamp::Off, Stamp::Line),
            Err(error) => {
                log.stop(StopWhy::Failed(format!(
                    "a hand-off's item cannot be written as JSON: {error}"
                )));
                Stamp::Off
            }
        };
        Stamped { stamp, item }
    }

    /// Takes `stamped` into its receiver's reducer, writing a `take` line:
    /// by its stamp, or with its content when no line holds it.
    pub fn take<T: Serialize>(&self, stamped: Stamped<T>) -> T {
        let Stamped { stamp, item } = stamped;
        let Self::On(log) = self else {
            return item;
        };
        let take = match stamp {
            Stamp::Line(n) => Ok(Take::Line(n)),
            Stamp::Key { seq, place } => Json::of(&item).map(|item| Take::Key { seq, place, item }),
            Stamp::Pass(n) => Json::of(&item).map(|item| Take::Pass { n, item }),
            Stamp::Off => Json::of(&item).map(|item| Take::Off { item }),
        };
        match take {
            Ok(take) => {
                log.write(&Kind::Take(take));
            }
            Err(error) => log.stop(StopWhy::Failed(format!(
                "a taken item cannot be written as JSON: {error}"
            ))),
        }
        item
    }

    /// Writes that the message at `at` is about to be written to its pipe.
    pub fn pipe_send(&self, at: PipePlace) {
        if let Self::On(log) = self {
            log.write(&Kind::Send(Sent::Pipe(at)));
        }
    }

    /// Writes the message `item` read at `at`, with its content, and
    /// stamps it for its reducer by that line.
    pub fn receive<T: Serialize>(&self, at: PipePlace, item: T) -> Stamped<T> {
        let Self::On(log) = self else {
            return Stamped {
                stamp: Stamp::Off,
                item,
            };
        };
        let stamp = match Json::of(&item) {
            Ok(content) => log
                .write(&Kind::Receive(Receive { at, item: content }))
                .map_or(Stamp::Off, Stamp::Line),
            Err(error) => {
                log.stop(StopWhy::Failed(format!(
                    "a pipe message cannot be written as JSON: {error}"
                )));
                Stamp::Off
            }
        };
        Stamped { stamp, item }
    }

    /// Writes a panic from the panic hook: never waits for the lock, since
    /// the panic may have come from inside an append on this thread; when
    /// any thread holds it, nothing is written (limit 12). A lock poisoned
    /// by an earlier panic is taken as it is.
    pub fn panic(&self, message: &str, location: &str, backtrace: Backtrace) {
        let Self::On(log) = self else {
            return;
        };
        let kind = Kind::Panic(Panic {
            message: message.to_owned(),
            location: location.to_owned(),
            backtrace,
        });
        let content = kind.content();
        let mut state = match log.state.try_lock() {
            Ok(state) => state,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return,
        };
        let State::Recording(writing) = &mut *state else {
            return;
        };
        let outcome = content
            .map_err(unwritable)
            .and_then(|content| log.append(writing, &Naming::Unnamed, kind.name(), &content));
        if let Err(why) = outcome {
            log.halt(&mut state, why);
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

/// A line that records what a process observed, written by
/// [`Recorder::observe`]: the kinds no reducer takes back.
#[derive(Clone, Debug, PartialEq)]
pub enum Observed {
    /// A key the keyboard hook received.
    Key(KeyRecord),
    /// An utterance's start, mark, end or cut.
    Speech(Recorded),
    /// The synthesizer link.
    Synth(Synth),
    /// The audio device.
    Device(Recorded),
    /// An audio pass.
    Pass(Pass),
    /// The guardian's: a Core generation's start or end.
    Generation(GenerationLine),
    /// The guardian's: a process's exit code.
    Exit(ExitLine),
}

impl Observed {
    /// The line's kind.
    fn into_kind(self) -> Kind {
        match self {
            Self::Key(key) => Kind::Key(key),
            Self::Speech(speech) => Kind::Speech(speech),
            Self::Synth(synth) => Kind::Synth(synth),
            Self::Device(device) => Kind::Device(device),
            Self::Pass(pass) => Kind::Pass(pass),
            Self::Generation(generation) => Kind::Generation(generation),
            Self::Exit(exit) => Kind::Exit(exit),
        }
    }
}

/// The process's one recorder, set once by its start ([`install`]).
static INSTALLED: OnceLock<Recorder> = OnceLock::new();

/// The recorder of a process that installed none, which records nothing.
static NOT_INSTALLED: Recorder = Recorder::Off;

/// Installs `recorder` as the process's one recorder, and hands it out:
/// the process's start (`verbatim_live::Live::start`) installs it before
/// any thread but its log writer and its segment thread, and passes it to
/// every writer, `Recorded` and the shells' neutral halves (section 3.10;
/// "The replay build's amendment"). Only [`quit`], at the process's
/// deliberate end, reads it without being handed it; no other crate can:
///
/// ```compile_fail
/// let _ = verbatim_recording::recorder::get();
/// ```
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

/// The recorder of a process or a test that does not record, which writes
/// nothing: the old crates', a tool's or a test's.
#[must_use]
pub fn unrecorded() -> &'static Recorder {
    &NOT_INSTALLED
}

/// The process's recorder: the one installed, or [`Recorder::Off`] in a
/// process that installed none. Private to this crate, so that every
/// writer is handed its recorder.
#[must_use]
pub(crate) fn get() -> &'static Recorder {
    INSTALLED.get().unwrap_or(&NOT_INSTALLED)
}

/// The token a deliberate end hands `verbatim_process::log::finish`, made
/// only by [`quit`] once the installed recorder has stopped with its
/// `stopped` line, so that the line is written before the log's end
/// (section 8.2).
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

impl Log {
    /// Writes the log's first lines, the `process` line and the starting
    /// thread's `thread` line, by the starting thread, the process's
    /// first.
    fn first_lines(&self, process: &str, thread: &str) -> Result<(), String> {
        let mut state = self.lock();
        let State::Recording(writing) = &mut *state else {
            return Err("the log stopped before its first line".to_owned());
        };
        let number = match self.register(writing) {
            Ok(Some(number)) => number,
            Ok(None) => return Err("the starting thread is ending".to_owned()),
            Err(why) => return Err(format!("{why:?}")),
        };
        for (name, content) in [("process", process), ("thread", thread)] {
            match self.put(writing, number, name, content) {
                Ok(Given::Written(_)) => {}
                Ok(Given::Lost(_)) => return Err(format!("the {name} line was lost")),
                Err(why) => return Err(format!("{why:?}")),
            }
        }
        Ok(())
    }

    /// The log's state, a poisoned lock taken as it is.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The calling thread's standing in this log.
    fn own(&self) -> Own {
        let found = THREADS.try_with(|threads| {
            threads
                .borrow()
                .iter()
                .find(|entry| entry.serial == self.serial)
                .map(|entry| entry.number)
        });
        match found {
            Ok(Some(number)) => Own::Numbered(number),
            Ok(None) => Own::New,
            Err(AccessError { .. }) => Own::Ending,
        }
    }

    /// The calling thread's next object id for this log.
    fn next_object(&self) -> Minted {
        let minted = THREADS.try_with(|threads| {
            let mut threads = threads.borrow_mut();
            let Some(entry) = threads.iter_mut().find(|entry| entry.serial == self.serial) else {
                return Minted::Unnumbered;
            };
            let Some(n) = NonZeroU32::MIN.checked_add(entry.objects) else {
                return Minted::Full;
            };
            entry.objects = n.get();
            Minted::Id(ObjectId {
                thread: entry.number,
                n,
            })
        });
        match minted {
            Ok(minted) => minted,
            Err(AccessError { .. }) => Minted::Unnumbered,
        }
    }

    /// Under the lock: gives the calling thread the next number, with no
    /// line written; none when its thread-local values are being
    /// destroyed.
    fn register(&self, writing: &mut Writing) -> Result<Option<ThreadNo>, StopWhy> {
        let n = NonZeroU32::MIN
            .checked_add(writing.threads)
            .ok_or_else(|| StopWhy::Failed("the log numbered every thread it can".to_owned()))?;
        let number = ThreadNo(n);
        let pushed = THREADS.try_with(|threads| {
            threads.borrow_mut().push(ThreadEntry {
                serial: self.serial,
                number,
                objects: 0,
            });
        });
        match pushed {
            Ok(()) => {
                writing.threads = n.get();
                Ok(Some(number))
            }
            Err(AccessError { .. }) => Ok(None),
        }
    }

    /// Under the lock: numbers the calling thread and writes its `thread`
    /// line; none when it can be given no number.
    fn number_thread(
        &self,
        writing: &mut Writing,
        naming: &Naming,
    ) -> Result<Option<ThreadNo>, StopWhy> {
        let Some(number) = self.register(writing)? else {
            return Ok(None);
        };
        let start = match naming {
            Naming::Named(start) => start.clone(),
            Naming::Unnamed => ThreadStart {
                name: std::thread::current().name().map(str::to_owned),
                role: ThreadRole::Unnamed,
                apartment: Apartment::None,
            },
        };
        let content = Kind::Thread(start).content().map_err(unwritable)?;
        self.put(writing, number, "thread", &content)?;
        Ok(Some(number))
    }

    /// Writes `kind`, numbering its line; none when recording stopped,
    /// which a failure of the sink or of the line's encoding does now.
    fn lost(&self, count: NonZeroU64) {
        let mut state = self.lock();
        let State::Recording(writing) = &mut *state else {
            return;
        };
        if let Err(why) = lose_many(writing, count) {
            self.halt(&mut state, why);
        }
    }

    fn write(&self, kind: &Kind) -> Option<NonZeroU64> {
        let content = kind.content();
        let mut state = self.lock();
        let State::Recording(writing) = &mut *state else {
            return None;
        };
        let outcome = content
            .map_err(unwritable)
            .and_then(|content| self.append(writing, &Naming::Unnamed, kind.name(), &content));
        match outcome {
            Ok(number) => Some(number),
            Err(why) => {
                self.halt(&mut state, why);
                None
            }
        }
    }

    /// Under the lock: numbers the thread if it is new, then writes one
    /// line, its number returned. A thread that can be given no number
    /// has its line counted lost.
    fn append(
        &self,
        writing: &mut Writing,
        naming: &Naming,
        name: &str,
        content: &str,
    ) -> Result<NonZeroU64, StopWhy> {
        let number = match self.own() {
            Own::Numbered(number) => number,
            Own::New => match self.number_thread(writing, naming)? {
                Some(number) => number,
                None => return lose(writing),
            },
            Own::Ending => return lose(writing),
        };
        self.put(writing, number, name, content).map(Given::number)
    }

    /// Under the lock: writes a gap line first if lines were lost, then
    /// the line. When the gap line is lost too, the line is counted lost
    /// without being offered, since the loader could not number it.
    fn put(
        &self,
        writing: &mut Writing,
        thread: ThreadNo,
        name: &str,
        content: &str,
    ) -> Result<Given, StopWhy> {
        let t = (self.clock)();
        if let Some(lost) = NonZeroU64::new(writing.lost) {
            let gap = Kind::Gap(Gap { lost });
            let gap_content = gap.content().map_err(unwritable)?;
            let text = assemble(self.id, Origin::Thread(thread), t, gap.name(), &gap_content);
            match give(writing, &text)? {
                Given::Written(_) => writing.lost = 0,
                Given::Lost(_) => return lose(writing).map(Given::Lost),
            }
        }
        let text = assemble(self.id, Origin::Thread(thread), t, name, content);
        give(writing, &text)
    }

    /// Stops recording for `why`, writing the `stopped` line. Stopped is
    /// never left.
    /// Stores `bytes` (section 6.6), with no lock held but the brief one
    /// that reads whether the log still records: [`BlobRef::Off`] once it
    /// stopped, or when the store fails, which stops it.
    fn store(&self, bytes: &[u8]) -> BlobRef {
        // Numbered under the lock, which is let go before the store.
        let n = match &mut *self.lock() {
            State::Recording(writing) => {
                let n = writing.stores;
                writing.stores = n.saturating_add(1);
                n
            }
            State::Stopped(_) => return BlobRef::Off,
        };
        match put(&*self.store, self.id, n, bytes) {
            Ok(hash) => BlobRef::Stored(hash),
            Err(why) => {
                self.stop(StopWhy::Failed(format!(
                    "a blob could not be stored: {why}"
                )));
                BlobRef::Off
            }
        }
    }

    fn stop(&self, why: StopWhy) {
        let mut state = self.lock();
        self.halt(&mut state, why);
    }

    /// Under the lock: writes the log's last lines, a `gap` line if lines
    /// were lost and the `stopped` line with `why`, through the sink's
    /// kept room, and stops recording. The lines are written under the
    /// calling thread's number, or the number it would be given next where
    /// it has none, which the loader accepts for these lines only; they
    /// are not written when the log has numbered every thread it can.
    fn halt(&self, state: &mut State, why: StopWhy) {
        let State::Recording(writing) = state else {
            return;
        };
        let thread = match self.own() {
            Own::Numbered(number) => Some(number),
            Own::New | Own::Ending => NonZeroU32::MIN.checked_add(writing.threads).map(ThreadNo),
        };
        if let Some(thread) = thread {
            let t = (self.clock)();
            let origin = Origin::Thread(thread);
            let mut text = String::new();
            if let Some(lost) = NonZeroU64::new(writing.lost)
                && let Ok(content) = Kind::Gap(Gap { lost }).content()
            {
                text.push_str(&assemble(self.id, origin, t, "gap", &content));
            }
            let stopped = Kind::Stopped(Stopped { why: cut_why(&why) });
            if let Ok(content) = stopped.content() {
                text.push_str(&assemble(self.id, origin, t, "stopped", &content));
            }
            // The log ends here whatever the sink does with its last
            // lines; a sink that kept no room loses them, and the loader
            // reads a log that ends without its `stopped` line.
            let _last = writing.sink.append_last(text.as_bytes());
        }
        *state = State::Stopped(why);
    }
}

/// Under the lock: gives one numbered line to the sink, counting it lost
/// when the sink lost it. The number advances once the sink has answered,
/// and not when it failed, after which only the `stopped` line follows.
fn give(writing: &mut Writing, text: &str) -> Result<Given, StopWhy> {
    let number = writing.next;
    let following = number
        .checked_add(1)
        .ok_or_else(|| StopWhy::Failed("the log numbered every line it can".to_owned()))?;
    match writing.sink.append(text.as_bytes()) {
        Appended::Written => {
            writing.next = following;
            Ok(Given::Written(number))
        }
        Appended::Lost => lose(writing).map(Given::Lost),
        Appended::Failed(why) => Err(StopWhy::Failed(why)),
    }
}

/// Under the lock: counts one line lost, giving it the next number.
fn lose(writing: &mut Writing) -> Result<NonZeroU64, StopWhy> {
    let number = writing.next;
    lose_many(writing, NonZeroU64::MIN)?;
    Ok(number)
}

/// Under the lock: counts `count` lines lost, giving them the next
/// numbers.
fn lose_many(writing: &mut Writing, count: NonZeroU64) -> Result<(), StopWhy> {
    let following = writing
        .next
        .checked_add(count.get())
        .ok_or_else(|| StopWhy::Failed("the log numbered every line it can".to_owned()))?;
    writing.lost = writing
        .lost
        .checked_add(count.get())
        .ok_or_else(|| StopWhy::Failed("the log lost more lines than it can count".to_owned()))?;
    writing.next = following;
    Ok(())
}

/// `why` with a failure's text cut to [`WHY_LIMIT`] bytes, at a character's
/// edge, so that the `stopped` line fits the sink's kept room.
fn cut_why(why: &StopWhy) -> StopWhy {
    match why {
        StopWhy::Quit => StopWhy::Quit,
        StopWhy::Failed(text) => {
            let mut kept = String::new();
            for c in text.chars() {
                if kept.len().saturating_add(c.len_utf8()) > WHY_LIMIT {
                    break;
                }
                kept.push(c);
            }
            StopWhy::Failed(kept)
        }
    }
}

/// Why recording stops when a line cannot be encoded.
#[expect(
    clippy::needless_pass_by_value,
    reason = "used as `map_err`'s function, which passes the error by value"
)]
fn unwritable(error: serde_json::Error) -> StopWhy {
    StopWhy::Failed(format!("a line cannot be written as JSON: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sink that takes every line.
    struct Taking;

    impl Sink for Taking {
        fn append(&mut self, _line: &[u8]) -> Appended {
            Appended::Written
        }

        fn append_last(&mut self, _lines: &[u8]) -> Appended {
            Appended::Written
        }

        fn abandon(&mut self) {}
    }

    fn writing() -> Writing {
        Writing {
            sink: Box::new(Taking),
            next: NonZeroU64::MIN,
            lost: 0,
            threads: 0,
            stores: 1,
        }
    }

    fn log() -> Log {
        Log {
            serial: SERIALS.fetch_add(1, Ordering::Relaxed),
            id: LogId::Core {
                pid: NonZeroU32::MIN,
                generation: NonZeroU32::MIN,
            },
            clock: Box::new(|| 0),
            store: Box::new(crate::memory::MemoryStore::default()),
            state: Mutex::new(State::Stopped(StopWhy::Quit)),
        }
    }

    #[test]
    fn a_line_past_the_last_number_stops_recording() {
        let mut writing = writing();
        writing.next = NonZeroU64::MAX;
        assert!(matches!(give(&mut writing, "x\n"), Err(StopWhy::Failed(_))));
        assert!(matches!(lose(&mut writing), Err(StopWhy::Failed(_))));
    }

    #[test]
    fn a_thread_past_the_last_number_stops_recording() {
        let mut writing = writing();
        writing.threads = u32::MAX;
        assert!(matches!(
            log().register(&mut writing),
            Err(StopWhy::Failed(_))
        ));
    }

    #[test]
    fn an_object_past_the_last_id_is_refused() {
        let log = log();
        let mut writing = writing();
        let number = log.register(&mut writing).unwrap().unwrap();
        THREADS.with_borrow_mut(|threads| {
            let entry = threads
                .iter_mut()
                .find(|entry| entry.serial == log.serial)
                .unwrap();
            entry.objects = u32::MAX - 1;
        });
        assert!(matches!(log.next_object(), Minted::Id(id) if id.thread == number));
        assert!(matches!(log.next_object(), Minted::Full));
    }

    #[test]
    fn a_failure_text_is_cut_at_a_character_edge() {
        let long = "é".repeat(WHY_LIMIT);
        let StopWhy::Failed(cut) = cut_why(&StopWhy::Failed(long)) else {
            panic!("a failure stays a failure");
        };
        assert_eq!(cut.len(), WHY_LIMIT);
        assert_eq!(
            cut_why(&StopWhy::Failed("short".to_owned())),
            StopWhy::Failed("short".to_owned())
        );
    }
}
