//! The recorder a process appends its lines through (the design's sections
//! 3.3, 3.9 and 8.1), and the stamps its hand-offs carry.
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
//! Its life is `Recording`, then `Stopped` only when its sink fails or
//! its process quits, never left. Lines a sink could not take while its
//! next segment was not ready are lost and counted, and a `gap` line with
//! their count is written before the next line that is taken.
//!
//! Threads are numbered in the order they first record. A thread names its
//! role with [`Recorder::thread`] before it records; one that records
//! without, such as a thread of UI Automation's releasing an object, is
//! written as unnamed at its first line, so every thread's first line is
//! its `thread` line.

use std::cell::RefCell;
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};

use serde::Serialize;

use crate::ids::{LogId, ObjectId, PipePlace, ThreadNo};
use crate::line::{
    Answer, Apartment, Backtrace, Call, Callback, Clock, Gap, Header, Kind, Origin, Panic,
    ProcessStart, Receive, Release, Sent, StopWhy, Stopped, Take, ThreadRole, ThreadStart,
    assemble, header_text,
};
use crate::raw::Raw;

/// Where a log's lines go: the Windows side's memory-mapped segments, or a
/// test's buffer.
pub trait Sink: Send {
    /// Appends one whole line, newline included.
    fn append(&mut self, line: &[u8]) -> Appended;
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
#[derive(Debug)]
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
}

/// An object's recording id, or none when its process does not record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectRef {
    /// Its process does not record.
    Off,
    /// Its id.
    Id(ObjectId),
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

/// A recording process's log.
pub struct Log {
    /// This log's own number among every log this process made, so that
    /// a thread's number for one log is never taken for another's.
    serial: u64,
    /// The process's log.
    id: LogId,
    /// The run's shared clock.
    clock: ClockFn,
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

impl Recorder {
    /// A recorder that writes nothing.
    #[must_use]
    pub fn off() -> Self {
        Self::Off
    }

    /// A recorder writing `id`'s log into `sink`, with `header`, the
    /// `process` line and the starting thread's line, `starting`, written
    /// before it returns, its times read from `clock`. The calling thread
    /// is the process's first.
    ///
    /// # Errors
    ///
    /// The header or a first line could not be written: the sink's failure
    /// or its loss of the line, or the header's encoding.
    pub fn start(
        mut sink: Box<dyn Sink>,
        id: LogId,
        header: &Header,
        process: ProcessStart,
        starting: ThreadStart,
        clock: ClockFn,
    ) -> Result<Self, String> {
        let header = header_text(header).map_err(|error| error.to_string())?;
        match sink.append(header.as_bytes()) {
            Appended::Written => {}
            Appended::Lost => return Err("the header's line was lost".to_owned()),
            Appended::Failed(why) => return Err(why),
        }
        let log = Log {
            serial: SERIALS.fetch_add(1, Ordering::Relaxed),
            id,
            clock,
            state: Mutex::new(State::Recording(Writing {
                sink,
                next: NonZeroU64::MIN,
                lost: 0,
                threads: 0,
            })),
        };
        let content = Kind::Process(process)
            .content()
            .map_err(|error| error.to_string())?;
        let mut state = log.lock();
        let State::Recording(writing) = &mut *state else {
            return Err("the log stopped before its first line".to_owned());
        };
        // The process line is the log's first, written by the starting
        // thread, the process's first; that thread's own line follows it.
        let number = log.register(writing);
        let thread = Kind::Thread(starting)
            .content()
            .map_err(|error| error.to_string())?;
        for (name, content) in [("process", content), ("thread", thread)] {
            let text = assemble(
                log.id,
                Origin::Thread(number),
                (log.clock)(),
                name,
                &content,
            );
            match give(writing, &text) {
                Ok(true) => {}
                Ok(false) => return Err(format!("the {name} line was lost")),
                Err(why) => return Err(format!("{why:?}")),
            }
        }
        drop(state);
        Ok(Self::On(Arc::new(log)))
    }

    /// Numbers the calling thread with its `name`, `role` and `apartment`,
    /// writing its `thread` line, before it records anything else.
    pub fn thread(&self, name: &str, role: &str, apartment: Apartment) -> Registered {
        let Self::On(log) = self else {
            return Registered::NotRecording;
        };
        if log.own_number().is_some() {
            return Registered::Before;
        }
        let start = ThreadStart {
            name: name.to_owned(),
            role: ThreadRole::Named(role.to_owned()),
            apartment,
        };
        let mut state = log.lock();
        let State::Recording(writing) = &mut *state else {
            return Registered::NotRecording;
        };
        match log.number_thread(writing, &Naming::Named(start)) {
            Ok(_) => Registered::Now,
            Err(why) => {
                *state = State::Stopped(why);
                Registered::NotRecording
            }
        }
    }

    /// Makes a call through `make`, writing a `call` line with `kind` and
    /// the arguments `args` gives before it, and an `answer` line with the
    /// raw answer `raw` reads from its result after it. The arguments and
    /// the answer are read only when the process records.
    pub fn call<R>(
        &self,
        kind: &str,
        args: impl FnOnce() -> Vec<Raw>,
        make: impl FnOnce() -> R,
        raw: impl FnOnce(&R) -> Raw,
    ) -> R {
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
    pub fn mint(&self) -> ObjectRef {
        let Self::On(log) = self else {
            return ObjectRef::Off;
        };
        if log.own_number().is_none() {
            let mut state = log.lock();
            let State::Recording(writing) = &mut *state else {
                return ObjectRef::Off;
            };
            if let Err(why) = log.number_thread(writing, &Naming::Unnamed) {
                *state = State::Stopped(why);
                return ObjectRef::Off;
            }
        }
        match log.next_object() {
            Some(id) => ObjectRef::Id(id),
            None => ObjectRef::Off,
        }
    }

    /// Writes the release of a reference to `object`, on whatever thread
    /// releases it.
    pub fn release(&self, object: ObjectRef) {
        if let (Self::On(log), ObjectRef::Id(object)) = (self, object) {
            log.write(&Kind::Release(Release { object }));
        }
    }

    /// Writes a world input as it arrived: `kind`, with the raw arguments
    /// `args` gives.
    pub fn callback(&self, kind: &str, args: impl FnOnce() -> Vec<Raw>) {
        if let Self::On(log) = self {
            log.write(&Kind::Callback(Callback {
                kind: kind.to_owned(),
                args: args(),
            }));
        }
    }

    /// Writes a clock read `us` given to a reducer.
    pub fn clock(&self, us: u64) {
        if let Self::On(log) = self {
            log.write(&Kind::Clock(Clock { us }));
        }
    }

    /// Gives `item` to another thread, writing its content in a `send`
    /// line whose number stamps it.
    pub fn send<T: Serialize>(&self, item: T) -> Stamped<T> {
        let Self::On(log) = self else {
            return Stamped {
                stamp: Stamp::Off,
                item,
            };
        };
        let stamp = match serde_json::to_value(&item) {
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
            Stamp::Key { seq, place } => {
                serde_json::to_value(&item).map(|item| Take::Key { seq, place, item })
            }
            Stamp::Pass(n) => serde_json::to_value(&item).map(|item| Take::Pass { n, item }),
            Stamp::Off => serde_json::to_value(&item).map(|item| Take::Off { item }),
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
        let stamp = match serde_json::to_value(&item) {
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
    /// any thread holds it, nothing is written (limit 12).
    pub fn panic(&self, message: &str, location: &str, backtrace: Backtrace) {
        let Self::On(log) = self else {
            return;
        };
        let kind = Kind::Panic(Panic {
            message: message.to_owned(),
            location: location.to_owned(),
            backtrace,
        });
        let Ok(content) = kind.content() else {
            return;
        };
        let mut state = match log.state.try_lock() {
            Ok(state) => state,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return,
        };
        if let State::Recording(writing) = &mut *state
            && let Err(why) = log.append(writing, &Naming::Unnamed, kind.name(), &content)
        {
            *state = State::Stopped(why);
        }
    }

    /// Ends recording at a normal quit, with a `stopped` line.
    pub fn quit(&self) {
        if let Self::On(log) = self {
            log.write(&Kind::Stopped(Stopped { why: StopWhy::Quit }));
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

impl Log {
    /// The log's state, a poisoned lock taken as it is.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The calling thread's number for this log, if it has one.
    fn own_number(&self) -> Option<ThreadNo> {
        THREADS.with_borrow(|threads| {
            threads
                .iter()
                .find(|entry| entry.serial == self.serial)
                .map(|entry| entry.number)
        })
    }

    /// The calling thread's next object id for this log; none when the
    /// thread has no number for it.
    fn next_object(&self) -> Option<ObjectId> {
        THREADS.with_borrow_mut(|threads| {
            let entry = threads
                .iter_mut()
                .find(|entry| entry.serial == self.serial)?;
            let n = NonZeroU32::MIN.saturating_add(entry.objects);
            entry.objects = entry.objects.saturating_add(1);
            Some(ObjectId {
                thread: entry.number,
                n,
            })
        })
    }

    /// Under the lock: gives the calling thread the next number, with no
    /// line written.
    fn register(&self, writing: &mut Writing) -> ThreadNo {
        let number = ThreadNo(NonZeroU32::MIN.saturating_add(writing.threads));
        writing.threads = writing.threads.saturating_add(1);
        THREADS.with_borrow_mut(|threads| {
            threads.push(ThreadEntry {
                serial: self.serial,
                number,
                objects: 0,
            });
        });
        number
    }

    /// Under the lock: numbers the calling thread and writes its `thread`
    /// line.
    fn number_thread(&self, writing: &mut Writing, naming: &Naming) -> Result<ThreadNo, StopWhy> {
        let number = self.register(writing);
        let start = match naming {
            Naming::Named(start) => start.clone(),
            Naming::Unnamed => ThreadStart {
                name: std::thread::current().name().unwrap_or("").to_owned(),
                role: ThreadRole::Unnamed,
                apartment: Apartment::None,
            },
        };
        let content = Kind::Thread(start).content().map_err(unwritable)?;
        self.put(writing, number, "thread", &content)?;
        Ok(number)
    }

    /// Writes `kind`, numbering its line; none when recording stopped,
    /// which a failure of the sink or of the line's encoding does now.
    fn write(&self, kind: &Kind) -> Option<NonZeroU64> {
        let content = match kind.content() {
            Ok(content) => content,
            Err(error) => {
                self.stop(unwritable(error));
                return None;
            }
        };
        let mut state = self.lock();
        let State::Recording(writing) = &mut *state else {
            return None;
        };
        match self.append(writing, &Naming::Unnamed, kind.name(), &content) {
            Ok(number) => Some(number),
            Err(why) => {
                *state = State::Stopped(why);
                None
            }
        }
    }

    /// Under the lock: numbers the thread if it is new, then writes one
    /// line, its number returned.
    fn append(
        &self,
        writing: &mut Writing,
        naming: &Naming,
        name: &str,
        content: &str,
    ) -> Result<NonZeroU64, StopWhy> {
        let number = match self.own_number() {
            Some(number) => number,
            None => self.number_thread(writing, naming)?,
        };
        self.put(writing, number, name, content)
    }

    /// Under the lock: writes a gap line first if lines were lost, then
    /// the line, and returns the line's number, which a lost line takes
    /// too.
    fn put(
        &self,
        writing: &mut Writing,
        thread: ThreadNo,
        name: &str,
        content: &str,
    ) -> Result<NonZeroU64, StopWhy> {
        let t = (self.clock)();
        if let Some(lost) = NonZeroU64::new(writing.lost) {
            let gap = Kind::Gap(Gap { lost });
            let gap_content = gap.content().map_err(unwritable)?;
            let text = assemble(self.id, Origin::Thread(thread), t, gap.name(), &gap_content);
            if give(writing, &text)? {
                writing.lost = 0;
            }
        }
        let number = writing.next;
        let text = assemble(self.id, Origin::Thread(thread), t, name, content);
        give(writing, &text)?;
        Ok(number)
    }

    /// Stops recording for `why`. Stopped is never left.
    fn stop(&self, why: StopWhy) {
        let mut state = self.lock();
        if let State::Recording(_) = &*state {
            *state = State::Stopped(why);
        }
    }
}

/// Under the lock: gives one numbered line to the sink, counting it lost
/// when the sink lost it; whether it was written, or the sink's failure.
fn give(writing: &mut Writing, text: &str) -> Result<bool, StopWhy> {
    writing.next = writing.next.saturating_add(1);
    match writing.sink.append(text.as_bytes()) {
        Appended::Written => Ok(true),
        Appended::Lost => {
            writing.lost = writing.lost.saturating_add(1);
            Ok(false)
        }
        Appended::Failed(why) => Err(StopWhy::Failed(why)),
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
