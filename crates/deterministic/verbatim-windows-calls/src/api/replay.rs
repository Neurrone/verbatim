//! The replayed API: each call answered from the recording, or a miss.

use std::fmt::Debug;
use std::num::NonZeroU64;
use std::sync::Arc;

use serde::Deserialize;

use super::call::Call;
use super::shape::{Replays, ShapeIn};
use super::{Halt, Hands, Only, Refusal, Sends, Stamp, Stamped, Turns};
use super::{Misses, callback};
use crate::blob::Hash;
use crate::ids::PipePlace;
use crate::json::Json;
use crate::object::ObjectId;

/// Where a replayed call finds its recorded answer: the recording's lines
/// of the turn being replayed.
pub trait Source {
    /// The recorded answer to `call`, made now; none for a miss, which the
    /// source lists.
    fn answer(&mut self, call: &Call) -> Option<Json>;

    /// A recorded answer to `call` that its answer's type does not read: a
    /// miss, which the source lists.
    fn unparsed(&mut self, call: &Call, error: &serde_json::Error);

    /// The time a read of the clock now answers: the recording's `clock`
    /// line at this place; none for a miss, which the source lists.
    fn now(&mut self) -> Option<u64>;

    /// The time of the line that begins the turn being replayed; none for a
    /// miss, which the source lists.
    fn began(&mut self) -> Option<u64>;

    /// Whether the thread's own timer, set for `due`, is stepped now, at the
    /// recorded step of it, whose line holds the due it was: one that is
    /// another is listed, and stepped only if it had come.
    fn timer(&mut self, due: u64) -> bool;

    /// Whether the thread's own timer, set for `due`, is stepped before the
    /// input of the turn being replayed: where that turn holds its `due` line
    /// next, which it then uses. A due that is another, and one that had come
    /// with no line, are listed.
    fn due(&mut self, due: Option<u64>) -> bool;

    /// Keeps `sink`, the sink of the hook the recording names `hook`, so
    /// that the replay delivers the hook's recorded callbacks into it.
    fn hooked(&mut self, hook: ObjectId, sink: callback::WinEventSink);

    /// Keeps `sink`, the sink of the UI Automation handler the recording
    /// names `handler`, so that the replay delivers the handler's recorded
    /// invocations into it.
    fn handled(&mut self, handler: ObjectId, sink: callback::ReplayedSink);

    /// The id of the hook or handler that the call `asked` gives, made now,
    /// registers, as that call's recorded line holds it; none for a miss,
    /// which the source lists.
    fn registering(&mut self, asked: &callback::Asked) -> Option<ObjectId>;

    /// Holds `content`, the JSON text of a hand-off on `route` a replayed turn or callback
    /// makes now, or a thread before its first turn, against its recorded
    /// `send`, and gives that line's number; none for one the recording lacks,
    /// which the source lists.
    fn handed(&self, route: super::route::Route, content: &str) -> Option<NonZeroU64>;

    /// Whether the gate refuses now: true exactly where the turn holds a
    /// `refused` line before its next call, which it then uses.
    fn refused(&mut self) -> bool;

    /// Why the callback just entered dropped its event with nothing read, as
    /// its `refused` line says, which it then uses; none where it read.
    fn dropped(&mut self) -> Option<Refusal>;

    /// How a reader's write to Core made now, at the place `at` its shell
    /// counted, ended: the error of a write the recording holds failing as it
    /// was made, which its `unwritten` line after the write's `send` line
    /// names; none for one that was made. The source holds `at` against the
    /// recorded `send`'s place.
    fn unwritten(&mut self, at: std::num::NonZeroU32) -> Option<std::io::Error>;

    /// The bytes of the blob `hash`, which the answer to `call` names, from
    /// the recording's blob store; none for a miss, which the source lists.
    fn blob(&mut self, call: &Call, hash: Hash) -> Option<Arc<[u8]>>;
}

/// A recording that holds the answers a test gives it ([`Self::with`]), and
/// at first none: every other call a miss, the clock at 0, no write failed and
/// no refusal. It is also what a test of a miss's handling replays, since only a
/// replay makes a [`Missed`]. Behind the `test-support` feature, which only a
/// dev-dependency enables.
#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Debug, Default)]
pub struct GivenAnswers(Vec<(Call, Json)>);

#[cfg(any(test, feature = "test-support"))]
impl GivenAnswers {
    /// With `call` answered `answer`, in place of an answer given before.
    ///
    /// # Panics
    ///
    /// For an answer that is not written as JSON.
    #[must_use]
    #[expect(clippy::expect_used, reason = "a test's own answer fails its test")]
    pub fn with(mut self, call: Call, answer: &impl serde::Serialize) -> Self {
        self.0.retain(|(answered, _)| *answered != call);
        let answer = Json::of(answer).expect("an answer written as JSON");
        self.0.push((call, answer));
        self
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Source for GivenAnswers {
    fn answer(&mut self, call: &Call) -> Option<Json> {
        let answered = self.0.iter().find(|(answered, _)| answered == call);
        answered.map(|(_, answer)| answer.clone())
    }

    /// The test's own mistake, which fails it: as a miss it would pass a test
    /// of one.
    #[expect(clippy::panic, reason = "a test's own answer fails its test")]
    fn unparsed(&mut self, call: &Call, error: &serde_json::Error) {
        panic!("{call:?}'s given answer is not its type: {error}");
    }

    fn now(&mut self) -> Option<u64> {
        Some(0)
    }

    fn began(&mut self) -> Option<u64> {
        Some(0)
    }

    fn timer(&mut self, due: u64) -> bool {
        due == 0
    }

    fn due(&mut self, due: Option<u64>) -> bool {
        due == Some(0)
    }

    fn hooked(&mut self, _: ObjectId, _: callback::WinEventSink) {}

    fn handled(&mut self, _: ObjectId, _: callback::ReplayedSink) {}

    fn registering(&mut self, _: &callback::Asked) -> Option<ObjectId> {
        None
    }

    fn handed(&self, _: super::route::Route, _: &str) -> Option<NonZeroU64> {
        None
    }

    fn refused(&mut self) -> bool {
        false
    }

    fn dropped(&mut self) -> Option<Refusal> {
        None
    }

    fn unwritten(&mut self, _: std::num::NonZeroU32) -> Option<std::io::Error> {
        None
    }

    fn blob(&mut self, _: &Call, _: Hash) -> Option<Arc<[u8]>> {
        None
    }
}

/// An API answered from a recording.
#[derive(Debug)]
pub struct Replayed<S> {
    source: S,
}

impl<S> Replayed<S> {
    /// An API answered from `source`.
    #[must_use]
    pub const fn new(source: S) -> Self {
        Self { source }
    }

    /// Its source.
    #[must_use]
    pub const fn source(&self) -> &S {
        &self.source
    }

    /// Its source, to change.
    pub const fn source_mut(&mut self) -> &mut S {
        &mut self.source
    }
}

impl<S> Misses for Replayed<S> {
    type Miss = Missed;
}

/// A replayed call that the recording does not answer, which its source
/// lists, so that the replay fails. Its field is private, so only
/// [`Replayed`] makes one, and a live API's miss is
/// [`std::convert::Infallible`]: no live code holds one, and a variant that
/// holds one is never reached live. Code passes it on, by `?` or `From`,
/// into a miss variant of its own result that its caller handles, never a
/// default that looks valid. The type cannot stop a handler that takes
/// every error alike (`Err(_)`, `Missed { .. }`) from dropping one: the
/// scenario replay's source lists each miss as it is made, so the scenario
/// fails whatever its taker does.
///
/// The old acknowledgement that dropped it for a default does not compile, by
/// the workspace's denied warnings, since the name then binds a variable; nor
/// does the same by its type at its full path; and no code outside the replay
/// makes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Missed(());

impl From<std::convert::Infallible> for Missed {
    fn from(never: std::convert::Infallible) -> Self {
        match never {}
    }
}

/// A replayed thread's [`Turns`], over the recording's turn its scheduler
/// entered.
#[derive(Clone, Debug)]
pub struct ReplayedTurns<S>(pub S);

impl<S: Source> ReplayedTurns<S> {
    /// `item`, an input of the recording's, for the replay's scheduler to
    /// give a thread's loop: its line is the one the scheduler entered.
    #[must_use]
    pub const fn given<T>(&self, item: T) -> Stamped<T> {
        Stamped::new(Stamp::Off, item)
    }

    /// `item`, handed on, and held against its recorded `send`, by whose line
    /// it is stamped; [`Stamp::Off`] where the recording lacks one.
    fn hand<T: super::HandOff>(&self, item: T) -> Stamped<T> {
        // The live turn writes every item's line, so each one serializes.
        let content = serde_json::to_string(&item).unwrap_or_else(|_| "null".to_owned());
        let sent = self.0.handed(item.route(), &content);
        Stamped::new(sent.map_or(Stamp::Off, Stamp::Line), item)
    }
}

/// What a replayed thread hands on before its first turn, as the live one
/// does by its [`Start`](super::carrier::Start).
impl<S: Source> Hands for ReplayedTurns<S> {
    fn send<T: super::HandOff>(&self, item: T) -> Stamped<T> {
        self.hand(item)
    }
}

impl<S: Source> Sends for ReplayedTurns<S> {
    fn pipe_send(&self, _: PipePlace) {}

    fn unwritten(&self, _: PipePlace, _: &std::io::Error) {}
}

impl<S: Source> super::turn::sealed::Sealed for ReplayedTurns<S> {}

impl<S: Source> Turns for ReplayedTurns<S> {
    type Miss = Missed;

    fn take<T: serde::Serialize>(
        &mut self,
        given: Stamped<T>,
        _: Only,
    ) -> Result<(T, u64), Missed> {
        let began = self.0.began().ok_or(Missed(()))?;
        Ok((given.into_item(), began))
    }

    fn timer(&mut self, due: u64, _: Only) -> Result<Option<u64>, Missed> {
        let began = self.0.began().ok_or(Missed(()))?;
        Ok(self.0.timer(due).then_some(began))
    }

    fn due(&mut self, due: Option<u64>, _: u64, _: Only) -> Result<bool, Missed> {
        Ok(self.0.due(due))
    }

    fn halt(&mut self, _: Halt<'_>, _: Only) -> Result<(), Missed> {
        self.0.began().map(|_| ()).ok_or(Missed(()))
    }

    fn frame(&mut self, _: std::num::NonZeroU32, _: &[u8], _: Only) -> Result<u64, Missed> {
        self.0.began().ok_or(Missed(()))
    }

    fn failed(&mut self, _: &std::io::Error, _: Only) -> Result<(), Missed> {
        self.0.began().map(|_| ()).ok_or(Missed(()))
    }

    fn clock(&mut self, _: Only) -> Result<u64, Missed> {
        self.0.now().ok_or(Missed(()))
    }

    fn send<T: super::HandOff>(&self, item: T, _: Only) -> Stamped<T> {
        self.hand(item)
    }

    fn pipe_send(&self, _: PipePlace, _: Only) {}

    fn unwritten(&self, _: PipePlace, _: &std::io::Error, _: Only) {}
}

impl<S: Source> Replayed<S> {
    /// The recorded clock read made now.
    pub(super) fn clock(&mut self) -> Result<u64, Missed> {
        self.source.now().ok_or(Missed(()))
    }

    /// The answer to `call`, read as `T`.
    ///
    /// # Errors
    ///
    /// [`Missed`] when the source has no answer, or one `T` does not read.
    pub fn answer<T: for<'de> Deserialize<'de>>(&mut self, call: &Call) -> Result<T, Missed> {
        let answer = self.source.answer(call).ok_or(Missed(()))?;
        serde_json::from_str(answer.text()).map_err(|error| {
            self.source.unparsed(call, &error);
            Missed(())
        })
    }

    /// The id of what the call `asked` gives registers.
    pub(super) fn registering(&mut self, asked: &callback::Asked) -> Result<ObjectId, Missed> {
        self.source.registering(asked).ok_or(Missed(()))
    }

    /// The answer to `call`, read as its shape `T` and each blob in it
    /// given its bytes from the source's store.
    ///
    /// # Errors
    ///
    /// [`Missed`] as [`answer`](Self::answer) gives it, or when a blob the
    /// answer names is not in the store.
    pub fn answer_shaped<T: Replays<S>>(&mut self, call: &Call) -> Result<ShapeIn<T, Self>, Missed>
    where
        T::Line: for<'de> Deserialize<'de>,
    {
        let at: T::Line = self.answer(call)?;
        let source = &mut self.source;
        T::resolved(at, &mut |hash| source.blob(call, hash)).ok_or(Missed(()))
    }
}

#[cfg(test)]
mod tests {
    use verbatim_model::WindowHandle;

    use super::super::{WindowsApi, WindowsCall};
    use super::*;

    /// An answer that is not its call's type is the test's own mistake, which
    /// a test of a miss would pass by, were it a miss.
    #[test]
    #[should_panic(
        expected = "Windows(IsWindow { window: WindowHandle(32) })'s given answer is not its type"
    )]
    fn a_given_answer_of_another_type_fails_its_test() {
        let window = WindowHandle::of::<0x20>();
        let call = Call::Windows(WindowsCall::IsWindow { window });
        let mut api = Replayed::new(GivenAnswers::default().with(call, &"true"));
        let _ = api.is_window(&window);
    }
}
