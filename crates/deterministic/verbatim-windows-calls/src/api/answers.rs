//! What a test's source answers a replay, behind the `test-support` feature,
//! which only a dev-dependency enables.

#![expect(
    clippy::panic,
    reason = "a call that a test did not script ends the test"
)]

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;

use super::replay::Source;
use super::{Call, Refusal, callback};
use crate::blob::Hash;
use crate::json::Json;
use crate::object::ObjectId;

/// A [`Source`] of a test's: what its type leaves out panics, or holds
/// nothing where every replay asks. A test writes the methods it answers, so
/// that a new one of `Source`'s edits this trait alone.
pub trait Answers {
    /// [`Source::answer`].
    fn answer(&mut self, call: &Call) -> Option<Json>;

    /// [`Source::now`].
    fn now(&mut self) -> Option<u64> {
        panic!("the test scripted no clock read");
    }

    /// [`Source::began`].
    fn began(&mut self) -> Option<u64> {
        panic!("the test scripted no turn");
    }

    /// [`Source::due`].
    fn due(&mut self, _: Option<u64>) -> bool {
        false
    }

    /// [`Source::hooked`].
    fn hooked(&mut self, hook: ObjectId, _: callback::WinEventSink) {
        panic!("the test scripted no hook, yet {hook} is set");
    }

    /// [`Source::handled`].
    fn handled(&mut self, handler: ObjectId, _: callback::ReplayedSink) {
        panic!("the test scripted no handler, yet {handler} is added");
    }

    /// [`Source::registering`].
    fn registering(&mut self, asked: &callback::Asked) -> Option<ObjectId> {
        panic!("the test scripted no registration: {asked:?}");
    }

    /// [`Source::refused`], which only a counted call asks.
    fn refused(&mut self) -> bool {
        panic!("the test scripted no counted call");
    }
}

impl<A: Answers> Source for A {
    fn answer(&mut self, call: &Call) -> Option<Json> {
        Answers::answer(self, call)
    }

    fn unparsed(&mut self, call: &Call, error: &serde_json::Error) {
        panic!("{call:?}'s scripted answer is not its type: {error}");
    }

    fn now(&mut self) -> Option<u64> {
        Answers::now(self)
    }

    fn began(&mut self) -> Option<u64> {
        Answers::began(self)
    }

    fn timer(&mut self, due: u64) -> bool {
        panic!("the test scripted no timer, due at {due}");
    }

    fn due(&mut self, due: Option<u64>) -> bool {
        Answers::due(self, due)
    }

    fn hooked(&mut self, hook: ObjectId, sink: callback::WinEventSink) {
        Answers::hooked(self, hook, sink);
    }

    fn handled(&mut self, handler: ObjectId, sink: callback::ReplayedSink) {
        Answers::handled(self, handler, sink);
    }

    fn registering(&mut self, asked: &callback::Asked) -> Option<ObjectId> {
        Answers::registering(self, asked)
    }

    fn handed(&self, _: super::route::Route, _: &str) -> Option<NonZeroU64> {
        None
    }

    fn refused(&mut self) -> bool {
        Answers::refused(self)
    }

    fn dropped(&mut self) -> Option<Refusal> {
        None
    }

    fn unwritten(&mut self, at: NonZeroU32) -> Option<std::io::Error> {
        panic!("the test scripted no write to Core, yet one is made at {at}");
    }

    fn blob(&mut self, call: &Call, hash: Hash) -> Option<Arc<[u8]>> {
        panic!("{call:?}: the test scripted no blob, yet {hash} is named");
    }
}
