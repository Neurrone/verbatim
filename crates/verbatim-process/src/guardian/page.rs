//! The link between the guardian and one Core (ADR 0010, "The guardian"): the Core page, one small unnamed section the
//! guardian creates for each Core and Core inherits, holding Core's busy
//! stamp and its crash record; the events of each Core's run; and the
//! `--guardian` argument that hands them to Core.
//!
//! The guardian's side is [`CoreLink`], made anew for each Core, so a set
//! left by a dead Core cannot be read as the next one's. Core's side is
//! [`GuardianLink`], taken once from its command line, whose parts each have
//! one owner: the one [`StampWriter`], moved to Core's thread; [`Started`],
//! consumed by its one set; the exiting event; the two stop events, waited
//! on by the pool; and the crash handshake, installed process-wide for the
//! panic hook and the exception filter ([`crash`]).

use std::io;
use std::num::NonZeroU64;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{
    GetHandleInformation, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
    PAGE_READWRITE, UnmapViewOfFile,
};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, SetEvent, WaitForSingleObject};

use super::raw;
use crate::overlapped::win32_error;
use verbatim_model::{CoreThread, ThreadId};

/// The Core page's layout: each field has one writer
/// (ADR 0010, "The guardian"). Zeroed memory, as a new section
/// is, is a valid page: an idle stamp and no crash.
#[repr(C)]
struct Page {
    /// Core's busy stamp: the performance counter as Core's thread's wait
    /// returned, 0 while it waits. Written only by Core's thread; read as a
    /// [`CoreThread`], which the guardian and the keyboard hook judge by the
    /// one Core activity limit ([`verbatim_model::CORE_ACTIVITY_LIMIT`]).
    reducer_busy: AtomicU64,
    /// The thread that claimed the crash record.
    crash_thread: AtomicU32,
    /// Why it crashed: [`CrashReason`]'s code.
    crash_reason: AtomicU32,
    /// The address of the exception's `EXCEPTION_POINTERS` in Core, or 0.
    crash_pointers: AtomicU64,
}

/// A mapped view of a section holding a [`Page`], unmapped at its drop.
struct View {
    address: MEMORY_MAPPED_VIEW_ADDRESS,
}

impl View {
    /// Maps `section` whole.
    fn map(section: &OwnedHandle) -> io::Result<Self> {
        // SAFETY: a section handle this process holds, mapped for reading
        // and writing over the page's size; the view is checked below.
        let address =
            unsafe { MapViewOfFile(raw(section), FILE_MAP_ALL_ACCESS, 0, 0, size_of::<Page>()) };
        if address.Value.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { address })
    }

    /// The page.
    fn page(&self) -> &Page {
        // SAFETY: the view is mapped while `self` lives, at a page-aligned
        // address, over at least a `Page`'s size; a section's memory starts
        // zeroed, a valid `Page`, and every field is an atomic, so shared
        // access from two processes is sound.
        unsafe { &*self.address.Value.cast::<Page>() }
    }
}

impl Drop for View {
    fn drop(&mut self) {
        // SAFETY: the view this value mapped, unmapped once, here; no
        // reference to its page outlives `self`.
        let _ = unsafe { UnmapViewOfFile(self.address) };
    }
}

/// A manual-reset event of one Core's run, made by the guardian.
#[derive(Debug)]
pub struct Signal(OwnedHandle);

impl Signal {
    /// A new event, not set, that no other process can open by name.
    ///
    /// # Errors
    ///
    /// The error of an event that cannot be made.
    pub fn new() -> io::Result<Self> {
        // SAFETY: a manual-reset event, unnamed, not set, with default
        // security; owned below.
        let event = unsafe { CreateEventW(None, true, false, None) }.map_err(win32_error)?;
        // SAFETY: a valid handle just made, owned by nothing else.
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(event.0) }))
    }

    /// Takes an event this process inherited, as its value.
    ///
    /// # Safety
    ///
    /// `value` must be an event this process inherited and that nothing
    /// else owns, taken once.
    ///
    /// # Errors
    ///
    /// The value names no open handle.
    pub unsafe fn inherited(value: usize) -> io::Result<Self> {
        // SAFETY: the caller's promise.
        Ok(Self(unsafe { super::job::take_inherited(value) }?))
    }

    /// Sets it.
    ///
    /// # Errors
    ///
    /// The error of a set that failed.
    pub fn set(&self) -> io::Result<()> {
        // SAFETY: the event this value owns.
        unsafe { SetEvent(raw(&self.0)) }.map_err(win32_error)
    }

    /// Resets it.
    ///
    /// # Errors
    ///
    /// The error of a reset that failed.
    pub fn reset(&self) -> io::Result<()> {
        // SAFETY: the event this value owns.
        unsafe { ResetEvent(raw(&self.0)) }.map_err(win32_error)
    }

    /// Whether it is set, read with a zero wait.
    #[must_use]
    pub fn is_set(&self) -> bool {
        // SAFETY: the event this value owns; a zero wait only reads it.
        unsafe { WaitForSingleObject(raw(&self.0), 0) == WAIT_OBJECT_0 }
    }

    /// Its handle, for a wait.
    #[must_use]
    pub const fn handle(&self) -> &OwnedHandle {
        &self.0
    }
}

/// The guardian's side of one Core's link: the Core page and the events of
/// its run, all made anew for each Core (ADR 0010, "The guardian").
pub struct CoreLink {
    section: OwnedHandle,
    view: View,
    /// Set by Core's thread just before its first turn.
    pub started: Signal,
    /// Set by the thread of Core's that begins its exit.
    pub exiting: Signal,
    /// Set by Core's crashing thread once the crash record is written.
    pub snapshot_wanted: Signal,
    /// Set by the guardian once it has snapshotted Core, or failed to.
    pub snapshot_taken: Signal,
    /// Set by the guardian to make Core quit.
    pub stop_quit: Signal,
    /// Set by the guardian to make Core stop for a replacement.
    pub stop_replaced: Signal,
}

impl std::fmt::Debug for CoreLink {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("CoreLink").finish_non_exhaustive()
    }
}

/// What the crash record holds, read once Core has set `snapshot_wanted`,
/// parsed once here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CrashRecord {
    /// The thread that claimed it.
    pub thread: ThreadId,
    /// Why.
    pub reason: CrashReason,
}

/// A crash record Core did not write whole: no thread, a code no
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

impl CrashRecord {
    /// The record the page's three words hold.
    ///
    /// # Errors
    ///
    /// [`UnwrittenRecord`] for words Core did not write whole.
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

impl CoreLink {
    /// A new link: the page's section, mapped, and the six events.
    ///
    /// # Errors
    ///
    /// The error of a section, a view or an event that cannot be made.
    pub fn new() -> io::Result<Self> {
        let size = u32::try_from(size_of::<Page>()).map_err(io::Error::other)?;
        // SAFETY: a section backed by the paging file, unnamed, of the
        // page's size, with default security; owned below.
        let section = unsafe {
            CreateFileMappingW(INVALID_HANDLE_VALUE, None, PAGE_READWRITE, 0, size, None)
        }
        .map_err(win32_error)?;
        // SAFETY: a valid handle just made, owned by nothing else.
        let section = unsafe { OwnedHandle::from_raw_handle(section.0) };
        let view = View::map(&section)?;
        Ok(Self {
            section,
            view,
            started: Signal::new()?,
            exiting: Signal::new()?,
            snapshot_wanted: Signal::new()?,
            snapshot_taken: Signal::new()?,
            stop_quit: Signal::new()?,
            stop_replaced: Signal::new()?,
        })
    }

    /// Core's thread as its busy stamp shows it now.
    #[must_use]
    pub fn stamp(&self) -> CoreThread {
        // Relaxed: the guardian acts on the value alone
        // (ADR 0010, "The guardian").
        CoreThread::of_stamp(self.view.page().reducer_busy.load(Ordering::Relaxed))
    }

    /// The crash record, read once `snapshot_wanted` is set, whose set and
    /// wait order Core's write before this read.
    ///
    /// # Errors
    ///
    /// [`UnwrittenRecord`] for a record Core did not write whole.
    pub fn crash(&self) -> Result<CrashRecord, UnwrittenRecord> {
        let page = self.view.page();
        CrashRecord::parse(
            page.crash_thread.load(Ordering::Acquire),
            page.crash_reason.load(Ordering::Acquire),
            page.crash_pointers.load(Ordering::Acquire),
        )
    }

    /// The handles Core inherits, in the order [`Self::argument`] names
    /// them.
    #[must_use]
    pub const fn inherited(&self) -> [&OwnedHandle; 7] {
        [
            &self.section,
            self.started.handle(),
            self.exiting.handle(),
            self.snapshot_wanted.handle(),
            self.snapshot_taken.handle(),
            self.stop_quit.handle(),
            self.stop_replaced.handle(),
        ]
    }

    /// The value of Core's `--guardian` argument: the inherited handles'
    /// raw values, in decimal, separated by commas.
    #[must_use]
    pub fn argument(&self) -> String {
        self.inherited()
            .iter()
            .map(|handle| handle.as_raw_handle().expose_provenance().to_string())
            .collect::<Vec<_>>()
            .join(",")
    }
}

/// Why Core's `--guardian` argument could not be taken.
#[derive(Debug)]
pub enum LinkMiss {
    /// Core was started without it.
    Missing,
    /// It is not seven distinct decimal handle values.
    Malformed(String),
    /// A value names no open handle of this process.
    NotOpen(usize),
    /// The page could not be mapped.
    Unmapped(io::Error),
}

impl std::fmt::Display for LinkMiss {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => formatter.write_str("no --guardian argument"),
            Self::Malformed(value) => {
                write!(formatter, "a malformed --guardian argument {value:?}")
            }
            Self::NotOpen(value) => write!(formatter, "the handle {value} is not open"),
            Self::Unmapped(error) => {
                write!(formatter, "the Core page could not be mapped: {error}")
            }
        }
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
}

impl GuardianLink {
    /// Takes the link `argument`, the value of Core's `--guardian`, maps
    /// the page for the process's life and installs the crash handshake
    /// ([`crash`]). Each handle is made non-inheritable, so no process Core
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
        let Some(argument) = argument else {
            return Err(LinkMiss::Missing);
        };
        let values: Vec<usize> = argument
            .split(',')
            .map(str::parse)
            .collect::<Result<_, _>>()
            .map_err(|_unparsed| LinkMiss::Malformed(argument.to_owned()))?;
        let distinct: std::collections::BTreeSet<usize> = values.iter().copied().collect();
        let [section, started, exiting, wanted, taken, quit, replaced] = values[..] else {
            return Err(LinkMiss::Malformed(argument.to_owned()));
        };
        if distinct.len() != 7 {
            return Err(LinkMiss::Malformed(argument.to_owned()));
        }
        for &value in &values {
            let mut flags = 0u32;
            let handle = HANDLE(std::ptr::with_exposed_provenance_mut(value));
            // SAFETY: only reads the handle table, failing for a value that
            // names no open handle.
            if unsafe { GetHandleInformation(handle, &raw mut flags) }.is_err() {
                return Err(LinkMiss::NotOpen(value));
            }
        }
        // SAFETY: each value names an open handle (checked above), distinct
        // from the others, and the caller guarantees each is owned by the
        // link alone.
        let own = |value: usize| unsafe {
            OwnedHandle::from_raw_handle(std::ptr::with_exposed_provenance_mut(value))
        };
        let section = own(section);
        let [started, exiting, wanted, taken, quit, replaced] =
            [started, exiting, wanted, taken, quit, replaced].map(own);
        let all = [
            &section, &started, &exiting, &wanted, &taken, &quit, &replaced,
        ];
        let raw_all: Vec<HANDLE> = all.iter().map(|handle| raw(handle)).collect();
        crate::inherited::set_inheritable(&raw_all, false).map_err(LinkMiss::Unmapped)?;
        let view = View::map(&section).map_err(LinkMiss::Unmapped)?;
        // Core's page lives as long as Core's process.
        let view: &'static View = Box::leak(Box::new(view));
        drop(section);
        let page = view.page();
        crash::install(page, wanted, taken);
        Ok(Self {
            stamp: StampWriter(&page.reducer_busy),
            started: Started(started),
            exiting: ExitingSignal(exiting),
            stops: Stops { quit, replaced },
        })
    }

    /// Its parts, each to its one owner.
    #[must_use]
    pub fn into_parts(self) -> (StampWriter, Started, ExitingSignal, Stops) {
        (self.stamp, self.started, self.exiting, self.stops)
    }
}

/// Why a crash record was claimed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CrashReason {
    /// A panic on a thread of Core's.
    Panicked,
    /// A native exception reached the unhandled-exception filter.
    Exception {
        /// The address of its `EXCEPTION_POINTERS` in Core, `None` when the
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

/// The crash handshake on Core's side (ADR 0010, "The guardian"): the thread that claims the record writes it, sets
/// `snapshot_wanted` and waits up to 2 seconds for `snapshot_taken`.
pub mod crash {
    use super::{
        AtomicU64, CrashReason, Duration, HANDLE, OnceLock, Ordering, OwnedHandle, Page,
        WAIT_OBJECT_0, WAIT_TIMEOUT, WaitForSingleObject, io, raw, win32_error,
    };
    use windows::Win32::System::Threading::SetEvent;

    /// How long a crashing thread waits for the guardian's snapshot.
    pub const SNAPSHOT_WAIT: Duration = Duration::from_secs(2);

    /// The link the handshake writes through, installed once.
    struct CrashLink {
        page: &'static Page,
        wanted: OwnedHandle,
        taken: OwnedHandle,
    }

    static LINK: OnceLock<CrashLink> = OnceLock::new();

    /// The claim: taken by the first crashing thread alone.
    static CLAIMED: OnceLock<()> = OnceLock::new();

    pub(super) fn install(page: &'static Page, wanted: OwnedHandle, taken: OwnedHandle) {
        if LINK
            .set(CrashLink {
                page,
                wanted,
                taken,
            })
            .is_err()
        {
            crate::report_error!("the crash handshake was installed twice; the first is kept");
        }
    }

    /// Installs the process's unhandled-exception filter: a native
    /// exception runs the handshake, then ends the process with the
    /// exception's code, so the guardian reads it as a crash; a second
    /// crashing thread parks (ADR 0010, "The guardian").
    pub fn install_exception_filter() {
        use windows::Win32::System::Diagnostics::Debug::SetUnhandledExceptionFilter;
        // SAFETY: a filter of the right signature that lives for the
        // process; the previous filter is not chained, since this one ends
        // the process.
        let _ = unsafe { SetUnhandledExceptionFilter(Some(on_exception)) };
    }

    /// The unhandled-exception filter.
    unsafe extern "system" fn on_exception(
        info: *const windows::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS,
    ) -> i32 {
        // SAFETY: the system passes the exception's valid pointers to the
        // filter, read by value here.
        let code = unsafe { info.as_ref() }
            .and_then(|pointers| {
                // SAFETY: as above: its record is valid during the call.
                unsafe { pointers.ExceptionRecord.as_ref() }
            })
            .map_or(0xC000_0001, |record| record.ExceptionCode.0.cast_unsigned());
        match claim() {
            Claim::Claimed(claimed) => {
                // A 64-bit address: Verbatim builds only for 64-bit Windows,
                // and the conversion compiles only there.
                let address = u64::from_ne_bytes(info.expose_provenance().to_ne_bytes());
                let reason = CrashReason::Exception {
                    pointers: std::num::NonZeroU64::new(address),
                };
                if let Ok(asked) = claimed.ask(reason) {
                    let _ = asked.wait();
                }
                crate::child::end_without_detach(code)
            }
            Claim::Second => park_forever(),
            Claim::Unlinked => crate::child::end_without_detach(code),
        }
    }

    /// Raises an access violation on the calling thread, for the
    /// guardian's tests of a crash: the exception a stray write gives,
    /// which no handler of Rust's catches.
    pub fn raise_access_violation() -> ! {
        use windows::Win32::System::Diagnostics::Debug::RaiseException;
        // SAFETY: raises a non-continuable exception with no arguments;
        // the unhandled-exception filter ends the process.
        unsafe { RaiseException(0xC000_0005, 1, None) };
        park_forever()
    }

    /// What a crashing thread's claim gives.
    #[derive(Debug)]
    pub enum Claim {
        /// This thread claimed the record.
        Claimed(Claimed),
        /// Another thread claimed it first: this one parks.
        Second,
        /// No guardian's link is installed.
        Unlinked,
    }

    /// The claim of the crash record, written once by [`Claimed::ask`].
    #[derive(Debug)]
    pub struct Claimed {
        _private: (),
    }

    /// Claims the crash record for this thread.
    #[must_use]
    pub fn claim() -> Claim {
        if LINK.get().is_none() {
            return Claim::Unlinked;
        }
        if CLAIMED.set(()).is_err() {
            return Claim::Second;
        }
        Claim::Claimed(Claimed { _private: () })
    }

    /// The record written and `snapshot_wanted` set.
    #[derive(Debug)]
    pub struct Asked {
        _private: (),
    }

    /// Why the snapshot's answer did not come.
    #[derive(Debug)]
    pub enum WaitMiss {
        /// Not within [`SNAPSHOT_WAIT`].
        TimedOut,
        /// The wait or the set failed.
        Failed(io::Error),
    }

    /// What the wait for the snapshot came to.
    #[derive(Debug)]
    pub enum Snapshot {
        /// The guardian answered.
        Taken,
        /// It did not.
        NotTaken(WaitMiss),
    }

    /// The thread id of the calling thread.
    fn thread_id() -> u32 {
        // SAFETY: no arguments; reads the calling thread's id.
        unsafe { windows::Win32::System::Threading::GetCurrentThreadId() }
    }

    impl Claimed {
        /// Writes the record and sets `snapshot_wanted`.
        ///
        /// # Errors
        ///
        /// The set's error.
        pub fn ask(self, reason: CrashReason) -> Result<Asked, WaitMiss> {
            let Some(link) = LINK.get() else {
                return Err(WaitMiss::Failed(io::Error::other("no link")));
            };
            let page = link.page;
            page.crash_thread.store(thread_id(), Ordering::Release);
            page.crash_reason.store(reason.code(), Ordering::Release);
            AtomicU64::store(&page.crash_pointers, reason.pointers(), Ordering::Release);
            // SAFETY: the event the link owns, open for the process's life.
            unsafe { SetEvent(raw(&link.wanted)) }
                .map_err(|error| WaitMiss::Failed(win32_error(error)))?;
            Ok(Asked { _private: () })
        }
    }

    impl Asked {
        /// Waits up to [`SNAPSHOT_WAIT`] for the guardian's snapshot.
        #[must_use]
        pub fn wait(self) -> Snapshot {
            let Some(link) = LINK.get() else {
                return Snapshot::NotTaken(WaitMiss::Failed(io::Error::other("no link")));
            };
            let taken: HANDLE = raw(&link.taken);
            let limit = u32::try_from(SNAPSHOT_WAIT.as_millis()).unwrap_or(u32::MAX);
            // SAFETY: the event the link owns, open for the process's life.
            let waited = unsafe { WaitForSingleObject(taken, limit) };
            if waited == WAIT_OBJECT_0 {
                Snapshot::Taken
            } else if waited == WAIT_TIMEOUT {
                Snapshot::NotTaken(WaitMiss::TimedOut)
            } else {
                Snapshot::NotTaken(WaitMiss::Failed(io::Error::last_os_error()))
            }
        }
    }

    /// Runs the crash handshake at a panic in Core (`crate::panics`): the
    /// first crashing thread writes the record and waits up to
    /// [`SNAPSHOT_WAIT`] for the guardian's snapshot, a second parks for
    /// good, and a process with no link goes on.
    pub fn handshake(reason: CrashReason) {
        match claim() {
            Claim::Claimed(claimed) => match claimed.ask(reason) {
                Ok(asked) => match asked.wait() {
                    Snapshot::Taken => {}
                    Snapshot::NotTaken(miss) => {
                        crate::report_error!("the guardian's snapshot did not come: {miss:?}");
                    }
                },
                Err(miss) => {
                    crate::report_error!(
                        "the guardian could not be asked for a snapshot: {miss:?}"
                    );
                }
            },
            Claim::Second => park_forever(),
            Claim::Unlinked => {}
        }
    }

    /// Parks the calling thread for good: a second crashing thread, which
    /// leaves the first's handshake to end the process.
    pub fn park_forever() -> ! {
        loop {
            std::thread::park();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A record is parsed once: a page Core did not write whole is never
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

    /// The guardian's link hands Core a page whose stamp Core writes and
    /// the guardian reads, through two mappings of one section.
    #[test]
    fn a_stamp_core_writes_is_the_one_the_guardian_reads() {
        let link = CoreLink::new().expect("a link");
        let section = {
            let mut copy = HANDLE::default();
            // SAFETY: this process's pseudo-handle; no precondition.
            let own = unsafe { windows::Win32::System::Threading::GetCurrentProcess() };
            // SAFETY: duplicates the section for this process, as Core's
            // inherited copy would be.
            unsafe {
                windows::Win32::Foundation::DuplicateHandle(
                    own,
                    raw(&link.section),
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
        let core = View::map(&section).expect("Core's view");
        let writer = StampWriter(&Box::leak(Box::new(core)).page().reducer_busy);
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
        assert!(matches!(take(None), Err(LinkMiss::Missing)));
        assert!(matches!(take(Some("1,2,3")), Err(LinkMiss::Malformed(_))));
        assert!(matches!(
            take(Some("4,4,8,12,16,20,24")),
            Err(LinkMiss::Malformed(_))
        ));
        assert!(matches!(
            take(Some("a,b,c,d,e,f,g")),
            Err(LinkMiss::Malformed(_))
        ));
        assert!(matches!(
            take(Some(
                "999992,999996,1000000,1000004,1000008,1000012,1000016"
            )),
            Err(LinkMiss::NotOpen(999_992))
        ));
    }
}
