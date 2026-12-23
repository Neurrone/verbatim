//! Recordings that start and stop while Verbatim runs, by requests on Core's
//! control pipe (`books/dev/src/explanation/design/copying-the-ring.md`).

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvError, TryRecvError};
use std::time::Instant;

use verbatim_control::client::Client;
use verbatim_control::protocol::{Frame, ReplyPayload, Request};
use verbatim_process::guardian::job::{Access, Child, ProcessHandle, children};
use verbatim_protocol::peer::recording::{ShortLog, VideoOf};
use verbatim_recording::copying::LOGS;
use verbatim_recording::line::Exit;
use verbatim_recording::load::{Ending, Folder, Log, startless};
use verbatim_recording_db::{DATABASE, DATABASE_PART};

use super::dumps::ask;
use super::held::Held;
use super::low::launched_after;
use super::mid_run::{COPIED_RING, passes};
use super::recorded::{cuts, loaded};
use super::removed::each_form_is_missed_after_its_start;
use super::{Guardian, Names, bound, pid_of, quit, subscribe};

/// Recordings asked for with a video.
#[path = "asked_video.rs"]
mod video;

/// What Core answers a start while a recording runs.
const RECORDING_ALREADY: &str = "Verbatim is recording already";
/// What it answers either request while one starts.
const RECORDING_STARTS: &str = "Verbatim is already starting a recording, which goes on; it can be stopped once it has started";
/// What it answers a stop while none runs.
const NOT_RECORDING: &str = "Verbatim is not recording";

/// How a process ends that the test ends, as none does itself.
const KILLED: u32 = 0xDEAD;

/// What the guardian says as a recording process starts.
const RECORDER: &str = "the recording process started";

/// The executable of a listener.
const LISTENER: &str = "verbatim-listener-rewrite.exe";
/// The executable of an outpost.
const OUTPOST: &str = "verbatim-outpost-rewrite.exe";

/// A client of one Core's control pipe, which asks it for recordings.
struct Asker {
    client: Client,
    folders: PathBuf,
}

impl Asker {
    /// Of Core number `generation` of `guardian`, once it is ready, and its pid.
    fn of(guardian: &mut Guardian, names: &Names, generation: u32) -> (Self, u32) {
        let pid = guardian.core_started();
        guardian.expect_once(&format!(
            " core-{generation} info processes [-] Core is ready"
        ));
        let folders = names.copies();
        std::fs::create_dir_all(&folders).expect("a folder for the recordings");
        let client = Client::connect_pipe_named(&names.control);
        let client = client.expect("Core's control pipe");
        (Self { client, folders }, pid)
    }

    fn folder(&self, name: &str) -> PathBuf {
        self.folders.join(name)
    }

    fn start_of(folder: &Path) -> Request {
        Self::start_with(folder, false)
    }

    /// A start in `folder`, with a `video` or without.
    fn start_with(folder: &Path, video: bool) -> Request {
        let folder = folder.to_str().expect("a path of text").to_owned();
        Request::StartRecording { folder, video }
    }

    /// The answer to `request`.
    fn asks(&mut self, request: Request) -> ReplyPayload {
        match self.client.request(request).expect("the reply") {
            Frame::Reply { payload, .. } => payload,
            other => panic!("it is not done: {other:?}"),
        }
    }

    /// Why `request` is refused.
    fn refused(&mut self, request: Request) -> String {
        match self.client.request(request).expect("the reply") {
            Frame::Error { message, .. } => message,
            other => panic!("it is not refused: {other:?}"),
        }
    }

    /// Starts a recording in the folder `name`, which must run.
    fn starts(&mut self, name: &str) -> PathBuf {
        let folder = self.folder(name);
        let started = ReplyPayload::RecordingStarted {
            folder: folder.to_str().expect("a path of text").to_owned(),
            video: VideoOf::NotAsked,
        };
        assert_eq!(self.asks(Self::start_of(&folder)), started);
        folder
    }

    /// Stops the recording, which is sealed: the logs named.
    fn stops(&mut self) -> Vec<ShortLog> {
        match self.asks(Request::StopRecording) {
            ReplyPayload::RecordingStopped { short, .. } => short,
            other => panic!("no answer to a stop: {other:?}"),
        }
    }

    /// Has Core and its readers pass messages both ways, `times` times.
    fn works(&mut self, times: usize) {
        ask(&mut self.client, times, Instant::now() + bound());
    }
}

/// Why `short` names the log whose name begins with `log`.
fn why<'a>(short: &'a [ShortLog], log: &str) -> &'a str {
    let found = short.iter().find(|short| short.log.starts_with(log));
    &found
        .unwrap_or_else(|| panic!("{log} is not named: {short:?}"))
        .why
}

/// `folder`'s log whose name begins with `log`.
fn of<'a>(folder: &'a Folder, log: &str) -> &'a Log {
    let found = folder
        .logs
        .iter()
        .find(|each| each.id.to_string().starts_with(log));
    found.unwrap_or_else(|| panic!("no log of {log}"))
}

/// What Core says of recordings, from now on.
fn recordings_said(names: &Names) -> Receiver<String> {
    subscribe(names, |line| {
        line.starts_with("SpeechQueued") && line.to_lowercase().contains("recording")
    })
}

/// The next thing `said`, which must come within the bound.
fn heard(said: &Receiver<String>) -> String {
    words(&said.recv_timeout(bound()).expect("it is said"))
}

/// The words of the frame `line`.
fn words(line: &str) -> String {
    let text = line
        .split('"')
        .find(|text| text.to_lowercase().contains("recording"));
    text.expect("its text").to_owned()
}

/// Waits until `holds`.
fn waits(what: &str, holds: impl Fn() -> bool) {
    let until = Instant::now() + bound();
    while !holds() {
        assert!(Instant::now() < until, "{what} is not there");
        std::thread::yield_now();
    }
}

/// Waits until the copier of the process whose log's name begins with `log` has begun
/// its file in `folder`.
fn copied(folder: &Path, log: &str) {
    waits(log, || begun(folder, log));
}

/// Whether the copier of the process whose log's name begins with `log` has begun its
/// file in `folder`.
fn begun(folder: &Path, log: &str) -> bool {
    let files = std::fs::read_dir(folder.join(LOGS)).into_iter().flatten();
    files.flatten().any(|file| {
        let name = file.file_name();
        let named = name.to_str().is_some_and(|name| name.starts_with(log));
        named && file.path().metadata().is_ok_and(|file| file.len() > 0)
    })
}

/// Waits until the copier of each reader that Core `core` runs has begun its file in
/// `folder`. A stop waits for Core's own copier alone, and names a reader whose copier
/// had not, so a test that a recording lacks nothing waits for this before it stops.
fn readers_copied(folder: &Path, core: u32) {
    let core = ProcessHandle::open(core, Access::Watch).expect("Core opens");
    waits("a reader's file", || {
        let started = children(&core).expect("Core's processes");
        started.into_iter().all(|child| {
            // One not opened, or with no image, has ended.
            let Child::Watched { pid, process } = child else {
                return true;
            };
            let image = process.image().unwrap_or_default();
            let role = if image.ends_with(LISTENER) {
                "listener"
            } else if image.ends_with(OUTPOST) {
                "outpost"
            } else {
                return true;
            };
            begun(folder, &format!("{role}-{pid}-"))
        })
    });
}

/// Ends process `pid` at once, as from Task Manager.
fn kill(pid: u32) {
    let process = ProcessHandle::open(pid, Access::WatchAndEnd).expect("it opens");
    process.terminate(KILLED).expect("it ends");
}

/// The recording process `guardian` started next.
fn recorder(guardian: &mut Guardian) -> ProcessHandle {
    let line = guardian.expect(RECORDER);
    ProcessHandle::open(pid_of(&line), Access::Watch).expect("it opens")
}

/// The recording process sealed what it recorded.
fn seals(recorder: &ProcessHandle, folder: &Path) -> Folder {
    assert!(recorder.wait_exit(bound()).expect("the wait"), "it stays");
    loaded(folder)
}

const RAN_ON: Ending = Ending::Finalized { exit: Exit::RanOn };

/// A folder whose making fails though the guardian's look at it passes: its
/// parent is there, and lets nobody add to it.
fn unmakeable(parent: &Path) -> PathBuf {
    std::fs::create_dir(parent).expect("the parent");
    let denied = std::process::Command::new("icacls")
        .arg(parent)
        .args(["/deny", "*S-1-1-0:(AD,WD)"])
        .output()
        .expect("icacls runs");
    assert!(denied.status.success(), "{denied:?}");
    parent.join("recording")
}

/// One run of Verbatim: a stop with nothing to stop is refused, and a start whose
/// folder cannot be made. A recording starts, a second start is refused, a listener
/// is killed and the next one launched into it, and it stops, sealed, each log that
/// is not whole named, and replays.
#[test]
fn recordings_start_and_stop_while_verbatim_runs() {
    on_own_desktop!();
    let mut names = Names::new("asked");
    names.ring = COPIED_RING;
    let mut guardian = Guardian::start(&names, &[], None);
    let (mut asker, core_pid) = Asker::of(&mut guardian, &names, 1);
    let core = format!("core-{core_pid}-1");
    let listener = launched_after(&mut guardian, LISTENER, 0);
    let said = recordings_said(&names);

    // Refused by its state, which says nothing.
    assert_eq!(asker.refused(Request::StopRecording), NOT_RECORDING);
    let no_parent = asker.folder("missing").join("recording");
    let refused = asker.refused(Asker::start_of(&no_parent));
    assert!(refused.contains("neither does its parent"), "{refused}");
    let denied = unmakeable(&asker.folder("denied"));
    let refused = asker.refused(Asker::start_of(&denied));
    assert!(refused.contains("could not be made"), "{refused}");
    assert!(!denied.exists());
    assert_eq!(heard(&said), "Recording failed to start");
    assert_eq!(heard(&said), "Recording failed to start");

    // Whole, with a listener's end and the next one's whole life in it.
    let first = asker.starts("first");
    let second = asker.folder("second");
    assert_eq!(asker.refused(Asker::start_of(&second)), RECORDING_ALREADY);
    assert_eq!(heard(&said), "Recording enabled");
    asker.works(5);
    copied(&first, &format!("listener-{listener}-1"));
    kill(listener);
    let next = launched_after(&mut guardian, LISTENER, 1);
    asker.works(20);
    readers_copied(&first, core_pid);
    let short = asker.stops();
    assert_eq!(heard(&said), "Saving recording");
    assert_eq!(heard(&said), "Recording saved");
    let whole = loaded(&first);
    assert!(!startless(of(&whole, &core)));
    assert_eq!(of(&whole, &core).ending, RAN_ON);
    let exit = Exit::Code(KILLED);
    let killed = of(&whole, &format!("listener-{listener}-1"));
    assert_eq!(killed.ending, Ending::Finalized { exit });
    let launched = of(&whole, &format!("listener-{next}-1"));
    assert!(launched.lacks.is_none(), "recorded from its start");
    assert_eq!(launched.ending, RAN_ON);
    let ran_before = |id: &str| {
        let mut logs = whole.logs.iter();
        logs.any(|log| log.id.to_string().starts_with(id) && log.lacks.is_some())
    };
    assert!(ran_before("listener-") && ran_before("outpost-"));
    // Those alone are named that no replay can start in or that wrote nothing.
    for named in &short {
        let log = whole
            .logs
            .iter()
            .find(|log| log.id.to_string() == named.log);
        assert!(log.is_none_or(startless), "{named:?}");
    }
    let mut started = whole.clone();
    started.logs.retain(|log| !startless(log));
    each_form_is_missed_after_its_start(&started);
    passes(&"the first", whole);

    guardian.end(&names);
}

/// A quit during a recording saves it first, says so once it is, and then ends Verbatim;
/// it is whole, and replays.
#[test]
fn a_quit_saves_a_recording_first() {
    on_own_desktop!();
    let mut names = Names::new("asked-quit");
    names.ring = COPIED_RING;
    let mut guardian = Guardian::start(&names, &[], None);
    let (mut asker, core) = Asker::of(&mut guardian, &names, 1);
    let said = recordings_said(&names);
    let folder = asker.starts("recording");
    let sealing = recorder(&mut guardian);
    asker.works(20);
    readers_copied(&folder, core);
    quit(&names);
    for words in ["Recording enabled", "Saving recording", "Recording saved"] {
        assert_eq!(heard(&said), words);
    }
    let saved = folder.join(DATABASE).exists();
    assert!(saved, "it was said before it was so");
    assert_eq!(guardian.exited(), 0);
    let whole = seals(&sealing, &folder);
    assert_eq!(
        cuts(&whole),
        Vec::<String>::new(),
        "the guardian's among them"
    );
    of(&whole, "guardian");
    assert_eq!(of(&whole, &format!("core-{core}-1")).ending, RAN_ON);
    passes(&"the one of a quit", whole);
}

/// Recordings that cannot be whole. A listener killed before it read of one is named
/// by its stop, and the rest replays. Stops with Core's rest unwritten, or with a
/// file in the way of the seal, end their recordings all the same, and say why.
#[test]
fn a_stop_says_what_is_not_whole() {
    on_own_desktop!();
    let mut names = Names::new("asked-short");
    names.ring = COPIED_RING;
    let mut guardian = Guardian::start(&names, &[], None);
    let (mut asker, core) = Asker::of(&mut guardian, &names, 1);
    let core = format!("core-{core}-1");
    let listener = launched_after(&mut guardian, LISTENER, 0);
    let said = recordings_said(&names);
    let says = |came| {
        for words in ["Recording enabled", "Saving recording", came] {
            assert_eq!(heard(&said), words);
        }
    };
    let partly = "Recording saved, but part of it is missing";

    // One reader ends before it reads that there is a recording.
    // Once it serves: one that starts may be about to have a thread not held.
    asker.works(5);
    let held = Held::hold(listener);
    let second = asker.starts("second");
    kill(listener);
    drop(held);
    launched_after(&mut guardian, LISTENER, 1);
    asker.works(20);
    let short = asker.stops();
    let why_not = why(&short, &format!("listener-{listener}-1"));
    assert!(why_not.contains("not recorded"), "{why_not}");
    says(partly);
    passes(&"the second", loaded(&second));

    // Core's rest cannot be written.
    let third = asker.starts("third");
    asker.works(1);
    let part = third.join(LOGS).join(format!("{core}.stop.part"));
    std::fs::create_dir(part).expect("in the rest's way");
    let short = asker.stops();
    let why_cut = why(&short, &core);
    assert!(
        why_cut.contains("nothing holds what its ring had after"),
        "{why_cut}"
    );
    says(partly);
    of(&loaded(&third), &core);

    // Another's file is in the way of the seal.
    let fourth = asker.starts("fourth");
    let file = fourth.join(LOGS).join("core-9-4.frames");
    std::fs::write(file, [7; 64]).expect("the file");
    let unsealed = asker.refused(Request::StopRecording);
    assert!(unsealed.contains("is not its file's mark"), "{unsealed}");
    says("Recording could not be saved");
    guardian.end(&names);
}

/// A Core that crashes while a recording runs leaves it running: the next Core
/// records from its own start, and refuses a second. One that dies with a stop
/// begun, its own rest saved, while its guardian does nothing, ends the recording
/// there: what it recorded is whole and replays, and the next Core, which the
/// account does not name, records nothing until it is asked to.
#[test]
fn a_crash_leaves_a_recording_running_and_a_stop_begun_ends_it() {
    on_own_desktop!();
    let mut names = Names::new("asked-crash");
    names.ring = COPIED_RING;
    let mut guardian = Guardian::start(&names, &[], None);
    let (mut asker, first) = Asker::of(&mut guardian, &names, 1);
    let folder = asker.starts("recording");
    let sealing = recorder(&mut guardian);
    // One killed before its copier wrote its file's start is not recorded.
    copied(&folder, &format!("core-{first}-1"));
    kill(first);
    let started = guardian.expect("Core is starting");
    assert!(started.contains("generation: Records"), "{started}");

    let (mut asker, second) = Asker::of(&mut guardian, &names, 2);
    assert_eq!(asker.refused(Asker::start_of(&folder)), RECORDING_ALREADY);
    let held = Held::hold(guardian.child.id());
    let stop = asker.client.send(Request::StopRecording);
    stop.expect("the stop is sent");
    let rest = folder.join(LOGS).join(format!("core-{second}-2.stop"));
    waits("Core's rest", || rest.exists());
    kill(second);
    drop(held);
    let started = guardian.expect("Core is starting");
    assert!(started.contains("generation: DoesNotRecord"), "{started}");
    let mut whole = seals(&sealing, &folder);
    of(&whole, &format!("core-{first}-1"));
    assert_eq!(of(&whole, &format!("core-{second}-2")).ending, RAN_ON);
    // The first Core's log has no start point where it was killed.
    whole.logs.retain(|log| {
        let of = log.id.generation();
        of.is_none_or(|of| of.get() == 2)
    });
    passes(&"the second Core", whole);

    let (mut asker, third) = Asker::of(&mut guardian, &names, 3);
    let account = std::fs::read_to_string(folder.join("recorder.jsonl"));
    let account = account.expect("its account");
    assert!(!account.contains(&format!("core-{third}-3")), "{account}");
    assert_eq!(asker.refused(Request::StopRecording), NOT_RECORDING);
    let again = asker.starts("again");
    asker.stops();
    of(&loaded(&again), &format!("core-{third}-3"));
    guardian.end(&names);
}

/// Core's own copying ends while Core runs on: its copier stands still, as at a disk
/// that does not answer, until the ring laps it, or a line is lost, here one longer
/// than the ring. Each time the whole recording stops by itself, said once, and is
/// sealed with Core's log named, while Core answers on; then another can start.
#[test]
fn a_recording_whose_core_copies_no_more_stops_by_itself() {
    on_own_desktop!();
    let mut names = Names::new("asked-early");
    names.ring = COPIED_RING;
    let mut guardian = Guardian::start(&names, &[], None);
    let (mut asker, core) = Asker::of(&mut guardian, &names, 1);
    let said = recordings_said(&names);
    let mut ends_early =
        |asker: &mut Asker, name: &str, end: &mut dyn FnMut(&mut Asker) -> String| {
            let folder = asker.starts(name);
            assert_eq!(heard(&said), "Recording enabled");
            assert_eq!(end(asker), "Recording stopped");
            let sealed = guardian.expect("a recording that no client stopped");
            assert!(sealed.contains("is sealed"), "{sealed}");
            let partly = "Recording saved, but part of it is missing";
            assert_eq!(heard(&said), partly);
            assert!(sealed.contains(&format!("core-{core}-1")), "{sealed}");
            of(&loaded(&folder), &format!("core-{core}-1"));
            assert_eq!(asker.refused(Request::StopRecording), NOT_RECORDING);
        };
    ends_early(&mut asker, "overrun", &mut |asker| {
        // One held before it made its file leaves Core no log.
        copied(&asker.folder("overrun"), &format!("core-{core}-1"));
        let _held = Held::thread(core, "copier");
        let until = Instant::now() + bound();
        loop {
            asker.works(10);
            match said.try_recv() {
                Ok(line) => return words(&line),
                Err(TryRecvError::Empty) => {
                    assert!(Instant::now() < until, "its copying goes on");
                }
                Err(TryRecvError::Disconnected) => panic!("nothing more is read of Core"),
            }
        }
    });
    ends_early(&mut asker, "lost", &mut |asker| {
        let long = asker.folder(&"long".repeat(1 << 18));
        assert_eq!(asker.refused(Asker::start_of(&long)), RECORDING_ALREADY);
        heard(&said)
    });
    let last = asker.starts("last");
    assert_eq!(heard(&said), "Recording enabled");
    readers_copied(&last, core);
    let faults = asker.stops();
    assert_eq!(heard(&said), "Saving recording");
    assert_eq!(heard(&said), "Recording saved", "{faults:?}");
    guardian.end(&names);
}

/// A recording process killed as it reads the logs into its database leaves them whole:
/// the finalize command refuses while the recording runs, and after the quit seals it
/// from the logs.
#[test]
fn a_recording_process_killed_as_it_follows_loses_nothing() {
    on_own_desktop!();
    let mut names = Names::new("asked-followed");
    names.ring = COPIED_RING;
    let mut guardian = Guardian::start(&names, &[], Some("recorder:look-often"));
    let (mut asker, core) = Asker::of(&mut guardian, &names, 1);
    let folder = asker.starts("recording");
    let following = recorder(&mut guardian);
    let part = folder.join(DATABASE_PART);
    asker.works(20);
    kill(following.pid().expect("its id"));
    assert!(following.wait_exit(bound()).expect("the wait"), "it stays");
    assert!(part.exists(), "it had begun its database");
    asker.works(5);
    assert!(!finalized(&folder), "its processes run");
    quit(&names);
    assert_eq!(guardian.exited(), 0);
    assert!(finalized(&folder));
    assert!(!part.exists());
    let whole = loaded(&folder);
    of(&whole, &format!("core-{core}-1"));
    assert_eq!(cuts(&whole), Vec::<String>::new());
    passes(&"the one finalized", whole);
}

/// A quit whose recording is not saved yet, its recording process held: Core goes on with
/// its work, refuses another recording, and a second exit quits at once, with nothing
/// more said. The recording process, let go, saves it once Verbatim is gone.
#[test]
fn a_second_exit_quits_while_the_recording_is_saved() {
    let mut names = Names::new("asked-again");
    names.ring = COPIED_RING;
    let mut guardian = Guardian::start(&names, &[], None);
    let (mut asker, _) = Asker::of(&mut guardian, &names, 1);
    let said = recordings_said(&names);
    let folder = asker.starts("recording");
    let sealing = recorder(&mut guardian);
    asker.works(5);
    let held = Held::hold(sealing.pid().expect("its id"));
    quit(&names);
    assert_eq!(heard(&said), "Recording enabled");
    assert_eq!(heard(&said), "Saving recording");
    asker.works(1);
    let refused = asker.refused(Asker::start_of(&asker.folder("other")));
    assert_eq!(refused, "Verbatim is already stopping a recording");
    quit(&names);
    assert_eq!(guardian.exited(), 0);
    assert_eq!(said.recv(), Err(RecvError), "nothing more is said");
    assert!(!folder.join(DATABASE).exists());
    drop(held);
    seals(&sealing, &folder);
}

/// Whether the finalize command seals `folder`.
fn finalized(folder: &Path) -> bool {
    let recorder = Path::new(super::GUARDIAN).with_file_name("verbatim-recorder.exe");
    let ended = std::process::Command::new(recorder)
        .arg("--finalize")
        .arg(folder)
        .status();
    ended.expect("it runs").success()
}

/// While a recording is made, its recording process held before it is ready, a
/// second start is refused and a stop finds none; the Core that asked for it dies,
/// and the start is withdrawn, not ended for being late: its recording process
/// ends, and the next Core does not record.
#[test]
fn a_start_is_withdrawn_with_the_core_that_asked_for_it() {
    let names = Names::new("asked-withdrawn");
    let mut guardian = Guardian::start(&names, &[], Some("recorder:hold"));
    let (mut asker, core) = Asker::of(&mut guardian, &names, 1);
    let start = Asker::start_of(&asker.folder("first"));
    asker.client.send(start).expect("the start is sent");
    let made = recorder(&mut guardian);
    // A connection is served one request at a time.
    let client = Client::connect_pipe_named(&names.control);
    asker.client = client.expect("another connection");
    let second = asker.folder("second");
    assert_eq!(asker.refused(Asker::start_of(&second)), RECORDING_STARTS);
    assert_eq!(asker.refused(Request::StopRecording), RECORDING_STARTS);
    kill(core);
    assert!(made.wait_exit(bound()).expect("the wait"), "it stays");
    let started = guardian.expect("Core is starting");
    assert!(started.contains("generation: DoesNotRecord"), "{started}");
    // Said after the late line, where there is one, so that is read by then.
    guardian.expect_once("a recording's start is withdrawn");
    let late = |line: &String| line.contains("has exited or is late");
    assert!(!guardian.log.iter().any(late), "{:?}", guardian.log);
    guardian.core_started();
    guardian.end(&names);
}
