//! The Windows [`Sink`]: a log's memory-mapped segments, and the segment
//! thread that makes and retires them
//! (`docs/design/recording-from-a-running-verbatim.md`, "What a wait means
//! on each thread").
//!
//! The sink lives inside the recorder's lock. It copies a line into the
//! current segment; at a line that does not fit, it takes the next segment
//! from the [`Backlog`], which the segment thread keeps [`AHEAD`] segments
//! ahead once the first is half used, so that a short log makes no spare
//! file, and hands the filled one back for the thread to unmap. With none
//! ready, the writer waits on the backlog inside the recorder's lock, and
//! every other writer of the process waits at that lock: a line is never
//! lost. The wait ends at the thread's next segment, or at `Failed`, which
//! a segment that could not be made or the thread's panic sets, and which
//! ends the log. A line that fits touches nothing of the backlog, but for
//! the one that half fills its segment, so the common append takes no lock,
//! wake or allocation.
//!
//! The segment thread never takes the recorder's lock while a writer
//! holding it may be waiting for this thread: a panic here sets `Failed`
//! first ([`fail_on_panic`], called by the panic hook), after which no
//! writer waits for it, and only then writes its line, if the lock is free,
//! and in Core posts Core's end, whose `send` line takes the lock. This
//! thread logs nothing above a warning, since an error logged in Core posts
//! a hand-off, whose `send` line would take the lock too.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::mem::ManuallyDrop;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use verbatim_log::{self as log, Category};
use verbatim_recording::ids::LogId;
use verbatim_recording::recorder::{
    Appended, Losses, NumberedLine, Offered, Placed, STOPPED_ROOM, Sink, Window,
};
use verbatim_win32::segment::{self, Mapped, NewSegment, SEGMENT_BYTES};

/// The longest line a segment can take: its size less the room kept for
/// the log's last lines.
const LONGEST_LINE: usize = SEGMENT_BYTES - STOPPED_ROOM;

/// How many segments the thread keeps made ahead of the current one, once
/// the log's first is half used, so that a writer waits only when the disk is
/// slower than half a segment of lines for the first spare, and than two
/// segments after (the roadmap's "A recording never has a gap").
const AHEAD: usize = 2;

/// The written bytes of the log's first segment at which its spares are
/// asked for. A short log makes none: finishing a recording reads every
/// file whole, and two unused ones per process took it past seven seconds
/// on GitHub's runner (Claude, 2026-12-22).
const HALF: usize = SEGMENT_BYTES / 2;

/// What the sink gives back to the segment thread.
#[derive(Debug)]
enum Retired {
    /// A segment to unmap and close, keeping what it holds: a filled one,
    /// the current one at the log's end, or one made ahead and never
    /// written, which finalizing deletes.
    Kept(Mapped),
    /// A segment of a log whose recorder could not start: unmapped and
    /// deleted, so that no log is left without its first lines.
    Deleted(Mapped),
}

/// The segment thread's work, one value under the backlog's lock.
#[derive(Debug)]
enum Work {
    /// The sink writes: how many segments to keep made ahead, none until it
    /// asks for them ([`Backlog::ask`]) and [`AHEAD`] from then on; those
    /// made; and those it gave back.
    Open {
        ahead: usize,
        ready: VecDeque<Mapped>,
        retired: Vec<Retired>,
    },
    /// No segment can be made, and why, which ends the log at its next
    /// segment; what the sink gave back is still unmapped.
    Failed { why: String, retired: Vec<Retired> },
    /// The sink has gone: what is left to unmap or delete, after which the
    /// thread ends, and what becomes of a segment made meanwhile.
    Closed(Vec<Retired>, Ending),
}

/// What becomes of a log's segments once its sink has gone.
#[derive(Clone, Copy, Debug)]
enum Ending {
    /// They keep what they hold: the log's end.
    Keep,
    /// They are deleted: its recorder could not start ([`Sink::abandon`]).
    Delete,
}

impl Ending {
    /// `mapped`, retired as this says.
    const fn retire(self, mapped: Mapped) -> Retired {
        match self {
            Self::Keep => Retired::Kept(mapped),
            Self::Delete => Retired::Deleted(mapped),
        }
    }
}

/// The segment thread's work and its one condition variable, which the
/// writer and the thread each wait on for their own condition.
#[derive(Debug)]
struct Backlog {
    work: Mutex<Work>,
    changed: Condvar,
}

impl Backlog {
    /// The work, a poisoned lock taken as it is: no code under it panics.
    fn lock(&self) -> MutexGuard<'_, Work> {
        self.work.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks the thread to keep [`AHEAD`] segments made, waking it, if `work`,
    /// this backlog's, is open and was not asked before.
    fn ask(&self, work: &mut Work) {
        if let Work::Open { ahead, .. } = work
            && *ahead == 0
        {
            *ahead = AHEAD;
            self.changed.notify_all();
        }
    }

    /// Sets `Failed` with `why`, unless it is failed or closed already,
    /// and wakes a writer that waits.
    fn fail(&self, why: String) {
        let mut work = self.lock();
        if let Work::Open { retired, .. } = &mut *work {
            let retired = std::mem::take(retired);
            *work = Work::Failed { why, retired };
        }
        self.changed.notify_all();
    }
}

/// What the segment thread does next.
enum Job {
    /// Make the next segment.
    Make,
    /// Unmap these, or delete them.
    Retire(Vec<Retired>),
    /// Unmap or delete these, then end.
    End(Vec<Retired>),
}

/// What names each segment of a log: its folder and the log's id.
#[derive(Clone, Debug)]
pub struct SegmentNames {
    /// The recording's folder.
    pub folder: PathBuf,
    /// The log's id.
    pub id: LogId,
}

impl SegmentNames {
    /// The path of segment `number`: `<id>-<number>.jsonl`.
    #[must_use]
    pub fn path(&self, number: NonZeroU32) -> PathBuf {
        self.folder.join(format!("{}-{number}.jsonl", self.id))
    }
}

/// A log's segments, the Windows [`Sink`].
#[derive(Debug)]
pub struct Segments {
    /// The current segment, taken only by `Drop`.
    current: ManuallyDrop<Mapped>,
    /// What `Drop` does with the segments.
    ending: Ending,
    /// The segment thread's work, shared with it.
    backlog: Arc<Backlog>,
    /// The log, which a test's points name.
    #[cfg(test)]
    id: LogId,
}

/// Why a log's segments could not start: the first segment could not be
/// mapped, or the thread could not be spawned. The first segment's file is
/// deleted.
#[derive(Debug)]
pub struct NotStarted(pub String);

impl std::fmt::Display for NotStarted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl Segments {
    /// Maps and touches `first`, the log's first segment, which the
    /// starting thread created, on the calling thread; then spawns the
    /// segment thread, which makes the next [`AHEAD`] once `first` is half
    /// used, and gives the sink.
    ///
    /// # Errors
    ///
    /// `first` could not be mapped, or the thread could not be spawned;
    /// either way `first`'s file is unmapped and deleted.
    pub fn start(first: NewSegment, names: SegmentNames) -> Result<Self, NotStarted> {
        Self::start_serving(first, names).map(|(sink, _thread)| sink)
    }

    /// [`Self::start`], with the segment thread's handle, which a test
    /// joins.
    fn start_serving(
        first: NewSegment,
        names: SegmentNames,
    ) -> Result<(Self, JoinHandle<()>), NotStarted> {
        let mapped = first.map().map_err(|error| {
            NotStarted(format!(
                "the log's first segment could not be mapped: {error}"
            ))
        })?;
        let backlog = Arc::new(Backlog {
            work: Mutex::new(Work::Open {
                ahead: 0,
                ready: VecDeque::with_capacity(AHEAD),
                retired: Vec::new(),
            }),
            changed: Condvar::new(),
        });
        #[cfg(test)]
        let id = names.id;
        let served = Arc::clone(&backlog);
        let spawned = std::thread::Builder::new()
            .name("verbatim-segments".to_owned())
            .spawn(move || serve(&served, &names));
        match spawned {
            Ok(thread) => Ok((
                Self {
                    current: ManuallyDrop::new(mapped),
                    ending: Ending::Keep,
                    backlog,
                    #[cfg(test)]
                    id,
                },
                thread,
            )),
            Err(error) => {
                let deleted = match mapped.delete() {
                    Ok(()) => String::new(),
                    Err(deleted) => format!("; its first segment could not be deleted: {deleted}"),
                };
                Err(NotStarted(format!(
                    "the segment thread could not be spawned: {error}{deleted}"
                )))
            }
        }
    }

    /// Makes the next segment current, waiting for the segment thread
    /// while none is ready, and gives the filled one back to it. It asks
    /// for the spares too, since a long line may not fit a first segment
    /// under half used.
    ///
    /// # Errors
    ///
    /// Why no segment can be made ([`Work::Failed`]).
    fn take(&mut self) -> Result<(), String> {
        let mut work = self.backlog.lock();
        self.backlog.ask(&mut work);
        #[cfg(test)]
        let mut waited = false;
        loop {
            match &mut *work {
                Work::Open { ready, retired, .. } => {
                    if let Some(next) = ready.pop_front() {
                        let filled = std::mem::replace(&mut *self.current, next);
                        retired.push(Retired::Kept(filled));
                        self.backlog.changed.notify_all();
                        return Ok(());
                    }
                }
                Work::Failed { why, .. } => return Err(why.clone()),
                // Only the sink's drop closes the work.
                Work::Closed(..) => return Err("the log's segments were closed".to_owned()),
            }
            #[cfg(test)]
            if !waited {
                waited = true;
                verbatim_faults::reach(verbatim_faults::Fault::WriterWaits, &self.id);
            }
            work = self
                .backlog
                .changed
                .wait(work)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl Sink for Segments {
    fn append(&mut self, line: Offered<'_>) -> Appended {
        let line = line.text();
        if line.len() > LONGEST_LINE {
            return Appended::Failed(format!(
                "a line of {} bytes is longer than a segment holds",
                line.len()
            ));
        }
        if line.len() > self.current.room().saturating_sub(STOPPED_ROOM)
            && let Err(why) = self.take()
        {
            return Appended::Failed(why);
        }
        let before = self.current.written();
        if !self.current.write(line) {
            return Appended::Failed(format!(
                "a line of {} bytes did not fit a new segment",
                line.len()
            ));
        }
        // The one line of a segment that half fills it.
        if before < HALF && self.current.written() >= HALF {
            self.backlog.ask(&mut self.backlog.lock());
        }
        Appended::Written {
            at: Placed::NotInRing,
            took: u64::try_from(line.len()).unwrap_or(u64::MAX),
        }
    }

    fn append_last(&mut self, lines: &[NumberedLine<'_>]) -> Appended {
        let text: Vec<u8> = lines
            .iter()
            .flat_map(|line| line.text.iter().copied())
            .collect();
        if self.current.write(&text) {
            Appended::Written {
                at: Placed::NotInRing,
                took: u64::try_from(text.len()).unwrap_or(u64::MAX),
            }
        } else {
            Appended::Failed("the log's last lines did not fit the room kept for them".to_owned())
        }
    }

    fn abandon(&mut self) {
        self.ending = Ending::Delete;
    }

    /// A segment's bytes: a recording keeps every segment, so its window
    /// is the whole run, and a checkpoint every half segment keeps a
    /// recording's checkpoints as far apart as a trace's, whose ring is a
    /// segment's size (Claude, 2026-12-21).
    fn window(&self) -> Window {
        u64::try_from(SEGMENT_BYTES)
            .ok()
            .and_then(std::num::NonZeroU64::new)
            .map_or(Window::Whole, Window::Bytes)
    }

    /// A recording holds every line, so a loss ends its log.
    fn losses(&self) -> Losses {
        Losses::EndTheLog
    }
}

impl Drop for Segments {
    /// Gives the thread every segment to unmap, or to delete when the
    /// recorder could not start, and lets it end; no system call is made
    /// here, under the recorder's lock.
    fn drop(&mut self) {
        #[expect(unsafe_code, reason = "the current segment is taken once, at the drop")]
        // SAFETY: `current` is taken here only, and `self` is not used after.
        let current = unsafe { ManuallyDrop::take(&mut self.current) };
        let ending = self.ending;
        let mut work = self.backlog.lock();
        let mut left = match std::mem::replace(&mut *work, Work::Closed(Vec::new(), ending)) {
            Work::Open {
                ready, mut retired, ..
            } => {
                retired.extend(ready.into_iter().map(|mapped| ending.retire(mapped)));
                retired
            }
            Work::Failed { retired, .. } | Work::Closed(retired, _) => retired,
        };
        left.push(ending.retire(current));
        *work = Work::Closed(left, ending);
        self.backlog.changed.notify_all();
    }
}

thread_local! {
    /// The backlog of the log whose segment thread this is, set once at
    /// its start, for [`fail_on_panic`].
    static SERVING: RefCell<Option<Arc<Backlog>>> = const { RefCell::new(None) };
}

/// On a segment thread, from the panic hook: sets its log's backlog to
/// `Failed`, naming the panic's `message`, and wakes the writer that waits,
/// whose log then stops; true, so that the hook writes its `panic` line
/// only if the recorder's lock is free. False on any other thread. It must
/// run before the hook could wait for the recorder's lock, which a writer
/// waiting for this thread holds.
pub(crate) fn fail_on_panic(message: &str) -> bool {
    let serving = SERVING
        .try_with(|serving| serving.try_borrow().ok().and_then(|held| held.clone()))
        .ok()
        .flatten();
    match serving {
        Some(backlog) => {
            backlog.fail(format!("the segment thread panicked: {message}"));
            true
        }
        None => false,
    }
}

/// The segment thread's loop: takes the first there is of a segment to
/// make and a segment to retire, until the sink has gone.
fn serve(backlog: &Arc<Backlog>, names: &SegmentNames) {
    let _ = SERVING.try_with(|serving| *serving.borrow_mut() = Some(Arc::clone(backlog)));
    let _unwinding = FailsOnUnwind(backlog);
    let mut next = NonZeroU32::MIN.checked_add(1);
    loop {
        match next_job(backlog) {
            Job::Make => {
                #[cfg(test)]
                {
                    verbatim_faults::hold(verbatim_faults::Fault::SegmentThreadHeld, &names.id);
                    assert!(
                        !verbatim_faults::hit(
                            verbatim_faults::Fault::SegmentThreadPanics,
                            &names.id
                        ),
                        "a test's segment thread panics"
                    );
                }
                let Some(number) = next else {
                    backlog.fail("the log's segments ran out of numbers".to_owned());
                    continue;
                };
                next = number.checked_add(1);
                made(backlog, names, number);
            }
            Job::Retire(retired) => retired.into_iter().for_each(retire),
            Job::End(retired) => {
                retired.into_iter().for_each(retire);
                return;
            }
        }
    }
}

/// Fails the backlog as the segment thread unwinds, where no panic hook
/// did first ([`fail_on_panic`]): in the guardian, whose hook only writes
/// the panic's line (`log::write_panics`), and in a test's process. So a
/// writer waiting for the thread never waits for good.
struct FailsOnUnwind<'a>(&'a Backlog);

impl Drop for FailsOnUnwind<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.fail("the segment thread panicked".to_owned());
        }
    }
}

/// Makes segment `number`, and puts it in the backlog, or fails the
/// backlog with why; a warning, never an error, which in Core would take
/// the recorder's lock (the module's docs).
fn made(backlog: &Backlog, names: &SegmentNames, number: NonZeroU32) {
    let path = names.path(number);
    match segment::make(&path) {
        Ok(mapped) => {
            let mut work = backlog.lock();
            match &mut *work {
                Work::Open { ready, .. } => ready.push_back(mapped),
                // The sink went meanwhile: retired with the rest.
                Work::Closed(left, ending) => left.push(ending.retire(mapped)),
                Work::Failed { retired, .. } => retired.push(Retired::Kept(mapped)),
            }
            backlog.changed.notify_all();
        }
        Err(error) => {
            let why = format!("segment {} could not be made: {error}", path.display());
            log::warning!(Category::Recording, why, "the recording stops");
            backlog.fail(why);
        }
    }
}

/// The thread's next job, waiting until there is one.
fn next_job(backlog: &Backlog) -> Job {
    let mut work = backlog.lock();
    loop {
        match &mut *work {
            Work::Open { ahead, ready, .. } if ready.len() < *ahead => return Job::Make,
            Work::Open { retired, .. } | Work::Failed { retired, .. } if !retired.is_empty() => {
                return Job::Retire(std::mem::take(retired));
            }
            Work::Closed(left, _) => return Job::End(std::mem::take(left)),
            Work::Open { .. } | Work::Failed { .. } => {}
        }
        work = backlog
            .changed
            .wait(work)
            .unwrap_or_else(PoisonError::into_inner);
    }
}

/// Unmaps and closes `retired`, deleting it when its recorder could not
/// start.
fn retire(retired: Retired) {
    match retired {
        Retired::Kept(mapped) => drop(mapped),
        Retired::Deleted(mapped) => {
            if let Err(error) = mapped.delete() {
                log::warning!(
                    Category::Recording,
                    %error, "an abandoned log's segment could not be deleted"
                );
            }
        }
    }
}

#[cfg(test)]
#[path = "segments_tests.rs"]
mod tests;
