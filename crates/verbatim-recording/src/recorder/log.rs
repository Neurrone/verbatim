//! The log a recording recorder writes its lines to, under its one lock: its
//! state, its threads' and objects' numbers, and how it stops.

use std::cell::{Cell, RefCell};
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};
use std::thread::AccessError;

use verbatim_windows_calls::blob::BlobRef;

use super::{
    Appended, ClockFn, InputLine, Losses, NumberedLine, Placed, Role, Sink, Store, WHY_LIMIT,
    Window, put,
};
use crate::ids::{LogId, ThreadNo};
use crate::line::{
    Apartment, Delivered, Gap, Kind, Origin, StopWhy, Stopped, ThreadRole, ThreadStart, Unwritten,
    assemble,
};

mod checkpoint;

pub use checkpoint::{Checkpoints, DueCheckpoint};

/// A recording process's log.
pub struct Log {
    /// This log's own number among every log this process made, so that
    /// a thread's number for one log is never taken for another's.
    pub(super) serial: u64,
    /// The process's log.
    pub(super) id: LogId,
    /// The run's shared clock.
    pub(super) clock: ClockFn,
    /// Where its blobs go, outside the lock.
    pub(super) store: Box<dyn Store>,
    /// Where its checkpoints' count is, the one value of their lifecycle
    /// ([`Checkpoints`]): the bytes its sink may take, as it reports them
    /// for lines and blobs, before a checkpoint is due; 0 when one is; or
    /// never. Half its window from its start, from each root part's line
    /// and from each failed attempt, taken from as the sink reports, and
    /// set to never by a stop; loaded without the lock by the shell that
    /// decides a checkpoint. A sink that keeps every line leaves it never.
    left: AtomicU64,
    /// The log's state, under its lock, private to this file so that only
    /// [`Held`] takes it and no thread holds it unmarked (Claude, 2026-12-20).
    state: Mutex<State>,
}

/// A log's state.
pub(super) enum State {
    /// Lines are written.
    Recording(Writing),
    /// Recording stopped, and why.
    Stopped(StopWhy),
}

/// A recording log's writing state.
pub(super) struct Writing {
    /// Where lines go.
    pub(super) sink: Box<dyn Sink>,
    /// The next line's number.
    pub(super) next: NonZeroU64,
    /// Lines lost since the last line written.
    pub(super) lost: u64,
    /// The time of the line written last, none when it was lost.
    pub(super) written_at: Option<u64>,
    /// Each numbered thread's `thread` line, the thread numbered `n` at
    /// `n - 1`, which a root part holds.
    pub(super) threads: Vec<ThreadStart>,
    /// The next store's number, which names its part file; the start's
    /// one blob, Core's settings, is stored as 0.
    pub(super) stores: u64,
    /// The bytes between two checkpoints, half its sink's window, read
    /// once its start is in; none for a sink that keeps every line, or
    /// before.
    pub(super) checkpoints: Option<u64>,
}

/// A thread's numbering for one log.
pub(super) struct ThreadEntry {
    /// The log's serial.
    pub(super) serial: u64,
    /// The thread's number.
    number: ThreadNo,
    /// Objects this thread received so far.
    pub(super) objects: u32,
    /// Its last input line, the one its current turn began at; none
    /// before its first.
    input: Option<InputLine>,
    /// Its typed calls not yet answered, the innermost last: what a callback
    /// it runs now runs inside.
    calls: Vec<NonZeroU64>,
    /// The callbacks it is in, the innermost last.
    running: Vec<Running>,
}

/// A callback a thread is in, with what the thread is in again once it
/// returns or unwinds.
struct Running {
    /// The number of its `delivered` line.
    delivered: NonZeroU64,
    /// The thread's last input line before it.
    input: Option<InputLine>,
    /// How many calls the thread was in before it.
    calls: usize,
    /// Whether its `ended` line closes it ([`Delivered::is_ended`]).
    ended: bool,
}

thread_local! {
    /// This thread's numbers, one per log it recorded to.
    pub(super) static THREADS: RefCell<Vec<ThreadEntry>> = const { RefCell::new(Vec::new()) };
}

thread_local! {
    /// Whether this thread holds a log's lock, set by [`Held`] alone. It
    /// needs no drop, so it stays readable while the thread's other locals
    /// are destroyed.
    static HOLDING: Cell<bool> = const { Cell::new(false) };
}

/// Whether the calling thread holds a log's lock: a panic hook running on
/// it must not wait for the lock, which it would wait for forever.
pub(super) fn holding() -> bool {
    HOLDING.try_with(Cell::get).unwrap_or(false)
}

/// A log's state under its lock, the one way it is taken, which marks the
/// thread as holding it until the guard drops (Claude, 2026-12-20).
pub(super) struct Held<'a> {
    state: MutexGuard<'a, State>,
}

impl<'a> Held<'a> {
    /// Marks the thread as holding `state`'s lock.
    fn marking(state: MutexGuard<'a, State>) -> Self {
        let _ = HOLDING.try_with(|holding| holding.set(true));
        Self { state }
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        // Cleared before the field drops and unlocks: the thread holds the
        // lock until then, and a panic between the two runs no hook.
        let _ = HOLDING.try_with(|holding| holding.set(false));
    }
}

impl std::ops::Deref for Held<'_> {
    type Target = State;

    fn deref(&self) -> &State {
        &self.state
    }
}

impl std::ops::DerefMut for Held<'_> {
    fn deref_mut(&mut self) -> &mut State {
        &mut self.state
    }
}

/// The next log's serial.
pub(super) static SERIALS: AtomicU64 = AtomicU64::new(0);

/// How a write names its thread when the thread has not recorded before.
#[derive(Clone)]
pub(super) enum Naming {
    /// As [`ThreadRole::Unnamed`], by the system's name for it.
    Unnamed,
    /// As the thread said.
    Named(ThreadStart),
}

/// The calling thread's standing in one log.
pub(super) enum Own {
    /// It has this number, and minted this many object ids and
    /// reference numbers.
    Numbered {
        /// Its number.
        number: ThreadNo,
        /// The object ids and reference numbers it gave in this log.
        minted: u32,
    },
    /// It has recorded nothing yet.
    New,
    /// Its thread-local values are being destroyed: it has no number and
    /// can be given none.
    Ending,
}

/// What became of one numbered line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Given {
    /// Written, with its number, where its sink put it and the bytes the
    /// sink took for it.
    Written(NonZeroU64, Placed, u64),
    /// Lost and counted, with the number it took.
    Lost(NonZeroU64),
}

impl Given {
    /// The number the line took.
    fn number(self) -> NonZeroU64 {
        match self {
            Self::Written(number, ..) | Self::Lost(number) => number,
        }
    }

    /// The line as a thread's last input line.
    fn input(self) -> InputLine {
        match self {
            Self::Written(n, at, _) => InputLine { n, at },
            Self::Lost(n) => InputLine {
                n,
                at: Placed::NotInRing,
            },
        }
    }
}

/// Whether a line of `kind` is an input line, one a thread's turn begins
/// at, whose place its thread's entry keeps for a panic slot.
fn role_of(kind: &Kind) -> Role {
    match kind {
        Kind::Take(_)
        | Kind::Receive(_)
        | Kind::Delivered(_)
        | Kind::Halt(_)
        | Kind::Unwritten(Unwritten::Completing { .. }) => Role::Input,
        Kind::Process(_)
        | Kind::Thread(_)
        | Kind::Call(_)
        | Kind::Answer(_)
        | Kind::Release(_)
        | Kind::Send(_)
        | Kind::Clock(_)
        | Kind::Panic(_)
        | Kind::Gap(_)
        | Kind::Stopped(_)
        | Kind::Cut(_)
        | Kind::End(_)
        | Kind::Key(_)
        | Kind::Speech(_)
        | Kind::Synth(_)
        | Kind::Device(_)
        | Kind::Pass(_)
        | Kind::Generation(_)
        | Kind::Exit(_)
        | Kind::Typed(_)
        | Kind::Returned(_)
        | Kind::Copy(_)
        | Kind::Refused(_)
        | Kind::Unwritten(Unwritten::Sending { .. })
        | Kind::Due(_)
        | Kind::Ended(_)
        | Kind::Over(_)
        | Kind::Checkpoint(_) => Role::Other,
    }
}

/// The calling thread's next object id or reference number for a log.
pub(super) enum Minted {
    /// The thread, and the next of its count.
    Next(ThreadNo, NonZeroU32),
    /// The thread has no number for the log.
    Unnumbered,
    /// The thread has given every id there is.
    Full,
}

impl Log {
    /// The log numbered `serial` of `id`, timed by `clock`, storing its
    /// blobs in `store`, in `state`.
    pub(super) fn new(
        (serial, id): (u64, LogId),
        clock: ClockFn,
        store: Box<dyn Store>,
        state: State,
    ) -> Self {
        Self {
            serial,
            id,
            clock,
            store,
            left: AtomicU64::new(checkpoint::NEVER),
            state: Mutex::new(state),
        }
    }

    /// Its state, once no thread can hold its lock: the log is given up.
    pub(super) fn into_state(self) -> State {
        self.state
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Writes the log's first lines, the `process` line and the starting
    /// thread's `thread` line, by the starting thread, the process's
    /// first.
    pub(super) fn first_lines(
        &self,
        process: &str,
        (thread, starting): (&str, ThreadStart),
    ) -> Result<(), String> {
        let mut state = self.lock();
        let State::Recording(writing) = &mut *state else {
            return Err("the log stopped before its first line".to_owned());
        };
        let number = match self.register(writing, starting) {
            Ok(Some(number)) => number,
            Ok(None) => return Err("the starting thread is ending".to_owned()),
            Err(why) => return Err(format!("{why:?}")),
        };
        for (name, content) in [("pr", process), ("th", thread)] {
            match self.put(writing, number, (name, Role::Other), content) {
                Ok(Given::Written(..)) => {}
                Ok(Given::Lost(_)) => return Err(format!("the {name} line was lost")),
                Err(why) => return Err(format!("{why:?}")),
            }
        }
        writing.sink.begun();
        writing.checkpoints = match writing.sink.window() {
            Window::Bytes(bytes) => Some(bytes.get() / 2),
            Window::Whole => None,
        };
        self.restart_count(writing);
        Ok(())
    }

    /// The log's state, a poisoned lock taken as it is, with the thread
    /// marked as holding it ([`Held`]).
    pub(super) fn lock(&self) -> Held<'_> {
        Held::marking(self.state.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The log's state when no thread holds it now, a poisoned lock taken
    /// as it is; `None` when one does.
    pub(super) fn try_lock(&self) -> Option<Held<'_>> {
        match self.state.try_lock() {
            Ok(state) => Some(Held::marking(state)),
            Err(TryLockError::Poisoned(poisoned)) => Some(Held::marking(poisoned.into_inner())),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    /// The calling thread's standing in this log.
    pub(super) fn own(&self) -> Own {
        let found = THREADS.try_with(|threads| {
            threads
                .borrow()
                .iter()
                .find(|entry| entry.serial == self.serial)
                .map(|entry| (entry.number, entry.objects))
        });
        match found {
            Ok(Some((number, minted))) => Own::Numbered { number, minted },
            Ok(None) => Own::New,
            Err(AccessError { .. }) => Own::Ending,
        }
    }

    /// What `with` makes of the calling thread's entry for this log; none
    /// before its first line, or while its thread-local values are being
    /// destroyed.
    fn entry<T>(&self, with: impl FnOnce(&mut ThreadEntry) -> T) -> Option<T> {
        THREADS
            .try_with(|threads| {
                threads
                    .borrow_mut()
                    .iter_mut()
                    .find(|entry| entry.serial == self.serial)
                    .map(with)
            })
            .unwrap_or(None)
    }

    /// The calling thread's last input line in this log; none before its
    /// first.
    pub(super) fn last_input(&self) -> Option<InputLine> {
        self.entry(|entry| entry.input).flatten()
    }

    /// Keeps `given` as the calling thread's last input line.
    fn note_input(&self, given: Given) {
        self.entry(|entry| entry.input = Some(given.input()));
    }

    /// Writes a typed call's line, `kind`, which the calling thread is in
    /// until [`Self::answered`], or a panic.
    pub(super) fn calling(&self, kind: &Kind) -> Option<NonZeroU64> {
        let call = self.write(kind)?;
        self.entry(|entry| entry.calls.push(call));
        Some(call)
    }

    /// The calling thread's call `call` returned.
    pub(super) fn answered(&self, call: NonZeroU64) {
        self.entry(|entry| {
            if let Some(at) = entry.calls.iter().rposition(|open| *open == call) {
                entry.calls.truncate(at);
            }
        });
    }

    /// Writes the `delivered` line `line` makes of the call the calling thread
    /// is in, which the callback runs inside, and has the thread in that
    /// callback until [`Self::left`].
    pub(super) fn entered(
        &self,
        line: impl FnOnce(Option<NonZeroU64>) -> Delivered,
    ) -> Option<NonZeroU64> {
        let before =
            self.entry(|entry| (entry.input, entry.calls.len(), entry.calls.last().copied()));
        let (input, calls, inside) = before.unwrap_or_default();
        let line = line(inside);
        let ended = line.is_ended();
        let delivered = self.write(&Kind::Delivered(line))?;
        self.entry(|entry| {
            entry.running.push(Running {
                delivered,
                input,
                calls,
                ended,
            });
        });
        Some(delivered)
    }

    /// The calling thread returned or unwound from the callback `delivered`,
    /// and is in what it was in before it. Whether its `ended` line closes it;
    /// not where it was in no such callback.
    pub(super) fn left(&self, delivered: NonZeroU64) -> bool {
        self.entry(|entry| {
            let at = entry
                .running
                .iter()
                .rposition(|running| running.delivered == delivered)?;
            let running = entry.running.drain(at..).next()?;
            entry.input = running.input;
            entry.calls.truncate(running.calls);
            Some(running.ended)
        })
        .flatten()
        .unwrap_or(false)
    }

    /// The calling thread panics: no call it made in its innermost callback,
    /// or in its turn, will be answered.
    pub(super) fn unwinding(&self) {
        self.entry(|entry| {
            let kept = entry.running.last().map_or(0, |running| running.calls);
            entry.calls.truncate(kept);
        });
    }

    /// The next of the calling thread's count of the object ids and
    /// reference numbers it gives in this log.
    pub(super) fn next_object(&self) -> Minted {
        let minted = THREADS.try_with(|threads| {
            let mut threads = threads.borrow_mut();
            let Some(entry) = threads.iter_mut().find(|entry| entry.serial == self.serial) else {
                return Minted::Unnumbered;
            };
            let Some(n) = NonZeroU32::MIN.checked_add(entry.objects) else {
                return Minted::Full;
            };
            entry.objects = n.get();
            Minted::Next(entry.number, n)
        });
        match minted {
            Ok(minted) => minted,
            Err(AccessError { .. }) => Minted::Unnumbered,
        }
    }

    /// Under the lock: gives the calling thread the next number, with no
    /// line written; none when its thread-local values are being
    /// destroyed.
    pub(super) fn register(
        &self,
        writing: &mut Writing,
        start: ThreadStart,
    ) -> Result<Option<ThreadNo>, StopWhy> {
        let number = next_thread(writing.threads.len())
            .ok_or_else(|| StopWhy::Failed("the log numbered every thread it can".to_owned()))?;
        let pushed = THREADS.try_with(|threads| {
            threads.borrow_mut().push(ThreadEntry {
                serial: self.serial,
                number,
                objects: 0,
                input: None,
                calls: Vec::new(),
                running: Vec::new(),
            });
        });
        match pushed {
            Ok(()) => {
                writing.threads.push(start);
                Ok(Some(number))
            }
            Err(AccessError { .. }) => Ok(None),
        }
    }

    /// Under the lock: numbers the calling thread and writes its `thread`
    /// line; none when it can be given no number.
    pub(super) fn number_thread(
        &self,
        writing: &mut Writing,
        naming: &Naming,
    ) -> Result<Option<ThreadNo>, StopWhy> {
        let start = match naming {
            Naming::Named(start) => start.clone(),
            Naming::Unnamed => ThreadStart {
                name: std::thread::current().name().map(str::to_owned),
                role: ThreadRole::Unnamed,
                apartment: Apartment::None,
            },
        };
        let content = Kind::Thread(start.clone()).content().map_err(unwritable)?;
        let Some(number) = self.register(writing, start)? else {
            return Ok(None);
        };
        self.put(writing, number, ("th", Role::Other), &content)?;
        Ok(Some(number))
    }

    /// Counts `count` records `ring` dropped as lines lost, giving them the
    /// next numbers, or ends the log as its sink's losses say.
    pub(super) fn lost(&self, count: NonZeroU64, ring: &'static str) {
        let mut state = self.lock();
        let State::Recording(writing) = &mut *state else {
            return;
        };
        if let Err(why) = lose_many(writing, count, Lost::Dropped(ring)) {
            self.halt(&mut state, why);
        }
    }

    /// Writes `kind`, numbering its line; none when recording stopped,
    /// which a failure of the sink or of the line's encoding does now.
    pub(super) fn write(&self, kind: &Kind) -> Option<NonZeroU64> {
        self.timed(kind).map(|(number, _)| number)
    }

    /// [`Self::write`], with the time the line was written at, for a
    /// thread's turn that takes it; no line when it was lost.
    pub(super) fn write_at(&self, kind: &Kind) -> Option<(NonZeroU64, u64)> {
        self.timed(kind)
            .and_then(|(number, at)| Some((number, at?)))
    }

    /// Writes `kind`: its number, and its time unless it was lost.
    fn timed(&self, kind: &Kind) -> Option<(NonZeroU64, Option<u64>)> {
        let content = kind.content();
        let mut state = self.lock();
        let State::Recording(writing) = &mut *state else {
            return None;
        };
        writing.written_at = None;
        let outcome = content.map_err(unwritable).and_then(|content| {
            self.append(
                writing,
                &Naming::Unnamed,
                (kind.key(), role_of(kind)),
                &content,
            )
        });
        match outcome {
            Ok(number) => Some((number, writing.written_at)),
            Err(why) => {
                self.halt(&mut state, why);
                None
            }
        }
    }

    /// Under the lock: numbers the thread if it is new, then writes one
    /// line of kind `name` in its `role`, its number returned. A thread
    /// that can be given no number has its line counted lost.
    pub(super) fn append(
        &self,
        writing: &mut Writing,
        naming: &Naming,
        (name, role): (&str, Role),
        content: &str,
    ) -> Result<NonZeroU64, StopWhy> {
        let number = match self.own() {
            Own::Numbered { number, .. } => number,
            Own::New => match self.number_thread(writing, naming)? {
                Some(number) => number,
                None => return lose(writing, Lost::ThreadEnding),
            },
            Own::Ending => return lose(writing, Lost::ThreadEnding),
        };
        self.put(writing, number, (name, role), content)
            .map(Given::number)
    }

    /// Under the lock: writes a gap line first if lines were lost, then
    /// the line, of kind `name` in its `role`. When the gap line is lost
    /// too, the line is counted lost without being offered, since the
    /// loader could not number it. An input line, written or lost, becomes
    /// the thread's last.
    fn put(
        &self,
        writing: &mut Writing,
        thread: ThreadNo,
        (name, role): (&str, Role),
        content: &str,
    ) -> Result<Given, StopWhy> {
        let given = self.put_after_gap(writing, thread, (name, role), content)?;
        if role == Role::Input {
            self.note_input(given);
        }
        Ok(given)
    }

    /// [`Self::put`]'s writing.
    fn put_after_gap(
        &self,
        writing: &mut Writing,
        thread: ThreadNo,
        (name, role): (&str, Role),
        content: &str,
    ) -> Result<Given, StopWhy> {
        let t = (self.clock)();
        if let Some(lost) = NonZeroU64::new(writing.lost) {
            let gap = Kind::Gap(Gap { lost });
            let gap_content = gap.content().map_err(unwritable)?;
            let text = assemble(self.id, Origin::Thread(thread), t, gap.key(), &gap_content);
            let given = give(writing, &text, Role::Other)?;
            match self.counted(given) {
                Given::Written(..) => writing.lost = 0,
                Given::Lost(_) => return lose(writing, Lost::Sink).map(Given::Lost),
            }
        }
        let text = assemble(self.id, Origin::Thread(thread), t, name, content);
        let given = give(writing, &text, role)?;
        writing.written_at = match given {
            Given::Written(..) => Some(t),
            Given::Lost(_) => None,
        };
        Ok(self.counted(given))
    }

    /// Counts the bytes the sink took for `given` when it was written.
    fn counted(&self, given: Given) -> Given {
        if let Given::Written(_, _, took) = given {
            self.count(took);
        }
        given
    }

    /// Stores `bytes`, with no lock held but the brief one
    /// that reads whether the log still records: [`BlobRef::Off`] once it
    /// stopped, or when the store fails, which stops it.
    pub(super) fn store(&self, bytes: &[u8]) -> BlobRef {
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
            Ok((hash, took)) => {
                // Counted outside the lock: the count is one atomic.
                self.count(took);
                BlobRef::Stored(hash)
            }
            Err(why) => {
                self.stop(StopWhy::Failed(format!(
                    "a blob could not be stored: {why}"
                )));
                BlobRef::Off
            }
        }
    }

    /// Stops recording for `why`, writing the `stopped` line. Stopped is
    /// never left.
    pub(super) fn stop(&self, why: StopWhy) {
        let mut state = self.lock();
        self.halt(&mut state, why);
    }

    /// Under the lock: writes the log's last lines, a `gap` line if lines
    /// were lost and the `stopped` line with `why`, through the sink's
    /// kept room, and stops recording. The lines are written under the
    /// calling thread's number, or the number it would be given next where
    /// it has none, which the loader accepts for these lines only; they
    /// are not written when the log has numbered every thread it can. No
    /// checkpoint is due after it.
    pub(super) fn halt(&self, state: &mut State, why: StopWhy) {
        let State::Recording(writing) = state else {
            return;
        };
        self.left.store(checkpoint::NEVER, Ordering::Relaxed);
        let thread = match self.own() {
            Own::Numbered { number, .. } => Some(number),
            Own::New | Own::Ending => next_thread(writing.threads.len()),
        };
        if let Some(thread) = thread {
            let t = (self.clock)();
            let origin = Origin::Thread(thread);
            // Numbered as `give` would number them: the gap's number after
            // the lines it counts, the `stopped` line's after it.
            let mut texts: Vec<(NonZeroU64, String)> = Vec::with_capacity(2);
            let mut n = Some(writing.next);
            if let Some(lost) = NonZeroU64::new(writing.lost)
                && let Ok(content) = Kind::Gap(Gap { lost }).content()
                && let Some(number) = n
            {
                texts.push((number, assemble(self.id, origin, t, "gp", &content)));
                n = number.checked_add(1);
            }
            let stopped = Kind::Stopped(Stopped { why: cut_why(&why) });
            if let Ok(content) = stopped.content()
                && let Some(number) = n
            {
                texts.push((number, assemble(self.id, origin, t, "st", &content)));
            }
            let lines: Vec<NumberedLine<'_>> = texts
                .iter()
                .map(|(n, text)| NumberedLine {
                    n: *n,
                    role: Role::Other,
                    text: text.as_bytes(),
                })
                .collect();
            // The log ends here whatever the sink does with its last
            // lines; a sink that kept no room loses them, and the loader
            // reads a log that ends without its `stopped` line.
            let _last = writing.sink.append_last(&lines);
        }
        *state = State::Stopped(why);
    }
}

/// The number of the thread numbered after `count` threads; none past the
/// last.
pub(super) fn next_thread(count: usize) -> Option<ThreadNo> {
    let count = u32::try_from(count).ok()?;
    NonZeroU32::MIN.checked_add(count).map(ThreadNo)
}

/// Under the lock: gives one numbered line in its `role` to the sink,
/// counting it lost when the sink lost it. The number advances once the
/// sink has answered, and not when it failed, after which only the
/// `stopped` line follows.
pub(super) fn give(writing: &mut Writing, text: &str, role: Role) -> Result<Given, StopWhy> {
    let number = writing.next;
    let following = number
        .checked_add(1)
        .ok_or_else(|| StopWhy::Failed("the log numbered every line it can".to_owned()))?;
    let line = NumberedLine {
        n: number,
        role,
        text: text.as_bytes(),
    };
    match writing.sink.append(super::Offered::Line(line)) {
        Appended::Written { at, took } => {
            writing.next = following;
            Ok(Given::Written(number, at, took))
        }
        Appended::Lost => lose(writing, Lost::Sink).map(Given::Lost),
        Appended::Failed(why) => Err(StopWhy::Failed(why)),
    }
}

/// Why lines were lost.
#[derive(Clone, Copy, Debug)]
pub(super) enum Lost {
    /// The sink could not take a line.
    Sink,
    /// A thread whose thread-local values are being destroyed wrote it,
    /// which can be given no number.
    ThreadEnding,
    /// A thread that may not wait dropped records, its ring, named here,
    /// being full.
    Dropped(&'static str),
}

impl Lost {
    /// Why a log whose sink holds every line ends at `count` lines lost.
    fn why(self, count: NonZeroU64) -> String {
        match self {
            Self::Sink => format!("the sink lost {count} line(s)"),
            Self::ThreadEnding => {
                "a thread wrote a line as its thread-local values were destroyed".to_owned()
            }
            Self::Dropped(ring) => format!("{ring} dropped {count} record(s), its ring full"),
        }
    }
}

/// Under the lock: counts one line lost for `lost`, giving it the next
/// number, or ends the log as its sink's losses say.
pub(super) fn lose(writing: &mut Writing, lost: Lost) -> Result<NonZeroU64, StopWhy> {
    let number = writing.next;
    lose_many(writing, NonZeroU64::MIN, lost)?;
    Ok(number)
}

/// Under the lock: counts `count` lines lost for `lost`, giving them the
/// next numbers; a sink that holds every line ([`Losses::EndTheLog`]) ends
/// the log instead, with why.
fn lose_many(writing: &mut Writing, count: NonZeroU64, lost: Lost) -> Result<(), StopWhy> {
    match writing.sink.losses() {
        Losses::Counted => {}
        Losses::EndTheLog => return Err(StopWhy::Failed(lost.why(count))),
    }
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
pub(super) fn cut_why(why: &StopWhy) -> StopWhy {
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
pub(super) fn unwritable(error: serde_json::Error) -> StopWhy {
    StopWhy::Failed(format!("a line cannot be written as JSON: {error}"))
}
