//! The crash record: its page in the crash link's section, which a crashing
//! process writes once and its parent reads once.

use std::num::NonZeroU64;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use verbatim_model::ThreadId;
use verbatim_win32::section::Shared;

/// The page's layout, written once, by the thread that claims it. Zeroed
/// memory, as a new section is, is a valid page: no crash.
#[derive(Debug)]
#[repr(C)]
pub(super) struct CrashPage {
    /// The thread that claimed the crash record.
    thread: AtomicU32,
    /// Why it crashed: [`CrashReason`]'s code.
    reason: AtomicU32,
    /// The address of the exception's `EXCEPTION_POINTERS` in the crashed
    /// process, or 0.
    pointers: AtomicU64,
}

// SAFETY: every field is an atomic; zeroed memory is no crash; its alignment
// is 8.
unsafe impl Shared for CrashPage {}

impl CrashPage {
    /// Writes the record of `thread`, whose set of `asked` comes after.
    pub(super) fn write(&self, thread: u32, reason: CrashReason) {
        self.thread.store(thread, Ordering::Release);
        self.reason.store(reason.code(), Ordering::Release);
        self.pointers.store(reason.pointers(), Ordering::Release);
    }

    /// The record, read once `asked` is set, whose set and wait order the
    /// child's write before this read.
    ///
    /// # Errors
    ///
    /// [`UnwrittenRecord`] for a record the child did not write whole.
    pub(super) fn read(&self) -> Result<CrashRecord, UnwrittenRecord> {
        CrashRecord::parse(
            self.thread.load(Ordering::Acquire),
            self.reason.load(Ordering::Acquire),
            self.pointers.load(Ordering::Acquire),
        )
    }
}

/// What the crash record holds, read once the child has asked, parsed
/// once here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CrashRecord {
    /// The thread that claimed it.
    pub thread: ThreadId,
    /// Why.
    pub reason: CrashReason,
}

/// A crash record the child did not write whole: no thread, a code no
/// [`CrashReason`] has, or a panic with exception pointers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnwrittenRecord {
    /// The thread id the page held.
    pub thread: u32,
    /// The reason's code.
    pub reason: u32,
    /// The pointers' address.
    pub pointers: u64,
}

/// Where a crashed process holds its exception, as a minidump names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExceptionAt {
    /// The thread it was raised on.
    pub thread: ThreadId,
    /// The address of its `EXCEPTION_POINTERS` in the process, which the
    /// process wrote and nothing has checked.
    pub pointers: NonZeroU64,
}

impl CrashRecord {
    /// The exception it names; none for a panic, or where the system passed
    /// no pointers.
    #[must_use]
    pub const fn exception(&self) -> Option<ExceptionAt> {
        match self.reason {
            CrashReason::Exception {
                pointers: Some(pointers),
            } => Some(ExceptionAt {
                thread: self.thread,
                pointers,
            }),
            CrashReason::Panicked | CrashReason::Exception { pointers: None } => None,
        }
    }

    /// The record the page's three words hold.
    ///
    /// # Errors
    ///
    /// [`UnwrittenRecord`] for words the child did not write whole.
    pub fn parse(thread: u32, reason: u32, pointers: u64) -> Result<Self, UnwrittenRecord> {
        let unwritten = UnwrittenRecord {
            thread,
            reason,
            pointers,
        };
        let reason = match (reason, NonZeroU64::new(pointers)) {
            (1, None) => CrashReason::Panicked,
            (2, pointers) => CrashReason::Exception { pointers },
            _ => return Err(unwritten),
        };
        let thread = ThreadId::new(thread).ok_or(unwritten)?;
        Ok(Self { thread, reason })
    }
}

/// Why a crash record was claimed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CrashReason {
    /// A panic on a thread of the child's.
    Panicked,
    /// A native exception reached the unhandled-exception filter.
    Exception {
        /// The address of its `EXCEPTION_POINTERS` in the child, `None` when the
        /// system passed none.
        pointers: Option<NonZeroU64>,
    },
}

impl CrashReason {
    /// The code written in the page.
    #[must_use]
    pub const fn code(self) -> u32 {
        match self {
            Self::Panicked => 1,
            Self::Exception { .. } => 2,
        }
    }

    /// The pointers' address written in the page, 0 for none.
    #[must_use]
    pub const fn pointers(self) -> u64 {
        match self {
            Self::Panicked | Self::Exception { pointers: None } => 0,
            Self::Exception {
                pointers: Some(pointers),
            } => pointers.get(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A record is parsed once: a page the child did not write whole is never
    /// read as a panic, and an exception keeps its pointers.
    #[test]
    fn a_crash_record_not_written_whole_is_unwritten() {
        let thread = ThreadId::new(7).unwrap();
        let pointers = NonZeroU64::new(0x1000);
        assert_eq!(
            CrashRecord::parse(7, 1, 0),
            Ok(CrashRecord {
                thread,
                reason: CrashReason::Panicked
            })
        );
        assert_eq!(
            CrashRecord::parse(7, 2, 0x1000),
            Ok(CrashRecord {
                thread,
                reason: CrashReason::Exception { pointers }
            })
        );
        let exception = |reason, pointers| {
            CrashRecord::parse(7, reason, pointers).map(|record| record.exception())
        };
        assert_eq!(
            exception(2, 0x1000),
            Ok(pointers.map(|pointers| ExceptionAt { thread, pointers }))
        );
        assert_eq!(exception(2, 0), Ok(None));
        assert_eq!(exception(1, 0), Ok(None));
        for (thread, reason, pointers) in [(0, 1, 0), (7, 0, 0), (7, 3, 0), (7, 1, 0x1000)] {
            assert_eq!(
                CrashRecord::parse(thread, reason, pointers),
                Err(UnwrittenRecord {
                    thread,
                    reason,
                    pointers
                })
            );
        }
        let written = CrashReason::Exception { pointers };
        assert_eq!((written.code(), written.pointers()), (2, 0x1000));
    }
}
