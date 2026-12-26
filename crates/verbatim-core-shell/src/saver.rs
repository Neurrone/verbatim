//! The saver: the one thread that writes `settings.toml`, whole, each time
//! Core changes it, after NVDA's save (`docs/design/settings-owner.md`).
//!
//! Its first act is the start's file work ([`first_act`]), before it takes any
//! post, and all it keeps of it is what stands as the file ([`Standing`]): a bad
//! file that could not be moved to the backup is never written over. Then it takes everything waiting, writes the newest settings once, and
//! answers each `Finish` it took. Core's thread alone posts to it and never waits
//! for a write, but at Core's exit, for [`Finishing::within`]'s bound. It holds
//! no settings between two writes: each post is the whole file. A panic of it
//! ends Core, as one of any thread does, and the guardian starts Core again.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use verbatim_config::{Disk, Loaded, Settings, first_act};
use verbatim_log::Category;

/// The saver's thread, by name.
const THREAD: &str = "verbatim-settings-saver";

/// What Core's thread posts.
#[derive(Debug)]
enum Message {
    /// Write this, unless a newer one waits.
    Save(Settings),
    /// Answer once everything posted before was taken, and its newest written.
    Finish(Sender<()>),
}

/// The saver's port, which Core's shell holds until the process ends.
#[derive(Debug)]
pub struct Saver(Sender<Message>);

/// The answer to come of [`Saver::finish`].
#[derive(Debug)]
#[must_use = "the exit waits for it"]
pub struct Finishing(Receiver<()>);

impl Saver {
    /// Starts the saver over the settings file in `root` on `disk`, of which
    /// Core's read gave `loaded`.
    ///
    /// # Errors
    ///
    /// The error of a thread that could not start.
    pub fn start(disk: impl Disk, root: PathBuf, loaded: Loaded) -> std::io::Result<Self> {
        let (posts, posted) = channel();
        std::thread::Builder::new()
            .name(THREAD.to_owned())
            .spawn(move || run(disk, &root, loaded, &posted))?;
        Ok(Self(posts))
    }

    /// Hands it the whole settings file to write.
    pub fn save(&self, settings: Settings) {
        self.post(Message::Save(settings));
    }

    /// Asks it to say once all that was posted before is dealt with.
    pub fn finish(&self) -> Finishing {
        let (done, finished) = channel();
        self.post(Message::Finish(done));
        Finishing(finished)
    }

    fn post(&self, message: Message) {
        if self.0.send(message).is_err() {
            verbatim_log::warning!(
                Category::Processes,
                "the settings saver has ended; a change is not saved"
            );
        }
    }
}

impl Finishing {
    /// Whether the saver finished `within` this time.
    #[must_use]
    pub fn within(self, within: Duration) -> bool {
        self.0.recv_timeout(within).is_ok()
    }
}

/// The saver's thread, until its port's other end is dropped.
fn run<D: Disk>(mut disk: D, root: &Path, loaded: Loaded, posted: &Receiver<Message>) {
    let (mut standing, _) = first_act(&mut disk, root, &loaded);
    // The whole file's settings, which nothing here reads again.
    drop(loaded);
    while let Ok(first) = posted.recv() {
        let mut newest = None;
        let mut finished = Vec::new();
        for message in std::iter::once(first).chain(posted.try_iter()) {
            match message {
                Message::Save(settings) => newest = Some(settings),
                Message::Finish(done) => finished.push(done),
            }
        }
        // Not tried again: the next change writes the whole file.
        if let Some(settings) = newest {
            let _ = standing.write(&mut disk, root, &settings);
        }
        for done in finished {
            // Core's exit no longer waits for one past its bound.
            let _ = done.send(());
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use verbatim_config::{ConfigStore, ScriptedDisk};

    use super::*;

    const WAIT: Duration = Duration::from_secs(5);
    const RENAME: &str = "rename settings.toml.tmp settings.toml";

    /// A saver of a disk in memory, for a shell whose file no test reads.
    pub(crate) fn in_memory() -> Saver {
        started(&ScriptedDisk::default(), file())
    }

    fn root() -> PathBuf {
        PathBuf::from("root")
    }

    fn named(locale: &str) -> Settings {
        Settings {
            locale: Some(locale.to_owned()),
            ..Settings::default()
        }
    }

    /// The settings the disk's file holds.
    fn written(disk: &ScriptedDisk) -> Settings {
        let text = disk.text(&root().join(ConfigStore::SETTINGS_FILE));
        let read = Ok(text.expect("a file").into_bytes());
        match Loaded::of(&root(), read) {
            Loaded::File(settings) => settings,
            other => panic!("{other:?}"),
        }
    }

    fn writes(disk: &ScriptedDisk) -> usize {
        disk.calls().iter().filter(|call| *call == RENAME).count()
    }

    fn started(disk: &ScriptedDisk, loaded: Loaded) -> Saver {
        Saver::start(disk.clone(), root(), loaded).unwrap()
    }

    fn file() -> Loaded {
        Loaded::File(Settings::default())
    }

    /// A post never waits for a write under way; those that come meanwhile are
    /// written in one write, the newest, before a finish after them is answered.
    #[test]
    fn what_is_posted_during_a_write_is_written_once_and_newest() {
        let disk = ScriptedDisk::default();
        let saver = started(&disk, file());
        disk.hold(RENAME);
        saver.save(named("one"));
        assert!(disk.came(RENAME, 1));
        saver.save(named("two"));
        saver.save(named("three"));
        let finishing = saver.finish();
        disk.release();
        assert!(finishing.within(WAIT));
        assert_eq!(writes(&disk), 2);
        assert_eq!(written(&disk), named("three"));
    }

    /// A save posted while the defaults are being written lands after them.
    #[test]
    fn a_save_during_the_first_act_is_written_after_it() {
        let disk = ScriptedDisk::default();
        disk.hold(RENAME);
        let saver = started(&disk, Loaded::Missing);
        assert!(disk.came(RENAME, 1));
        saver.save(named("de"));
        let finishing = saver.finish();
        disk.release();
        assert!(finishing.within(WAIT));
        assert_eq!(writes(&disk), 2);
        assert_eq!(written(&disk), named("de"));
    }

    /// A finish taken with a save is answered only once that is written: one a
    /// held write keeps is given up at its bound, so a slow disk never holds
    /// Core's exit past it.
    #[test]
    fn a_finish_taken_with_a_held_save_is_given_up_at_its_bound() {
        let disk = ScriptedDisk::default();
        disk.hold(RENAME);
        let (posts, posted) = channel();
        let saver = Saver(posts);
        // Both wait before the thread starts, so it takes them together.
        saver.save(named("de"));
        let finishing = saver.finish();
        let thread = {
            let disk = disk.clone();
            std::thread::spawn(move || run(disk, &root(), file(), &posted))
        };
        assert!(disk.came(RENAME, 1));
        assert!(!finishing.within(Duration::from_millis(1)));
        disk.release();
        drop(saver);
        thread.join().unwrap();
        assert_eq!(written(&disk), named("de"));
    }

    /// The thread ends once its port's other end is gone, all that was posted
    /// written first; a refused write is one warning and is not tried again,
    /// and the next writes the whole file.
    #[test]
    fn a_refused_write_waits_for_the_next_save_and_the_thread_ends_with_its_port() {
        let disk = ScriptedDisk::default();
        disk.fail(RENAME);
        let (posts, posted) = channel();
        let saver = Saver(posts);
        let run = |posted: Receiver<Message>| {
            let disk = disk.clone();
            std::thread::spawn(move || {
                verbatim_test_log::logged(|| run(disk, &root(), file(), &posted)).1
            })
        };
        let thread = run(posted);
        saver.save(named("one"));
        assert!(saver.finish().within(WAIT));
        // A finish with nothing to save writes nothing.
        assert!(saver.finish().within(WAIT));
        assert_eq!(writes(&disk), 1);
        disk.mend();
        saver.save(named("two"));
        drop(saver);
        let log = thread.join().unwrap();
        assert_eq!(log.len(), 1, "{log:?}");
        assert_eq!(writes(&disk), 2);
        assert_eq!(written(&disk), named("two"));
    }

    /// Says when it is dropped, inside an error of a read.
    #[derive(Debug)]
    struct Probe(#[expect(dead_code, reason = "held, to be dropped")] std::sync::Arc<()>);

    impl std::fmt::Display for Probe {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a probe")
        }
    }

    impl std::error::Error for Probe {}

    /// What was loaded is dropped once the first act is done, not held for the
    /// thread's life; a file it could not keep is still kept before a save
    /// replaces it, and until then nothing is written.
    #[test]
    fn the_first_act_leaves_only_what_stands() {
        const KEEP: &str = "rename settings.toml settings.toml.corrupted.bak";
        let disk = ScriptedDisk::default();
        disk.put(&root().join(ConfigStore::SETTINGS_FILE), "held");
        disk.fail(KEEP);
        let held = std::sync::Arc::new(());
        let read = Err(std::io::Error::other(Probe(held.clone())));
        let saver = started(&disk, Loaded::of(&root(), read));
        saver.save(named("one"));
        assert!(saver.finish().within(WAIT));
        assert_eq!(std::sync::Arc::strong_count(&held), 1);
        assert_eq!(disk.calls(), [KEEP, "make themes", KEEP]);
        disk.mend();
        saver.save(named("two"));
        assert!(saver.finish().within(WAIT));
        assert_eq!(written(&disk), named("two"));
        let backup = disk.text(&root().join(ConfigStore::BACKUP_FILE));
        assert_eq!(backup.as_deref(), Some("held"));
    }
}
