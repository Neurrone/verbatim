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
use std::marker::PhantomData;
use std::num::NonZeroU64;

use serde::Serialize;

use super::{ClockApi, Only, Writes};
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

/// An item crossing between threads with its stamp, made by the recorder's
/// `send` and `receive`, which write the line that holds its content, by the
/// numbering of the one thread that mints it, or by the replay from the
/// recorded line. It is opened by its `take` line alone.
#[derive(Debug, PartialEq, Eq)]
pub struct Stamped<T> {
    stamp: Stamp,
    item: T,
}

impl<T> Stamped<T> {
    /// `item` with `stamp`, the one its line gave.
    #[must_use]
    pub const fn new(stamp: Stamp, item: T) -> Self {
        Self { stamp, item }
    }

    /// An item the keyboard hook posts, numbered by its key.
    #[must_use]
    pub const fn key(seq: u64, place: u32, item: T) -> Self {
        Self::new(Stamp::Key { seq, place }, item)
    }

    /// An item the audio thread gives, numbered by its pass.
    #[must_use]
    pub const fn pass(n: u64, item: T) -> Self {
        Self::new(Stamp::Pass(n), item)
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

    /// The item a channel refused, given back to its sender: its `send`
    /// line stays, and no `take` ever names it.
    #[must_use]
    pub fn refused(self) -> T {
        self.item
    }

    /// The same hand-off in its receiver's own form.
    #[must_use]
    pub fn map<U>(self, form: impl FnOnce(T) -> U) -> Stamped<U> {
        Stamped::new(self.stamp, form(self.item))
    }

    /// Takes it, writing its `take` line, with the line's time; none when
    /// no line was written.
    pub fn taken(self, recorder: &dyn Writes) -> (T, Option<u64>)
    where
        T: Serialize,
    {
        let Self { stamp, item } = self;
        let at = recorder.take(stamp, &mut || Json::of(&item), Only(()));
        (item, at)
    }
}

/// A thread's inputs, opened one at a time: live, each written as it is
/// opened; replayed, each the recording's.
pub trait Turns {
    /// What a read the recording does not answer gives.
    type Miss: Debug;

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

    /// Reads the clock inside a turn: a `clock` line.
    ///
    /// # Errors
    ///
    /// Only a replayed one, when the recording holds no such line.
    fn clock(&mut self, only: Only) -> Result<u64, Self::Miss>;
}

/// One input's turn, which its thread's loop steps by and lends to each
/// step. No code outside a loop reads its clock.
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

    /// Opens the thread's start, `given`.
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

    /// Whether `due` had come when its input was opened.
    #[must_use]
    pub const fn came(&self, due: u64) -> bool {
        due <= self.began
    }

    /// Ends it, for its loop to open the next.
    #[must_use]
    pub const fn end(self) -> &'t mut S {
        self.turns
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

impl<T: Serialize> Untaken<T> {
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

/// An input opened, with its turn.
#[derive(Debug)]
pub enum Opened<'t, T, S> {
    /// An item taken.
    Item(T, Turn<'t, S>),
    /// The thread's own timer, whose due has come.
    Timer(Turn<'t, S>),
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
    /// The calling thread's; none while it has one.
    #[must_use]
    pub fn of_thread(clock: A, recorder: &'static dyn Writes) -> Option<Self> {
        if OPENED.replace(true) {
            return None;
        }
        Some(Self {
            clock,
            recorder,
            thread: PhantomData,
        })
    }
}

impl<A> Drop for LiveTurns<A> {
    fn drop(&mut self) {
        OPENED.set(false);
    }
}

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
        Ok(Some(self.recorder.timer(Only(())).unwrap_or(now)))
    }

    fn clock(&mut self, _: Only) -> Result<u64, Self::Miss> {
        let us = self.clock.now()?;
        self.recorder.clock(us, Only(()));
        Ok(us)
    }
}
