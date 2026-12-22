//! A recorded thread's turns, live and replayed
//! (`docs/design/replay-by-types.md`, "The turn"): one [`Turns`] for each
//! thread opens each input it is woken with, which writes the input's
//! line, and gives a [`Turn`], the one way its loop reads the clock. A
//! wait gives an [`Untaken`], whose content only a [`Turns`] opens, so a
//! wake with nothing to do reads no recorded clock, and inputs are recorded
//! in the order they are stepped.

use std::cell::Cell;
use std::collections::VecDeque;
use std::fmt::Debug;
use std::io;
use std::marker::PhantomData;
use std::num::{NonZeroU32, NonZeroU64};

use serde::Serialize;

use super::carrier::{AfterTurns, Carrier, Hands, Sends, Start};
use super::route::{HandOff, Route};
use super::{ClockApi, Halt, Missed, Only, Over, Writes};
use crate::ids::PipePlace;
use crate::json::Json;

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

/// An item crossing between threads with its stamp, made by a [`Turn`] or a
/// [`Carrier`] as it writes the line that holds its content, by the
/// keyboard hook's numbering of its posts, or by the replay from the
/// recorded line ([`ReplayedTurns`](super::ReplayedTurns)). It is opened by
/// its `take` line alone, and nothing else makes one:
///
/// ```compile_fail,E0451
/// use verbatim_windows_calls::api::{Stamp, Stamped};
/// let _made = Stamped { stamp: Stamp::Off, item: 1 };
/// ```
///
/// ```compile_fail,E0624
/// use verbatim_windows_calls::api::{Stamp, Stamped};
/// let _made = Stamped::new(Stamp::Off, 1);
/// ```
#[derive(Debug, PartialEq, Eq)]
pub struct Stamped<T> {
    stamp: Stamp,
    item: T,
}

impl<T> Stamped<T> {
    /// `item` with `stamp`, the one its line gave.
    pub(super) const fn new(stamp: Stamp, item: T) -> Self {
        Self { stamp, item }
    }

    /// `item` with `stamp`, for a test, which hands on with no line. Behind
    /// the `test-support` feature, which only a dev-dependency enables.
    #[cfg(feature = "test-support")]
    #[must_use]
    pub const fn made(stamp: Stamp, item: T) -> Self {
        Self::new(stamp, item)
    }

    /// Its stamp and its item, for a test, with no line: behind
    /// `test-support`, as [`Stamped::made`] is.
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn parts(self) -> (Stamp, T) {
        (self.stamp, self.item)
    }

    /// Its stamp.
    #[must_use]
    pub const fn stamp(&self) -> Stamp {
        self.stamp
    }

    /// The item, for reading before it is taken.
    #[must_use]
    pub const fn item(&self) -> &T {
        &self.item
    }

    /// The item, with no line.
    pub(super) fn into_item(self) -> T {
        self.item
    }

    /// The same hand-off in its receiver's own form.
    #[must_use]
    pub fn map<U>(self, form: impl FnOnce(T) -> U) -> Stamped<U> {
        Stamped::new(self.stamp, form(self.item))
    }

    /// Takes it, writing its `take` line, with the line's time; none when
    /// no line was written.
    pub(super) fn taken(self, recorder: &dyn Writes) -> (T, Option<u64>)
    where
        T: Serialize,
    {
        let Self { stamp, item } = self;
        let at = recorder.take(stamp, &mut || Json::of(&item), Only(()));
        (item, at)
    }
}

/// `item`, stamped by the line `write` writes of its route and content.
pub(super) fn stamped<T: HandOff>(
    item: T,
    write: impl FnOnce(Route, &mut dyn FnMut() -> Result<Json, serde_json::Error>) -> Stamp,
) -> Stamped<T> {
    let stamp = write(item.route(), &mut || Json::of(&item));
    Stamped::new(stamp, item)
}

/// What seals [`Turns`]: private to this crate's `api`.
pub(super) mod sealed {
    /// Implemented by this module's and the replay's turns alone.
    pub trait Sealed {}
}
use sealed::Sealed;

/// A thread's inputs, opened one at a time: live, each written as it is
/// opened; replayed, each the recording's. Sealed, so that no other crate
/// steps a root at times of its own:
///
/// ```compile_fail,E0277
/// use std::{convert::Infallible, io, num::NonZeroU32};
/// use verbatim_windows_calls::api::{Halt, Only, Stamped, Turns};
/// use verbatim_windows_calls::ids::PipePlace;
/// struct Mine;
/// impl Turns for Mine {
///     type Miss = Infallible;
///     fn take<T: serde::Serialize>(
///         &mut self,
///         _: Stamped<T>,
///         _: Only,
///     ) -> Result<(T, u64), Infallible> {
///         loop {}
///     }
///     fn timer(&mut self, _: u64, _: Only) -> Result<Option<u64>, Infallible> {
///         Ok(None)
///     }
///     fn frame(&mut self, _: NonZeroU32, _: &[u8], _: Only) -> Result<u64, Infallible> {
///         Ok(0)
///     }
///     fn failed(&mut self, _: &io::Error, _: Only) -> Result<(), Infallible> {
///         Ok(())
///     }
///     fn due(&mut self, _: Option<u64>, _: u64, _: Only) -> Result<bool, Infallible> {
///         Ok(false)
///     }
///     fn halt(&mut self, _: Halt<'_>, _: Only) -> Result<(), Infallible> {
///         Ok(())
///     }
///     fn clock(&mut self, _: Only) -> Result<u64, Infallible> {
///         Ok(0)
///     }
///     fn send<T: verbatim_windows_calls::api::HandOff>(&self, _: T, _: Only) -> Stamped<T> {
///         loop {}
///     }
///     fn pipe_send(&self, _: PipePlace, _: Only) {}
///     fn unwritten(&self, _: PipePlace, _: &io::Error, _: Only) {}
/// }
/// ```
pub trait Turns: Sealed {
    /// What a read the recording does not answer gives.
    type Miss: Into<Missed> + Debug;

    /// Takes `given`, with its line's time.
    ///
    /// # Errors
    ///
    /// Only a replayed one, when the recording holds no such line.
    fn take<T: Serialize>(&mut self, given: Stamped<T>, only: Only)
    -> Result<(T, u64), Self::Miss>;

    /// The time of the step of the thread's own timer, due at `due`; none,
    /// with nothing written, when that has not come.
    ///
    /// # Errors
    ///
    /// Only a replayed one, when the recording holds no such line.
    fn timer(&mut self, due: u64, only: Only) -> Result<Option<u64>, Self::Miss>;

    /// Whether the thread's own timer, set for `due`, is stepped before the
    /// input opened at `began`, whose due had come by then: a `due` line,
    /// which the replay goes by.
    ///
    /// # Errors
    ///
    /// Only a replayed one, when the recording holds no such line.
    fn due(&mut self, due: Option<u64>, began: u64, only: Only) -> Result<bool, Self::Miss>;

    /// Takes what ends its root with no input, so it gives no time.
    ///
    /// # Errors
    ///
    /// Only a replayed one, when the recording holds no such line.
    fn halt(&mut self, halt: Halt<'_>, only: Only) -> Result<(), Self::Miss>;

    /// The time of the line of the message `body`, the `place`th a reader
    /// read from Core's pipe.
    ///
    /// # Errors
    ///
    /// Only a replayed one, when the recording holds no such line.
    fn frame(&mut self, place: NonZeroU32, body: &[u8], only: Only) -> Result<u64, Self::Miss>;

    /// Takes that a reader's write to Core failed as it completed, with
    /// `error`, which ends its root, so it gives no time.
    ///
    /// # Errors
    ///
    /// Only a replayed one, when the recording holds no such line.
    fn failed(&mut self, error: &io::Error, only: Only) -> Result<(), Self::Miss>;

    /// Reads the clock inside a turn: a `clock` line.
    ///
    /// # Errors
    ///
    /// Only a replayed one, when the recording holds no such line.
    fn clock(&mut self, only: Only) -> Result<u64, Self::Miss>;

    /// Hands `item` on ([`Hands::send`]).
    fn send<T: HandOff>(&self, item: T, only: Only) -> Stamped<T>;

    /// Tells of a message about to be written ([`Sends::pipe_send`]).
    fn pipe_send(&self, at: PipePlace, only: Only);

    /// Tells of a write that failed as it was made ([`Sends::unwritten`]).
    fn unwritten(&self, at: PipePlace, error: &io::Error, only: Only);
}

/// One input's turn, which its thread's loop steps by and lends to each
/// step. No code outside a loop reads its clock. What the turn hands to other
/// threads and writes to a pipe, it writes by it ([`Hands`], [`Sends`]).
#[derive(Debug)]
pub struct Turn<'t, S> {
    turns: &'t mut S,
    /// The time its input's line was written at.
    began: u64,
    /// Whether a step was given that time.
    stepped: bool,
}

impl<'t, S: Turns> Turn<'t, S> {
    const fn begun(turns: &'t mut S, began: u64) -> Self {
        Self {
            turns,
            began,
            stepped: false,
        }
    }

    /// Opens `given` alone: a thread's start, or what the wait of a thread
    /// that takes one item at a time gave, a worker's or the registration
    /// thread's.
    ///
    /// # Errors
    ///
    /// As [`Turns::take`].
    pub fn start<T: Serialize>(turns: &'t mut S, given: Stamped<T>) -> Result<(T, Self), S::Miss> {
        let (item, began) = turns.take(given, Only(()))?;
        Ok((item, Self::begun(turns, began)))
    }

    /// The next step's time: its input's line's own, then a read of the
    /// clock for each later step.
    ///
    /// # Errors
    ///
    /// As [`Turns::clock`].
    pub fn next_time(&mut self) -> Result<u64, S::Miss> {
        if self.stepped {
            return self.turns.clock(Only(()));
        }
        self.stepped = true;
        Ok(self.began)
    }

    /// Whether `due`, the thread's own timer's, is stepped before the input
    /// it opened, since it had come by then: its `due` line says so.
    ///
    /// # Errors
    ///
    /// As [`Turns::due`].
    pub fn came(&mut self, due: Option<u64>) -> Result<bool, S::Miss> {
        self.turns.due(due, self.began, Only(()))
    }

    /// Ends it, for its loop to open the next.
    #[must_use]
    pub const fn end(self) -> &'t mut S {
        self.turns
    }
}

impl<S: Turns> Hands for Turn<'_, S> {
    fn send<T: HandOff>(&self, item: T) -> Stamped<T> {
        self.turns.send(item, Only(()))
    }
}

impl<S: Turns> Sends for Turn<'_, S> {
    fn pipe_send(&self, at: PipePlace) {
        self.turns.pipe_send(at, Only(()));
    }

    fn unwritten(&self, at: PipePlace, error: &io::Error) {
        self.turns.unwritten(at, error, Only(()));
    }
}

/// What woke a thread, not yet taken: its content is opened, and its line
/// written, only by the thread's [`Turns`], one item at a time.
///
/// ```compile_fail,E0616
/// fn peek(woken: verbatim_windows_calls::api::Untaken<u32>) {
///     let _items = woken.items;
/// }
/// ```
#[derive(Debug)]
pub struct Untaken<T> {
    items: VecDeque<Stamped<T>>,
    /// The due of the thread's own timer, whose wake it is.
    due: Option<u64>,
}

impl<T> Untaken<T> {
    /// Items, to be taken in order.
    #[must_use]
    pub fn items(items: impl IntoIterator<Item = Stamped<T>>) -> Self {
        Self {
            items: items.into_iter().collect(),
            due: None,
        }
    }

    /// A wake of the thread's own timer, set for `due`.
    #[must_use]
    pub const fn due(due: u64) -> Self {
        Self {
            items: VecDeque::new(),
            due: Some(due),
        }
    }

    /// How many items are left in it.
    #[must_use]
    pub fn left(&self) -> usize {
        self.items.len()
    }
}

impl<T: Serialize> Untaken<T> {
    /// Opens the next of it; none when nothing is left, or its timer's due
    /// has not come.
    ///
    /// # Errors
    ///
    /// As [`Turns::take`].
    pub fn open<'t, S: Turns>(
        &mut self,
        turns: &'t mut S,
    ) -> Result<Option<Opened<'t, T, S>>, S::Miss> {
        if let Some(given) = self.items.pop_front() {
            let (item, turn) = Turn::start(turns, given)?;
            return Ok(Some(Opened::Item(item, turn)));
        }
        let Some(due) = self.due.take() else {
            return Ok(None);
        };
        let came = turns.timer(due, Only(()))?;
        Ok(came.map(|began| Opened::Timer(Turn::begun(turns, began))))
    }
}

/// A message of Core's opened: its body, with its turn.
pub type Message<'t, S> = (Vec<u8>, Turn<'t, S>);

/// The messages one read of Core's pipe gave a reader, in order, not yet
/// taken: each is opened, and its `receive` line written, only as its turn
/// comes.
///
/// ```compile_fail,E0616
/// fn peek(frames: verbatim_windows_calls::api::Frames) {
///     let _bodies = frames.bodies;
/// }
/// ```
#[derive(Debug)]
pub struct Frames {
    /// The next one's place on the pipe.
    next: NonZeroU32,
    bodies: VecDeque<Vec<u8>>,
}

impl Frames {
    /// The messages `bodies`, the first at place `next` on the pipe, which
    /// is moved past them.
    #[must_use]
    pub fn read(next: &mut NonZeroU32, bodies: Vec<Vec<u8>>) -> Self {
        let first = *next;
        let count = u32::try_from(bodies.len()).unwrap_or(u32::MAX);
        *next = first.saturating_add(count);
        Self {
            next: first,
            bodies: bodies.into(),
        }
    }

    /// How many are left.
    #[must_use]
    pub fn left(&self) -> usize {
        self.bodies.len()
    }

    /// Opens the next; none when nothing is left.
    ///
    /// # Errors
    ///
    /// As [`Turns::frame`].
    pub fn open<'t, S: Turns>(
        &mut self,
        turns: &'t mut S,
    ) -> Result<Option<Message<'t, S>>, S::Miss> {
        let Some(body) = self.bodies.pop_front() else {
            return Ok(None);
        };
        let place = self.next;
        self.next = place.saturating_add(1);
        let began = turns.frame(place, &body, Only(()))?;
        Ok(Some((body, Turn::begun(turns, began))))
    }
}

/// A reader's write to Core that failed as it completed, not yet taken.
#[derive(Debug)]
pub struct FailedWrite {
    error: io::Error,
}

impl FailedWrite {
    /// The write that failed with `error`.
    #[must_use]
    pub const fn new(error: io::Error) -> Self {
        Self { error }
    }

    /// Opens it. It gives no [`Turn`], since the failure ends the root.
    ///
    /// # Errors
    ///
    /// As [`Turns::failed`].
    pub fn open<S: Turns>(self, turns: &mut S) -> Result<io::Error, S::Miss> {
        turns.failed(&self.error, Only(()))?;
        Ok(self.error)
    }
}

impl Halt<'_> {
    /// Opens it, writing its line. It gives no [`Turn`], since it ends the
    /// root.
    ///
    /// # Errors
    ///
    /// As [`Turns::halt`].
    pub fn open<S: Turns>(self, turns: &mut S) -> Result<(), S::Miss> {
        turns.halt(self, Only(()))
    }
}

/// An input opened, with its turn.
#[derive(Debug)]
pub enum Opened<'t, T, S> {
    /// An item taken.
    Item(T, Turn<'t, S>),
    /// The thread's own timer, whose due has come.
    Timer(Turn<'t, S>),
}

/// A thread's inputs all opened at the time it holds, which each read of its
/// clock moves on by one microsecond, with nothing recorded: what a test steps a root by. Behind the `test-support`
/// feature, which only a dev-dependency enables.
#[cfg(feature = "test-support")]
#[derive(Clone, Copy, Debug)]
pub struct At(pub u64);

#[cfg(feature = "test-support")]
impl At {
    /// A turn of its own.
    pub const fn turn(&mut self) -> Turn<'_, Self> {
        let began = self.0;
        Turn::begun(self, began)
    }
}

#[cfg(feature = "test-support")]
impl Sealed for At {}

#[cfg(feature = "test-support")]
impl Turns for At {
    type Miss = std::convert::Infallible;

    fn take<T: Serialize>(&mut self, given: Stamped<T>, _: Only) -> Result<(T, u64), Self::Miss> {
        Ok((given.into_item(), self.0))
    }

    fn timer(&mut self, due: u64, _: Only) -> Result<Option<u64>, Self::Miss> {
        Ok((due <= self.0).then_some(self.0))
    }

    fn due(&mut self, due: Option<u64>, began: u64, _: Only) -> Result<bool, Self::Miss> {
        Ok(due.is_some_and(|due| due <= began))
    }

    fn halt(&mut self, _: Halt<'_>, _: Only) -> Result<(), Self::Miss> {
        Ok(())
    }

    fn frame(&mut self, _: NonZeroU32, _: &[u8], _: Only) -> Result<u64, Self::Miss> {
        Ok(self.0)
    }

    fn failed(&mut self, _: &io::Error, _: Only) -> Result<(), Self::Miss> {
        Ok(())
    }

    fn clock(&mut self, _: Only) -> Result<u64, Self::Miss> {
        self.0 = self.0.saturating_add(1);
        Ok(self.0)
    }

    fn send<T: HandOff>(&self, item: T, _: Only) -> Stamped<T> {
        Stamped::new(Stamp::Off, item)
    }

    fn pipe_send(&self, _: PipePlace, _: Only) {}

    fn unwritten(&self, _: PipePlace, _: &io::Error, _: Only) {}
}

thread_local! {
    static OPENED: Cell<bool> = const { Cell::new(false) };
}

/// A live thread's [`Turns`], over the run's clock and its process's
/// recorder: one at a time on each thread, and it never leaves its own.
///
/// ```compile_fail,E0451
/// use verbatim_windows_calls::api::{ClockApi, LiveTurns, Writes};
/// fn made<A: ClockApi>(clock: A, recorder: &'static dyn Writes) -> LiveTurns<A> {
///     LiveTurns { clock, recorder, thread: std::marker::PhantomData }
/// }
/// ```
#[derive(Debug)]
pub struct LiveTurns<A> {
    clock: A,
    recorder: &'static dyn Writes,
    thread: PhantomData<*const ()>,
}

impl<A: ClockApi> LiveTurns<A> {
    /// The calling thread's, over the recorder of `start`, what it wrote by
    /// before its first turn, which it gives up here.
    ///
    /// # Errors
    ///
    /// `start`, given back where the thread has its turns already, or had
    /// them until they were [`over`](Self::over).
    pub fn of_thread<R: Writes>(
        clock: A,
        start: Carrier<Start, R>,
    ) -> Result<Self, Carrier<Start, R>> {
        if OPENED.replace(true) {
            return Err(start);
        }
        Ok(Self {
            clock,
            recorder: start.through(),
            thread: PhantomData,
        })
    }
}

impl<A> LiveTurns<A> {
    /// Ends the thread's turns for good, for `why`, its `over` line, by value,
    /// so that none is open and no input is opened after it, and gives what the
    /// thread writes by from then on.
    ///
    /// ```compile_fail,E0382
    /// use verbatim_windows_calls::api::{ClockApi, LiveTurns, Over, Stamped, Turn};
    /// fn after<A: ClockApi>(mut turns: LiveTurns<A>, late: Stamped<u32>) {
    ///     let _after = turns.over(&Over::Ended);
    ///     let _late = Turn::start(&mut turns, late);
    /// }
    /// ```
    pub fn over(self, why: &Over) -> AfterTurns {
        let recorder = self.recorder;
        // Not dropped, which would let the thread open its turns again.
        std::mem::forget(self);
        AfterTurns::of(recorder, why)
    }
}

impl<A> Drop for LiveTurns<A> {
    fn drop(&mut self) {
        OPENED.set(false);
    }
}

impl<A: ClockApi> Sealed for LiveTurns<A> {}

impl<A: ClockApi> Turns for LiveTurns<A> {
    type Miss = A::Unread;

    fn take<T: Serialize>(&mut self, given: Stamped<T>, _: Only) -> Result<(T, u64), Self::Miss> {
        let (item, at) = given.taken(self.recorder);
        // With no line, as when nothing is recorded, the time is read.
        Ok((item, at.map_or_else(|| self.clock.now(), Ok)?))
    }

    fn timer(&mut self, due: u64, _: Only) -> Result<Option<u64>, Self::Miss> {
        let now = self.clock.now()?;
        if now < due {
            return Ok(None);
        }
        Ok(Some(self.recorder.timer(due, Only(())).unwrap_or(now)))
    }

    fn due(&mut self, due: Option<u64>, began: u64, _: Only) -> Result<bool, Self::Miss> {
        let came = due.filter(|due| *due <= began);
        if let Some(due) = came {
            self.recorder.due(due, Only(()));
        }
        Ok(came.is_some())
    }

    fn halt(&mut self, halt: Halt<'_>, _: Only) -> Result<(), Self::Miss> {
        self.recorder.halt(halt, Only(()));
        Ok(())
    }

    fn frame(&mut self, place: NonZeroU32, body: &[u8], _: Only) -> Result<u64, Self::Miss> {
        let at = self.recorder.frame(place, body, Only(()));
        at.map_or_else(|| self.clock.now(), Ok)
    }

    fn failed(&mut self, error: &io::Error, _: Only) -> Result<(), Self::Miss> {
        self.recorder.failed(error, Only(()));
        Ok(())
    }

    fn clock(&mut self, _: Only) -> Result<u64, Self::Miss> {
        let us = self.clock.now()?;
        self.recorder.clock(us, Only(()));
        Ok(us)
    }

    fn send<T: HandOff>(&self, item: T, _: Only) -> Stamped<T> {
        stamped(item, |route, content| {
            self.recorder.send(route, content, Only(()))
        })
    }

    fn pipe_send(&self, at: PipePlace, _: Only) {
        self.recorder.pipe_send(at, Only(()));
    }

    fn unwritten(&self, at: PipePlace, error: &io::Error, _: Only) {
        self.recorder.unwritten(at, error, Only(()));
    }
}
