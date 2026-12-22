//! Recordings that start and stop while Verbatim runs
//! (`docs/design/recording-by-copying-the-ring.md`, "12. The guardian's states").
//!
//! Core asks for none yet, so a test does Core's part from outside, by copies of
//! the handles a real Core holds ([`Asker`]): it writes the two requests on that
//! Core's own pipe and reads the answers, and has the product's copier and its
//! function for the rests work on the rings of Core and its readers, as Core's own
//! code will. A Core started while a recording runs is the product alone.

use std::io::Write as _;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

use verbatim_control::client::Client;
use verbatim_process::guardian::job::{Access, Child, ProcessHandle, children};
use verbatim_process::recording::copier::Copier;
use verbatim_process::transport::{BlockingReader, BlockingWriter, put_frame, read_frame};
use verbatim_protocol::peer::recording::{
    FromGuardian, RecordingLevel, ShortLog, Started, Stopped, ToGuardian, VideoOf,
};
use verbatim_recording::copying::{LOGS, Rest, frames_file, rest_file, save_rest};
use verbatim_recording::ids::LogId;
use verbatim_recording::line::Exit;
use verbatim_recording::load::{Ending, Folder, FramesLog, load_frames, start_points, startless};
use verbatim_recording::ring::RingReader;
use verbatim_win32::section::{Section, View};
use windows::Win32::Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, UNICODE_STRING};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, PROCESS_DUP_HANDLE, PROCESS_QUERY_LIMITED_INFORMATION,
};

use super::dumps::ask;
use super::error_mode::NtQueryInformationProcess;
use super::held::Held;
use super::mid_run::{COPIED_RING, passes};
use super::recorded::loaded;
use super::{Guardian, Names, bound, pid_of, quit};

/// `ProcessCommandLineInformation`: a process's command line, a
/// `UNICODE_STRING` and then its text.
const COMMAND_LINE: i32 = 60;

/// How a killed Core ends, as no Core does itself.
const KILLED: u32 = 0xDEAD;

/// A process whose handles the test copies.
struct Holder(OwnedHandle);

impl Holder {
    fn of(pid: u32) -> Self {
        let rights = PROCESS_DUP_HANDLE | PROCESS_QUERY_LIMITED_INFORMATION;
        // SAFETY: opens a process by its id; the handle is owned below.
        let process = unsafe { OpenProcess(rights, false, pid) }.expect("the process opens");
        // SAFETY: the handle just opened, which nothing else owns.
        Self(unsafe { OwnedHandle::from_raw_handle(process.0) })
    }

    /// The handles the value after `flag` on its command line names, some of which
    /// it may have closed since.
    fn named(&self, flag: &str) -> Vec<usize> {
        let mut read = vec![0_u64; 4096];
        // SAFETY: an open process and a buffer of the size given, aligned for the
        // structure the class writes at its start.
        let status = unsafe {
            NtQueryInformationProcess(
                HANDLE(self.0.as_raw_handle()),
                COMMAND_LINE,
                read.as_mut_ptr().cast(),
                u32::try_from(size_of_val(read.as_slice())).expect("a small buffer"),
                std::ptr::null_mut(),
            )
        };
        assert_eq!(status, 0, "the command line is not readable");
        // SAFETY: what the call wrote at the buffer's start.
        let line = unsafe { read.as_ptr().cast::<UNICODE_STRING>().read() };
        // SAFETY: its text lies in the buffer, with a zero after it.
        let line = unsafe { line.Buffer.to_string() };
        let line = line.expect("a command line");
        let mut words = line.split(' ');
        words.find(|word| *word == flag).expect("the flag");
        let values = words.next().expect("its value").split(',');
        values
            .map(|value| value.parse().expect("a handle's value"))
            .collect()
    }

    /// A copy of its handle `value`.
    fn copy(&self, value: usize) -> OwnedHandle {
        let mut copy = HANDLE::default();
        // SAFETY: this process's pseudo-handle; no precondition.
        let own = unsafe { GetCurrentProcess() };
        // SAFETY: copies a handle of an open process into this one.
        unsafe {
            DuplicateHandle(
                HANDLE(self.0.as_raw_handle()),
                HANDLE(std::ptr::with_exposed_provenance_mut(value)),
                own,
                &raw mut copy,
                0,
                false,
                DUPLICATE_SAME_ACCESS,
            )
        }
        .expect("its handle is copied");
        // SAFETY: the copy just made.
        unsafe { OwnedHandle::from_raw_handle(copy.0) }
    }
}

/// A running process's ring, and its copying where the test has it copied.
struct Ringed {
    log: LogId,
    section: Section,
    copier: Option<Copier<View>>,
}

impl Ringed {
    /// Process `pid`'s, whose log its own first line names. Its parent keeps the
    /// section by the value the line names; the process has closed its own handle.
    fn of(pid: u32, parent: u32) -> Self {
        let named = Holder::of(pid).named("--trace");
        let section = Section::of(Holder::of(parent).copy(named[0]));
        let first = RingReader::of(section.map().expect("its ring")).expect("a ring");
        let first = String::from_utf8_lossy(&first.start_region()).into_owned();
        let (_, name) = first.split_once(r#""p":""#).expect("its first line");
        let name = name.split('"').next().expect("its log's name");
        Self {
            log: name.parse().expect("a log's name"),
            section,
            copier: None,
        }
    }

    fn ring(&self) -> RingReader<View> {
        RingReader::of(self.section.map().expect("its ring")).expect("a ring")
    }

    /// Has it copied into the recording in `folder` from here on.
    fn copied(mut self, folder: &Path) -> Self {
        let copier = Copier::start(self.ring(), &folder.join(LOGS), self.log);
        self.copier = Some(copier.expect("its copier"));
        self
    }

    /// Whether what is copied of it holds a place a replay may start at, once all
    /// its ring holds is.
    fn starts(&self, folder: &Path) -> bool {
        let copier = self.copier.as_ref().expect("it is copied");
        assert!(copier.finish(bound()), "{:?}", copier.ended());
        let file = std::fs::read(folder.join(LOGS).join(frames_file(self.log)));
        match load_frames(self.log, &file.expect("its file"), None).expect("it loads") {
            FramesLog::Loaded { log, .. } => !start_points(&log).is_empty(),
            FramesLog::Empty | FramesLog::NotRecorded => false,
        }
    }

    /// Saves its rest of a stop, as its parent does.
    fn stops(&self, folder: &Path) -> std::io::Result<()> {
        save_rest(&self.ring(), &folder.join(LOGS), self.log, Rest::Stopped)
    }
}

/// What a Core does for a recording it starts and stops.
struct Asker {
    core: ProcessHandle,
    pid: u32,
    guardian: u32,
    requests: BlockingWriter,
    answers: Receiver<FromGuardian>,
}

impl Asker {
    /// The next Core `guardian` starts, once it is ready.
    fn next(guardian: &mut Guardian, generation: u32) -> Self {
        let pid = guardian.core_started();
        guardian.expect_once(&format!(
            " core-{generation} info processes [-] Core is ready"
        ));
        let holder = Holder::of(pid);
        let named = holder.named("--guardian");
        let &[.., requests, answers] = named.as_slice() else {
            panic!("Core's line names no pipes");
        };
        let (requests, answers) = (holder.copy(requests), holder.copy(answers));
        let answers = BlockingReader::new(answers).expect("the answers' reader");
        let mut reader = std::io::BufReader::new(answers);
        let (send, answers) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            while let Ok(Some(frame)) = read_frame(&mut reader) {
                let answer = serde_json::from_slice(frame.parts().body).expect("an answer");
                if send.send(answer).is_err() {
                    return;
                }
            }
        });
        Self {
            core: ProcessHandle::open(pid, Access::WatchAndEnd).expect("Core opens"),
            pid,
            guardian: guardian.child.id(),
            requests: BlockingWriter::new(requests).expect("the requests' writer"),
            answers,
        }
    }

    fn send(&mut self, request: &ToGuardian) {
        self.write(&serde_json::to_vec(request).expect("a request"));
    }

    fn write(&mut self, bytes: &[u8]) {
        let mut frame = Vec::new();
        put_frame(&mut frame, |body| body.write_all(bytes)).expect("a frame");
        self.requests.write_all(&frame).expect("it is sent");
    }

    fn asks_to_start(&mut self, folder: &Path) {
        self.send(&ToGuardian::StartRecording {
            level: RecordingLevel::Detailed,
            folder: folder.to_str().expect("a path of text").to_owned(),
        });
    }

    fn started(&self) -> Started {
        match self.answers.recv_timeout(bound()) {
            Ok(FromGuardian::RecordingStarted(started)) => started,
            other => panic!("no answer to a start: {other:?}"),
        }
    }

    /// Starts a recording into `folder`, which must run; its recording process.
    fn starts(&mut self, guardian: &mut Guardian, folder: &Path) -> ProcessHandle {
        self.asks_to_start(folder);
        assert_eq!(self.started(), Started::Ready(VideoOf::NotAsked));
        recorder(guardian)
    }

    fn stopped(&self) -> Stopped {
        match self.answers.recv_timeout(bound()) {
            Ok(FromGuardian::RecordingStopped(stopped)) => stopped,
            other => panic!("no answer to a stop: {other:?}"),
        }
    }

    /// Core's ring and each of its readers'.
    fn rings(&self) -> (Ringed, Vec<Ringed>) {
        let is_reader = |process: &ProcessHandle| {
            let image = process.image().expect("a child's image");
            let name = image.file_name().and_then(|name| name.to_str());
            name.is_some_and(|name| name.ends_with("-rewrite.exe"))
        };
        let children = children(&self.core).expect("Core's children").into_iter();
        let readers = children.filter_map(|child| match child {
            Child::Watched { pid, process } if is_reader(&process) => {
                Some(Ringed::of(pid, self.pid))
            }
            _ => None,
        });
        (Ringed::of(self.pid, self.guardian), readers.collect())
    }

    /// Ends Core at once, as from Task Manager.
    fn dies(&self) {
        self.core.terminate(KILLED).expect("Core ends");
    }
}

/// The recording process `guardian` started next.
fn recorder(guardian: &mut Guardian) -> ProcessHandle {
    let line = guardian.expect("the recording process started");
    ProcessHandle::open(pid_of(&line), Access::Watch).expect("it opens")
}

/// The recording process sealed what it recorded.
fn seals(recorder: &ProcessHandle, folder: &Path) -> Folder {
    assert!(recorder.wait_exit(bound()).expect("the wait"), "it stays");
    loaded(folder)
}

/// The folders of a test's recordings, whose parent it makes.
fn folders(names: &Names) -> impl Fn(&str) -> PathBuf {
    let copies = names.copies();
    std::fs::create_dir_all(&copies).expect("a folder for the recordings");
    move |name| copies.join(name)
}

/// The names of the logs `short` lists.
fn listed(short: &[ShortLog]) -> Vec<&str> {
    short.iter().map(|log| log.log.as_str()).collect()
}

fn of_core(folder: &Folder, core: LogId) -> Option<&verbatim_recording::load::Log> {
    folder.logs.iter().find(|log| log.id == core)
}

const RAN_ON: Ending = Ending::Finalized { exit: Exit::RanOn };

/// One run of Verbatim, in which a stop with nothing to stop and a start whose
/// folder cannot be made are refused; a recording starts, a second start is
/// refused, and it stops, whole, and replays from its first start point; a stop at
/// which Core's rest cannot be saved ends its recording all the same, naming
/// Core's log; a third starts while the second still seals; and a quit ends that
/// one.
#[test]
fn recordings_start_and_stop_while_verbatim_runs() {
    on_own_desktop!();
    let mut names = Names::new("asked");
    names.ring = COPIED_RING;
    let folder = folders(&names);
    let mut guardian = Guardian::start(&names, &[], None);
    let mut asker = Asker::next(&mut guardian, 1);

    asker.send(&ToGuardian::StopRecording);
    assert_eq!(
        asker.stopped(),
        Stopped::Unsealed("no recording runs".to_owned())
    );
    asker.asks_to_start(&folder("missing").join("recording"));
    let Started::Refused(why) = asker.started() else {
        panic!("a folder with no parent was made");
    };
    assert!(why.contains("neither does its parent"), "{why}");

    // Whole, and replayed from the first place it can be.
    let first = folder("first");
    let _sealing = asker.starts(&mut guardian, &first);
    asker.asks_to_start(&folder("second"));
    let twice = Started::Refused("a recording runs already".to_owned());
    assert_eq!(asker.started(), twice);
    let client = Client::connect_pipe_named(&names.control);
    let mut client = client.expect("Core's control pipe");
    let until = std::time::Instant::now() + bound();
    let (core, readers) = asker.rings();
    assert!(!readers.is_empty(), "Core has readers");
    let core = core.copied(&first);
    // Each reader has read all that Core sent it before Core was copied.
    ask(&mut client, 1, until);
    let readers: Vec<Ringed> = readers.into_iter().map(|one| one.copied(&first)).collect();
    while !core.starts(&first) {
        ask(&mut client, 20, until);
    }
    for process in [&core].into_iter().chain(&readers) {
        process.stops(&first).expect("its rest");
    }
    let (core, readers) = (core.log, readers.iter().map(|one| one.log));
    let readers: Vec<LogId> = readers.collect();
    asker.send(&ToGuardian::StopRecording);
    let Stopped::Sealed(short) = asker.stopped() else {
        panic!("it was not sealed");
    };
    let whole = loaded(&first);
    assert!(whole.logs.iter().all(|log| log.ending == RAN_ON));
    assert!(of_core(&whole, core).is_some_and(|log| !startless(log)));
    // A reader that had nothing to record left an empty log, which is no part of
    // the recording; both it and one no replay can start in are named.
    let unreplayed = readers.iter().filter(|id| {
        let log = whole.logs.iter().find(|log| log.id == **id);
        log.is_none_or(startless)
    });
    let mut unreplayed: Vec<String> = unreplayed.map(LogId::to_string).collect();
    unreplayed.sort();
    let mut listed = listed(&short);
    listed.sort_unstable();
    assert_eq!(listed, unreplayed, "{short:?}");
    passes(&"asked for", whole);

    // Its Core's rest cannot be written, and a third starts as it seals.
    let second = folder("second");
    let sealing = asker.starts(&mut guardian, &second);
    let copied = asker.rings().0.copied(&second);
    ask(&mut client, 1, until);
    let _ = copied.starts(&second);
    let part = format!("{}.part", rest_file(core, Rest::Stopped));
    std::fs::create_dir(second.join(LOGS).join(part)).expect("in the rest's way");
    copied.stops(&second).expect_err("its rest is not written");
    let held = Held::hold(sealing.pid().expect("its id"));
    asker.send(&ToGuardian::StopRecording);
    let third = folder("third");
    let quitting = asker.starts(&mut guardian, &third);
    drop(held);
    let Stopped::Sealed(short) = asker.stopped() else {
        panic!("it was not sealed");
    };
    let cut = short.iter().find(|log| log.log == core.to_string());
    let why = &cut.expect("Core's log is named").why;
    assert!(
        why.contains("nothing holds what its ring had after"),
        "{why}"
    );
    assert!(of_core(&loaded(&second), core).is_some());

    // A quit ends the third, of which nothing of Core's was copied.
    quit(&names);
    assert_eq!(guardian.exited(), 0);
    let last = seals(&quitting, &third);
    assert!(of_core(&last, core).is_none());
    let account = std::fs::read_to_string(third.join("recorder.jsonl")).expect("its account");
    let unrecorded = format!(r#"{{"log":"{core}","outcome":"not_recorded"}}"#);
    assert!(account.contains(&unrecorded), "{account}");
}

/// A Core that crashes while a recording runs leaves it running: the next Core
/// records from its own start. One that crashes having begun a stop, its own rest
/// saved, ends the recording there, with nobody to answer: what it recorded is
/// whole and replays, and the next Core does not record.
#[test]
fn a_crash_leaves_a_recording_running_and_a_stop_begun_ends_it() {
    on_own_desktop!();
    let mut names = Names::new("asked-crash");
    names.ring = COPIED_RING;
    let folder = folders(&names)("recording");
    let mut guardian = Guardian::start(&names, &[], None);
    let mut asker = Asker::next(&mut guardian, 1);
    let recorder = asker.starts(&mut guardian, &folder);
    let first = asker.rings().0.copied(&folder);
    let client = Client::connect_pipe_named(&names.control);
    let mut client = client.expect("Core's control pipe");
    ask(&mut client, 1, std::time::Instant::now() + bound());
    asker.dies();
    let started = guardian.expect("Core is starting");
    assert!(started.contains("generation: Records"), "{started}");

    let asker = Asker::next(&mut guardian, 2);
    let (core, readers) = asker.rings();
    assert!(!readers.is_empty(), "Core has readers");
    for process in [&core].into_iter().chain(&readers) {
        process.stops(&folder).expect("its rest");
    }
    asker.dies();
    let started = guardian.expect("Core is starting");
    assert!(started.contains("generation: DoesNotRecord"), "{started}");
    let mut whole = seals(&recorder, &folder);
    assert!(of_core(&whole, first.log).is_some());
    assert_eq!(of_core(&whole, core.log).expect("its log").ending, RAN_ON);
    // The first Core's log ends where it was killed, with no start point.
    let second = core.log.generation();
    whole
        .logs
        .retain(|log| log.id.generation().is_none_or(|of| Some(of) == second));
    let unrun = passes(&"the second Core", whole);
    assert!(unrun.is_empty(), "{unrun:?}");
    guardian.core_started();
    guardian.end(&names);
}

/// No recording being made was ended for being late, as one is that outlives the
/// Core that asked for it.
fn withdrawn(guardian: &Guardian) {
    let late = |line: &String| line.contains("has exited or is late");
    assert!(!guardian.log.iter().any(late), "{:?}", guardian.log);
}

/// While a recording is made, its recording process held before it is ready, a
/// second start is refused and a stop finds none; the Core that asked for it
/// crashes, or writes what is no request, and the start is withdrawn, its recording
/// process ended; the pipe of that Core is closed, and the next Core does not
/// record.
#[test]
fn a_start_is_withdrawn_with_the_core_that_asked_for_it() {
    let names = Names::new("asked-withdrawn");
    let folder = folders(&names);
    let mut guardian = Guardian::start(&names, &[], Some("recorder:hold"));
    let mut asker = Asker::next(&mut guardian, 1);
    asker.asks_to_start(&folder("first"));
    let made = recorder(&mut guardian);
    asker.asks_to_start(&folder("second"));
    let twice = Started::Refused("a recording runs already".to_owned());
    assert_eq!(asker.started(), twice);
    asker.send(&ToGuardian::StopRecording);
    let none = Stopped::Unsealed("no recording runs".to_owned());
    assert_eq!(asker.stopped(), none);
    asker.dies();
    assert!(made.wait_exit(bound()).expect("the wait"), "it stays");
    let started = guardian.expect("Core is starting");
    assert!(started.contains("generation: DoesNotRecord"), "{started}");
    withdrawn(&guardian);

    let mut asker = Asker::next(&mut guardian, 2);
    asker.asks_to_start(&folder("second"));
    let made = recorder(&mut guardian);
    asker.write(b"no request");
    assert!(made.wait_exit(bound()).expect("the wait"), "it stays");
    asker
        .answers
        .recv_timeout(bound())
        .expect_err("the pipe's end is its answer");
    guardian.expect("a recording's start is withdrawn");
    withdrawn(&guardian);
    quit(&names);
    assert_eq!(guardian.exited(), 0);
}
