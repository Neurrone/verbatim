//! The copier: the thread that copies this process's ring to its file while
//! it records (`docs/design/recording-by-copying-the-ring.md`, "When the
//! copier looks").
//!
//! It wakes by itself every [`EVERY`], and once as a reader begins to end
//! ([`Copier::wake`]). No writer wakes it, waits for it or shares a lock with it: it is made from the ring's words alone. It runs
//! at normal priority, since below it a busy machine could starve it until the
//! ring fills. It logs a warning or below, since an error logged in Core posts
//! an item, whose line takes the recorder's lock. It catches no panic, so one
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
use std::thread::{self, JoinHandle, Thread};
use std::time::Duration;

use verbatim_log::{self as log, Category};
use verbatim_recording::copying::{Copying, Ended, copy, frames_file};
use verbatim_recording::ids::LogId;
use verbatim_recording::ring::RingReader;

/// How long the copier waits after a look: what a process that dies with
/// nobody left to save its ring loses.
const EVERY: Duration = Duration::from_millis(100);

/// This process's copying of its ring, whose thread ends at the look that
/// finds this dropped.
pub struct Copier<W> {
    copying: Arc<Copying<W>>,
    thread: Thread,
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

    /// [`Self::start`], with the thread's handle, which a test joins. The
    /// process never waits for it, since its write may be stuck.
    fn start_copying(
        ring: RingReader<W>,
        logs: &Path,
        log: LogId,
    ) -> io::Result<(Self, JoinHandle<()>)> {
        let copying = Arc::new(Copying::from_newest(ring));
        let path = logs.join(frames_file(log));
        let copied = Arc::clone(&copying);
        let thread = thread::Builder::new()
            .name("copier".to_owned())
            .spawn(move || {
                let make = || File::create_new(&path);
                if let Some(why) = copy(copied, make, || thread::park_timeout(EVERY)) {
                    log::warning!(
                        Category::Recording,
                        path = %path.display(), %why, "this process's recording ends here"
                    );
                }
            })?;
        let copier = Self {
            copying,
            thread: thread.thread().clone(),
        };
        Ok((copier, thread))
    }

    /// Has it look now, and waits for nothing: a reader's end, which nobody
    /// may be left to save the ring of ("7. Crashes and hangs").
    pub fn wake(&self) {
        self.thread.unpark();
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
    use verbatim_recording::load::{FramesLog, load_frames};
    use verbatim_recording::memory::Memory;
    use verbatim_recording::recorder::testing::TestLines as _;
    use verbatim_recording::ring::{SLOT_BYTES, ring};
    use verbatim_test_temp::TempFolder;
    use verbatim_win32::section::Section;

    use super::*;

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
        let section = Section::new(2 << 20).unwrap();
        let (sink, store) = ring(section.map().unwrap(), SLOT_BYTES).unwrap();
        let memory = Memory::teeing(id, Box::new(sink), Box::new(store)).unwrap();
        let reader = || RingReader::of(section.map().unwrap()).unwrap();
        let (copier, thread) = Copier::start_copying(reader(), &folder, id).unwrap();
        for us in 0..1000 {
            memory.recorder.clock(us);
        }
        assert_eq!(copier.ended(), None);
        copier.wake();
        drop(copier);
        thread.join().unwrap();
        save_rest(&reader(), &folder, id).unwrap();
        let read = |name: String| std::fs::read(folder.join(name)).unwrap();
        let (file, rest) = (read(frames_file(id)), read(rest_file(id)));
        let FramesLog::Loaded { log, short } = load_frames(id, &file, Some(&rest)).unwrap() else {
            panic!("its start is in");
        };
        assert_eq!(short, None);
        assert_eq!(log.log().lines, memory.log().unwrap().lines);
    }
}
