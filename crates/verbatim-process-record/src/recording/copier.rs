//! The copier: the thread that copies this process's ring to its file while
//! it records (`books/dev/src/explanation/design/copying-the-ring.md`,
//! "The copier").
//!
//! It wakes by itself every [`EVERY`], and once more for its process, which
//! waits for a last look: a reader at its end, Core at a stop, and the guardian
//! before it saves its own rest ([`Copier::finish`]). No writer wakes
//! it, waits for it or shares a lock with it: it is made from the ring's words
//! alone. It runs at normal priority: the main, hook and event threads run above
//! it, so it never takes a processor from one of them that holds a lock, and
//! below normal a busy machine could starve it until the ring fills. It logs a
//! warning or below, since an error logged in Core posts an item, whose line takes the recorder's lock. It catches no panic, so one
//! ends Core or a reader as a panic on any thread that does not catch does
//! ([`crate::panics`]). In the guardian, whose hook only writes the panic's
//! line, it ends this thread alone, and [`Copier::ended`] says so only once
//! the ring has lapped what was copied.

use std::fs::File;
use std::io;
use std::ops::Deref;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use verbatim_log::{self as log, Category};
use verbatim_recording::copying::{Copying, Ended, Rest, copy, frames_file};
use verbatim_recording::ids::LogId;
use verbatim_recording::recorder::Recorder;
use verbatim_recording::ring::RingReader;

/// How long the copier waits after a look: what a process that dies with
/// nobody left to save its ring loses.
const EVERY: Duration = Duration::from_millis(100);

/// This process's copying of its ring, whose thread ends at the look that
/// finds this dropped.
pub struct Copier<W> {
    copying: Arc<Copying<W>>,
    ask: Sender<Sender<()>>,
}

/// The copier's waits: each ends at its time, or as its process asks for a
/// look. An asker is told as the look after its asking ends.
struct Waits {
    asked: Receiver<Sender<()>>,
    looking: Option<Sender<()>>,
}

impl Waits {
    fn wait(&mut self) {
        if let Some(asker) = self.looking.take() {
            // One that no longer waits is gone.
            let _ = asker.send(());
        }
        // An error is its time, or its process's copying dropped, which the look
        // finds.
        self.looking = self.asked.recv_timeout(EVERY).ok();
    }
}

impl<W: Deref<Target = [AtomicU64]> + Send + Sync + 'static> Copier<W> {
    /// Starts copying `ring`, which holds `log`, from its newest frame on into
    /// the folder `logs`.
    ///
    /// # Errors
    ///
    /// The thread could not be started.
    pub fn start(ring: RingReader<W>, logs: &Path, log: LogId) -> io::Result<Self> {
        Self::start_copying(ring, logs, log).map(|(copier, _thread)| copier)
    }

    /// Starts a recording of a process in mid-run, called on the thread that
    /// runs its reducer, between two turns: `post` sends that thread an item
    /// behind all that waits, then copying starts as [`Self::start`] has it.
    /// The item is older than the file, so taking it makes the first checkpoint
    /// due, from which a replay can start ([`Recorder::begin`]).
    ///
    /// The file is made on the copier's thread, after this returns: one that
    /// cannot be made is told by a warning and by [`Self::ended`], and the
    /// recording's account names the process as not recorded.
    ///
    /// # Errors
    ///
    /// The thread could not be started; the item then makes nothing due.
    pub fn start_in_mid_run(
        recorder: &Recorder,
        post: impl FnOnce(),
        ring: RingReader<W>,
        logs: &Path,
        log: LogId,
    ) -> io::Result<Self> {
        let begun = recorder.begin();
        post();
        let copier = Self::start(ring, logs, log)?;
        begun.copied();
        Ok(copier)
    }

    /// [`Self::start`], with the thread's handle, which a test joins. The
    /// process never waits for it, since its write may be stuck.
    fn start_copying(
        ring: RingReader<W>,
        logs: &Path,
        log: LogId,
    ) -> io::Result<(Self, JoinHandle<()>)> {
        let copying = Arc::new(Copying::from_newest(ring));
        let path = logs.join(frames_file(log));
        let shared = Arc::clone(&copying);
        let (ask, asked) = channel();
        let mut waits = Waits {
            asked,
            looking: None,
        };
        let thread = thread::Builder::new()
            .name("copier".to_owned())
            .spawn(move || {
                let make = || File::create_new(&path);
                if let Some(why) = copy(shared, make, move || waits.wait()) {
                    log::warning!(
                        Category::Recording,
                        path = %path.display(), %why, "this process's recording ends here"
                    );
                }
            })?;
        let copier = Self { copying, ask };
        Ok((copier, thread))
    }

    /// Has it copy all the ring holds now, and waits until it has, its copying
    /// has ended or its thread has, or for `bound`: for a reader's end, whose
    /// ring nobody may be left to save, and before a rest that follows on from the
    /// file. Whether it has.
    #[must_use]
    pub fn finish(&self, bound: Duration) -> bool {
        let (asker, looked) = channel();
        self.ask.send(asker).is_ok() && looked.recv_timeout(bound).is_ok()
    }

    /// Saves the rest of its own ring in the folder `logs`, at the end `at`: for the
    /// guardian, whose ring no parent saves. It first has the copier look once more, for
    /// at most `bound`, since only the copier makes the file that the rest follows on
    /// from, and it may not have begun it yet.
    ///
    /// # Errors
    ///
    /// As [`Copying::save_rest`].
    pub fn save_rest(&self, bound: Duration, logs: &Path, log: LogId, at: Rest) -> io::Result<()> {
        // Whatever came of it, what the file lacks is saved, or the save says why not.
        let _looked = self.finish(bound);
        self.copying.save_rest(logs, log, at)
    }

    /// Why the copying ended, or `None` while it goes on: a few loads, with no
    /// lock ([`Copying::ended`]).
    #[must_use]
    pub fn ended(&self) -> Option<Ended> {
        self.copying.ended()
    }
}

impl<W> std::fmt::Debug for Copier<W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Copier").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use verbatim_recording::copying::{rest_file, save_rest};
    use verbatim_recording::line::Json;
    use verbatim_recording::load::{FramesLog, load_frames, load_recorded, start_points};
    use verbatim_recording::memory::Memory;
    use verbatim_recording::recorder::route::Route;
    use verbatim_recording::recorder::testing::TestLines as _;
    use verbatim_recording::recorder::{Carrier, Checkpoints, Parts as _, carrier};
    use verbatim_recording::ring::{SLOT_BYTES, ring};
    use verbatim_test_temp::TempFolder;
    use verbatim_win32::section::{Section, View};

    use super::*;

    /// How long a test waits for a thread before it fails.
    const BOUND: Duration = Duration::from_secs(10);

    /// The ring of a process that records `log`, and the same lines in memory.
    struct RecordedRing {
        section: Section,
        memory: Memory,
    }

    impl RecordedRing {
        fn of(log: LogId) -> Self {
            let section = Section::new(2 << 20).unwrap();
            let (sink, store) = ring(section.map().unwrap(), SLOT_BYTES).unwrap();
            let memory = Memory::teeing(log, Box::new(sink), Box::new(store)).unwrap();
            Self { section, memory }
        }

        fn reader(&self) -> RingReader<View> {
            RingReader::of(self.section.map().unwrap()).unwrap()
        }
    }

    /// What `work` gives on a thread of its own, failing if it has not within
    /// [`BOUND`].
    fn within_the_bound<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
        let (done, told) = channel();
        thread::spawn(move || done.send(work()));
        told.recv_timeout(BOUND).expect("it ends within its bound")
    }

    /// A process whose copier is stuck in a write, as one to a disk that does
    /// not answer: its last look is given up at its bound, and dropping the
    /// copier waits for nothing.
    #[test]
    fn a_copier_stuck_in_a_write_holds_up_neither_a_last_look_nor_its_drop() {
        let recorded = RecordedRing::of(LogId::Guardian);
        let copying = Arc::new(Copying::from_newest(recorded.reader()));
        // More than the pipe holds, so that the write waits for its reader.
        for us in 0..1000 {
            recorded.memory.recorder.clock(us);
        }
        let (unread, file) = std::io::pipe().unwrap();
        let (ask, asked) = channel();
        let mut waits = Waits {
            asked,
            looking: None,
        };
        let shared = Arc::clone(&copying);
        let thread = thread::spawn(move || copy(shared, || Ok(file), move || waits.wait()));
        let copier = Copier { copying, ask };
        let finished = within_the_bound(move || {
            let finished = copier.finish(Duration::from_millis(10));
            drop(copier);
            finished
        });
        assert!(!finished, "the copier's write waits");
        assert!(!thread.is_finished(), "its write still waits");
        drop(unread);
        within_the_bound(|| thread.join().unwrap());
    }

    /// A recorder's lines go into its section while the copier's thread
    /// copies them; the process drops its copying, the thread ends, and its
    /// parent saves the rest through a view of its own. However far the thread
    /// got, the two files are the whole log.
    #[test]
    fn a_process_s_file_and_the_rest_its_parent_saves_are_its_whole_log() {
        let id = LogId::Core {
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
        };
        let folder = TempFolder::new("copier");
        let recorded = RecordedRing::of(id);
        let memory = &recorded.memory;
        let (copier, thread) = Copier::start_copying(recorded.reader(), &folder, id).unwrap();
        for us in 0..1000 {
            memory.recorder.clock(us);
        }
        assert_eq!(copier.ended(), None);
        assert!(copier.finish(BOUND));
        let read = |name: String| std::fs::read(folder.join(name)).unwrap();
        let alone = load_frames(id, &read(frames_file(id)), None).unwrap();
        let FramesLog::Loaded { log, .. } = alone else {
            panic!("its start is in");
        };
        assert_eq!(log.lines, memory.log().unwrap().lines, "no rest");
        for us in 1000..2000 {
            memory.recorder.clock(us);
        }
        drop(copier);
        within_the_bound(|| thread.join().unwrap());
        save_rest(&recorded.reader(), &folder, id, Rest::Ended).unwrap();
        let (file, rest) = (read(frames_file(id)), read(rest_file(id, Rest::Ended)));
        let FramesLog::Loaded { log, short } =
            load_frames(id, &file, Some((Rest::Ended, &rest))).unwrap()
        else {
            panic!("its start is in");
        };
        assert_eq!(short, None);
        assert_eq!(log.lines, memory.log().unwrap().lines);
    }

    /// The guardian leaves before its copier has made its file: its lines are in the
    /// recording all the same. This copier makes its file only once it was asked for a
    /// look, so a save that does not ask first finds none.
    #[test]
    fn a_process_that_leaves_before_its_copier_began_has_its_lines_saved() {
        let id = LogId::Guardian;
        let folder = TempFolder::new("copier-late");
        let recorded = RecordedRing::of(id);
        let memory = &recorded.memory;
        memory.recorder.clock(1);
        let copying = Arc::new(Copying::from_newest(recorded.reader()));
        memory.recorder.clock(2);
        let (ask, asked) = channel();
        let shared = Arc::clone(&copying);
        let path = folder.join(frames_file(id));
        let thread = thread::spawn(move || {
            let looking = asked.recv().ok();
            let mut waits = Waits { asked, looking };
            copy(shared, || File::create_new(&path), move || waits.wait())
        });
        let copier = Copier { copying, ask };
        let saved = copier.save_rest(BOUND, &folder, id, Rest::Ended);
        drop(copier);
        assert_eq!(within_the_bound(|| thread.join().unwrap()), None);
        saved.unwrap();
        let (FramesLog::Loaded { log, short }, end) = load_recorded(&folder, id).unwrap() else {
            panic!("its start is in");
        };
        assert_eq!((short, end), (None, Some(Rest::Ended)));
        assert_eq!(log.lines.last(), memory.log().unwrap().lines.last());
    }

    /// A process started into a recording in mid-run posts itself an item first,
    /// so that taking it makes a checkpoint due, and its file begins at one a
    /// replay may start at. One whose file cannot be made says so by its copying's
    /// end alone.
    #[test]
    fn a_start_in_mid_run_makes_a_checkpoint_due_once_its_item_is_taken() {
        let id = LogId::Guardian;
        let folder = TempFolder::new("copier-mid-run");
        let recorded = RecordedRing::of(id);
        let recorder = recorded.memory.recorder;
        recorder.clock(1);
        let start = |post: &mut dyn FnMut()| {
            Copier::start_in_mid_run(recorder, post, recorded.reader(), &folder, id).unwrap()
        };
        let mut item = None;
        let copier = start(&mut || item = Some(recorder.send(Route::CoreInbox, ())));
        recorder.take(item.unwrap());
        let Checkpoints::Due(due) = Carrier::<carrier::Part>::of(recorder).due() else {
            panic!("a checkpoint is due");
        };
        let part = due.write(Json::of(&()).unwrap(), Vec::new()).unwrap();
        assert!(copier.finish(BOUND));
        let file = std::fs::read(folder.join(frames_file(id))).unwrap();
        let FramesLog::Loaded { log, .. } = load_frames(id, &file, None).unwrap() else {
            panic!("its start is in");
        };
        assert_eq!(log.lacks.map(|lacks| lacks.count), Some(2));
        assert_eq!(start_points(&log), [part]);

        let second = start(&mut || ());
        assert!(!second.finish(Duration::MAX));
        assert!(matches!(second.ended(), Some(Ended::File(_))));
    }
}
