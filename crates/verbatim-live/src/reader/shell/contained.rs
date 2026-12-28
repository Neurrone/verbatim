//! A panic the live reader contained, replayed from the live reader's own
//! recording: each test runs itself as its child, which serves the real
//! listener's root over the real shell, recording into a folder, with a
//! fault point armed where its edge's panic stands and a thread of its own
//! playing Core on the pipes; the parent replays the recorded log alone
//! (`verbatim_scenario_replay::alone`) and judges that the replay goes past
//! the panic with no miss and no departure but the reader's end where the
//! panic ended it, writing Core what the live reader wrote.
//!
//! Where UI Automation gives the listener's focus handler no focus inside
//! `AddFocusChangedEventHandler`, the child gives it a window's of its own
//! ([`focus`]).

use std::collections::BTreeSet;
use std::io::{BufReader, Read as _, Write as _};
use std::num::{NonZeroU32, NonZeroU64};
use std::os::windows::io::OwnedHandle;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use verbatim_config::Settings;
use verbatim_core_shell_logic::start::KeysStart;
use verbatim_listener_logic::root::ListenerRoot;
use verbatim_process::overlapped::{End, Flow, pipe};
use verbatim_process::transport::{BlockingReader, BlockingWriter, put_frame, read_frame};
use verbatim_protocol::peer::batch::{Batch, BatchStep, ListenerBatch, Op, Read, ReadSet, Subject};
use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_protocol::peer::fixtures::{self, TRACE, request};
use verbatim_protocol::peer::{
    Addressed, Ask, FromListener, Handled, HeldView, ListenerAsk, ProcessKey, Program, ToListener,
    ToUnstartedListener,
};
use verbatim_reader_rules::crew::WorkerId;
use verbatim_reader_rules::platform::Runs;
use verbatim_recording::blob::Hash;
use verbatim_recording::files::Disk;
use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::line::{Apartment, Kind, Sent};
use verbatim_recording::load::Folder;
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::{
    Appended, Carrier, Offered, Placed, Recorder, Registered, Sink, Store, carrier,
};
use verbatim_recording::start::{CoreStart, FileRead, Start};
use verbatim_recording::threads;
use verbatim_recording::utf16::Utf16;
use verbatim_scenario_replay::alone::{ReaderReplayed, replay_reader};
use verbatim_scenario_replay::recording::Process;
use verbatim_scenario_replay::whole::{Checks, Listed, Of, check};
use verbatim_speech::Renderer;
use verbatim_windows_calls::api;

use self::focus::{Heard, told_focus};
use super::{Shell, Started};
use crate::reader::platform::Element;
use crate::reader::worker::cancel::WorkerThread;

pub(crate) mod focus;

/// The folder of the Core that a case's recording is checked beside, which holds
/// nothing.
const CORES_FOLDER: &str = "C:\\verbatim";

/// Set in a child to the case it runs.
const CHILD: &str = "VERBATIM_TEST_CONTAINED_CHILD";

/// Set in a child to the folder it records into.
const FOLDER: &str = "VERBATIM_TEST_CONTAINED_FOLDER";

/// How long a case's child may run, far longer than any case takes: one
/// that hangs is ended, and its test fails with its error output.
const CHILD_LIMIT: Duration = Duration::from_secs(10);

/// The listener's log.
const LISTENER: LogId = LogId::Reader {
    role: ReaderRole::Listener,
    pid: NonZeroU32::MIN,
    generation: NonZeroU32::MIN,
    peer: NonZeroU64::MIN,
};

/// Each edge's case.
#[derive(Clone, Copy, Debug)]
enum Case {
    /// A worker's job panics: Core asks a read, then a ping.
    Job,
    /// The registration thread's first item, the desktop's registration,
    /// panics, which ends the reader.
    Registration,
    /// The main thread panics reading Core's third message, a ping after
    /// a ping after its rules, which ends the reader.
    MainThread,
    /// No fault: Core asks a ping, and closes its end once it has read the
    /// focus's event.
    Plain,
    /// The focus handler's first invocation panics: Core asks a ping once it
    /// has, and closes its end once it has read a later focus's event.
    Callback,
    /// No fault: Core asks a read, and closes its end once it is answered.
    Read,
    /// The worker that checks the focus's event cannot start, and its thread
    /// has ended as the root sends it that job.
    UnstartedJob,
    /// The worker that reads for the focus's application cannot start, and
    /// its thread has ended as the root, told by Core of that application's
    /// exit, sends it its end.
    UnstartedEnd,
    /// As `UnstartedJob`, but the worker's thread ended without a word.
    EndedSilently,
    /// As `Plain`, but the main thread panics in the reader's clean end,
    /// outside its catch, once Core has closed its end.
    End,
    /// The main thread's port refuses the first item another thread posts it.
    RefusedPost,
}

impl Case {
    const fn name(self) -> &'static str {
        match self {
            Self::Job => "job",
            Self::Registration => "registration",
            Self::MainThread => "main",
            Self::Plain => "plain",
            Self::Callback => "callback",
            Self::Read => "read",
            Self::UnstartedJob => "unstarted-job",
            Self::UnstartedEnd => "unstarted-end",
            Self::EndedSilently => "ended-silently",
            Self::End => "end",
            Self::RefusedPost => "refused-post",
        }
    }

    fn of(name: &str) -> Self {
        [
            Self::Job,
            Self::Registration,
            Self::MainThread,
            Self::Plain,
            Self::Callback,
            Self::Read,
            Self::UnstartedJob,
            Self::UnstartedEnd,
            Self::EndedSilently,
            Self::End,
            Self::RefusedPost,
        ]
        .into_iter()
        .find(|case| case.name() == name)
        .expect("a case")
    }

    /// Core's messages, each sent once the reader answered the one before.
    fn asks(self) -> Vec<ToListener> {
        match self {
            Self::Job => vec![plain_read(2), ping(3)],
            Self::Read => vec![plain_read(2)],
            // Core asks nothing and keeps its end open.
            Self::Registration
            | Self::UnstartedJob
            | Self::UnstartedEnd
            | Self::EndedSilently
            | Self::RefusedPost => Vec::new(),
            Self::MainThread => vec![ping(2), ping(3)],
            Self::Plain | Self::Callback | Self::End => vec![ping(2)],
        }
    }
}

/// How a worker's start fails at its fault point.
#[derive(Clone, Copy, Debug)]
pub(crate) enum StartFails {
    /// It tells the root why.
    Saying,
    /// Its thread ends without a word, as only a defect has one do.
    Silently,
}

/// The worker whose start fails, once the root sends to it.
struct Failing {
    how: StartFails,
    worker: WorkerId,
    posting: Sender<()>,
    posted: Mutex<Receiver<()>>,
}

/// Set in a child whose case has one.
static FAILING: OnceLock<Failing> = OnceLock::new();

/// How long a step of the case is waited for.
const STEP_LIMIT: Duration = Duration::from_secs(5);

/// Has the start of `worker` fail, as `how` says, at the root's first
/// message to it.
fn fail_start(worker: WorkerId, how: StartFails) {
    let (posting, posted) = std::sync::mpsc::channel();
    let failing = Failing {
        how,
        worker,
        posting,
        posted: Mutex::new(posted),
    };
    assert!(FAILING.set(failing).is_ok(), "one worker's start fails");
}

/// The fault point at worker `id`'s start: how it fails, which it does
/// only once the main thread is about to send to it ([`posting`]), so that
/// the root has not taken its word.
pub(crate) fn start_fails(id: WorkerId) -> Option<StartFails> {
    let failing = FAILING.get().filter(|failing| failing.worker == id)?;
    let posted = failing.posted.lock().expect("one worker waits");
    posted
        .recv_timeout(STEP_LIMIT)
        .expect("the root sends to it");
    Some(failing.how)
}

/// The main thread is about to send to worker `id`: one whose start fails
/// fails now, and its thread has ended before the message is sent.
pub(super) fn posting(id: WorkerId, thread: &WorkerThread) {
    if let Some(failing) = FAILING.get().filter(|failing| failing.worker == id) {
        let _ = failing.posting.send(());
        assert!(thread.ended_within(STEP_LIMIT), "its thread ends");
    }
}

/// What Core holds, as it tells the listener.
fn held() -> HeldView {
    HeldView {
        handled: Handled::NoneYet,
        ids: std::collections::BTreeSet::new(),
    }
}

/// Core's request `number`: a read of window 10 as NVDA's plain `Window`,
/// which the plain worker runs.
fn plain_read(number: u64) -> ToListener {
    let read =
        Op::Read(BatchStep::boxed(Read {
            subject: Subject::<
                verbatim_protocol::peer::CoreRef<verbatim_protocol::peer::PlainWindow>,
            >::plain(verbatim_model::WindowHandle::of::<10>())
            .into(),
            set: ReadSet::new(),
        }));
    ToListener::Ask(Ask {
        number: request(number),
        deadline: None,
        held: held(),
        ask: ListenerAsk::Steps(ListenerBatch::from(Addressed::fixture(
            Batch::new(vec![read], Vec::new()).expect("a batch"),
        ))),
        trace: TRACE,
    })
}

/// Core's `Ping`, request `number`.
fn ping(number: u64) -> ToListener {
    ToListener::Ask(Ask {
        number: request(number),
        deadline: None,
        held: held(),
        ask: ListenerAsk::Ping,
        trace: TRACE,
    })
}

/// A sink appending each line to a file.
struct ToFile(std::fs::File);

impl Sink for ToFile {
    fn append(&mut self, line: Offered<'_>) -> Appended {
        match self.0.write_all(line.text()) {
            Ok(()) => Appended::Written {
                at: Placed::NotInRing,
                took: u64::try_from(line.text().len()).unwrap_or(u64::MAX),
            },
            Err(error) => Appended::Failed(error.to_string()),
        }
    }

    fn abandon(&mut self) {}

    /// A contained reader's file keeps every line, and its reader writes no
    /// checkpoint yet.
    fn window(&self) -> verbatim_recording::recorder::Window {
        verbatim_recording::recorder::Window::Whole
    }
}

/// A blob store writing each blob to a file named by its hash.
struct Blobs(PathBuf);

impl Store for Blobs {
    fn put(&self, hash: Hash, bytes: &[u8]) -> Result<u64, String> {
        std::fs::write(self.0.join(hash.to_string()), bytes)
            .map(|()| 0)
            .map_err(|error| error.to_string())
    }
}

/// The listener's recorder, writing into `folder`, installed so that the
/// panic hook writes its `panic` lines, its starting thread the main one.
fn install_recorder(folder: &Path) -> &'static Recorder {
    use verbatim_recording::line::{
        Header, ProcessStart, Profile, ThreadRole, ThreadStart, VERSION, VideoStart, Windows,
    };
    let header = Header {
        version: VERSION,
        commit: "test".to_owned(),
        profile: Profile::Debug,
        windows: Windows {
            build: 1,
            revision: 0,
            display_version: Utf16::from("test"),
            uia_core: Utf16::from("test"),
        },
        frequency: NonZeroU64::MIN,
        offset: 0,
        video: VideoStart::None,
    };
    let log = std::fs::File::create(folder.join("log.jsonl")).expect("the log's file");
    let started = Recorder::start(
        Box::new(ToFile(log)),
        Box::new(Blobs(folder.to_owned())),
        LISTENER,
        &header,
        ProcessStart {
            pid: NonZeroU32::MIN,
            image: Utf16::from("test.exe"),
            created: 1,
            start: verbatim_recording::start::Start::Listener {
                ignored: Vec::new(),
                windows_crash_dumps: false,
            },
        },
        ThreadStart {
            name: Some(threads::MAIN.to_owned()),
            role: ThreadRole::Named("reader main".to_owned()),
            apartment: Apartment::Mta,
        },
        Box::new(|| 1),
    )
    .expect("the child's recorder starts");
    let Ok(installed) = verbatim_recording::recorder::install(started) else {
        panic!("a recorder was installed before");
    };
    installed
}

/// When Core plays its part.
struct Pacing {
    /// A fault point whose firing Core waits for before its first ask.
    after: Option<verbatim_faults::Guard>,
    /// Whether Core keeps its end open, once answered, until it has read the
    /// focus's event.
    until_focus: bool,
    /// Whether Core says the first program it is told of has exited.
    exits: bool,
}

/// Core's side, on a thread of the child's: sends each of `asks` once the
/// reader answered the one before, writing every message it reads to
/// `read.jsonl` in `folder` as it reads it, then closes its end after the
/// last answer, as `pacing` says, or keeps it open when it asks nothing,
/// and reads until the reader's end.
fn play_core(
    asks: Vec<ToListener>,
    (writes, reads): (OwnedHandle, OwnedHandle),
    folder: &Path,
    pacing: Pacing,
) {
    let mut core = Some(BlockingWriter::new(writes).expect("a writer"));
    let mut reader = BufReader::new(BlockingReader::new(reads).expect("a reader"));
    let mut file = std::fs::File::create(folder.join("read.jsonl")).expect("the read file");
    let write = |core: &mut Option<BlockingWriter>, body: Vec<u8>| {
        let mut frame = Vec::new();
        put_frame(&mut frame, |framed| framed.write_all(&body)).expect("framed");
        if let Some(core) = core {
            core.write_all(&frame).expect("written");
        }
    };
    let send = |core: &mut Option<BlockingWriter>, ask: &ToListener| {
        write(core, serde_json::to_vec(ask).expect("a message"));
    };
    let rules = ToUnstartedListener::Rules(fixtures::rules());
    write(&mut core, serde_json::to_vec(&rules).expect("the rules"));
    if let Some(after) = pacing.after {
        assert!(
            after.wait_fired(std::time::Duration::from_secs(5)),
            "the fault point never fired"
        );
        // The process ends without dropping it, as the reader ends.
        std::mem::forget(after);
    }
    let mut asks = asks.into_iter();
    // With nothing to ask, Core keeps its end open until the reader's own
    // end, so that the reader ends by what happened to it, not by Core.
    if let Some(first) = asks.next() {
        send(&mut core, &first);
    }
    let mut exits = pacing.exits;
    let mut answered = false;
    let mut read = Vec::new();
    while let Ok(Some(frame)) = read_frame(&mut reader) {
        let body = frame.parts().body.to_vec();
        file.write_all(&body).expect("written");
        file.write_all(b"\n").expect("written");
        file.flush().expect("flushed");
        let message: serde_json::Value = serde_json::from_slice(&body).expect("a message");
        if message.get("Answer").is_some() {
            match asks.next() {
                Some(ask) => send(&mut core, &ask),
                None => answered = true,
            }
        }
        if exits && let Some(process) = message.get("Process") {
            let program: Program = serde_json::from_value(process.clone()).expect("a program");
            let ProcessKey::Run(run) = program.key else {
                panic!("the focus's process could not be opened: {process}");
            };
            send(&mut core, &ToListener::Exited(run));
            exits = false;
        }
        read.push(message);
        if answered && (!pacing.until_focus || told_focus(&read)) {
            drop(core.take());
        }
    }
}

/// The child's run of `case`: the listener's root served over the real
/// shell, recording into `folder`, with the case's fault point armed.
fn child(case: Case, folder: &Path) -> ! {
    verbatim_process::panics::install(verbatim_process::panics::Policy::Ends);
    let recorder = install_recorder(folder);
    focus::make_own_window(matches!(case, Case::Callback));
    let armed = match case {
        Case::Plain | Case::Read => None,
        // The root starts the plain reads' worker, 0, then the focus's
        // application's two: 1, which checks its events, and 2, which reads
        // for it.
        Case::UnstartedJob => {
            fail_start(WorkerId::mint(1), StartFails::Saying);
            None
        }
        Case::EndedSilently => {
            fail_start(WorkerId::mint(1), StartFails::Silently);
            None
        }
        Case::UnstartedEnd => {
            fail_start(WorkerId::mint(2), StartFails::Saying);
            None
        }
        Case::Callback => Some(verbatim_faults::arm(
            verbatim_faults::Fault::UiaCallbackPanics,
            |kind: &verbatim_protocol::peer::EventKind| {
                *kind == verbatim_protocol::peer::EventKind::UiaFocus
            },
            1,
        )),
        Case::Job => Some(verbatim_faults::arm(
            verbatim_faults::Fault::ReaderJobPanics,
            |_: &u64| true,
            1,
        )),
        Case::Registration => Some(verbatim_faults::arm(
            verbatim_faults::Fault::RegistrationItemPanics,
            |_: &u64| true,
            1,
        )),
        Case::MainThread => Some(verbatim_faults::arm(
            verbatim_faults::Fault::ReaderMessagePanics,
            |place: &u32| *place == 3,
            1,
        )),
        Case::RefusedPost => Some(verbatim_process::port_queue::refused::<
            super::Posting<verbatim_protocol::peer::FromListener>,
        >(1)),
        Case::End => Some(verbatim_faults::arm(
            verbatim_faults::Fault::ReaderEndPanics,
            |(): &()| true,
            1,
        )),
    };
    let pacing = match case {
        Case::Plain | Case::End => {
            // The process ends without dropping it, as the reader ends.
            std::mem::forget(armed);
            Pacing {
                after: None,
                until_focus: true,
                exits: false,
            }
        }
        Case::Callback => Pacing {
            after: armed,
            until_focus: true,
            exits: false,
        },
        Case::Job
        | Case::Read
        | Case::Registration
        | Case::MainThread
        | Case::UnstartedJob
        | Case::UnstartedEnd
        | Case::EndedSilently
        | Case::RefusedPost => {
            // The process ends without dropping it, as the reader ends.
            std::mem::forget(armed);
            Pacing {
                after: None,
                until_focus: false,
                exits: matches!(case, Case::UnstartedEnd),
            }
        }
    };
    let (core_writes, commands) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
    let (core_reads, messages) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
    let playing = folder.to_owned();
    std::thread::spawn(move || {
        play_core(case.asks(), (core_writes, core_reads), &playing, pacing);
    });
    let shell = Shell::<FromListener>::new(
        Started {
            pipes: (commands, messages),
            recorder,
            own: None,
            origin: TRACE.origin(),
            fault: crate::reader::begin::StartFault::None,
        },
        Runs::Listener,
    )
    .expect("a shell");
    shell.serve(ListenerRoot::<Element>::new(BTreeSet::new()))
}

/// What a case's child recorded: its log, its blobs, what its Core read,
/// and its exit code.
struct Recorded {
    /// The log's bytes.
    bytes: Vec<u8>,
    /// The blobs, by hash.
    blobs: std::collections::BTreeMap<Hash, Vec<u8>>,
    /// What Core read, in order.
    read: Vec<serde_json::Value>,
    /// The child's exit code.
    code: Option<u32>,
    /// The child's error output, which a log that does not load shows.
    stderr: String,
}

impl Recorded {
    /// Its log, loaded.
    fn log(&self) -> verbatim_recording::load::Log {
        verbatim_recording::load::load_log(LISTENER, &self.bytes, &self.blobs)
            .unwrap_or_else(|error| panic!("the log loads: {error:?}\n{}", self.stderr))
    }

    /// Its log replayed alone, as its Core read it.
    fn replay(&self) -> ReaderReplayed {
        replay_reader(self.log(), &self.read).expect("a reader's log")
    }

    /// Its log checked as a recording's is, beside the log of a Core that did
    /// nothing, which a recording must hold: what that listed, or why the
    /// recording fails.
    fn checked(&self) -> Result<Listed, String> {
        let memory = Memory::start(LogId::Core {
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
        })
        .expect("a Core's log");
        let recorder = memory.recorder;
        let reads = move || {
            let main = recorder.thread(threads::MAIN, "main", Apartment::None);
            assert_eq!(main, Registered::Now);
            let mut files = api::Recorded::new(Disk, recorder);
            let _renderer =
                Renderer::read(&mut files, Path::new(CORES_FOLDER), &Settings::default());
        };
        std::thread::spawn(reads).join().expect("its main thread");
        let start = move || {
            let registered = recorder.thread(threads::CORE, "core", Apartment::None);
            // The hook's first table, which every Core's start writes.
            let before = Carrier::<carrier::Start>::of(recorder);
            let _ = KeysStart::new(&Settings::default()).tell(&before);
            registered
        };
        let registered = std::thread::spawn(start).join().expect("Core's thread");
        assert_eq!(registered, Registered::Now);
        let mut core = memory.log().expect("Core's log");
        for line in &mut core.lines {
            if let Kind::Process(process) = &mut line.line.kind {
                process.start = Start::Core(CoreStart {
                    arguments: Vec::new(),
                    folder: Utf16::from(CORES_FOLDER),
                    settings: FileRead::Code(2),
                    variables: Vec::new(),
                });
            }
        }
        let logs = vec![core, self.log()];
        let mut checked = check(Folder { logs }, Of::Scenario, Checks::Restores).expect("one Core");
        let only = checked.pop().expect("its part");
        assert!(checked.is_empty(), "{checked:?}");
        only.outcome
    }
}

/// The log `recorded`, stopped just before its one `panic` line, or just after
/// it where `after`, as a dump or a kill at that moment leaves it, replays with
/// no miss and no departure.
fn stops_at_its_panic(recorded: &Recorded) {
    for after in [true, false] {
        let mut log = recorded.log();
        let panic =
            |line: &verbatim_recording::load::Numbered| matches!(line.line.kind, Kind::Panic(_));
        let panic = log.lines.iter().position(panic).expect("a panic");
        log.lines.truncate(panic + usize::from(after));
        let sends = log
            .lines
            .iter()
            .filter(|line| matches!(line.line.kind, Kind::Send(Sent::Pipe(_))));
        let read = &recorded.read[..sends.count()];
        let judge = replay_reader(log, read).expect("a reader's log").judge;
        assert_eq!(judge.misses, Vec::<String>::new(), "after {after}");
        assert_eq!(judge.departures, Vec::<String>::new(), "after {after}");
    }
}

/// What a case's run gave: the replay of its log, what its Core read, its
/// exit code, and its log's shape.
struct Ran {
    /// What the replay did.
    replayed: ReaderReplayed,
    /// What its log lists as a recording's ([`Recorded::checked`]).
    checked: Result<Listed, String>,
    /// What Core read, in order.
    read: Vec<serde_json::Value>,
    /// The child's exit code.
    code: Option<u32>,
    /// The focuses its handler heard.
    heard: Heard,
    /// How many `panic` lines the log holds.
    panics: usize,
}

/// Runs `case` in a child recording into a new folder, the test `test`
/// run again, and gives what it recorded.
fn record(case: Case, test: &str) -> Recorded {
    if let Some(name) = std::env::var_os(CHILD) {
        let folder = PathBuf::from(std::env::var_os(FOLDER).expect("the child's folder"));
        child(Case::of(&name.to_string_lossy()), &folder);
    }
    // Named by the test, since two tests may record one case at once.
    let name = test.rsplit("::").next().unwrap_or(test);
    let folder = verbatim_test_temp::TempFolder::new(&format!("contained-{name}"));
    let mut child = std::process::Command::new(std::env::current_exe().expect("this test binary"))
        .args([
            test,
            "--exact",
            "--include-ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD, case.name())
        .env(FOLDER, folder.path())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the child starts");
    let mut errors = child.stderr.take().expect("the child's error output");
    let (ended, end) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut said = Vec::new();
        let read = errors.read_to_end(&mut said).map(|_| said);
        let _ = ended.send(read);
    });
    // Its error output ends as the child does.
    let stderr = end.recv_timeout(CHILD_LIMIT).unwrap_or_else(|_| {
        child.kill().expect("the child is ended");
        let said = end.recv().expect("the reading thread").expect("read");
        panic!(
            "the child had not ended after {CHILD_LIMIT:?}:\n{}",
            String::from_utf8_lossy(&said)
        );
    });
    let stderr = stderr.expect("the child's error output is read");
    let code = child
        .wait()
        .expect("the child ended")
        .code()
        .map(i32::cast_unsigned);
    let read: Vec<serde_json::Value> = std::fs::read_to_string(folder.join("read.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).expect("a message"))
        .collect();
    let mut blobs = std::collections::BTreeMap::new();
    for entry in std::fs::read_dir(&folder).expect("the folder").flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(hash) = Hash::parse(&name) {
            blobs.insert(hash, std::fs::read(entry.path()).expect("a blob"));
        }
    }
    let bytes = std::fs::read(folder.join("log.jsonl")).expect("the log");
    Recorded {
        bytes,
        blobs,
        read,
        code,
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    }
}

/// Runs `case` in a child recording into a new folder, and replays its
/// log alone, with what its Core read and its exit code; and, where it holds
/// one panic, the log stopped there ([`stops_at_its_panic`]).
fn run(case: Case, test: &str) -> Ran {
    let recorded = record(case, test);
    let indexed = Process::of(recorded.log());
    let count = |is: fn(&Kind) -> bool| indexed.lines.iter().filter(|line| is(&line.kind)).count();
    let heard = Heard::of(&indexed, &recorded);
    let panics = count(|kind| matches!(kind, Kind::Panic(_)));
    if panics == 1 {
        stops_at_its_panic(&recorded);
    }
    Ran {
        replayed: recorded.replay(),
        checked: recorded.checked(),
        read: recorded.read,
        code: recorded.code,
        heard,
        panics,
    }
}

/// Core's answers among what it read, in order: the listener also writes
/// its focus's process and event, at a time the desktop decides.
fn answers(read: &[serde_json::Value]) -> Vec<String> {
    read.iter()
        .filter_map(|message| message.get("Answer"))
        .map(ToString::to_string)
        .collect()
}

/// The replay missed nothing and departed from nothing, wrote Core what the
/// live reader wrote, and noted nothing but `past`, what its code did past the
/// panic, if it did anything there; and its log passes as a recording's.
fn went_past(ran: &Ran, past: Option<&str>) {
    let judge = &ran.replayed.judge;
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);
    assert_eq!(judge.departures, Vec::<String>::new());
    let notes: Vec<String> = judge.notes.iter().map(ToString::to_string).collect();
    match (notes.as_slice(), past) {
        ([], None) => {}
        ([note], Some(past)) => assert!(note.contains(past), "{note}"),
        (notes, past) => panic!("noted {notes:?}, not {past:?}"),
    }
    assert_eq!(ran.replayed.written, ran.read);
    let checked = ran.checked.as_ref().expect("its recording passes");
    assert_eq!(checked.departures, judge.departures);
    // Its Core takes nothing, so each message it was written is noted too.
    assert_eq!(checked.notes.len(), judge.notes.len() + ran.read.len());
    assert!(judge.notes.iter().all(|note| checked.notes.contains(note)));
}

/// The focus handler is called as the listener registers it, on the
/// registering thread inside `AddFocusChangedEventHandler`; the replay
/// delivers it inside that call, so the registration's turn goes on whole,
/// each later registration is answered, and the focus's event reaches Core as
/// it did live.
#[test]
fn a_callback_delivered_inside_its_registration_call_replays_inside_it() {
    let ran = run(
        Case::Plain,
        "reader::shell::contained::a_callback_delivered_inside_its_registration_call_replays_inside_it",
    );
    ran.heard.inside();
    went_past(&ran, None);
    assert!(told_focus(&ran.read), "{:?}", ran.read);
    let answered = answers(&ran.read);
    assert_eq!(answered.len(), 1, "{:?}", ran.read);
    assert!(answered[0].contains("Pong"), "{:?}", ran.read);
    assert_eq!(ran.code, Some(ReaderEnd::PipeClosed.code()));
}

/// A worker's job that panicked live is answered `Ended` in the replay
/// too, and Core's next request is answered as live: the panic was in code
/// only the live worker runs, its fault point, so the replay's job runs
/// whole, its reads past the panic unlisted, and the reader goes on.
#[test]
fn a_contained_worker_panic_replays_past_it() {
    let ran = run(
        Case::Job,
        "reader::shell::contained::a_contained_worker_panic_replays_past_it",
    );
    assert_eq!(ran.panics, 1);
    went_past(&ran, Some("a clock read"));
    assert!(
        ran.replayed.ended,
        "by the end of Core's pipe, as the live one"
    );
    let answered = answers(&ran.read);
    assert_eq!(answered.len(), 2, "{:?}", ran.read);
    assert!(answered[0].contains("\"Ended\""), "{:?}", ran.read);
    assert!(answered[1].contains("Pong"), "{:?}", ran.read);
    assert_eq!(ran.code, Some(ReaderEnd::PipeClosed.code()));
}

/// A worker ends as its channel closes, at its reader's clean end, which
/// Core's close begins: its `over` line alone says it. No `send` holds an end,
/// and the replay, which runs none either, misses and departs nothing.
#[test]
fn a_worker_ends_as_its_channel_closes_live_and_replayed() {
    let recorded = record(
        Case::Read,
        "reader::shell::contained::a_worker_ends_as_its_channel_closes_live_and_replayed",
    );
    assert_eq!(recorded.code, Some(ReaderEnd::PipeClosed.code()));
    let log = recorded.log();
    let of_worker = |content: &str| {
        let content: serde_json::Value = serde_json::from_str(content).expect("an item");
        ["Job", "End"].map(|kind| usize::from(content.get(kind).is_some()))
    };
    let sent = (log.lines.iter()).filter_map(|numbered| {
        if let Kind::Send(Sent::Hand { item: content, .. }) = &numbered.line.kind {
            Some(of_worker(content.text()))
        } else {
            None
        }
    });
    let [jobs, ends] = sent.fold([0, 0], |[jobs, ends], [job, end]| [jobs + job, ends + end]);
    assert!(jobs >= 1, "a worker ran the read");
    assert_eq!(ends, 0, "no item says a worker's end");
    let over = verbatim_recording::closes::closes(&log);
    assert_eq!(over[&verbatim_recording::threads::worker(0)], ["Ended"]);
    let replayed = recorded.replay();
    let judge = &replayed.judge;
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);
    assert!(judge.departures.is_empty(), "{:?}", judge.departures);
    assert_eq!(replayed.written, recorded.read);
    assert_eq!(answers(&recorded.read).len(), 1, "{:?}", recorded.read);
}

/// A worker that could not start ends the reader `StartFailed`, live and
/// replayed, though its thread had ended when the root sent it `what`
/// before taking its word, which says why.
fn unstarted(case: Case, what: &str, test: &str) {
    let recorded = record(case, test);
    let ended = recorded.code.map(ReaderEnd::of_code);
    assert_eq!(
        recorded.code,
        Some(ReaderEnd::StartFailed.code()),
        "{ended:?}: {}",
        recorded.stderr
    );
    let log = recorded.log();
    let sent: Vec<serde_json::Value> = (log.lines.iter())
        .filter_map(|numbered| {
            let Kind::Send(Sent::Hand { item: content, .. }) = &numbered.line.kind else {
                return None;
            };
            serde_json::from_str(content.text()).ok()
        })
        .collect();
    let said = |kind: &str| sent.iter().find_map(|content| content.get(kind));
    assert!(said(what).is_some(), "the root sent it: {sent:?}");
    let why = said("Unstarted").expect("its word").to_string();
    assert!(why.contains("start fails at its fault point"), "{why}");
    let replayed = recorded.replay();
    let judge = &replayed.judge;
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);
    assert!(judge.departures.is_empty(), "{:?}", judge.departures);
    assert_eq!(replayed.written, recorded.read);
    assert!(replayed.ended);
}

/// A job sent to it.
#[test]
fn a_worker_that_could_not_start_ends_the_reader_past_a_job_sent_to_it() {
    unstarted(
        Case::UnstartedJob,
        "Job",
        "reader::shell::contained::a_worker_that_could_not_start_ends_the_reader_past_a_job_sent_to_it",
    );
}

/// A job sent to a worker whose thread ended without a word is a defect.
#[test]
fn a_job_for_a_worker_that_ended_without_a_word_is_a_defect() {
    let recorded = record(
        Case::EndedSilently,
        "reader::shell::contained::a_job_for_a_worker_that_ended_without_a_word_is_a_defect",
    );
    assert_eq!(recorded.code, Some(ReaderEnd::Defect.code()));
}

/// Its end sent to it.
#[test]
fn a_worker_that_could_not_start_ends_the_reader_past_an_end_sent_to_it() {
    unstarted(
        Case::UnstartedEnd,
        "End",
        "reader::shell::contained::a_worker_that_could_not_start_ends_the_reader_past_an_end_sent_to_it",
    );
}

/// The registration thread's panic, at the desktop's registration, ends the
/// reader in the replay as it did live.
#[test]
fn a_contained_registration_panic_replays_past_it() {
    let ran = run(
        Case::Registration,
        "reader::shell::contained::a_contained_registration_panic_replays_past_it",
    );
    assert_eq!(ran.panics, 1);
    went_past(&ran, Some("CacheRequest"));
    assert!(ran.replayed.ended);
    assert_eq!(ran.code, Some(ReaderEnd::Panicked.code()));
}

/// An item the main thread's port refuses ends the reader at once, whichever
/// thread posted it, rather than leave its main thread waiting for what is lost.
#[test]
fn a_post_the_main_threads_port_refuses_ends_the_reader() {
    let recorded = record(
        Case::RefusedPost,
        "reader::shell::contained::a_post_the_main_threads_port_refuses_ends_the_reader",
    );
    assert_eq!(
        recorded.code,
        Some(ReaderEnd::Panicked.code()),
        "{}",
        recorded.stderr
    );
}

/// The main thread's panic reading Core's second message ends the reader in
/// the replay where it ended live, after the first message's answer.
#[test]
fn a_contained_main_thread_panic_ends_the_reader_where_it_ended_live() {
    let ran = run(
        Case::MainThread,
        "reader::shell::contained::a_contained_main_thread_panic_ends_the_reader_where_it_ended_live",
    );
    assert_eq!(ran.panics, 1);
    went_past(&ran, None);
    let answered = answers(&ran.read);
    assert_eq!(answered.len(), 1, "{:?}", ran.read);
    assert!(answered[0].contains("Pong"), "{:?}", ran.read);
    assert!(ran.replayed.ended);
    assert_eq!(ran.code, Some(ReaderEnd::Panicked.code()));
}

/// A panic in the reader's clean end, after its last turn, is no catch's:
/// the replay does not take it for that turn's contained panic, though Core
/// read the reader ending panicked, so the reader ends there as Core's
/// closed end ended it live, with no departure. The replay's registrations end
/// too, where the live thread's log stopped with its process.
#[test]
fn a_panic_in_the_clean_end_is_not_taken_for_the_last_turns() {
    let ran = run(
        Case::End,
        "reader::shell::contained::a_panic_in_the_clean_end_is_not_taken_for_the_last_turns",
    );
    assert_eq!(ran.panics, 1);
    went_past(&ran, Some("Uia"));
    assert!(told_focus(&ran.read), "{:?}", ran.read);
    assert_eq!(ran.code, Some(ReaderEnd::Panicked.code()));
}

/// The focus handler's panic, inside the listener's registration call,
/// drops the focus's event in the replay as it did live, taking its event
/// number, and the reader goes on: Core's ping is answered, and the next
/// focus's event reaches Core.
#[test]
fn a_contained_callback_panic_replays_past_it() {
    let ran = run(
        Case::Callback,
        "reader::shell::contained::a_contained_callback_panic_replays_past_it",
    );
    let panicked = ran.heard.inside();
    assert_eq!(ran.panics, 1);
    went_past(&ran, None);
    let told = focus::told(&ran.read);
    assert!(
        !told.is_empty() && !told.contains(&panicked),
        "{panicked} panicked: {:?}",
        ran.read
    );
    let answered = answers(&ran.read);
    assert_eq!(answered.len(), 1, "{:?}", ran.read);
    assert!(answered[0].contains("Pong"), "{:?}", ran.read);
    assert_eq!(ran.code, Some(ReaderEnd::PipeClosed.code()));
}
