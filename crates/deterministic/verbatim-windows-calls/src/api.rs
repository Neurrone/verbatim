//! The API traits at Verbatim's boundary with Windows and applications,
//! each declared once, so that every call is recorded and replayed by
//! construction.
//!
//! `api!`, this module's own macro, declares an API from one list of its
//! methods. From
//! that list it writes:
//!
//! - the trait, each method exactly one call, deciding nothing;
//! - the API's call enum, one variant per method with its arguments, objects
//!   given as their recording ids;
//! - [`Recorded`]'s implementation, which makes the call through the API it
//!   wraps and has its [`Writes`] write the `typed` and `returned` lines;
//! - [`Replayed`]'s implementation, which answers the call from a
//!   recording's lines.
//!
//! A list marked `passed`, of calls that no replayed code makes, gets the trait and
//! [`Recorded`]'s implementation alone ([`passed`]).
//!
//! A method's arguments and answer are written as shapes ([`Shape`]): a
//! plain value [`P`], an object, such as [`El`], or an `Option`, `Vec`,
//! `Result` or pair of shapes. A shape names one type in each API: the live
//! one's, [`Recorded`]'s, which pairs each object with its recording id, and
//! [`Replayed`]'s; and one in a line ([`Wire`]), its objects as their ids.
//!
//! `objects!` declares the kinds of object one API hands out, as a trait of
//! handle types that the API's trait extends, such as [`UiaObjects`], so
//! that a new kind touches its own API's implementations alone.
//!
//! The recorder that writes the lines is the recording crate's, behind
//! [`Writes`], so that this module, which the readers' deciding layer on a
//! reducer's path names, reaches no file, thread or clock. Each of its
//! methods takes an [`Only`], which only this module makes, so that no code
//! outside it writes an input line.

#[cfg(feature = "test-support")]
mod answers;
mod call;
pub mod carrier;
#[cfg(feature = "test-support")]
pub mod desk;
mod ends;
mod gate;
mod replay;
pub mod route;
#[macro_use]
mod shape;
mod turn;
mod witnessed;

use std::fmt::{self, Debug};
use std::num::{NonZeroU32, NonZeroU64};

use serde::{Deserialize, Serialize};
use verbatim_model::{Pid, ThreadId, WindowHandle};

use crate::blob::BlobRef;
use crate::ids::PipePlace;
use crate::json::Json;
use crate::object::{ObjectId, RefId};
use crate::utf16::Utf16;

pub use callback::{
    Asked, Callback, EventNumbers, Handled, HookScope, MsaaCallback, Registration, ReplayedSink,
    Route, TreeScope, UiaCallback, UiaEventApi, UiaSink, WinEventApi, WinEventSink,
};
pub use msaa::{I2, Ia2Api, Ia2Call, Ia2Kind, MsaaApi, MsaaCall, MsaaKind, MsaaObjects, Ob, Reach};
pub use others::{
    Bl, ClipboardApi, ClipboardCall, ClipboardRead, ClockApi, En, EntryKind, FilesApi, FilesCall,
    FilesObjects, FolderEntry, FolderRead, Injected, LinkApi, MenuApi, MenuCall, MenuKind,
    MenuObjects, Pr, ProcessApi, ProcessCall, ProcessObjects, ProgramApi, ProgramCall, ShellApi,
    ShellCall, ShellKind, Signalled, TestFault,
};
pub use uia::{
    Cd, El, Named, Pt, Rn, Rq, UiaApi, UiaCacheApi, UiaCacheCall, UiaCacheKind, UiaCall, UiaKind,
    UiaObjects, Wk,
};

#[cfg(feature = "test-support")]
pub use answers::Answers;
pub use call::Call;
pub use carrier::{Hands, Sends};
pub use ends::{CoreStop, Halt, Over, Refusal, UntilDropped};
pub use gate::{Count, Counted, Gate, Gated, Unmade};
pub use passed::{Passed, Told};
#[cfg(any(test, feature = "test-support"))]
pub use replay::GivenAnswers;
pub use replay::{Missed, Replayed, ReplayedTurns, Source};
pub use route::HandOff;
pub use shape::{Arg, Lent, P, Records, Replays, Shape, ShapeIn, Wire};
#[cfg(feature = "test-support")]
pub use turn::At;
pub use turn::{
    FailedWrite, Frames, LiveTurns, Message, Opened, Stamp, Stamped, Turn, Turns, Untaken,
};
pub use witnessed::Witnessed;

/// What writes a recorded API's input lines: the recording crate's
/// recorder, or nothing for a process that does not record.
pub trait Writes: Debug + Sync {
    /// Writes a `typed` line with the call `call` gives, and gives its line
    /// number. Gives none, with `call` not asked, when nothing is recorded;
    /// none too for a call `call` cannot name, an object in it having no
    /// id.
    fn typed(&self, call: &mut dyn FnMut() -> Option<Call>, only: Only) -> Option<NonZeroU64>;

    /// Writes the `returned` line of the call whose `typed` line is `call`;
    /// an answer that could not be written ends the recording, failed.
    fn returned(&self, call: NonZeroU64, answer: Result<Json, serde_json::Error>, only: Only);

    /// A new id for an object just received.
    fn mint(&self, only: Only) -> ObjectRef;

    /// A new reference to the object `of` names, its own number written as
    /// a `copy` line.
    fn copy(&self, of: ObjectRef, only: Only) -> ObjectRef;

    /// Writes a reference's `release` line as its release begins, and gives
    /// its line number: none when nothing was written.
    fn release(&self, held: ObjectRef, only: Only) -> Option<NonZeroU64>;

    /// Writes the `released` line of the release whose `release` line is
    /// `release`, once Windows has returned from it.
    fn released(&self, release: NonZeroU64, only: Only);

    /// Writes the `send` line of a hand-off on `route` whose item `item`
    /// writes, and gives its stamp: [`Stamp::Off`] when nothing was written.
    fn send(
        &self,
        route: route::Route,
        item: &mut dyn FnMut() -> Result<Json, serde_json::Error>,
        only: Only,
    ) -> Stamp;

    /// Writes the `send` line of the message at `at`, about to be written
    /// to its pipe.
    fn pipe_send(&self, at: PipePlace, only: Only);

    /// Writes the `unwritten` line of the write of the message at `at`,
    /// which failed as it was made, with `error`.
    fn unwritten(&self, at: PipePlace, error: &std::io::Error, only: Only);

    /// Writes the `receive` line of the message read at `at`, whose content
    /// `item` writes, and gives its stamp, as [`Writes::send`] does.
    fn receive(
        &self,
        at: PipePlace,
        item: &mut dyn FnMut() -> Result<Json, serde_json::Error>,
        only: Only,
    ) -> Stamp;

    /// Writes the `take` line of a hand-off of `stamp`, whose item `item`
    /// writes where no line holds it, and gives the line's time; none when
    /// nothing was written.
    fn take(
        &self,
        stamp: Stamp,
        item: &mut dyn FnMut() -> Result<Json, serde_json::Error>,
        only: Only,
    ) -> Option<u64>;

    /// Writes the `take` line of a thread's own timer, whose due, `due`, has
    /// come, and gives its time, as [`Writes::take`] does.
    fn timer(&self, due: u64, only: Only) -> Option<u64>;

    /// Writes the `due` line of a thread's own timer, whose due, `due`, had
    /// come as an input was opened and is stepped before it.
    fn due(&self, due: u64, only: Only);

    /// Writes the `halt` line of what ends a root with no input.
    fn halt(&self, halt: Halt<'_>, only: Only);

    /// Writes the `over` line of the calling thread's loop, but where the
    /// thread is unwinding.
    fn over(&self, why: &Over, only: Only);

    /// Writes the `receive` line of the message `body`, the `place`th a
    /// reader read from Core's pipe, and gives its time, as
    /// [`Writes::take`] does. A body that is not JSON, which no root takes,
    /// is kept as its bytes, in a `halt` line.
    fn frame(&self, place: NonZeroU32, body: &[u8], only: Only) -> Option<u64>;

    /// Writes the `unwritten` line of a reader's write to Core that failed
    /// as it completed, with `error`.
    fn failed(&self, error: &std::io::Error, only: Only);

    /// Writes a read of the clock, `us`, as a `clock` line.
    fn clock(&self, us: u64, only: Only);

    /// Writes a `delivered` line: the callback `callback` gives, delivered
    /// to the registration `to`, its event numbered `number`; the line names
    /// the thread's call that the callback runs inside, if it runs in one.
    /// Gives the line's number. Writes nothing, with `callback` not asked, when
    /// nothing is recorded or the registration has no id.
    fn delivered(
        &self,
        to: ObjectRef,
        callback: &mut dyn FnMut() -> Callback,
        number: std::num::NonZeroU64,
        only: Only,
    ) -> Option<NonZeroU64>;

    /// The callback whose `delivered` line is `delivered` returned, or
    /// unwound: what its thread was in before it is what it is in again.
    /// Writes its `ended` line where only that closes it, unless it is
    /// unwinding.
    fn left(&self, delivered: NonZeroU64, only: Only);

    /// Writes a `refused` line, with why: the gate refused a counted call, or
    /// an event was dropped with nothing read.
    fn refused(&self, why: Refusal, only: Only);

    /// Stores `bytes` once in the recording's blob store, on the calling
    /// thread, and gives what it made of them: [`BlobRef::Off`] when
    /// nothing is recorded or the store failed, which stops recording, so
    /// that no line names a blob not stored.
    fn store(&self, bytes: &[u8], only: Only) -> BlobRef;
}

/// The proof that a [`Writes`] method is called from this module: its field
/// is private, so no other crate makes one.
#[derive(Debug)]
pub struct Only(());

/// A reference to an object as the recording names it, or none when its
/// process does not record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectRef {
    /// Its process does not record, its recording stopped, or the calling
    /// thread has no number for it.
    Off,
    /// The object it holds, and which of the object's references it is.
    Id {
        /// The object's id, which every line names it by.
        object: ObjectId,
        /// Its own number, which only its `copy` and `release` lines hold.
        reference: RefId,
    },
}

impl ObjectRef {
    /// The first reference to `object`, just received.
    #[must_use]
    pub const fn first(object: ObjectId) -> Self {
        Self::Id {
            object,
            reference: RefId::first(object),
        }
    }
}

/// What a call that cannot be answered gives, one for every API a type
/// implements, so that a caller of several names one miss.
pub trait Misses {
    /// Nothing a live call can ([`std::convert::Infallible`]), and the
    /// replay's [`Missed`].
    type Miss: Into<Missed> + Debug;
}

/// An API whose calls Windows answers, so that none misses. Only such an
/// API is recorded: a replay is not recorded again, and neither is a
/// recorded API, whose lines would nest, so each live type says that it is
/// one.
///
/// A second `Recorded` around a recorded one is what is refused, where one is
/// accepted:
///
/// ```
/// use verbatim_windows_calls::api::{Live, Recorded, WindowsApi};
/// fn reads(_: &mut impl WindowsApi) {}
/// fn recorded_once<A: WindowsApi + Live>(mut api: Recorded<A>) {
///     reads(&mut api);
/// }
/// ```
///
/// [`LinkApi`], whose recording is written by hand, asks for it too:
///
/// ```
/// use verbatim_windows_calls::api::{LinkApi, Live, Recorded};
/// fn reads(_: &mut impl LinkApi) {}
/// fn recorded_once<A: LinkApi + Live>(mut api: Recorded<A>) {
///     reads(&mut api);
/// }
/// ```
pub trait Live: Misses<Miss = std::convert::Infallible> {}

/// A live object with its recording id, which each clone keeps, and the
/// reference's own number, so that a clone's release is told from another
/// reference's. The number has no reader.
///
/// Its release can cross into the program that serves the object and wait there,
/// so it has two lines as a call has: `release` as the drop begins, and
/// `released` once `inner` is dropped.
pub struct Held<T> {
    inner: T,
    /// Dropped after `inner`, since fields are dropped in the order they are
    /// declared in, so that its own drop finds the object released.
    reference: Reference,
}

/// The recording's side of a [`Held`]: which reference it is, and the end of its
/// release.
struct Reference {
    named: ObjectRef,
    recorder: &'static dyn Writes,
    /// Its `release` line, once its release has begun and was written.
    release: Option<NonZeroU64>,
}

impl Drop for Reference {
    fn drop(&mut self) {
        if let Some(release) = self.release {
            self.recorder.released(release, Only(()));
        }
    }
}

impl<T> Held<T> {
    /// `inner`, just received, with a new id.
    fn minted(inner: T, recorder: &'static dyn Writes) -> Self {
        Self::named(inner, recorder.mint(Only(())), recorder)
    }

    /// `inner`, the reference `named`.
    const fn named(inner: T, named: ObjectRef, recorder: &'static dyn Writes) -> Self {
        Self {
            inner,
            reference: Reference {
                named,
                recorder,
                release: None,
            },
        }
    }

    /// Its object's recording id; none once its thread's recording stopped, or in a
    /// process that does not record.
    #[must_use]
    pub const fn id(&self) -> Option<ObjectId> {
        match self.reference.named {
            ObjectRef::Id { object, .. } => Some(object),
            ObjectRef::Off => None,
        }
    }
}

impl<T: WaitedOn> Held<T> {
    /// Lets go of the process, giving back a handle of its own to wait for its exit
    /// on, which no recorded call is made with.
    pub fn exiting(self) -> T::Exiting {
        self.inner.exiting()
    }
}

/// A process, whose exit is waited for once nothing more is asked of it. No other
/// object is one, since what is taken out of its [`Held`] is copied with no line.
pub trait WaitedOn {
    /// A handle of its own to wait on, or why there is none.
    type Exiting;

    /// The handle.
    fn exiting(&self) -> Self::Exiting;
}

impl<T: Clone> Clone for Held<T> {
    /// A new reference to the same object, under the same id, its own
    /// number written as a `copy` line.
    fn clone(&self) -> Self {
        let Reference {
            named, recorder, ..
        } = self.reference;
        let inner = self.inner.clone();
        Self::named(inner, recorder.copy(named, Only(())), recorder)
    }
}

impl<T> Drop for Held<T> {
    fn drop(&mut self) {
        let reference = &mut self.reference;
        reference.release = reference.recorder.release(reference.named, Only(()));
    }
}

/// A held object is written in a hand-off's or a saved part's content as
/// its object's recording id, whichever clone it is.
impl<T> Serialize for Held<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.id().serialize(serializer)
    }
}

impl<T: Debug> Debug for Held<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Held")
            .field("inner", &self.inner)
            .field("named", &self.reference.named)
            .field("recorder", self.reference.recorder)
            .finish()
    }
}

/// An API whose calls are recorded: each call made through `api`, with its
/// `typed` and `returned` lines written around it.
#[derive(Debug)]
pub struct Recorded<A> {
    api: A,
    recorder: &'static dyn Writes,
}

impl<A> Recorded<A> {
    /// `api`, recording into `recorder`.
    #[must_use]
    pub const fn new(api: A, recorder: &'static dyn Writes) -> Self {
        Self { api, recorder }
    }

    /// Ends it, giving back the API it wrapped, for a test's look at its stand-in:
    /// a live one, taken out, would make calls with no line.
    #[cfg(any(test, feature = "test-support"))]
    pub fn into_api(self) -> A {
        self.api
    }
}

impl<A: Ends> Recorded<A> {
    /// Ends it, giving back what its API was made of.
    pub fn end(self) -> A::Rest {
        self.api.end()
    }
}

/// An API that its thread ends, whose [`Recorded`] gives back what it was made of
/// and never the API itself.
pub trait Ends {
    /// What it was made of, such as the proof of its thread's apartment.
    type Rest;

    /// Ends it.
    fn end(self) -> Self::Rest;
}

impl<A: Misses> Misses for Recorded<A> {
    type Miss = A::Miss;
}

/// Gives [`Gated`] an API's methods. A `gated` API's are inherent methods,
/// so that none of its calls is made around the gate: one counted as a
/// kind of [`Counted`] asks the gate first and answers [`Unmade`]; one
/// declared `counts nothing`, made in this process, is made straight
/// through. Its kinds' `counted` is the one exhaustive match of what each
/// call counts as, written from the same declarations. An `open` API's
/// calls are never counted: [`Gated`] implements the API itself, straight
/// through.
macro_rules! gate {
    (
        gated, $api:ident, $kinds:ident,
        $( $variant:ident => fn $method:ident($($arg:ident: $arg_shape:ty),*) -> $answer:ty, counts $counted:ident; )*
    ) => {
        impl $kinds {
            /// What a call of this kind counts as, none for one made in
            /// this process. One call counts once, however
            /// many round trips it makes inside it.
            #[must_use]
            pub const fn counted(self) -> Option<$crate::api::Counted> {
                match self {
                    $( Self::$variant => gate!(@counted $counted), )*
                }
            }
        }

        impl<A: $api + $crate::api::LinkApi, C: $crate::api::Count> $crate::api::Gated<A, C> {
            $( gate!(@method $api, $kinds, $variant, $method, ($($arg: $arg_shape),*), $answer, $counted); )*
        }
    };
    (@counted nothing) => { None };
    (@counted $counted:ident) => { Some($crate::api::Counted::$counted) };
    (@method $api:ident, $kinds:ident, $variant:ident, $method:ident, ($($arg:ident: $arg_shape:ty),*), $answer:ty, nothing) => {
        #[doc = concat!(
            "[`", stringify!($api), "::", stringify!($method),
            "`], made in this process, so straight through the gate."
        )]
        ///
        /// # Errors
        ///
        /// Only a replayed call, when the recording does not answer it.
        pub fn $method(
            &mut self,
            $($arg: &$crate::api::ShapeIn<$arg_shape, A>),*
        ) -> Result<$crate::api::ShapeIn<$answer, A>, A::Miss> {
            self.api.$method($($arg),*)
        }
    };
    (@method $api:ident, $kinds:ident, $variant:ident, $method:ident, ($($arg:ident: $arg_shape:ty),*), $answer:ty, $counted:ident) => {
        #[doc = concat!(
            "[`", stringify!($api), "::", stringify!($method),
            "`], made only if the gate lets it through, and counted as `",
            stringify!($counted), "`."
        )]
        ///
        /// # Errors
        ///
        /// [`Unmade::Refused`](crate::api::Unmade::Refused) when the gate
        /// refused it, and [`Unmade::Missed`](crate::api::Unmade::Missed)
        /// for a replayed call the recording does not answer.
        pub fn $method(
            &mut self,
            $($arg: &$crate::api::ShapeIn<$arg_shape, A>),*
        ) -> Result<$crate::api::ShapeIn<$answer, A>, $crate::api::Unmade<A::Miss>> {
            self.admit($crate::api::Counted::$counted)?;
            self.api.$method($($arg),*).map_err($crate::api::Unmade::Missed)
        }
    };
    (
        open, $api:ident, $kinds:ident,
        $( $variant:ident => fn $method:ident($($arg:ident: $arg_shape:ty),*) -> $answer:ty; )*
    ) => {
        impl<A: $api, C> $api for $crate::api::Gated<A, C> {
            $(
                fn $method(
                    &mut self,
                    $($arg: &$crate::api::ShapeIn<$arg_shape, Self>),*
                ) -> Result<$crate::api::ShapeIn<$answer, Self>, Self::Miss> {
                    self.api.$method($($arg),*)
                }
            )*
        }
    };
}

/// Whether a call acts, by the word its method declares: every method of
/// `api!` has one, and no other word is one.
macro_rules! acts {
    (reads) => {
        false
    };
    (acts) => {
        true
    };
    (acts $on:ident.$when:ident) => {
        $on.$when()
    };
}

/// Declares an API: its trait, its call enum, and the [`Recorded`] and
/// [`Replayed`] implementations, from one list of its methods. It is this
/// module's own, since [`Recorded`]'s implementation makes an [`Only`].
///
/// Each method is written as its call enum's variant, then its signature
/// with a shape for each argument and for its answer (see `WindowsApi`'s
/// declaration below): an argument is a plain value or one object, and the
/// answer any shape. After the answer it says `reads`, or `acts` for an act on
/// an application, on the input or on the harness, which what the recording
/// holds after it reacted to, so that a replay must make it where the run made
/// it; `acts if` names an argument and its method that says so. The macro has
/// no form without one, so a method that leaves it out does not compile.
///
/// `over` names the trait of the handle types its shapes name, which the API
/// extends: [`Misses`] when they name none. `recorded over` bounds further
/// the API that is recorded.
///
/// A list that says `passed`, and its name in a line, is one whose calls no replayed
/// code makes ([`passed`]): it has no call enum and no [`Replayed`] implementation. Its
/// methods are written with the types themselves, each [`Told`], and `live` names those
/// that each implementation gives a type of its own.
macro_rules! api {
    (
        $(#[$meta:meta])*
        pub trait $api:ident, passed $list:ident $(, live { $( $(#[$live_meta:meta])* $live:ident ),+ $(,)? })? {
            $(
                $(#[$method_meta:meta])*
                fn $method:ident($($arg:ident: $arg_type:ty),* $(,)?) -> $answer:ty;
            )*
        }
    ) => {
        $(#[$meta])*
        pub trait $api: Sized {
            $($(
                $(#[$live_meta])*
                type $live: $crate::api::Told;
            )+)?
            $(
                $(#[$method_meta])*
                fn $method(&mut self, $($arg: $arg_type),*) -> $answer;
            )*
        }

        impl<A: $api + $crate::api::Live> $api for $crate::api::Recorded<A> {
            $($( type $live = A::$live; )+)?
            $(
                fn $method(&mut self, $($arg: $arg_type),*) -> $answer {
                    let (api, recorder) = self.parts();
                    let typed = recorder.typed(
                        &mut || {
                            $crate::api::Passed::of(
                                concat!(stringify!($list), " ", stringify!($method)),
                                &[$($crate::api::Told::told(&$arg)),*],
                            )
                            .map($crate::api::Call::Outside)
                        },
                        $crate::api::Only(()),
                    );
                    let answer = api.$method($($arg),*);
                    if let Some(call) = typed {
                        recorder.returned(
                            call,
                            $crate::json::Json::of(&$crate::api::Told::told(&answer)),
                            $crate::api::Only(()),
                        );
                    }
                    answer
                }
            )*
        }
    };
    (
        $(#[$meta:meta])*
        pub trait $api:ident, calls $calls:ident, kinds $kinds:ident, in $wrap:ident, $gate:tt, over $over:path $(, recorded over $recorded:path)? {
            $(
                $(#[$method_meta:meta])*
                $variant:ident => fn $method:ident($($arg:ident: $arg_shape:ty),* $(,)?) -> $answer:ty, $act:ident $(if $on:ident.$when:ident)? $(, counts $counted:ident)?;
            )*
        }
    ) => {
        $(#[$meta])*
        pub trait $api: $over + Sized {
            $(
                $(#[$method_meta])*
                ///
                /// # Errors
                ///
                /// Only a replayed call, when the recording does not answer it.
                fn $method(
                    &mut self,
                    $($arg: &$crate::api::ShapeIn<$arg_shape, Self>),*
                ) -> Result<$crate::api::ShapeIn<$answer, Self>, Self::Miss>;
            )*
        }

        #[doc = concat!("Which method of [`", stringify!($api), "`] a call is, with no arguments.")]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $kinds {
            $(
                #[doc = concat!("[`", stringify!($api), "::", stringify!($method), "`].")]
                $variant
            ),*
        }

        gate! {
            $gate, $api, $kinds,
            $( $variant => fn $method($($arg: $arg_shape),*) -> $answer $(, counts $counted)?; )*
        }

        #[doc = concat!("A call of [`", stringify!($api), "`], with its arguments.")]
        #[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
        #[serde(rename_all = "snake_case", deny_unknown_fields)]
        pub enum $calls {
            $(
                #[doc = concat!("[`", stringify!($api), "::", stringify!($method), "`].")]
                $variant {
                    $(
                        #[doc = concat!("`", stringify!($arg), "`.")]
                        $arg: <$arg_shape as $crate::api::Wire>::Line
                    ),*
                }
            ),*
        }

        impl $calls {
            /// The method's name, which a line's call writes after its
            /// API's.
            #[must_use]
            pub fn method(&self) -> &'static str {
                match self {
                    $( Self::$variant { .. } => stringify!($method), )*
                }
            }

            /// Whether it acts, as its method declares.
            #[must_use]
            pub fn acts(&self) -> bool {
                match self {
                    $(
                        #[allow(unused_variables, reason = "a condition reads one argument")]
                        Self::$variant { $($arg),* } => acts!($act $($on.$when)?),
                    )*
                }
            }

            /// Writes its arguments into `seq`, in the method's order.
            ///
            /// # Errors
            ///
            /// An argument cannot be written.
            pub(crate) fn write_args<Q: serde::ser::SerializeSeq>(
                &self,
                seq: &mut Q,
            ) -> Result<(), Q::Error> {
                // An API whose calls take no argument leaves `seq` unwritten.
                let _ = &seq;
                match self {
                    $(
                        Self::$variant { $($arg),* } => {
                            $( seq.serialize_element($arg)?; )*
                        }
                    )*
                }
                Ok(())
            }

            /// The call of `method` whose arguments are `seq`'s next
            /// elements; none when the API has no such method.
            ///
            /// # Errors
            ///
            /// An argument is missing or not of its type.
            pub(crate) fn read_args<'de, Q: serde::de::SeqAccess<'de>>(
                method: &str,
                seq: &mut Q,
            ) -> Result<Option<Self>, Q::Error> {
                let _ = &seq;
                $(
                    if method == stringify!($method) {
                        return Ok(Some(Self::$variant {
                            $(
                                $arg: seq.next_element()?.ok_or_else(|| {
                                    <Q::Error as serde::de::Error>::custom(concat!(
                                        "a call of ", stringify!($method), " lacks its argument ",
                                        stringify!($arg)
                                    ))
                                })?,
                            )*
                        }));
                    }
                )*
                Ok(None)
            }

            /// The objects its arguments name.
            #[must_use]
            pub fn objects(&self) -> Vec<$crate::object::ObjectId> {
                let mut out = Vec::new();
                // An API whose calls take no object leaves `out` untouched.
                let into = &mut out;
                match self {
                    $(
                        Self::$variant { $($arg),* } => {
                            $(<$arg_shape as $crate::api::Wire>::ids($arg, into);)*
                        }
                    )*
                }
                let _ = into;
                out
            }

            /// Changes each object its arguments name by `change`.
            pub fn objects_mut(&mut self, change: &mut dyn FnMut(&mut $crate::object::ObjectId)) {
                // An API whose calls take no object leaves `change` uncalled.
                let _ = &change;
                match self {
                    $(
                        Self::$variant { $($arg),* } => {
                            $(<$arg_shape as $crate::api::Wire>::ids_mut($arg, change);)*
                        }
                    )*
                }
            }

            /// The objects `answer`, its recorded answer, gives.
            ///
            /// # Errors
            ///
            /// The answer is not of the call's answer type.
            pub fn answered(
                &self,
                answer: &$crate::json::Json,
            ) -> Result<Vec<$crate::object::ObjectId>, serde_json::Error> {
                let mut out = Vec::new();
                match self {
                    $(
                        Self::$variant { .. } => {
                            let answer: <$answer as $crate::api::Wire>::Line =
                                serde_json::from_str(answer.text())?;
                            <$answer as $crate::api::Wire>::ids(&answer, &mut out);
                        }
                    )*
                }
                Ok(out)
            }

            /// The blobs `answer`, its recorded answer, names.
            ///
            /// # Errors
            ///
            /// The answer is not of the call's answer type.
            pub fn answered_blobs(
                &self,
                answer: &$crate::json::Json,
            ) -> Result<Vec<$crate::blob::Hash>, serde_json::Error> {
                let mut out = Vec::new();
                match self {
                    $(
                        Self::$variant { .. } => {
                            let answer: <$answer as $crate::api::Wire>::Line =
                                serde_json::from_str(answer.text())?;
                            <$answer as $crate::api::Wire>::blobs(&answer, &mut out);
                        }
                    )*
                }
                Ok(out)
            }
        }

        impl<A: $api + $crate::api::Live $(+ $recorded)?> $api for $crate::api::Recorded<A> {
            $(
                fn $method(
                    &mut self,
                    $($arg: &$crate::api::ShapeIn<$arg_shape, Self>),*
                ) -> Result<$crate::api::ShapeIn<$answer, Self>, Self::Miss> {
                    let (api, recorder) = self.parts();
                    let typed = recorder.typed(
                        &mut || {
                            Some($crate::api::Call::$wrap($calls::$variant {
                                $($arg: <$arg_shape as $crate::api::Records<A>>::wire($arg)?),*
                            }))
                        },
                        $crate::api::Only(()),
                    );
                    let result = api
                        .$method($(&*<$arg_shape as $crate::api::Arg<A>>::inner($arg)),*)
                        .map(|answer| <$answer as $crate::api::Records<A>>::held(answer, recorder));
                    if let (Some(call), Ok(answer)) = (typed, &result) {
                        if let Some(answer) = <$answer as $crate::api::Records<A>>::wire(answer) {
                            recorder.returned(
                                call,
                                $crate::json::Json::of(&answer),
                                $crate::api::Only(()),
                            );
                        }
                    }
                    result
                }
            )*
        }

        impl<S: $crate::api::Source> $api for $crate::api::Replayed<S> {
            $(
                fn $method(
                    &mut self,
                    $($arg: &$crate::api::ShapeIn<$arg_shape, Self>),*
                ) -> Result<$crate::api::ShapeIn<$answer, Self>, Self::Miss> {
                    let call = $crate::api::Call::$wrap($calls::$variant {
                        $($arg: Clone::clone($arg)),*
                    });
                    self.answer_shaped::<$answer>(&call)
                }
            )*
        }
    };
}

impl<A> Recorded<A> {
    /// The API and the recorder, borrowed apart.
    fn parts(&mut self) -> (&mut A, &'static dyn Writes) {
        (&mut self.api, self.recorder)
    }
}

/// Which ancestor of a window `GetAncestor` reads, written in a line by
/// name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ancestor {
    /// Its parent (`GA_PARENT`).
    Parent,
    /// Its top-level window (`GA_ROOT`).
    Root,
    /// The top of its owner chain (`GA_ROOTOWNER`).
    RootOwner,
}

/// Whose GUI thread `GetGUIThreadInfo` reads: Windows takes thread 0 for
/// the foreground's, so no thread id stands for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuiThreadOf {
    /// The foreground thread.
    Foreground,
    /// This thread.
    Of(ThreadId),
}

/// A thread's active and focus windows and the window its caret is in, each none
/// when it has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadWindows {
    /// The active window.
    pub active: Option<WindowHandle>,
    /// The window with the keyboard focus.
    pub focus: Option<WindowHandle>,
    /// The window the caret is in while it blinks (`hwndCaret`, with
    /// `GUI_CARETBLINKING`): none for a caret that is hidden.
    pub blinking_caret: Option<WindowHandle>,
}

/// The thread and process that own a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowOwner {
    /// The owning thread.
    pub thread: ThreadId,
    /// The owning process.
    pub process: Pid,
}

api! {
    /// Windows' reads of windows, each one call that sends no application
    /// a message: a window taken as its handle, and answered as none where
    /// Windows answers 0 for none. A read that can fail answers its
    /// failure as `GetLastError`'s code as an `HRESULT`, 0 when the call
    /// failed and set none.
    pub trait WindowsApi, calls WindowsCall, kinds WindowsKind, in Windows, open, over Misses {
        /// `IsWindow`.
        IsWindow => fn is_window(window: P<WindowHandle>) -> P<bool>, reads;
        /// `GetClassNameW`'s text; every class has a name, so an empty
        /// answer is its failure.
        ClassName => fn class_name(window: P<WindowHandle>) -> P<Result<Utf16, i32>>, reads;
        /// `GetWindowThreadProcessId`: the owning thread and process, none
        /// for no window (Windows' zeros).
        Owner => fn owner(window: P<WindowHandle>) -> P<Option<WindowOwner>>, reads;
        /// The console host serving console client `client`, none when it
        /// cannot be read.
        ConsoleHost => fn console_host(client: P<Pid>) -> P<Option<Pid>>, reads;
        /// `IsWindowVisible`.
        Visible => fn visible(window: P<WindowHandle>) -> P<bool>, reads;
        /// `GetWindowLongW(GWL_EXSTYLE)`; a 0 is its failure only when the
        /// last error it leaves is set.
        ExStyle => fn ex_style(window: P<WindowHandle>) -> P<Result<u32, i32>>, reads;
        /// `GetWindowLongPtrW(GWL_STYLE)`; a 0 is its failure only when the
        /// last error it leaves is set.
        Style => fn style(window: P<WindowHandle>) -> P<Result<isize, i32>>, reads;
        /// `GetDlgCtrlID`: 0 for a window with none, and for no window.
        ControlId => fn control_id(window: P<WindowHandle>) -> P<i32>, reads;
        /// `InternalGetWindowText`'s text; an empty text is its failure
        /// only when the last error it leaves is set.
        Text => fn text(window: P<WindowHandle>) -> P<Result<Utf16, i32>>, reads;
        /// `GetAncestor`, none for none.
        Ancestor => fn ancestor(window: P<WindowHandle>, which: P<Ancestor>) -> P<Option<WindowHandle>>, reads;
        /// `GetWindow(GW_HWNDPREV)`: the window before it among its
        /// siblings, none for none or for no window.
        PreviousWindow => fn previous_window(window: P<WindowHandle>) -> P<Option<WindowHandle>>, reads;
        /// `GetWindow(GW_HWNDNEXT)`: the window after it among its siblings,
        /// none for none or for no window.
        NextWindow => fn next_window(window: P<WindowHandle>) -> P<Option<WindowHandle>>, reads;
        /// `GetWindow(GW_CHILD)`: the first of its child windows, none for none or
        /// for no window.
        TopChild => fn top_child(window: P<WindowHandle>) -> P<Option<WindowHandle>>, reads;
        /// `GetDesktopWindow`, none for none.
        Desktop => fn desktop() -> P<Option<WindowHandle>>, reads;
        /// `GetForegroundWindow`, none for none.
        Foreground => fn foreground() -> P<Option<WindowHandle>>, reads;
        /// `GetGUIThreadInfo` of a thread: its windows, or none when the call
        /// failed.
        GuiThread => fn gui_thread(thread: P<GuiThreadOf>) -> P<Option<ThreadWindows>>, reads;
        /// `GhostWindowFromHungWindow`, none for none.
        GhostOf => fn ghost_of(window: P<WindowHandle>) -> P<Option<WindowHandle>>, reads;
        /// `HungWindowFromGhostWindow`, none for none.
        HungOfGhost => fn hung_of_ghost(window: P<WindowHandle>) -> P<Option<WindowHandle>>, reads;
        /// `IsHungAppWindow`.
        HungApp => fn hung_app(window: P<WindowHandle>) -> P<bool>, reads;
        /// Whether `OpenInputDesktop` opens the input desktop now, its
        /// handle closed at once.
        InputDesktopOpens => fn input_desktop_opens() -> P<bool>, reads;
    }
}

pub mod callback;
pub mod msaa;
pub mod others;
pub mod passed;
pub mod program;
pub mod uia;

#[cfg(test)]
pub(crate) mod tests;
