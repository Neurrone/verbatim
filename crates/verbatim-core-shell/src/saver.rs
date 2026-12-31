//! The saver: the one thread that writes `settings.toml`, whole, each time
//! Core changes it, after NVDA's save
//! (`books/dev/src/explanation/design/settings.md`).
//!
//! Its first act is the start's file work ([`first_act`]), before it takes any
//! post, and all it keeps of it is what stands as the file ([`Standing`](verbatim_config::Standing)): one
//! Verbatim never read is moved to the backup before anything is written there.
//! Then it takes everything waiting, writes the newest settings once, tells Core
//! what became of that where a change of the settings dialog, or the command that
//! saves them, waits for it, and answers each `Finish` it took. What each act on the disk came to is written
//! in the recording as the thread learns it ([`FileAct`]), before that answer, so
//! that Core's clean exit, which waits for the answer, has every line in its log. Core's thread alone posts to it and never waits
//! for a write, but at Core's exit, for [`Finishing::within`]'s bound. It holds
//! no settings between two writes: each post is the whole file. A panic of it
//! ends Core, as one of any thread does, and the guardian starts Core again.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use crate::shell::{Item, OutsideInbox};
use verbatim_config::dialog::{SaveOutcome, WaitingKeep};
use verbatim_config::{Disk, FirstAct, Loaded, Settings, Write, Written, first_act};
use verbatim_core::Posted;
use verbatim_log::Category;
use verbatim_protocol::peer::NonEmpty;
use verbatim_recording::recorder::route::Route;
use verbatim_recording::recorder::{Carrier, HandOff, Hands as _, Recorder, carrier};
use verbatim_windows_calls::api::OutsideCall;

/// The saver's thread, by name.
const THREAD: &str = "verbatim-settings-saver";

/// What Core's thread posts.
#[derive(Debug)]
enum Message {
    /// Write this, unless a newer one waits, and tell what waits for it.
    Save(Box<Settings>, Option<Waits>),
    /// Answer once everything posted before was taken, and its newest written.
    Finish(Sender<()>),
}

/// A change of the settings dialog, or a command, that waits for its save, and Core's
/// inbox, where [`Posted::Saved`] tells what became of it.
#[derive(Debug)]
pub struct Waits {
    keep: WaitingKeep,
    core: OutsideInbox,
}

impl Waits {
    /// `keep` waits, and `core` is told.
    #[must_use]
    pub const fn new(keep: WaitingKeep, core: OutsideInbox) -> Self {
        Self { keep, core }
    }
}

/// What a file act came to, as its line holds it. Core decides nothing by it and
/// the replay, which does not run the saver, judges none: it is there for whoever
/// debugs by the recording, which otherwise says that Core had a file written, and
/// not whether it was.
#[derive(Debug, serde::Serialize)]
enum FileAct {
    /// The start's file work.
    First(FirstAct),
    /// A save, of the newest of what waited.
    Save(Write),
}

impl HandOff for FileAct {
    fn route(&self) -> Route {
        Route::SaverDid
    }
}

/// Why `write` did not leave the file holding its settings, if it did not.
fn unwritten(write: &Write) -> Result<(), String> {
    match &write.came_to {
        Written::Whole { .. } => Ok(()),
        Written::Failed { error, .. } => Err(error.to_string()),
        Written::Unkept(error) => Err(error.to_string()),
    }
}

/// What of the start's file work failed first, if any did.
fn undone(first: &FirstAct) -> Result<(), String> {
    first.defaults.as_ref().map_or(Ok(()), unwritten)?;
    first
        .themes
        .as_ref()
        .map_or_else(|error| Err(error.to_string()), |()| Ok(()))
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
    /// Core's read gave `loaded`, writing what each file act came to through
    /// `recorder`.
    ///
    /// # Errors
    ///
    /// The error of a thread that could not start.
    pub fn start(
        disk: impl Disk,
        root: PathBuf,
        loaded: Loaded,
        recorder: &'static Recorder,
    ) -> std::io::Result<Self> {
        let (posts, posted) = channel();
        std::thread::Builder::new()
            .name(THREAD.to_owned())
            .spawn(move || run(disk, &root, loaded, &posted, recorder))?;
        Ok(Self(posts))
    }

    /// Hands it the whole settings file to write, for `waits` if a change of the
    /// settings dialog, or a command, waits for that.
    pub fn save(&self, settings: Settings, waits: Option<Waits>) {
        self.post(Message::Save(Box::new(settings), waits));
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
fn run<D: Disk>(
    mut disk: D,
    root: &Path,
    loaded: Loaded,
    posted: &Receiver<Message>,
    recorder: &'static Recorder,
) {
    let lines = Carrier::<carrier::Inbox>::of(recorder);
    let outside = Carrier::<carrier::Outside>::of(recorder);
    let (mut standing, first) = outside.judged(
        OutsideCall::WriteSettings,
        || first_act(&mut disk, root, &loaded),
        |(_, first)| undone(first),
    );
    // No thread takes a line of these.
    let _ = lines.send(FileAct::First(first));
    // The whole file's settings, which nothing here reads again.
    drop(loaded);
    while let Ok(first) = posted.recv() {
        let mut newest = None;
        let mut waiting = Vec::new();
        let mut finished = Vec::new();
        for message in std::iter::once(first).chain(posted.try_iter()) {
            match message {
                Message::Save(settings, waits) => {
                    newest = Some(settings);
                    waiting.extend(waits);
                }
                Message::Finish(done) => finished.push(done),
            }
        }
        // Not tried again: the next change writes the whole file.
        if let Some(settings) = newest {
            let write = outside.judged(
                OutsideCall::WriteSettings,
                || standing.write(&mut disk, root, *settings),
                unwritten,
            );
            let written = write.outcome();
            let _ = lines.send(FileAct::Save(write));
            tell(waiting, written);
        }
        for done in finished {
            // Core's exit no longer waits for one past its bound.
            let _ = done.send(());
        }
    }
}

/// Tells Core in one item what became of the write that all of `waiting` waited
/// for.
fn tell(waiting: Vec<Waits>, written: SaveOutcome) {
    let mut waiting = waiting.into_iter();
    let Some(Waits { keep, core }) = waiting.next() else {
        return;
    };
    let keeps = NonEmpty::of(keep, waiting.map(|waits| waits.keep));
    core.send(Item::Posted(Posted::Saved { keeps, written }));
}

#[cfg(test)]
pub(crate) mod tests {
    use verbatim_config::dialog::{ChangeNumber, SaveFailure};
    use verbatim_config::{ConfigStore, ScriptedDisk};
    use verbatim_live::core_shell::door::link::{RootPort, Woke};
    use verbatim_recording::line::{Kind, Sent};
    use verbatim_recording::recorder::testing::TestLines;
    use verbatim_recording::recorder::unrecorded;

    use super::*;
    use crate::shell::{CoreInbox, ToCore};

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
            Loaded::File(read) => read.settings,
            other => panic!("{other:?}"),
        }
    }

    fn writes(disk: &ScriptedDisk) -> usize {
        disk.calls().iter().filter(|call| *call == RENAME).count()
    }

    fn started(disk: &ScriptedDisk, loaded: Loaded) -> Saver {
        Saver::start(disk.clone(), root(), loaded, unrecorded()).unwrap()
    }

    fn file() -> Loaded {
        Loaded::File(Settings::default().into())
    }

    /// A post never waits for a write under way; those that come meanwhile are
    /// written in one write, the newest, before a finish after them is answered.
    #[test]
    fn what_is_posted_during_a_write_is_written_once_and_newest() {
        let disk = ScriptedDisk::default();
        let saver = started(&disk, file());
        disk.hold(RENAME);
        saver.save(named("one"), None);
        assert!(disk.came(RENAME, 1));
        saver.save(named("two"), None);
        saver.save(named("three"), None);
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
        saver.save(named("de"), None);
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
        saver.save(named("de"), None);
        let finishing = saver.finish();
        let thread = {
            let disk = disk.clone();
            std::thread::spawn(move || {
                run(disk, &root(), file(), &posted, unrecorded());
            })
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
                verbatim_test_log::logged(|| {
                    run(disk, &root(), file(), &posted, unrecorded());
                })
                .1
            })
        };
        let thread = run(posted);
        saver.save(named("one"), None);
        assert!(saver.finish().within(WAIT));
        // A finish with nothing to save writes nothing.
        assert!(saver.finish().within(WAIT));
        assert_eq!(writes(&disk), 1);
        disk.mend();
        saver.save(named("two"), None);
        drop(saver);
        let log = thread.join().unwrap();
        assert_eq!(log.len(), 1, "{log:?}");
        assert_eq!(writes(&disk), 2);
        assert_eq!(written(&disk), named("two"));
    }

    /// Core's port, with what a save hands the saver for each change of the dialog.
    struct Core {
        port: RootPort<ToCore>,
        inbox: OutsideInbox,
    }

    impl Core {
        fn new() -> Self {
            let port = RootPort::<ToCore>::new().expect("Core's port");
            let inbox = CoreInbox::new(port.inbox(), unrecorded()).outside();
            Self { port, inbox }
        }

        fn waits(&self, keep: u64) -> Waits {
            let keep = ChangeNumber(std::num::NonZeroU64::new(keep).unwrap());
            Waits::new(WaitingKeep::Whole(keep), self.inbox.clone())
        }

        /// The next word of the saver's: which changes, and what became of them.
        fn told(&mut self) -> (Vec<u64>, SaveOutcome) {
            let Woke::Item(ToCore::Item(item)) = self.port.wait(Some(WAIT)).expect("a wait") else {
                panic!("no word of the saver's came");
            };
            let Item::Posted(Posted::Saved { keeps, written }) =
                TestLines::take(unrecorded(), item)
            else {
                panic!("another item came");
            };
            let numbers = Vec::from(keeps).into_iter().map(|kept| match kept {
                WaitingKeep::Whole(number) => number.0.get(),
                WaitingKeep::ButDevice { .. } => panic!("no test refuses a device"),
                WaitingKeep::Command(command) => panic!("no test sends {command:?}"),
            });
            (numbers.collect(), written)
        }
    }

    /// Three changes that one write covers are all told of in one word, and
    /// those of a later write in its own. A save that no change waits for is
    /// told to nobody.
    #[test]
    fn every_change_a_write_covers_is_told_of_once() {
        let disk = ScriptedDisk::default();
        let mut core = Core::new();
        let saver = started(&disk, file());
        disk.hold(RENAME);
        saver.save(named("one"), None);
        assert!(disk.came(RENAME, 1));
        saver.save(named("two"), Some(core.waits(7)));
        saver.save(named("three"), Some(core.waits(9)));
        saver.save(named("four"), None);
        saver.save(named("five"), Some(core.waits(8)));
        disk.release();
        assert_eq!(core.told(), (vec![7, 9, 8], SaveOutcome::Written));
        assert_eq!(writes(&disk), 2);
        assert_eq!(written(&disk), named("five"));
        saver.save(named("six"), Some(core.waits(10)));
        assert_eq!(core.told(), (vec![10], SaveOutcome::Written));
    }

    /// Each step of a write, once refused, is told as not written, and so is a
    /// save that a file never read stands in the way of, each with its cause; the
    /// next is written.
    #[test]
    fn a_save_refused_at_any_step_is_told_as_not_written() {
        const KEEP: &str = "rename settings.toml settings.toml.corrupted.bak";
        let disk = ScriptedDisk::default();
        let saver = started(&disk, file());
        assert!(saver.finish().within(WAIT));
        let before = disk.calls().len();
        saver.save(named("one"), None);
        assert!(saver.finish().within(WAIT));
        let steps = disk.calls().split_off(before);
        assert!(steps.contains(&RENAME.to_owned()), "{steps:?}");
        let unread: fn() -> Loaded = || Loaded::of(&root(), Ok(b"not = [valid".to_vec()));
        let known = steps
            .iter()
            .map(|step| (step.as_str(), file as fn() -> Loaded));
        let steps = known.chain([(KEEP, unread)]);
        // A file another program holds, and a full disk.
        let causes = [(32, SaveFailure::Denied), (112, SaveFailure::Other)];
        let each = steps.flat_map(|step| causes.map(|cause| (step, cause)));
        for ((step, loaded), (code, cause)) in each {
            let disk = ScriptedDisk::default();
            disk.put(&root().join(ConfigStore::SETTINGS_FILE), "held");
            disk.fail_with(step, code);
            let mut core = Core::new();
            let saver = started(&disk, loaded());
            saver.save(named("one"), Some(core.waits(1)));
            assert_eq!(core.told(), (vec![1], SaveOutcome::Failed(cause)), "{step}");
            disk.mend();
            saver.save(named("two"), Some(core.waits(2)));
            assert_eq!(core.told(), (vec![2], SaveOutcome::Written), "{step}");
            assert_eq!(written(&disk), named("two"));
        }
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
        saver.save(named("one"), None);
        assert!(saver.finish().within(WAIT));
        assert_eq!(std::sync::Arc::strong_count(&held), 1);
        assert_eq!(disk.calls(), [KEEP, "make themes", KEEP]);
        disk.mend();
        saver.save(named("two"), None);
        assert!(saver.finish().within(WAIT));
        assert_eq!(written(&disk), named("two"));
        let backup = disk.text(&root().join(ConfigStore::BACKUP_FILE));
        assert_eq!(backup.as_deref(), Some("held"));
    }

    /// The content of every line the saver writes over `disk`, of whose read
    /// Core got `loaded`, by the time a finish after `saves` is answered.
    fn recorded(
        disk: &ScriptedDisk,
        loaded: Loaded,
        saves: Vec<Settings>,
    ) -> Vec<serde_json::Value> {
        let log = verbatim_recording::ids::LogId::Core {
            generation: std::num::NonZeroU32::MIN,
            pid: std::num::NonZeroU32::MIN,
        };
        let memory = verbatim_recording::memory::Memory::start(log).unwrap();
        let saver = Saver::start(disk.clone(), root(), loaded, memory.recorder).unwrap();
        for settings in saves {
            saver.save(settings, None);
            assert!(saver.finish().within(WAIT));
        }
        assert!(saver.finish().within(WAIT));
        let lines = memory.log().unwrap().lines;
        let sent = lines.iter().filter_map(|line| match &line.line.kind {
            Kind::Send(Sent::Hand { route, item }) if *route == Route::SaverDid => {
                Some(serde_json::from_str(item.text()).unwrap())
            }
            _ => None,
        });
        sent.collect()
    }

    /// What each file act came to is in the recording before a finish after it
    /// is answered: the first act's, that nothing was to do or what was written,
    /// and each save's, with the settings and the backup or the error.
    #[test]
    fn what_each_file_act_came_to_is_recorded() {
        use serde_json::json;
        const KEEP: &str = "rename settings.toml settings.toml.corrupted.bak";
        let denied = std::io::Error::from_raw_os_error(5).to_string();
        let defaults = Settings::default();
        let first = |defaults: serde_json::Value, themes: serde_json::Value| json!({"First": {"defaults": defaults, "themes": themes}});
        let whole = |settings: &Settings, backup: Option<&str>| json!({"settings": settings, "came_to": {"Whole": {"backup": backup}}});
        let made = || json!({"Ok": null});

        let disk = ScriptedDisk::default();
        let one = named("one");
        let lines = recorded(&disk, file(), vec![one.clone()]);
        let save = json!({"Save": whole(&one, None)});
        assert_eq!(lines, [first(json!(null), made()), save]);

        let empty = ScriptedDisk::default();
        empty.fail("make themes");
        let lines = recorded(&empty, Loaded::Missing, Vec::new());
        assert_eq!(
            lines,
            [first(whole(&defaults, None), json!({"Err": denied}))]
        );

        let bad = || Loaded::of(&root(), Ok(b"not = [valid".to_vec()));
        let lines = recorded(&disk, bad(), Vec::new());
        let backup = Some(ConfigStore::BACKUP_FILE);
        assert_eq!(lines, [first(whole(&defaults, backup), made())]);

        disk.fail(KEEP);
        let lines = recorded(&disk, bad(), vec![one.clone()]);
        let unkept =
            |settings: &Settings| json!({"settings": settings, "came_to": {"Unkept": denied}});
        let save = json!({"Save": unkept(&one)});
        assert_eq!(lines, [first(unkept(&defaults), made()), save]);

        disk.mend();
        disk.fail(RENAME);
        let lines = recorded(&disk, file(), vec![one.clone()]);
        let failed = &lines[1]["Save"]["came_to"]["Failed"];
        assert_eq!(failed["backup"], json!(null));
        assert!(
            failed["error"].as_str().unwrap().ends_with(&denied),
            "{failed}"
        );
    }
}
