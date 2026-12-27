//! The link between the guardian and one Core (ADR 0010, "The guardian"): the Core page, one small unnamed section the
//! guardian creates for each Core and Core inherits, holding Core's busy
//! stamp; the events of each Core's run; and the `--guardian` argument that
//! hands them to Core. Core's crash link ([`crate::crash`]) is made with it
//! and handed over by its own argument, as every child's is.
//!
//! The guardian's side is [`CoreLink`], made anew for each Core, so a set
//! left by a dead Core cannot be read as the next one's. Core's side is
//! [`GuardianLink`], taken once from its command line, whose parts each have
//! one owner: the one [`StampWriter`], moved to Core's thread; [`Started`],
//! consumed by its one set; the exiting event; the two stop events,
//! waited on by the pool; and Core's end of its requests' pipe
//! ([`super::requests`]).

use std::io;
use std::os::windows::io::OwnedHandle;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::System::Threading::SetEvent;

use super::raw;
use super::requests::{CoreEnd, CoreRequests};
use crate::crash::CrashLink;
pub use crate::inherited::LinkMiss;
use crate::inherited::{listed, take_listed};
use crate::overlapped::win32_error;
use crate::signal::Signal;
use verbatim_model::CoreThread;
use verbatim_win32::section::{Section, Shared, Typed};

/// The flag of Core's link.
const GUARDIAN: &str = "--guardian";

/// The Core page's layout (ADR 0010, "The guardian"). Zeroed memory, as a
/// new section is, is a valid page: an idle stamp.
#[repr(C)]
struct Page {
    /// Core's busy stamp: the performance counter as Core's thread's wait
    /// returned, 0 while it waits. Written only by Core's thread; read as a
    /// [`CoreThread`], which the guardian and the keyboard hook judge by the
    /// one Core activity limit ([`verbatim_model::CORE_ACTIVITY_LIMIT`]).
    reducer_busy: AtomicU64,
}

// SAFETY: its one field is an atomic; zeroed memory is an idle stamp; its
// alignment is 8.
unsafe impl Shared for Page {}

/// The guardian's side of one Core's link: the Core page, the section of
/// Core's trace when it is traced, and the events of its run, all made
/// anew for each Core (ADR 0010, "The guardian").
pub struct CoreLink {
    section: Section,
    page: Typed<Page>,
    /// The section Core's trace is in
    /// (`books/dev/src/explanation/design/dumps.md`), which Core inherits; none
    /// in a recorded run, or when it could not be made.
    ring: Option<Section>,
    /// Set by Core's thread just before its first turn.
    pub started: Signal,
    /// Set by the thread of Core's that begins its exit.
    pub exiting: Signal,
    /// Core's crash link.
    pub crash: CrashLink,
    /// Set by the guardian to make Core quit.
    pub stop_quit: Signal,
    /// Set by the guardian to make Core stop for a replacement.
    pub stop_replaced: Signal,
    /// What Core asks for.
    pub requests: CoreRequests,
}

impl std::fmt::Debug for CoreLink {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("CoreLink").finish_non_exhaustive()
    }
}

impl CoreLink {
    /// A new link: the page's section, mapped, `ring`, the section of
    /// Core's trace, the events, the requests' pipe and the crash link; and
    /// Core's end of that pipe, which is dropped once Core has inherited it, so
    /// that the pipe ends where Core closes it.
    ///
    /// # Errors
    ///
    /// The error of a section, a view or an event that cannot be made.
    pub fn new(ring: Option<Section>) -> io::Result<(Self, CoreEnd)> {
        let (requests, core_end) = CoreRequests::new()?;
        let section = Section::new(size_of::<Page>())?;
        let page = Typed::map(&section)?;
        let link = Self {
            section,
            page,
            ring,
            started: Signal::new()?,
            exiting: Signal::new()?,
            crash: CrashLink::new()?,
            stop_quit: Signal::new()?,
            stop_replaced: Signal::new()?,
            requests,
        };
        Ok((link, core_end))
    }

    /// Core's thread as its busy stamp shows it now.
    #[must_use]
    pub fn stamp(&self) -> CoreThread {
        // Relaxed: the guardian acts on the value alone
        // (ADR 0010, "The guardian").
        CoreThread::of_stamp(self.page.reducer_busy.load(Ordering::Relaxed))
    }

    /// Gives up the section of Core's trace, before the link's drop at
    /// Core's end, for the guardian's dump of it; none when Core was not
    /// traced, or it was given up already.
    pub fn take_ring(&mut self) -> Option<Section> {
        self.ring.take()
    }

    /// The handles Core inherits: the link's, `end`'s among them, its crash
    /// link's, then its trace's section.
    #[must_use]
    pub fn inherited<'a>(&'a self, end: &'a CoreEnd) -> Vec<&'a OwnedHandle> {
        let mut inherited = self.linked(end).to_vec();
        inherited.extend(self.crash.inherited());
        inherited.extend(self.ring.as_ref().map(Section::handle));
        inherited
    }

    /// The link's handles, in the order [`Self::argument`] names them.
    const fn linked<'a>(&'a self, end: &'a CoreEnd) -> [&'a OwnedHandle; 7] {
        [
            self.section.handle(),
            self.started.handle(),
            self.exiting.handle(),
            self.stop_quit.handle(),
            self.stop_replaced.handle(),
            &end.requests,
            &end.answers,
        ]
    }

    /// Core's `--guardian` argument and its crash link's, each a flag and its
    /// value.
    #[must_use]
    pub fn argument(&self, end: &CoreEnd) -> String {
        format!(
            "{GUARDIAN} {} {}",
            listed(&self.linked(end)),
            self.crash.argument()
        )
    }
}

/// Core's one writer of its busy stamp (ADR 0010, "The guardian"): neither `Clone` nor `Copy`, moved to Core's thread.
#[derive(Debug)]
pub struct StampWriter(&'static AtomicU64);

impl StampWriter {
    /// A stamp no other process reads, and a reader of it, for a shell
    /// that runs with no guardian, as in its tests.
    #[must_use]
    pub fn private() -> (Self, StampReader) {
        let stamp: &'static AtomicU64 = Box::leak(Box::new(AtomicU64::new(0)));
        (Self(stamp), StampReader(stamp))
    }

    /// Marks Core's thread busy from now: the performance counter, never 0.
    pub fn busy(&self) {
        let now = u64::try_from(crate::clock::counter()).unwrap_or(1).max(1);
        // Relaxed: no other data is published through it.
        self.0.store(now, Ordering::Relaxed);
    }

    /// Marks Core's thread idle, just before it waits, giving the turn
    /// it ends as the stamp held it.
    #[must_use = "the turn it ends is Core's overrun report's"]
    pub fn idle(&self) -> CoreThread {
        // Relaxed, as the store; this thread is the stamp's one writer.
        CoreThread::of_stamp(self.0.swap(0, Ordering::Relaxed))
    }

    /// A reader of this stamp, for the keyboard hook's thread.
    #[must_use]
    pub const fn reader(&self) -> StampReader {
        StampReader(self.0)
    }
}

/// A reader of a busy stamp, which can only load it.
#[derive(Clone, Copy, Debug)]
pub struct StampReader(&'static AtomicU64);

impl StampReader {
    /// Core's thread as the stamp shows it now: one relaxed load.
    #[must_use]
    pub fn read(&self) -> CoreThread {
        CoreThread::of_stamp(self.0.load(Ordering::Relaxed))
    }
}

/// Core's `started` event, consumed by its one set.
#[derive(Debug)]
pub struct Started(OwnedHandle);

impl Started {
    /// Marks Core's thread busy for its first turn, then sets `started`.
    ///
    /// # Errors
    ///
    /// The error of a set that failed, which ends Core as a failed wait
    /// does.
    pub fn set(self, stamp: &StampWriter) -> io::Result<()> {
        stamp.busy();
        // SAFETY: the event this value owns.
        unsafe { SetEvent(raw(&self.0)) }.map_err(win32_error)
    }
}

/// Core's `exiting` event.
#[derive(Debug)]
pub struct ExitingSignal(OwnedHandle);

impl ExitingSignal {
    /// Sets it, as Core begins its exit.
    ///
    /// # Errors
    ///
    /// The error of a set that failed.
    pub fn set(&self) -> io::Result<()> {
        // SAFETY: the event this value owns.
        unsafe { SetEvent(raw(&self.0)) }.map_err(win32_error)
    }
}

/// The guardian's two stop events, which Core waits on through the pool.
#[derive(Debug)]
pub struct Stops {
    /// Set for a quit.
    pub quit: OwnedHandle,
    /// Set for a replacement.
    pub replaced: OwnedHandle,
}

/// Core's side of its link, taken once from its command line.
#[derive(Debug)]
pub struct GuardianLink {
    stamp: StampWriter,
    started: Started,
    exiting: ExitingSignal,
    stops: Stops,
    requests: CoreEnd,
}

impl GuardianLink {
    /// Takes the link `argument`, the value of Core's `--guardian`, and maps
    /// the page for the process's life. Each handle is made non-inheritable, so no process Core
    /// creates holds one.
    ///
    /// # Errors
    ///
    /// Why the argument could not be taken.
    ///
    /// # Safety
    ///
    /// Each value must be a handle this process inherited for the link and
    /// that nothing else owns; each is owned by exactly one part. Called at
    /// most once.
    pub unsafe fn take(argument: Option<&str>) -> Result<Self, LinkMiss> {
        // SAFETY: the caller's promise.
        let [section, started, exiting, quit, replaced, requests, answers] =
            unsafe { take_listed(GUARDIAN, argument) }?;
        let page = Typed::<Page>::map(&Section::of(section)).map_err(LinkMiss::Unmapped)?;
        // Core's page lives as long as Core's process.
        let page: &'static Page = Box::leak(Box::new(page));
        Ok(Self {
            stamp: StampWriter(&page.reducer_busy),
            started: Started(started),
            exiting: ExitingSignal(exiting),
            stops: Stops { quit, replaced },
            requests: CoreEnd { requests, answers },
        })
    }

    /// Its parts, each to its one owner.
    #[must_use]
    pub fn into_parts(self) -> (StampWriter, Started, ExitingSignal, Stops, CoreEnd) {
        (
            self.stamp,
            self.started,
            self.exiting,
            self.stops,
            self.requests,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::os::windows::io::FromRawHandle;

    use windows::Win32::Foundation::HANDLE;

    use super::*;

    /// The guardian's link hands Core a page whose stamp Core writes and
    /// the guardian reads, through two mappings of one section.
    #[test]
    fn a_stamp_core_writes_is_the_one_the_guardian_reads() {
        let (link, _end) = CoreLink::new(None).expect("a link");
        let section = {
            let mut copy = HANDLE::default();
            // SAFETY: this process's pseudo-handle; no precondition.
            let own = unsafe { windows::Win32::System::Threading::GetCurrentProcess() };
            // SAFETY: duplicates the section for this process, as Core's
            // inherited copy would be.
            unsafe {
                windows::Win32::Foundation::DuplicateHandle(
                    own,
                    raw(link.section.handle()),
                    own,
                    &raw mut copy,
                    0,
                    false,
                    windows::Win32::Foundation::DUPLICATE_SAME_ACCESS,
                )
            }
            .expect("a copy");
            // SAFETY: the copy just made.
            unsafe { OwnedHandle::from_raw_handle(copy.0) }
        };
        let core = Typed::<Page>::map(&Section::of(section)).expect("Core's view");
        let writer = StampWriter(&Box::leak(Box::new(core)).reducer_busy);
        assert_eq!(link.stamp(), CoreThread::Waiting, "a new page is idle");
        writer.busy();
        let busy = link.stamp();
        assert!(matches!(busy, CoreThread::Busy { .. }), "{busy:?}");
        assert_eq!(writer.reader().read(), busy, "Core's own reader agrees");
        assert_eq!(writer.idle(), busy, "the idle gives the turn it ends");
        assert_eq!(link.stamp(), CoreThread::Waiting);
    }

    /// The argument names seven distinct open handles; anything else is
    /// refused before a handle is taken.
    #[test]
    fn a_malformed_argument_is_refused() {
        // SAFETY: each argument is refused before any handle is owned.
        let take = |argument| unsafe { GuardianLink::take(argument) };
        assert!(matches!(take(None), Err(LinkMiss::Missing(_))));
        assert!(matches!(take(Some("1,2,3")), Err(LinkMiss::Malformed(..))));
        assert!(matches!(
            take(Some("4,4,8,12,16,20,24")),
            Err(LinkMiss::Malformed(..))
        ));
        assert!(matches!(
            take(Some("a,b,c,d,e,f,g")),
            Err(LinkMiss::Malformed(..))
        ));
        assert!(matches!(
            take(Some(
                "999992,999996,1000000,1000004,1000008,1000012,1000016"
            )),
            Err(LinkMiss::NotOpen(999_992))
        ));
    }
}
