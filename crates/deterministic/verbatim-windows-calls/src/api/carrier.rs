//! The closed list of what writes a recording's hand-offs outside a turn
//! (`books/dev/src/explanation/design/replay.md`, "What only the live run has"):
//! a [`Carrier`] of one of the kinds declared here, each of which says who
//! holds it and how the replay treats its lines. Whatever a turn hands on, it
//! hands on by its [`Turn`](super::Turn).
//!
//! A write made with neither does not compile, since the recorder's own
//! writes take an [`Only`], nor does a carrier of a kind outside the list, which
//! no other crate can add to.

use std::fmt;
use std::io;
use std::marker::PhantomData;

use serde::Serialize;

use super::route::HandOff;
use super::turn::{Stamp, Stamped, stamped};
use super::{Only, Over, Writes};
use crate::ids::PipePlace;

mod sealed {
    /// Implemented by this module's kinds alone.
    pub trait Sealed {}
}

/// A kind on the list, which only this module adds to.
pub trait Carries: sealed::Sealed {}

/// Declares the list.
macro_rules! carriers {
    ($($(#[$doc:meta])* $kind:ident),+ $(,)?) => {$(
        $(#[$doc])*
        #[derive(Debug)]
        pub enum $kind {}
        impl sealed::Sealed for $kind {}
        impl Carries for $kind {}
    )+};
}

carriers! {
    /// Core's I/O thread's, which reads its children's pipes: it writes the
    /// `receive` line of each message. The replay delivers each to Core at
    /// its `take`, from the replayed reader that sent it.
    Pipe,
    /// Core's thread's, for the keyboard hook's records: it writes the `key`
    /// lines of those the hook pushed, in Core's wait, before a dump and at a
    /// quit. The replay checks each key's decision against its `key` line.
    /// The hook's own thread holds a [`HookStamp`] and never this.
    Keys,
    /// What any other thread holds to post an item from outside: a launch's
    /// answer, an exit, a stop, a control request, speech's progress, a
    /// callback's event, a pipe's end; and, whichever thread posts it, a
    /// defect the log's callback tells, a lost thread, and a dropped open
    /// pipe. So does whatever posts to speech but Core's turns and
    /// the hook ([`Route::SpeechInbox`](super::route::Route::SpeechInbox)), and the settings'
    /// saver, whose line of what a file act came to no thread takes
    /// ([`Route::SaverDid`](super::route::Route::SaverDid)); and what no thread takes
    /// either, that Windows would not end a child and how many keys the hook could not
    /// record. It
    /// writes the item's `send` line. The replay takes them from
    /// the line, and a reader's from the replayed callback that made it.
    Inbox,
    /// The speech and audio threads': it writes what is told of speech and
    /// the device, which hands nothing on. The replay makes speech's own again, and reads no
    /// other.
    Speech,
    /// A thread's that writes its part, between two of its turns: it writes a
    /// `checkpoint`. The replay never writes one; it may start from one.
    Part,
    /// A thread's until its [`Turns`](super::Turns) are made, which takes
    /// it by value ([`LiveTurns::of_thread`](super::LiveTurns::of_thread)):
    /// it writes what the thread hands on before its first turn, which are
    /// Core's start values, written by the thread that starts Core, and its
    /// `Hooked`, a reader's root's start's effects, and a worker's word that
    /// it could not start. The replay makes a reader's start's effects as
    /// the live one does, and reads Core's from their lines.
    Start,
    /// What any thread holds to do what no replayed code does
    /// ([`OutsideCall`](super::OutsideCall)): it writes the `typed` and
    /// `returned` lines of each. The replay passes over them.
    Outside,
    /// The guardian's, which takes no input: it writes its `generation`,
    /// `guardian` and `exit` lines. No replay reads one as an input; the replay
    /// splits a recording by its Cores with them, and passes over the rest,
    /// which are for debugging.
    Guardian,
}

/// A kind any number of holders may share: all but the one a thread has
/// before its turns, [`Start`].
pub trait Shared: Carries {}
impl Shared for Pipe {}
impl Shared for Keys {}
impl Shared for Inbox {}
impl Shared for Speech {}
impl Shared for Part {}
impl Shared for Guardian {}
impl Shared for Outside {}

/// A kind that hands items to other threads, each in a `send` line.
pub trait Gives: Carries {}
impl Gives for Inbox {}
impl Gives for Start {}

/// The right to write the lines of the kind `K`, and no others, through the
/// recorder `R`. The lines whose content this crate does not name are
/// `verbatim-recording`'s to write, by its traits on it.
///
/// The type says what its holder may write, not who holds it: whoever is
/// given the recorder can make one, by naming its kind.
pub struct Carrier<K, R: 'static> {
    recorder: &'static R,
    kind: PhantomData<fn() -> K>,
}

impl<K, R> fmt::Debug for Carrier<K, R> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Carrier").finish_non_exhaustive()
    }
}

impl<K: Shared, R> Clone for Carrier<K, R> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K: Shared, R> Copy for Carrier<K, R> {}

impl<K: Carries, R> Carrier<K, R> {
    /// The kind `K`'s, writing through `recorder`.
    #[must_use]
    pub const fn of(recorder: &'static R) -> Self {
        Self {
            recorder,
            kind: PhantomData,
        }
    }

    /// The recorder it writes through, for this module's own: [`LiveTurns`](super::LiveTurns),
    /// which takes a carrier's place, and an [`OutsideCall`](super::OutsideCall).
    pub(super) const fn through(&self) -> &'static R {
        self.recorder
    }
}

/// A recorder whose own crate writes the lines this crate does not name.
pub trait Owned {
    /// What only the recorder's crate can make: its key to the recorder of a
    /// carrier, so that no holder of one reaches another kind's lines or the
    /// recorder's lock through it.
    type Own;
}

impl<K: Carries, R: Owned> Carrier<K, R> {
    /// The recorder it writes through, for the recorder's own crate.
    #[must_use]
    pub const fn recorder(&self, _: &R::Own) -> &'static R {
        self.recorder
    }
}

/// What the keyboard hook's thread holds: it stamps each of the hook's
/// posts with its key's number and place. It holds no recorder, so the hook
/// can neither write a line nor wait for the recorder's lock. The replay
/// reads a post from its `take`. Its posts need name no route: they write no
/// line, and their `take` names the hook by its stamp.
#[derive(Clone, Copy, Debug)]
pub struct HookStamp;

impl HookStamp {
    /// `item`, the hook's post number `place` of the key numbered `seq`,
    /// stamped by them, with no line written.
    #[must_use]
    pub const fn stamp<T>(self, seq: u64, place: u32, item: T) -> Stamped<T> {
        Stamped::new(Stamp::Key { seq, place }, item)
    }
}

/// What a thread writes by once its turns are over, made from its
/// [`LiveTurns`](super::LiveTurns) alone ([`LiveTurns::over`](super::LiveTurns::over)),
/// so that nothing is written by it inside a turn, and no input is opened
/// after it: Core's, at its exit, hands on its exit sound's words and takes
/// what its inbox still gives. The replay steps none of it.
pub struct AfterTurns {
    recorder: &'static dyn Writes,
}

impl fmt::Debug for AfterTurns {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("AfterTurns").finish_non_exhaustive()
    }
}

impl AfterTurns {
    /// What the calling thread writes by after its loop, which ended for
    /// `why`: its `over` line, written here, is the only way to one.
    pub(super) fn of(recorder: &'static dyn Writes, why: &Over) -> Self {
        recorder.over(why, Only(()));
        Self { recorder }
    }

    /// Takes `given`, writing its `take` line.
    pub fn take<T: Serialize>(&self, given: Stamped<T>) -> T {
        given.taken(self.recorder).0
    }
}

impl Hands for AfterTurns {
    fn send<T: HandOff>(&self, item: T) -> Stamped<T> {
        stamped(item, |route, content| {
            self.recorder.send(route, content, Only(()))
        })
    }
}

/// What hands items to other threads: a [`Turn`](super::Turn), an [`Inbox`],
/// a [`Start`], an [`AfterTurns`], or, for a replayed thread's start, its
/// [`ReplayedTurns`](super::ReplayedTurns).
pub trait Hands {
    /// `item`, to be given to another thread, stamped by the `send` line
    /// that this writes of it.
    fn send<T: HandOff>(&self, item: T) -> Stamped<T>;
}

/// What writes a reader's messages to Core: a [`Turn`](super::Turn), or,
/// before the first, a [`Start`] or a replayed thread's
/// [`ReplayedTurns`](super::ReplayedTurns).
pub trait Sends: Hands {
    /// Writes that the message at `at` is about to be written to its pipe.
    fn pipe_send(&self, at: PipePlace);

    /// Writes that the write of the message at `at` failed as it was made,
    /// with `error`.
    fn unwritten(&self, at: PipePlace, error: &io::Error);
}

impl<K: Gives, R: Writes> Hands for Carrier<K, R> {
    fn send<T: HandOff>(&self, item: T) -> Stamped<T> {
        stamped(item, |route, content| {
            self.recorder.send(route, content, Only(()))
        })
    }
}

impl<R: Writes> Sends for Carrier<Start, R> {
    fn pipe_send(&self, at: PipePlace) {
        self.recorder.pipe_send(at, Only(()));
    }

    fn unwritten(&self, at: PipePlace, error: &io::Error) {
        self.recorder.unwritten(at, error, Only(()));
    }
}

impl<R: Writes> Carrier<Pipe, R> {
    /// The message `item`, read at `at`, stamped by the `receive` line that
    /// this writes of it.
    pub fn receive<T: HandOff>(&self, at: PipePlace, item: T) -> Stamped<T> {
        stamped(item, |_, content| {
            self.recorder.receive(at, content, Only(()))
        })
    }
}
