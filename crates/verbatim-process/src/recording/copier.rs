//! The copier: the thread that copies this process's ring to its file while
//! it records (`docs/design/recording-by-copying-the-ring.md`, "When the
//! copier looks"). Used by tests only so far.
//!
//! It wakes by itself every [`EVERY`], and no writer wakes it, waits for it
//! or shares a lock with it: it is made from the ring's words alone. It runs
//! at normal priority, since below it a busy machine could starve it until the
//! ring fills. It logs a warning or below, since an error logged in Core posts
//! an item, whose line takes the recorder's lock. It catches no panic, so one
//! ends Core or a reader as a panic on any thread that does not catch does
//! ([`crate::panics`]). In the guardian, whose hook only writes the panic's
//! line, it ends this thread alone, and [`Copier::ended`] says so only once
//! the ring has lapped what was copied.

use std::fs::File;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::thread::{self, JoinHandle};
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
    /// Never waited for by the process: its write may be stuck.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "a test alone waits for it, until a reader wakes it as it ends"
        )
    )]
    thread: JoinHandle<()>,
}

impl<W: AsRef<[AtomicU64]> + Send + Sync + 'static> Copier<W> {
    /// Starts copying `ring`, which holds `log`, from its newest frame on into
    /// the folder `logs`.
    ///
    /// # Errors
    ///
    /// The thread could not be started.
    pub fn start(ring: RingReader<W>, logs: &Path, log: LogId) -> std::io::Result<Self> {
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
        Ok(Self { copying, thread })
    }

    /// Why the copying ended, or `None` while it goes on: a few loads, with no
    /// lock ([`Copying::ended`]).
    #[must_use]
    pub fn ended(&self) -> Option<Ended> {
        self.copying.ended()
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use verbatim_recording::copying::{Rest, rest_file, save_rest};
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
    /// got, the two files are the whole log. A second copier into the same
    /// folder ends, its name taken.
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
        let copier = Copier::start(reader(), &folder, id).unwrap();
        for us in 0..1000 {
            memory.recorder.clock(us);
        }
        assert_eq!(copier.ended(), None);
        let Copier { copying, thread } = copier;
        drop(copying);
        thread.thread().unpark();
        thread.join().unwrap();
        assert_eq!(save_rest(&reader(), &folder, id).unwrap(), Rest::Saved);
        let read = |name: String| std::fs::read(folder.join(name)).unwrap();
        let (file, rest) = (read(frames_file(id)), read(rest_file(id)));
        let FramesLog::Loaded { log, short } = load_frames(id, &file, Some(&rest)).unwrap() else {
            panic!("its start is in");
        };
        assert_eq!(short, None);
        assert_eq!(log.log().lines, memory.log().unwrap().lines);

        let second = Copier::start(reader(), &folder, id).unwrap();
        let Copier { copying, thread } = second;
        thread.join().unwrap();
        assert!(matches!(copying.ended(), Some(Ended::File(_))));
    }
}
