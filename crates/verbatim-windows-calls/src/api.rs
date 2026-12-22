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
//! A method's arguments and answer are written as shapes ([`Shape`]): a
//! plain value [`P`], an object ([`El`], [`Rn`], [`Ob`] or [`Pr`]), or an
//! `Option`, `Vec`, `Result` or pair of shapes. A shape names one type for
//! each set of [`Objects`]: the live API's, [`Recorded`]'s, which pairs each
//! object with its recording id, and the recording's own, [`Ids`].
//!
//! The recorder that writes the lines is the recording crate's, behind
//! [`Writes`], so that this module, which the readers' deciding layer on a
//! reducer's path names, reaches no file, thread or clock. Each of its
//! methods takes an [`Only`], which only this module makes, so that only
//! [`Recorded`] and [`Held`] write an input line (the amendment, "How the
//! compiler enforces it").

mod call;
pub mod carrier;
mod ends;
mod gate;
mod replay;
pub mod route;
mod shape;
mod turn;
mod witnessed;

use std::fmt::{self, Debug};
use std::num::{NonZeroU32, NonZeroU64};

use serde::{Deserialize, Serialize};
use verbatim_model::{Pid, ThreadId, WindowHandle};

use crate::blob::{BlobRef, Hash, Kept};
use crate::ids::PipePlace;
use crate::json::Json;
use crate::object::{ObjectId, RefId};
use crate::utf16::Utf16;

pub use callback::{
    Asked, Callback, EventNumbers, Handled, HookScope, MsaaCallback, Registration, ReplayedSink,
    Route, RunBy, TreeScope, UiaCallback, UiaEventApi, UiaSink, WinEventApi, WinEventSink,
};
pub use msaa::{Ia2Api, MsaaApi, MsaaCall, MsaaKind};
pub use others::{
    ClockApi, EntryKind, FilesApi, FilesCall, FolderEntry, FolderRead, Injected, LinkApi, MenuApi,
    MenuAt, MenuCall, MenuEnded, MenuKind, MenuPosted, ProcessApi, ProcessCall, ShellApi,
    ShellCall, ShellKind, Signalled, TestFault,
};
pub use uia::{UiaApi, UiaCacheApi, UiaCacheCall, UiaCacheKind, UiaCall, UiaKind};

pub use call::Call;
pub use carrier::{Hands, Sends};
pub use ends::{Halt, Heard, Leaves, Over, Refusal, UntilDropped};
pub use gate::{Count, Counted, Gate, Gated, Unmade};
#[cfg(feature = "test-support")]
pub use replay::Unrecorded;
pub use replay::{Missed, Replayed, ReplayedTurns, Source};
pub use route::HandOff;
pub use shape::{Arg, Bl, Cd, El, En, I2, Lent, Named, Ob, P, Pr, Pt, Reach, Rn, Rq, Shape, Wk};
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

    /// Writes a reference's `release` line.
    fn release(&self, held: ObjectRef, only: Only);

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
    /// Writes its `ended` line where `on` says that no loop of Verbatim's runs
    /// it, unless it ran inside a call or is unwinding.
    fn left(&self, delivered: NonZeroU64, on: callback::RunBy, only: Only);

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

/// The kinds of object an API hands out, one type each.
pub trait Objects {
    /// A UI Automation element.
    type Element: Clone + Debug;
    /// A UI Automation text range.
    type Range: Clone + Debug;
    /// An MSAA object.
    type Object: Clone + Debug;
    /// An `IAccessible2` object, which only [`MsaaApi::ia2_of`] gives, so
    /// that no `IAccessible2` call can be made on a plain MSAA object.
    type Ia2: Clone + Debug;
    /// An open process.
    type Process: Debug;
    /// A UI Automation cache request.
    type Request: Clone + Debug;
    /// A UI Automation tree walker.
    type Walker: Clone + Debug;
    /// A UI Automation condition.
    type Condition: Clone + Debug;
    /// A UI Automation text pattern.
    type Pattern: Clone + Debug;
    /// The GUI's end, asked for and not yet waited for: what
    /// [`MenuApi::end`] answers and [`MenuApi::ended`] waits on, so that no
    /// wait can be written without its end.
    type Ending: Debug;
    /// A blob: a large value the recording keeps once, by its hash, in its
    /// blob store, such as a file's bytes.
    type Blob: Debug;
    /// What a call that cannot be answered gives: nothing a live call can
    /// ([`std::convert::Infallible`]), and the replay's [`Missed`].
    type Miss: Into<Missed> + Debug;
}

/// The recording's objects: each its recording id.
#[derive(Debug)]
pub enum Ids {}

impl Objects for Ids {
    type Element = ObjectId;
    type Range = ObjectId;
    type Object = ObjectId;
    type Ia2 = ObjectId;
    type Process = ObjectId;
    type Request = ObjectId;
    type Walker = ObjectId;
    type Condition = ObjectId;
    type Pattern = ObjectId;
    type Ending = ObjectId;
    type Blob = Hash;
    type Miss = Missed;
}

/// A live API's objects: its blobs are their bytes. Only a live API is
/// recorded, so only its blobs are stored.
pub trait Live: Objects<Blob = Vec<u8>> {}

impl<T: Objects<Blob = Vec<u8>>> Live for T {}

/// A live object with its recording id, which each clone keeps, and the
/// reference's own number, so that a clone's release is told from another
/// reference's. The number has no reader:
///
/// ```compile_fail,E0616
/// use verbatim_windows_calls::api::{Held, ObjectRef};
/// fn number(held: &Held<String>) -> ObjectRef {
///     held.named
/// }
/// ```
pub struct Held<T> {
    inner: T,
    named: ObjectRef,
    recorder: &'static dyn Writes,
}

impl<T> Held<T> {
    /// `inner`, just received, with a new id.
    fn minted(inner: T, recorder: &'static dyn Writes) -> Self {
        Self {
            inner,
            named: recorder.mint(Only(())),
            recorder,
        }
    }

    /// Its object's recording id; none once its thread's recording stopped, or in a
    /// process that does not record.
    #[must_use]
    pub const fn id(&self) -> Option<ObjectId> {
        match self.named {
            ObjectRef::Id { object, .. } => Some(object),
            ObjectRef::Off => None,
        }
    }
}

impl<T: Clone> Clone for Held<T> {
    /// A new reference to the same object, under the same id, its own
    /// number written as a `copy` line.
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            named: self.recorder.copy(self.named, Only(())),
            recorder: self.recorder,
        }
    }
}

impl<T> Drop for Held<T> {
    fn drop(&mut self) {
        self.recorder.release(self.named, Only(()));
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
            .field("named", &self.named)
            .field("recorder", self.recorder)
            .finish()
    }
}

/// An API whose calls are recorded: each call made through `api`, with its
/// `call` and `answer` lines written around it.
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

    /// Ends it, giving back the API it wrapped.
    pub fn into_api(self) -> A {
        self.api
    }
}

impl<A: Objects> Objects for Recorded<A> {
    type Element = Held<A::Element>;
    type Range = Held<A::Range>;
    type Object = Held<A::Object>;
    type Ia2 = Held<A::Ia2>;
    type Process = Held<A::Process>;
    type Request = Held<A::Request>;
    type Walker = Held<A::Walker>;
    type Condition = Held<A::Condition>;
    type Pattern = Held<A::Pattern>;
    type Ending = Held<A::Ending>;
    type Blob = Kept;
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
            $($arg: &<$arg_shape as $crate::api::Shape>::At<A>),*
        ) -> Result<<$answer as $crate::api::Shape>::At<A>, A::Miss> {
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
            $($arg: &<$arg_shape as $crate::api::Shape>::At<A>),*
        ) -> Result<<$answer as $crate::api::Shape>::At<A>, $crate::api::Unmade<A::Miss>> {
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
                    $($arg: &<$arg_shape as $crate::api::Shape>::At<Self>),*
                ) -> Result<<$answer as $crate::api::Shape>::At<Self>, Self::Miss> {
                    self.api.$method($($arg),*)
                }
            )*
        }
    };
}

/// Whether a call acts, by the word its method declares: every method of
/// [`api`] has one, and no other word is one.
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
macro_rules! api {
    (
        $(#[$meta:meta])*
        pub trait $api:ident, calls $calls:ident, kinds $kinds:ident, in $wrap:ident, $gate:tt {
            $(
                $(#[$method_meta:meta])*
                $variant:ident => fn $method:ident($($arg:ident: $arg_shape:ty),* $(,)?) -> $answer:ty, $act:ident $(if $on:ident.$when:ident)? $(, counts $counted:ident)?;
            )*
        }
    ) => {
        $(#[$meta])*
        pub trait $api: $crate::api::Objects + Sized {
            $(
                $(#[$method_meta])*
                ///
                /// # Errors
                ///
                /// Only a replayed call, when the recording does not answer it.
                fn $method(
                    &mut self,
                    $($arg: &<$arg_shape as $crate::api::Shape>::At<Self>),*
                ) -> Result<<$answer as $crate::api::Shape>::At<Self>, Self::Miss>;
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
                        $arg: <$arg_shape as $crate::api::Shape>::At<$crate::api::Ids>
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
                            $(<$arg_shape as $crate::api::Shape>::ids($arg, into);)*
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
                            $(<$arg_shape as $crate::api::Shape>::ids_mut($arg, change);)*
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
                            let answer: <$answer as $crate::api::Shape>::At<$crate::api::Ids> =
                                serde_json::from_str(answer.text())?;
                            <$answer as $crate::api::Shape>::ids(&answer, &mut out);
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
                            let answer: <$answer as $crate::api::Shape>::At<$crate::api::Ids> =
                                serde_json::from_str(answer.text())?;
                            <$answer as $crate::api::Shape>::blobs(&answer, &mut out);
                        }
                    )*
                }
                Ok(out)
            }
        }

        impl<A: $api + $crate::api::Live> $api for $crate::api::Recorded<A> {
            $(
                fn $method(
                    &mut self,
                    $($arg: &<$arg_shape as $crate::api::Shape>::At<Self>),*
                ) -> Result<<$answer as $crate::api::Shape>::At<Self>, Self::Miss> {
                    let (api, recorder) = self.parts();
                    let typed = recorder.typed(
                        &mut || {
                            Some($crate::api::Call::$wrap($calls::$variant {
                                $($arg: <$arg_shape as $crate::api::Shape>::wire::<A>($arg)?),*
                            }))
                        },
                        $crate::api::Only(()),
                    );
                    let result = api
                        .$method($(&*<$arg_shape as $crate::api::Arg>::inner::<A>($arg)),*)
                        .map(|answer| <$answer as $crate::api::Shape>::held::<A>(answer, recorder));
                    // A miss, which only a replayed API gives, has no answer
                    // to write.
                    if let (Some(call), Ok(answer)) = (typed, &result) {
                        if let Some(answer) = <$answer as $crate::api::Shape>::wire::<A>(answer) {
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
                    $($arg: &<$arg_shape as $crate::api::Shape>::At<Self>),*
                ) -> Result<<$answer as $crate::api::Shape>::At<Self>, Self::Miss> {
                    let call = $crate::api::Call::$wrap($calls::$variant {
                        $($arg: <$arg_shape as $crate::api::Arg>::replayed::<S>($arg)),*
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

/// A thread's active and focus windows, each none when it has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadWindows {
    /// The active window.
    pub active: Option<WindowHandle>,
    /// The window with the keyboard focus.
    pub focus: Option<WindowHandle>,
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
    pub trait WindowsApi, calls WindowsCall, kinds WindowsKind, in Windows, open {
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
        /// `InternalGetWindowText`'s text; an empty text is its failure
        /// only when the last error it leaves is set.
        Text => fn text(window: P<WindowHandle>) -> P<Result<Utf16, i32>>, reads;
        /// `GetAncestor`, none for none.
        Ancestor => fn ancestor(window: P<WindowHandle>, which: P<Ancestor>) -> P<Option<WindowHandle>>, reads;
        /// `GetWindow(GW_HWNDPREV)`: the window before it among its
        /// siblings, none for none or for no window.
        PreviousWindow => fn previous_window(window: P<WindowHandle>) -> P<Option<WindowHandle>>, reads;
        /// `GetDesktopWindow`, none for none.
        Desktop => fn desktop() -> P<Option<WindowHandle>>, reads;
        /// `GetForegroundWindow`, none for none.
        Foreground => fn foreground() -> P<Option<WindowHandle>>, reads;
        /// `GetGUIThreadInfo` of a thread: its active and focus windows, or
        /// none when the call failed.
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
pub mod program;
pub mod uia;

#[cfg(test)]
pub(crate) mod tests;
