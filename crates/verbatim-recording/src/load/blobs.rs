//! The blobs a log's lines name, and the first that is not good.

use std::collections::BTreeMap;
use std::num::NonZeroU64;
use std::sync::Arc;

use verbatim_windows_calls::api::Call;

use super::LoadError;
use super::check::unread_answer;
use crate::blob::Hash;
use crate::line::Kind;

/// A log's blobs as the check reads them: each named blob read from its
/// store once, by the loader's rule.
pub(super) struct Blobs<'a> {
    /// Where they are read.
    pub(super) store: &'a BTreeMap<Hash, Vec<u8>>,
    /// Those found good.
    pub(super) good: BTreeMap<Hash, Arc<[u8]>>,
}

/// The blobs a line of `kind` names: only `process` and `returned` lines
/// name any, a `returned` line's read as its call's answer type, which
/// `typed` holds by the call's number; a call lost in a gap names none.
///
/// # Errors
///
/// The call's number, and why its answer does not read as its type.
pub(super) fn named(
    kind: &Kind,
    typed: &BTreeMap<NonZeroU64, Call>,
) -> Result<Vec<Hash>, (NonZeroU64, serde_json::Error)> {
    match kind {
        Kind::Process(process) => Ok(process.start.blobs()),
        Kind::Returned(returned) => match typed.get(&returned.call) {
            Some(call) => call
                .answered_blobs(&returned.answer)
                .map_err(|error| (returned.call, error)),
            // A call lost in a gap: its answer's type is unknown, and
            // no replayed call is matched to it.
            None => Ok(Vec::new()),
        },
        Kind::Thread(_)
        | Kind::Call(_)
        | Kind::Answer(_)
        | Kind::Release(_)
        | Kind::Send(_)
        | Kind::Take(_)
        | Kind::Receive(_)
        | Kind::Clock(_)
        | Kind::Refused(_)
        | Kind::Unwritten(_)
        | Kind::Panic(_)
        | Kind::Gap(_)
        | Kind::Stopped(_)
        | Kind::Cut(_)
        | Kind::End(_)
        | Kind::Key(_)
        | Kind::Speech(_)
        | Kind::Device(_)
        | Kind::Pass(_)
        | Kind::Generation(_)
        | Kind::Guardian(_)
        | Kind::Exit(_)
        | Kind::Typed(_)
        | Kind::Copy(_)
        | Kind::Delivered(_)
        | Kind::Halt(_)
        | Kind::Due(_)
        | Kind::Ended(_)
        | Kind::Over(_)
        | Kind::Checkpoint(_) => Ok(Vec::new()),
    }
}

impl Blobs<'_> {
    /// The first blob `kind` names that is not good, reading
    /// each it names that was not read before; a `returned` line's are
    /// read as its call's answer type, which `typed` holds while the call
    /// awaits it.
    pub(super) fn first_bad(
        &mut self,
        kind: &Kind,
        typed: &BTreeMap<NonZeroU64, Call>,
        rule: &dyn Fn(String) -> LoadError,
    ) -> Result<Option<Hash>, LoadError> {
        let named = match named(kind, typed) {
            Ok(named) => named,
            Err((call, error)) => return Err(rule(unread_answer(call, &error))),
        };
        for hash in named {
            if self.good.contains_key(&hash) {
                continue;
            }
            match self.store.get(&hash) {
                Some(bytes) if crate::recorder::hash_of(bytes) == hash => {
                    self.good.insert(hash, Arc::from(bytes.as_slice()));
                }
                Some(_) | None => return Ok(Some(hash)),
            }
        }
        Ok(None)
    }
}
