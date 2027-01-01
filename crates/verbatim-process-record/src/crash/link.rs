//! The parent's side of a child's crash link: the section of its record, the
//! two events of the handshake and the handle to the parent the child waits
//! on, all unnamed and made anew for each child, so one left set by a dead
//! child cannot be read as the next one's.

use std::io;
use std::os::windows::io::OwnedHandle;
use std::time::Duration;

use verbatim_win32::inheriting::listed;
use verbatim_win32::process::own_to_wait_on;
use verbatim_win32::section::{Section, Typed};
use verbatim_win32::signal::Signal;

use super::record::{CrashPage, CrashRecord, UnwrittenRecord};
use super::snapshot::Snapshot;

/// The flag of a child's crash link.
pub const CRASH: &str = "--crash";

/// The parent's side of one child's crash link.
pub struct CrashLink {
    section: Section,
    page: Typed<CrashPage>,
    asked: Signal,
    taken: Signal,
    /// This process, which the child can only wait on.
    parent: OwnedHandle,
}

impl std::fmt::Debug for CrashLink {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("CrashLink").finish_non_exhaustive()
    }
}

/// What answering a crashed child came to, for its parent to log.
#[derive(Debug)]
#[must_use = "its parent logs it, and writes the snapshot"]
pub struct Answered {
    /// The crash record, or what the child wrote of one.
    pub record: Result<CrashRecord, UnwrittenRecord>,
    /// The snapshot, or its capture's error code.
    pub snapshot: Result<Snapshot, u32>,
}

impl CrashLink {
    /// A new link.
    ///
    /// # Errors
    ///
    /// The error of a section, a view, an event or a handle that cannot be
    /// made.
    pub fn new() -> io::Result<Self> {
        let section = Section::new(size_of::<CrashPage>())?;
        let page = Typed::map(&section)?;
        Ok(Self {
            section,
            page,
            asked: Signal::new()?,
            taken: Signal::new()?,
            parent: own_to_wait_on()?,
        })
    }

    /// Set by the child's crashing thread once its record is written.
    #[must_use]
    pub const fn asked(&self) -> &Signal {
        &self.asked
    }

    /// Answers the child once it has asked: reads its record, snapshots it by
    /// `capture`, gives both to `hand_on`, and only then tells it to end.
    /// Gives what `hand_on` gave, and whether the child was told: a failed
    /// set leaves it to its own bound.
    pub fn answer<T>(
        &self,
        capture: impl FnOnce() -> Result<Snapshot, u32>,
        hand_on: impl FnOnce(Answered) -> T,
    ) -> (T, io::Result<()>) {
        let record = self.page.read();
        let snapshot = capture();
        let handed = hand_on(Answered { record, snapshot });
        (handed, self.taken.set())
    }

    /// The page, which the child writes.
    pub(super) fn page(&self) -> &CrashPage {
        &self.page
    }

    /// The page, for a test that stands for the child.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn childs_page(&self) -> &CrashPage {
        &self.page
    }

    /// Waits at most `within` for the child to be answered, and says whether it
    /// was.
    ///
    /// # Errors
    ///
    /// The wait's error.
    pub fn answered_within(&self, within: Duration) -> io::Result<bool> {
        self.taken.wait(within)
    }

    /// The handles the child inherits, in the order [`Self::argument`] names
    /// them.
    #[must_use]
    pub const fn inherited(&self) -> [&OwnedHandle; 4] {
        [
            self.section.handle(),
            self.asked.handle(),
            self.taken.handle(),
            &self.parent,
        ]
    }

    /// The flag and its value on the child's line, which
    /// [`take`](super::take) reads.
    #[must_use]
    pub fn argument(&self) -> String {
        format!("{CRASH} {}", listed(&self.inherited()))
    }
}
