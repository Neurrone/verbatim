//! The recorder a process appends its lines through,
//! and the stamps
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
//! left; every stop writes a `stopped` line with why, as the log's last.
//! Every line, written or lost, takes the next number. Lines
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
//!
//! The log keeps each numbered thread's `thread` line and counts the bytes
//! its sink reports it took since the last root part, which a shell loads
//! with no lock to decide a checkpoint ([`Recorder::checkpoint_due`])
//! against its sink's [`Window`]; the root part's line
//! ([`DueCheckpoint::write`]) holds that thread table and the writing
//! thread's minted ids, and starts the count again, as a failed attempt
//! does, and a stop ends it (`docs/design/trace.md`, "3. Checkpoints").

mod log;
mod sink;

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};

use serde::Serialize;

use crate::ids::{LogId, ObjectId, PipePlace, RefId, ThreadNo};
use crate::line::{
    Apartment, Backtrace, Clock, Copied, Delivered, ExitLine, GenerationLine, Header, Json,
    KeyRecord, Kind, Panic, PanicCatch, PartName, Pass, ProcessStart, Receive, Recorded, Refused,
    Release, Returned, Sent, StopWhy, Synth, Take, ThreadRole, ThreadStart, Typed, header_text,
};
pub use verbatim_windows_calls::api::ObjectRef;
use verbatim_windows_calls::api::{Call as ApiCall, Callback as ApiCallback, Only, Writes};
use verbatim_windows_calls::blob::{BlobRef, Hash};

pub use log::{Checkpoints, DueCheckpoint, Log};
use log::{Minted, Naming, Own, SERIALS, State, Writing, unwritable};
pub use sink::{Appended, InputLine, NumberedLine, Offered, Placed, Role, Sink, Store, Window};

/// The bytes a [`Sink`] keeps free, after any failure, for the log's last
/// lines: a `gap` line and the `stopped` line, whose failure text is cut
/// to [`WHY_LIMIT`] bytes before it is escaped.
pub const STOPPED_ROOM: usize = 2048;

/// The most bytes of a failure's text a `stopped` line holds.
pub const WHY_LIMIT: usize = 256;

/// The hash a blob is stored under: SHA-256, which a collision is not
/// considered for, by accident or by design.
#[must_use]
pub fn hash_of(bytes: &[u8]) -> Hash {
    use sha2::Digest as _;
    Hash::new(sha2::Sha256::digest(bytes).into())
}

/// Stores `bytes` of `log`'s in `store`, its `n`th store, and gives its
/// hash with the bytes the log's sink took for it ([`Store::put`]).
fn put(store: &dyn Store, log: LogId, n: u64, bytes: &[u8]) -> Result<(Hash, u64), String> {
    let hash = hash_of(bytes);
    let took = store.put(hash, &format!("{hash}.{log}.{n}.part"), bytes)?;
    Ok((hash, took))
}

/// The run's shared clock, read under the recorder's lock.
pub type ClockFn = Box<dyn Fn() -> u64 + Send + Sync>;

/// A hand-off's stamp.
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

/// The recorder writes the input lines of a recorded API
/// ([`verbatim_windows_calls::api::Recorded`]), which alone can call these methods.
impl Writes for Recorder {
    fn typed(&self, call: &mut dyn FnMut() -> Option<ApiCall>, _: Only) -> Option<NonZeroU64> {
        let Self::On(log) = self else {
            return None;
        };
        log.write(&Kind::Typed(Typed(call()?)))
    }

    fn returned(&self, call: NonZeroU64, answer: Result<Json, serde_json::Error>, _: Only) {
        let Self::On(log) = self else {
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

    fn mint(&self, _: Only) -> ObjectRef {
        Self::mint(self)
    }

    fn copy(&self, of: ObjectRef, _: Only) -> ObjectRef {
        Self::copy(self, of)
    }

    fn release(&self, held: ObjectRef, _: Only) {
        Self::release(self, held);
    }

    fn clock(&self, us: u64, _: Only) {
        Self::clock(self, us);
    }

    fn delivered(
        &self,
        to: ObjectRef,
        callback: &mut dyn FnMut() -> ApiCallback,
        trace: NonZeroU64,
        _: Only,
    ) {
        let (Self::On(log), ObjectRef::Id { object: to, .. }) = (self, to) else {
            return;
        };
        log.write(&Kind::Delivered(Delivered {
            to,
            trace,
            callback: callback(),
        }));
    }

    fn refused(&self, _: Only) {
        if let Self::On(log) = self {
            log.write(&Kind::Refused(Refused {}));
        }
    }

    fn store(&self, bytes: &[u8], _: Only) -> BlobRef {
        match self {
            Self::Off => BlobRef::Off,
            Self::On(log) => log.store(bytes),
        }
    }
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
    ) -> Result<Self, String> {
        let ProcessStart {
            pid,
            image,
            created,
            start,
        } = process;
        // Stored before the log's start is in, which no checkpoint counts.
        let stored = start.try_map(|bytes| put(&*store, id, 0, &bytes).map(|(hash, _)| hash));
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
            clock,
            store,
            State::Recording(Writing {
                sink,
                next: NonZeroU64::MIN,
                lost: 0,
                threads: Vec::new(),
                stores: 1,
                checkpoints: None,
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

    /// Writes the release of the reference `held`, on whatever thread
    /// releases it.
    pub(crate) fn release(&self, held: ObjectRef) {
        if let (Self::On(log), ObjectRef::Id { object, reference }) = (self, held) {
            log.write(&Kind::Release(Release { reference, object }));
        }
    }

    /// Writes an observation, built only when the process records: a
    /// key, a speech, synthesizer link, device or pass line, or the
    /// guardian's `generation` and `exit` lines.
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
    /// stepped.
    pub fn due(&self) {
        if let Self::On(log) = self {
            log.write(&Kind::Due(crate::line::Due {}));
        }
    }

    /// Reads the clock with `read` for a reducer's time, writing the
    /// reading as a `clock` line, and gives it.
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

    /// Writes that a write to a pipe failed, as `unwritten` says.
    pub fn unwritten(&self, unwritten: crate::line::Unwritten) {
        if let Self::On(log) = self {
            log.write(&Kind::Unwritten(unwritten));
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

    /// Writes a panic from the panic hook, waiting for the lock as `waits`
    /// says, its backtrace captured by `backtrace` once the lock is taken,
    /// so that the line's place in the log is where the hook reached the
    /// lock, not where a capture ended. On a thread that holds the lock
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
        // Captured before the lock is taken, so no recording thread waits
        // on its symbolization (Claude, 2026-12-20).
        let backtrace = backtrace();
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
        // The thread's last input line, the one its unfinished turn began
        // at, which a ring copies into a panic slot.
        let input = log.last_input();
        let kind = Kind::Panic(Panic {
            message: message.to_owned(),
            location: location.to_owned(),
            catch,
            backtrace,
            input: input.map(|line| line.n),
        });
        let content = kind.content();
        let outcome = content.map_err(unwritable).and_then(|content| {
            log.append(
                writing,
                &Naming::Unnamed,
                (kind.key(), Role::Panic(input)),
                &content,
            )
        });
        if let Err(why) = outcome {
            log.halt(&mut state, why);
        }
    }

    /// Whether a checkpoint is due: the sink took half its window or more
    /// since the last root part or failed attempt (`docs/design/trace.md`,
    /// "3. Checkpoints"). A load of one count, with no lock;
    /// [`Checkpoints::Never`] while the process does not record, once its
    /// recording stopped, and for a sink that keeps every line.
    #[must_use]
    pub fn checkpoint_due(&self) -> Checkpoints<'_> {
        match self {
            Self::Off => Checkpoints::Never,
            Self::On(log) => log.checkpoint_due(),
        }
    }

    /// Writes the part `name`, holding `state`, which a root part named:
    /// a reader's worker's or registration thread's, on that thread, at its
    /// `Checkpoint` item. Its number; none while the process does not
    /// record, once its recording stopped, or when the line was lost.
    #[must_use]
    pub fn part(&self, name: PartName, state: Json) -> Option<NonZeroU64> {
        match self {
            Self::Off => None,
            Self::On(log) => log.named_part(name, state),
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
/// every writer, `Recorded` and the shells' neutral halves. Only [`quit`],
/// at the process's
/// deliberate end, and [`panicked`], from its panic hook, read it without
/// being handed it; no other crate can:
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
