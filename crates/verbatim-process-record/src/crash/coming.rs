//! A child's snapshot on its way from whoever answers the child to the dump
//! thread. Dropping what is [`Coming`] on any thread waits for no capture and
//! frees no snapshot, by its type: a snapshot on its way is not freed by its
//! drop.

use std::io;
use std::mem::ManuallyDrop;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SendError, Sender, channel};

use verbatim_protocol::peer::end::SNAPSHOT_LIMIT;

use super::link::{Answered, CrashLink};
use super::record::{CrashRecord, UnwrittenRecord};
use super::snapshot::Snapshot;

/// The way of `link`'s child's one answer to the dump thread: the end that hands
/// it on, and what is coming of it.
#[must_use]
pub fn handing_on(link: Arc<CrashLink>) -> (HandOn, Coming) {
    let (answer, answers) = channel();
    (HandOn(answer), Coming { answers, link })
}

/// The end a child's one answer is handed on by, which its drop without one
/// tells the dump thread.
#[derive(Debug)]
pub struct HandOn(Sender<OnItsWay>);

impl HandOn {
    /// Hands on `answered`.
    pub fn send(self, answered: Answered) {
        if let Err(SendError(unwanted)) = self.0.send(OnItsWay::of(answered)) {
            // With no one to write it, it is freed here.
            drop(unwanted.taken());
        }
    }
}

/// What a child's callback answered, on its way to the dump thread. Its drop
/// frees no snapshot, since it may be any thread's: one that is never taken is
/// left, with its clone of the child's memory, until this process ends.
struct OnItsWay {
    record: Result<CrashRecord, UnwrittenRecord>,
    snapshot: Result<ManuallyDrop<Snapshot>, u32>,
}

impl OnItsWay {
    fn of(Answered { record, snapshot }: Answered) -> Self {
        Self {
            record,
            snapshot: snapshot.map(ManuallyDrop::new),
        }
    }

    /// The answer, taken: its drop frees the snapshot.
    fn taken(self) -> Answered {
        Answered {
            record: self.record,
            snapshot: self.snapshot.map(ManuallyDrop::into_inner),
        }
    }
}

/// The snapshot of a child that was asked for, taken or still being taken,
/// for the dump thread, which alone waits for it and frees it.
#[derive(Debug)]
pub struct Coming {
    answers: Receiver<OnItsWay>,
    link: Arc<CrashLink>,
}

/// Who asked for a child's snapshot, by its record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// The child did, and its record is whole.
    Crashed,
    /// Core did, for a hung child, or a child that wrote no whole record.
    Unrecorded,
}

impl Coming {
    /// Who asked for it, as the child's page says now.
    #[must_use]
    pub fn asked(&self) -> Asked {
        if self.link.page().read().is_ok() {
            Asked::Crashed
        } else {
            Asked::Unrecorded
        }
    }

    /// [`Self::resolve`], for a test that stands for the dump thread.
    ///
    /// # Errors
    ///
    /// As [`Self::resolve`].
    #[cfg(any(test, feature = "test-support"))]
    pub fn resolved(self) -> io::Result<(Snapshot, Option<CrashRecord>)> {
        self.resolve()
    }

    /// The snapshot and the record, waited for at most [`SNAPSHOT_LIMIT`].
    /// Called on the dump thread.
    ///
    /// # Errors
    ///
    /// The capture failed, or did not end in time: its callback then frees the
    /// snapshot itself if it still comes.
    pub(super) fn resolve(self) -> io::Result<(Snapshot, Option<CrashRecord>)> {
        let answered = self.answers.recv_timeout(SNAPSHOT_LIMIT);
        // One sent as the wait ended is taken, since the receiver's drop
        // would not free it.
        let answered = answered.or_else(|missed| self.answers.try_recv().or(Err(missed)));
        match answered {
            Ok(answered) => {
                let Answered { record, snapshot } = answered.taken();
                snapshot
                    .map(|snapshot| (snapshot, record.ok()))
                    .map_err(|code| {
                        io::Error::other(format!("the snapshot failed with error {code}"))
                    })
            }
            Err(RecvTimeoutError::Timeout) => Err(io::Error::other(format!(
                "the snapshot did not come within {SNAPSHOT_LIMIT:?}"
            ))),
            Err(RecvTimeoutError::Disconnected) => {
                Err(io::Error::other("the snapshot's callback ended"))
            }
        }
    }
}

/// What is coming of a child whose capture does not return until the other end
/// is dropped.
#[cfg(test)]
pub(super) fn stuck() -> (Coming, HandOn) {
    let (never, coming) = handing_on(Arc::new(CrashLink::new().expect("a link")));
    (coming, never)
}
