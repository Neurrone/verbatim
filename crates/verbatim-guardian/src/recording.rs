//! The guardian's part of a recording, from a launch's `--record` or a request
//! of Core's: its one state, the folder's take, the copying of the guardian's own
//! log, the recording process, and what it reads of that process as a Core
//! starts (`books/dev/src/explanation/design/copying-the-ring.md`, "The
//! states").

use std::io;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc::channel;
use std::time::Duration;

use verbatim_log::{self as log, Category};
use verbatim_process::ExitRead;
use verbatim_process::crash::DumpWriter;
use verbatim_process::guardian::job::ProcessHandle;
use verbatim_process::guardian::requests::Asked;
use verbatim_process::guardian::window::unbiased_now;
use verbatim_process::recording::args::{
    GenerationRecording, Record, Recorded, RecordingLevel, check_folder,
};
use verbatim_process::recording::copier::Copier;
use verbatim_process::recording::link::RecorderLink;
use verbatim_process::recording::start::{Build, Starting, start_over};
use verbatim_process::signal::Signal;
use verbatim_protocol::peer::end::ENDED_BY_GUARDIAN;
use verbatim_protocol::peer::recording::{Named, ShortLog, Started, Stopped, VideoOf};
use verbatim_recording::account::{ACCOUNT, Account, LogOutcome, Logs, Skipped};
use verbatim_recording::copying::{LOGS, Rest, stop_saved};
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Apartment, ExitLine, Got};
use verbatim_recording::recorder::{Carrier, GuardianLines as _, Recorder, carrier};
use verbatim_recording::ring::RingReader;
use verbatim_win32::threads::MayBlock;

use crate::lines::Observed;
use crate::logic::start_within;

/// The recording process's executable, beside the guardian's.
const RECORDER: &str = "verbatim-recorder.exe";

/// How long the guardian waits for the recording process's `ready`, from when
/// that process exists ([`start_within`]): the token's
/// creation with its margin at `detailed`, and the first frame's 30 s with 5 s of
/// margin at `video`.
const fn ready_limit(level: RecordingLevel) -> Duration {
    match level {
        RecordingLevel::Detailed => Duration::from_secs(5),
        RecordingLevel::Video => Duration::from_secs(35),
    }
}

/// How long the next Core's start waits to learn whether the dead one had begun
/// a stop: a look for one file, which takes well under a millisecond on a disk
/// that answers. Speech waits for it, so a disk that stands still leaves the
/// recording going on instead.
const STOP_LOOK_LIMIT: Duration = Duration::from_secs(1);

/// How long the dump thread has the guardian's copier look once more before it saves
/// the guardian's rest: half of what the guardian's exit waits for rests, so that a
/// slow look leaves time for the rest.
const COPIED_WITHIN: Duration = Duration::from_millis(500);

/// The memory of the guardian's ring: half is panic slots.
const RING_BYTES: usize = 1 << 20;

/// The memory the guardian's ring is in, which no other process maps.
type Words = Arc<[AtomicU64]>;

/// What the guardian records with, for its whole run: its own log, always
/// written to its ring, and the recording that is copied to, if one runs.
#[derive(Debug)]
pub struct GuardianRecording {
    /// The recording process's executable.
    exe: PathBuf,
    /// The guardian's own recorder, as its start handed it.
    log: &'static Recorder,
    /// The memory of its ring.
    ring: Arc<[AtomicU64]>,
    state: State,
}

/// Whether a recording runs.
#[derive(Debug)]
enum State {
    /// None does.
    Off,
    /// One is being made, whose recording process is not ready yet.
    Preparing { recording: Recording, asker: Asker },
    /// One runs. Each Core started meanwhile records from its start.
    On(Recording),
}

/// Who asked for the recording being made.
#[derive(Debug)]
enum Asker {
    /// The launch, whose first Core waits for it.
    Launch,
    /// Core.
    Core(Asked<Started>),
}

/// A recording.
#[derive(Debug)]
pub struct Recording {
    /// The folder, taken.
    folder: PathBuf,
    level: RecordingLevel,
    /// The recording process; none where it could not start or has ended.
    recorder: Option<RecorderProcess>,
    /// What copies the guardian's own ring, which its own memory holds, since no
    /// parent makes it a section; none where it could not start.
    copier: Option<Copier<Words>>,
}

/// The recording process, not known to have ended.
#[derive(Debug)]
struct RecorderProcess {
    process: ProcessHandle,
    pid: NonZeroU32,
    /// Its events.
    link: RecorderLink,
    /// When its `ready` is waited for no longer.
    due: Duration,
}

/// Tells the recording process that every log's rest is saved, by its drop, so
/// that a stop is sealed though the work before it could not run.
struct Told(RecorderLink);

impl Drop for Told {
    fn drop(&mut self) {
        if let Err(error) = self.0.stop.set() {
            log::defect!(Category::Recording, %error, "the recording process could not be told of the stop");
        }
    }
}

/// Starts the guardian's recorder, and prepares the recording of `record`; a
/// folder that cannot be taken leaves recording off, logged.
pub fn start(record: Record, own_folder: &Path) -> GuardianRecording {
    let exe = own_folder.join(RECORDER);
    let taken = match record {
        Record::Off => None,
        Record::On { level, folder } => match take(&folder) {
            Ok(()) => Some((level, folder)),
            Err(error) => {
                log::warning!(
                    Category::Recording,
                    folder = %folder.display(), %error, "the recording's folder was not taken; Verbatim runs unrecorded"
                );
                None
            }
        },
    };
    let ring: Words = (0..RING_BYTES / 8).map(|_| AtomicU64::new(0)).collect();
    let (log, copier) = start_over(
        || Ok(Arc::clone(&ring)),
        taken.as_ref().map(|(_, folder)| folder.as_path()),
        LogId::Guardian,
        Build {
            commit: env!("VERBATIM_COMMIT"),
            profile: Build::profile(),
        },
        Starting {
            role: "guardian launch",
            apartment: Apartment::None,
            // No replay runs the guardian.
            start: verbatim_recording::start::Start::Unreplayed,
        },
    );
    let state = match taken {
        None => State::Off,
        Some((level, folder)) => State::Preparing {
            recording: Recording {
                recorder: start_recorder(&exe, &folder, level),
                folder,
                level,
                copier,
            },
            asker: Asker::Launch,
        },
    };
    GuardianRecording {
        exe,
        log,
        ring,
        state,
    }
}

/// Starts the recording process `exe` over `folder` at `level`; none, logged,
/// where it cannot be.
fn start_recorder(exe: &Path, folder: &Path, level: RecordingLevel) -> Option<RecorderProcess> {
    let started = RecorderLink::new().and_then(|link| {
        let start = || link.start(exe, folder, level);
        let ((process, pid), due) = start_within(ready_limit(level), start, unbiased_now)?;
        let pid = NonZeroU32::new(pid).ok_or_else(|| io::Error::other("its id reads as 0"))?;
        Ok(RecorderProcess {
            process,
            pid,
            link,
            due,
        })
    });
    match started {
        Ok(recorder) => {
            log::info!(
                Category::Recording,
                pid = recorder.pid,
                ?level,
                "the recording process started"
            );
            Some(recorder)
        }
        Err(error) => {
            log::warning!(
                Category::Recording,
                %error, exe = %exe.display(), "the recording process could not start"
            );
            None
        }
    }
}

/// Takes `folder`, found empty or missing: makes it, and in it the logs' folder
/// new.
fn take(folder: &Path) -> io::Result<()> {
    match std::fs::create_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        made => made?,
    }
    std::fs::create_dir(folder.join(LOGS))
}

impl Recording {
    /// What a Core started now records and says: the recording process's `ready`
    /// and, at `video`, `video_running`.
    fn recorded(&self) -> Recorded {
        match &self.recorder {
            Some(RecorderProcess { link, .. }) if link.ready.is_set() => match self.level {
                RecordingLevel::Detailed => Recorded::Detailed,
                RecordingLevel::Video if link.video_running.is_set() => Recorded::Video,
                RecordingLevel::Video => Recorded::VideoFailed,
            },
            Some(_) | None => Recorded::RecorderFailed,
        }
    }

    /// Writes the recording process's exit to `log`, the first time its handle is
    /// read signalled.
    fn read_exit(&mut self, log: &'static Recorder) {
        let Some(RecorderProcess { process, pid, .. }) = &self.recorder else {
            return;
        };
        match process.exit() {
            ExitRead::Running => return,
            ExitRead::Exited(code) => {
                log::warning!(
                    Category::Recording,
                    pid = *pid,
                    code,
                    "the recording process has exited"
                );
                write_exit(Carrier::of(log), *pid, process, code);
            }
            ExitRead::Unread(error) => log::warning!(
                Category::Recording,
                pid = *pid, %error, "the recording process has exited; its code is unread"
            ),
            // Not known to have exited: judged again at the next read.
            ExitRead::WaitFailed(error) => {
                log::warning!(
                    Category::Recording,
                    pid = *pid, %error, "whether the recording process has exited is unread"
                );
                return;
            }
        }
        self.recorder = None;
    }

    /// Ends a recording that never ran, its recording process with it. Its folder
    /// keeps what was made in it.
    fn withdraw(self) {
        if let Some(RecorderProcess { process, .. }) = &self.recorder
            && let Err(error) = process.terminate(ENDED_BY_GUARDIAN)
        {
            log::warning!(
                Category::Recording,
                %error, "the recording process of a recording that never ran could not be ended"
            );
        }
        log::info!(Category::Recording, folder = %self.folder.display(), "a recording's start is withdrawn");
    }

    /// Ends a recording that was stopped, every other log's rest saved or sent to
    /// `dumps`: the guardian's own is saved after them there, and its recording
    /// process then told to seal. A Core that `asked` is answered once it has
    /// ended, by a thread that waits for it (Dickson, 2026-12-22), which the
    /// guardian's exit abandons.
    pub fn seal(self, dumps: &mut DumpWriter, asked: Option<Asked<Stopped>>) {
        let Self {
            folder,
            recorder,
            copier,
            ..
        } = self;
        let recorder = recorder.map(|RecorderProcess { process, link, .. }| (process, Told(link)));
        let (process, told) = recorder.unzip();
        let logs = folder.join(LOGS);
        dumps.save_rest(LogId::Guardian, move || {
            let _told = told;
            let copier = copier.ok_or_else(|| io::Error::other("its copier could not start"))?;
            copier.save_rest(COPIED_WITHIN, &logs, LogId::Guardian, Rest::Stopped)
        });
        let Some(asked) = asked else { return };
        let Some(process) = process else {
            asked.answer(unsealed(&folder, "its recording process had ended"));
            return;
        };
        let answered = MayBlock::spawn("verbatim-sealing", move |thread| {
            asked.answer_and_wait(sealed(&process, &folder), thread);
        });
        if let Err(error) = answered {
            log::defect!(Category::Recording, %error, "no thread waits for the recording's seal");
        }
    }
}

/// What a stop is answered with, once `recorder` has sealed the recording in
/// `folder`: however long that takes.
fn sealed(recorder: &ProcessHandle, folder: &Path) -> Stopped {
    if let Err(error) = recorder.wait_exit(Duration::MAX) {
        return unsealed(
            folder,
            &format!("its recording process cannot be waited for: {error}"),
        );
    }
    let exit = recorder.exit();
    let account = account(folder).map(|account| {
        let video = account.video_faults().into_iter();
        let video =
            video.map(|Skipped { entry, why }| Named::Lacking(ShortLog { log: entry, why }));
        (video.collect::<Vec<_>>(), account)
    });
    match (account, exit) {
        (Ok((video, account)), exit) => match (account.unsealed(folder), account.logs) {
            (Some(why), _) => Stopped::Unsealed(why),
            (None, Logs::Finished { logs, .. }) => {
                let logs = logs.iter().filter_map(faulty);
                Stopped::Sealed(logs.chain(video).collect())
            }
            (None, _) => unsealed(folder, &format!("its recording process ended: {exit:?}")),
        },
        (Err(why), exit) => unsealed(
            folder,
            &format!("its recording process ended: {exit:?}, and its account was not read: {why}"),
        ),
    }
}

/// What a stop is answered with where its recording is not sealed.
fn unsealed(folder: &Path, why: &str) -> Stopped {
    Stopped::Unsealed(format!(
        "the recording was not sealed: {why}. {} keeps every file; verbatim-recorder --finalize seals it",
        folder.display()
    ))
}

/// The account in `folder`.
fn account(folder: &Path) -> io::Result<Account> {
    let read = std::fs::read(folder.join(ACCOUNT))?;
    serde_json::from_slice(&read).map_err(io::Error::from)
}

/// The log `outcome` is of, where it is at fault.
fn faulty(outcome: &LogOutcome) -> Option<Named> {
    let log = outcome.log.clone();
    let short = outcome.fault().map(|why| ShortLog { log, why })?;
    Some(if outcome.whole() {
        Named::Whole(short)
    } else {
        Named::Lacking(short)
    })
}

/// What `look` gives within `bound`; none, logged, where it has not by then, as
/// on a disk that stands still, or fails.
fn within(
    bound: Duration,
    look: impl FnOnce() -> io::Result<bool> + Send + 'static,
) -> Option<bool> {
    let (found, looked) = channel();
    let look = MayBlock::spawn("verbatim-stop-look", move |_| {
        // One that no longer waits is gone.
        let _ = found.send(look());
    });
    let looked = look.and_then(|_thread| (looked.recv_timeout(bound)).map_err(io::Error::other)?);
    looked
        .map_err(|error| {
            log::warning!(
                Category::Recording,
                %error, "whether the ended Core had begun a stop is unread; the recording goes on"
            );
        })
        .ok()
}

impl GuardianRecording {
    /// The guardian's recorder: the one its start handed out.
    pub const fn log(&self) -> &'static Recorder {
        self.log
    }

    /// What writes the guardian's own lines.
    pub fn lines(&self) -> Carrier<carrier::Guardian> {
        Carrier::of(self.log)
    }

    /// Writes a `guardian` line, built only while the guardian records. It gives
    /// nothing back, since nothing is decided from it.
    pub fn observe(&self, line: impl FnOnce() -> Observed) {
        self.lines().observed(|| line().recorded());
    }

    /// The recording made or being made.
    const fn held(&mut self) -> Option<&mut Recording> {
        match &mut self.state {
            State::Preparing { recording, .. } | State::On(recording) => Some(recording),
            State::Off => None,
        }
    }

    /// The recording that runs.
    const fn running(&self) -> Option<&Recording> {
        match &self.state {
            State::On(recording) => Some(recording),
            State::Off | State::Preparing { .. } => None,
        }
    }

    /// The folder of the recording that runs, which a dead Core's dump and its
    /// ring's rest go to; none where none does.
    pub fn folder(&self) -> Option<&Path> {
        self.running().map(|recording| recording.folder.as_path())
    }

    /// What saves the rest of the guardian's own ring as it exits, once it has
    /// quit recording; none when it does not record.
    pub fn own_rest(&mut self) -> Option<impl FnOnce() -> io::Result<()> + Send + 'static + use<>> {
        let recording = self.held()?;
        let copier = recording.copier.take()?;
        let logs = recording.folder.join(LOGS);
        Some(move || copier.save_rest(COPIED_WITHIN, &logs, LogId::Guardian, Rest::Ended))
    }

    /// The recording process of one being made, by its handle and its `ready`, and
    /// when it is waited for no longer.
    pub fn preparing(&self) -> Option<(Duration, &ProcessHandle, &Signal)> {
        match &self.state {
            State::Preparing { recording, .. } => {
                let recorder = recording.recorder.as_ref()?;
                Some((recorder.due, &recorder.process, &recorder.link.ready))
            }
            State::Off | State::On(_) => None,
        }
    }

    /// Prepares the recording Core `asked` for, refusing at once what cannot be
    /// had. Whether the guardian's own log is copied from here on.
    pub fn prepare(
        &mut self,
        level: RecordingLevel,
        folder: String,
        asked: Asked<Started>,
    ) -> bool {
        match self.make(level, PathBuf::from(folder)) {
            Ok(recording) => {
                self.state = State::Preparing {
                    recording,
                    asker: Asker::Core(asked),
                };
                true
            }
            Err(why) => {
                asked.answer(Started::Refused(why));
                false
            }
        }
    }

    /// Takes `folder`, copies the guardian's log to it and starts the recording
    /// process.
    fn make(&self, level: RecordingLevel, folder: PathBuf) -> Result<Recording, String> {
        match &self.state {
            State::Off => {}
            State::Preparing { .. } | State::On(_) => {
                return Err("a recording runs already".to_owned());
            }
        }
        if !folder.is_absolute() {
            return Err(format!("{} is not absolute", folder.display()));
        }
        check_folder(&folder).map_err(|refused| refused.to_string())?;
        take(&folder)
            .map_err(|error| format!("{} could not be made: {error}", folder.display()))?;
        let copier = RingReader::of(Arc::clone(&self.ring)).and_then(|ring| {
            Copier::start(ring, &folder.join(LOGS), LogId::Guardian)
                .map_err(|error| error.to_string())
        });
        let copier = copier.map_err(|why| format!("the guardian's log cannot be copied: {why}"))?;
        let recorder = start_recorder(&self.exe, &folder, level)
            .ok_or("the recording process could not start")?;
        Ok(Recording {
            folder,
            level,
            recorder: Some(recorder),
            copier: Some(copier),
        })
    }

    /// Moves a recording being made: on once its recording process is ready, or
    /// has ended or is late where the launch asked for it, each process's log then
    /// still sealed by `--finalize`; refused where Core did. Whether none is being
    /// made any longer.
    pub fn prepared(&mut self, now: Duration) -> bool {
        let (mut recording, asker) = match std::mem::replace(&mut self.state, State::Off) {
            State::Preparing { recording, asker } => (recording, asker),
            state @ (State::Off | State::On(_)) => {
                self.state = state;
                return true;
            }
        };
        recording.read_exit(self.log);
        let recorded = recording.recorded();
        let waits = (recording.recorder.as_ref()).is_some_and(|recorder| now < recorder.due);
        if recorded == Recorded::RecorderFailed && waits {
            self.state = State::Preparing { recording, asker };
            return false;
        }
        log::info!(
            Category::Recording,
            ?recorded,
            "the recording process is ready, has exited or is late"
        );
        let video = match recorded {
            Recorded::Detailed => VideoOf::NotAsked,
            Recorded::Video => VideoOf::Running,
            Recorded::VideoFailed => VideoOf::Failed,
            Recorded::RecorderFailed => {
                match asker {
                    Asker::Launch => self.state = State::On(recording),
                    Asker::Core(start) => {
                        recording.withdraw();
                        let why = "the recording process ended, or was not ready within its limit";
                        start.answer(Started::Refused(why.to_owned()));
                    }
                }
                return true;
            }
        };
        self.state = State::On(recording);
        if let Asker::Core(start) = asker {
            start.answer(Started::Ready(video));
        }
        true
    }

    /// Withdraws a recording being made, as the Core that asked for it has ended or
    /// closed its pipe.
    pub fn withdraw_start(&mut self) {
        match std::mem::replace(&mut self.state, State::Off) {
            State::Preparing { recording, .. } => recording.withdraw(),
            state @ (State::Off | State::On(_)) => self.state = state,
        }
    }

    /// Ends the recording that runs, which is then [`Recording::seal`]ed; none
    /// where none does.
    pub fn stop(&mut self) -> Option<Recording> {
        self.read_exit();
        match std::mem::replace(&mut self.state, State::Off) {
            State::On(recording) => Some(recording),
            state @ (State::Off | State::Preparing { .. }) => {
                self.state = state;
                None
            }
        }
    }

    /// Ends the recording that runs where the dead Core whose log is `core` had
    /// begun its stop: it has once its own rest of the stop is saved. One that could
    /// not save it and ended before it sent its `StopRecording` leaves the
    /// recording going on, which the next Core says.
    pub fn finish_stop_of(&mut self, core: LogId) -> Option<Recording> {
        let logs = self.folder()?.join(LOGS);
        let begun = within(STOP_LOOK_LIMIT, move || stop_saved(&logs, core))?;
        if !begun {
            return None;
        }
        log::info!(Category::Recording, %core, "the ended Core had begun to stop the recording; it ends here");
        self.stop()
    }

    /// Whether the Core about to start records, and what it says, read
    /// now. An exit of the recording process read for the first time is written.
    pub fn for_next_core(&mut self) -> GenerationRecording {
        self.read_exit();
        match self.running() {
            None => GenerationRecording::DoesNotRecord,
            Some(recording) => GenerationRecording::Records {
                folder: recording.folder.clone(),
                recorded: recording.recorded(),
            },
        }
    }

    /// Writes the recording process's exit, the first time its handle is
    /// read signalled.
    pub fn read_exit(&mut self) {
        let log = self.log;
        if let Some(recording) = self.held() {
            recording.read_exit(log);
        }
    }
}

/// Writes a process's exit code to the guardian's log, keyed by its id
/// and creation time, read only while the guardian records; a creation
/// time that cannot be read is written as such.
pub fn write_exit(
    lines: Carrier<carrier::Guardian>,
    pid: NonZeroU32,
    process: &ProcessHandle,
    code: u32,
) {
    lines.exit(|| ExitLine {
        pid,
        created: Got::of(&process.created()),
        code: Got::Read(code),
    });
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    /// A recording process whose creation Windows held for longer than its limit
    /// is not late when it exists: it has its whole limit from there.
    #[test]
    fn a_recording_process_has_its_whole_limit_from_when_it_exists() {
        for level in [RecordingLevel::Detailed, RecordingLevel::Video] {
            let limit = ready_limit(level);
            let now = Cell::new(Duration::from_secs(100));
            let start = || {
                now.set(now.get() + limit + Duration::from_secs(1));
                Ok(())
            };
            let ((), due) = start_within(limit, start, || Ok(now.get())).expect("it starts");
            assert_eq!(due.checked_sub(now.get()), Some(limit), "{level:?}");
        }
    }

    /// A disk that stands still holds the next Core's start for the bound alone,
    /// and says nothing of a stop.
    #[test]
    fn a_look_that_does_not_return_holds_nothing() {
        let (answers, stuck) = channel::<()>();
        // It returns long after the bound, so that an unbounded wait fails here.
        let look = move || Ok(stuck.recv_timeout(Duration::from_secs(10)).is_ok());
        assert_eq!(within(Duration::ZERO, look), None);
        drop(answers);
        assert_eq!(within(Duration::MAX, || Ok(true)), Some(true));
    }
}
