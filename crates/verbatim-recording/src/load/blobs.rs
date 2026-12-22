//! The blobs a log's lines name: where their bytes are read from, and the
//! first line whose blob's file is not good, where an unfinalized log is cut.

use std::collections::BTreeMap;
use std::fs;
use std::num::NonZeroU64;
use std::path::PathBuf;
use std::sync::Arc;

use verbatim_windows_calls::api::Call;

use super::check::unread_answer;
use super::{Cut, Ending, LoadError};
use crate::blob::Hash;
use crate::line::{Kind, Line, Origin};

/// The name of a recording's blob store, the folder beside its logs.
pub const BLOBS: &str = "blobs";

/// Where the loader reads a recording's blobs: its `blobs` folder, or a
/// test's map.
pub trait BlobSource {
    /// The bytes of the store file named `hash`; none when there is none.
    ///
    /// # Errors
    ///
    /// The file exists and cannot be read.
    fn bytes(&self, hash: Hash) -> Result<Option<Vec<u8>>, LoadError>;
}

/// A `blobs` folder.
impl BlobSource for PathBuf {
    fn bytes(&self, hash: Hash) -> Result<Option<Vec<u8>>, LoadError> {
        let path = self.join(hash.to_string());
        match fs::read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(LoadError::Io { path, error }),
        }
    }
}

/// A test's store.
impl BlobSource for BTreeMap<Hash, Vec<u8>> {
    fn bytes(&self, hash: Hash) -> Result<Option<Vec<u8>>, LoadError> {
        Ok(self.get(&hash).cloned())
    }
}

/// A log's blobs as the check reads them: each named blob read from its
/// store once, by the loader's rule.
pub(super) struct Blobs<'a> {
    /// Where they are read.
    pub(super) store: &'a dyn BlobSource,
    /// Those found good.
    pub(super) good: BTreeMap<Hash, Arc<[u8]>>,
}

/// Where a log whose line `n`, at `place`, names the blob `hash` that its
/// store does not hold whole ends: there, while it is unfinalized and
/// `rest`, its lines after it, holds no finalizing line; otherwise why it
/// is refused.
pub(super) fn cut_at(
    hash: Hash,
    cut: Cut,
    (n, place): (NonZeroU64, usize),
    rest: &mut impl Iterator<Item = (Line, usize)>,
) -> Result<Ending, String> {
    let finalized = match cut {
        Cut::Refused => true,
        Cut::Unfinalized => rest.any(|(later, _)| matches!(later.th, Origin::Finalizer)),
    };
    if finalized {
        Err(format!(
            "the line names the blob {hash}, which its store does not hold whole"
        ))
    } else {
        Ok(Ending::Unstored { n, place, hash })
    }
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
        | Kind::Synth(_)
        | Kind::Device(_)
        | Kind::Pass(_)
        | Kind::Generation(_)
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
    /// The first blob `kind` names whose store file is not good, reading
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
            match self.store.bytes(hash)? {
                Some(bytes) if crate::recorder::hash_of(&bytes) == hash => {
                    self.good.insert(hash, Arc::from(bytes));
                }
                Some(_) | None => return Ok(Some(hash)),
            }
        }
        Ok(None)
    }
}
