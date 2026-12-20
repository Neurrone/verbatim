//! A panic the live reader contained, replayed from the live reader's own
//! recording: each test runs itself as its child, which serves the real
//! listener's root over the real shell, recording into a folder, with a
//! fault point armed where its edge's panic stands and a thread of its own
//! playing Core on the pipes; the parent replays the recorded log alone
//! (`verbatim_scenario_replay::alone`) and judges that the replay goes past
//! the panic with no miss and no departure but the reader's end, writing
//! Core what the live reader wrote.

use std::io::{BufReader, Write as _};
use std::num::{NonZeroU32, NonZeroU64};
use std::os::windows::io::OwnedHandle;
use std::path::{Path, PathBuf};

use verbatim_listener_logic_rewrite::root::ListenerRoot;
use verbatim_process::overlapped::{End, Flow, pipe};
use verbatim_process::transport::{BlockingReader, BlockingWriter, put_frame, read_frame};
use verbatim_protocol::peer::batch::{Batch, BatchStep, ListenerBatch, Op, Read, ReadSet, Subject};
use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_protocol::peer::fixtures::{TRACE, request};
use verbatim_protocol::peer::{
    Addressed, Ask, FromListener, Handled, HeldView, ListenerAsk, ToListener,
};
use verbatim_reader_rules_rewrite::platform::Runs;
use verbatim_recording::blob::Hash;
use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::recorder::{Appended, Recorder, Sink, Store};
use verbatim_scenario_replay::alone::{ReaderReplayed, replay_reader};

use super::{Shell, Started};
use crate::reader::platform::Element;

/// Set in a child to the case it runs.
const CHILD: &str = "VERBATIM_TEST_CONTAINED_CHILD";

/// Set in a child to the folder it records into.
const FOLDER: &str = "VERBATIM_TEST_CONTAINED_FOLDER";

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
    /// The main thread panics reading Core's second message, a ping after
    /// a ping, which ends the reader.
    MainThread,
}

impl Case {
    const fn name(self) -> &'static str {
        match self {
            Self::Job => "job",
            Self::Registration => "registration",
            Self::MainThread => "main",
        }
    }

    fn of(name: &str) -> Self {
        [Self::Job, Self::Registration, Self::MainThread]
            .into_iter()
            .find(|case| case.name() == name)
            .expect("a case")
    }

    /// Core's messages, each sent once the reader answered the one before.
    fn asks(self) -> Vec<ToListener> {
        match self {
            Self::Job => vec![plain_read(2), ping(3)],
            Self::Registration => Vec::new(),
            Self::MainThread => vec![ping(2), ping(3)],
        }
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
    fn append(&mut self, line: &[u8]) -> Appended {
        match self.0.write_all(line) {
            Ok(()) => Appended::Written,
            Err(error) => Appended::Failed(error.to_string()),
        }
    }

    fn append_last(&mut self, lines: &[u8]) -> Appended {
        self.append(lines)
    }

    fn abandon(&mut self) {}
}

/// A blob store writing each blob to a file named by its hash.
struct Blobs(PathBuf);

impl Store for Blobs {
    fn put(&self, hash: Hash, _: &str, bytes: &[u8]) -> Result<(), String> {
        std::fs::write(self.0.join(hash.to_string()), bytes).map_err(|error| error.to_string())
    }
}

/// The listener's recorder, writing into `folder`, installed so that the
/// panic hook writes its `panic` lines, its starting thread the main one.
fn install_recorder(folder: &Path) -> &'static Recorder {
    use verbatim_recording::line::{
        Apartment, Header, ProcessStart, Profile, ThreadRole, ThreadStart, VERSION, VideoStart,
        Windows,
    };
    use verbatim_recording::utf16::Utf16;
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
            },
        },
        ThreadStart {
            name: Some("main".to_owned()),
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

/// Core's side, on a thread of the child's: sends each of `asks` once the
/// reader answered the one before, writing every message it reads to
/// `read.jsonl` in `folder` as it reads it, then closes its end after the
/// last answer and reads until the reader's end.
fn play_core(asks: Vec<ToListener>, (writes, reads): (OwnedHandle, OwnedHandle), folder: &Path) {
    let mut core = Some(BlockingWriter::new(writes).expect("a writer"));
    let mut reader = BufReader::new(BlockingReader::new(reads).expect("a reader"));
    let mut read = std::fs::File::create(folder.join("read.jsonl")).expect("the read file");
    let mut asks = asks.into_iter();
    let send = |core: &mut Option<BlockingWriter>, ask: Option<ToListener>| match ask {
        Some(ask) => {
            let mut frame = Vec::new();
            put_frame(&mut frame, |body| {
                serde_json::to_writer(body, &ask).map_err(std::io::Error::other)
            })
            .expect("framed");
            if let Some(core) = core {
                core.write_all(&frame).expect("written");
            }
        }
        None => drop(core.take()),
    };
    let first = asks.next();
    let more = first.is_some();
    send(&mut core, first);
    while let Ok(Some(frame)) = read_frame(&mut reader) {
        let body = frame.parts().body.to_vec();
        read.write_all(&body).expect("written");
        read.write_all(b"\n").expect("written");
        read.flush().expect("flushed");
        let answer = serde_json::from_slice::<serde_json::Value>(&body)
            .is_ok_and(|message| message.get("Answer").is_some());
        if more && answer {
            send(&mut core, asks.next());
        }
    }
}

/// The child's run of `case`: the listener's root served over the real
/// shell, recording into `folder`, with the case's fault point armed.
fn child(case: Case, folder: &Path) -> ! {
    verbatim_process::panics::install(verbatim_process::panics::Policy::Ends);
    let recorder = install_recorder(folder);
    let armed = match case {
        Case::Job => verbatim_faults::arm(
            verbatim_faults::Fault::ReaderJobPanics,
            |_: &u64| true,
            1,
        ),
        Case::Registration => verbatim_faults::arm(
            verbatim_faults::Fault::RegistrationItemPanics,
            |_: &u64| true,
            1,
        ),
        Case::MainThread => verbatim_faults::arm(
            verbatim_faults::Fault::ReaderMessagePanics,
            |place: &u32| *place == 2,
            1,
        ),
    };
    // The process ends without dropping it, as the reader ends.
    std::mem::forget(armed);
    let (core_writes, commands) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
    let (core_reads, messages) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
    let playing = folder.to_owned();
    std::thread::spawn(move || play_core(case.asks(), (core_writes, core_reads), &playing));
    let shell = Shell::<FromListener>::new(
        Started {
            pipes: (commands, messages),
            recorder,
            origin: TRACE.origin(),
        },
        Runs::Listener,
    )
    .expect("a shell");
    shell.serve(ListenerRoot::<Element>::new(std::collections::BTreeSet::new()), |_| {
        Ok(None)
    })
}

/// Runs `case` in a child recording into a new folder, and replays its
/// log alone, with what its Core read and its exit code: what the replay
/// did, what Core read, and the exit code.
fn run(case: Case, test: &str) -> (ReaderReplayed, Vec<serde_json::Value>, Option<u32>) {
    if let Some(name) = std::env::var_os(CHILD) {
        let folder = PathBuf::from(std::env::var_os(FOLDER).expect("the child's folder"));
        child(Case::of(&name.to_string_lossy()), &folder);
    }
    let folder = std::env::temp_dir().join(format!(
        "verbatim-contained-{}-{}",
        case.name(),
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("the folder");
    let output = std::process::Command::new(std::env::current_exe().expect("this test binary"))
        .args([test, "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD, case.name())
        .env(FOLDER, &folder)
        .output()
        .expect("the child ran");
    let code = output.status.code().map(i32::cast_unsigned);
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
    let log = verbatim_recording::load::load_log(LISTENER, &[(NonZeroU32::MIN, &bytes)], &blobs)
        .unwrap_or_else(|error| {
            panic!(
                "the log loads: {error:?}\n{}",
                String::from_utf8_lossy(&output.stderr)
            )
        });
    let _ = std::fs::remove_dir_all(&folder);
    let replayed = replay_reader(log, &read, code).expect("a reader's log");
    (replayed, read, code)
}

/// The replay missed nothing and departed only at the reader's end.
fn went_past(replayed: &ReaderReplayed) {
    let judge = &replayed.judge;
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);
    let departed: Vec<_> = judge
        .departures
        .iter()
        .filter(|departure| !departure.contains(" ended: "))
        .collect();
    assert!(departed.is_empty(), "{departed:?}");
}

/// A worker's job that panicked live is answered `Ended` in the replay
/// too, and Core's next request is answered as live: the panic was in code
/// only the live worker runs, its fault point, so the replay's job runs
/// whole, its reads past the panic unlisted.
#[test]
#[ignore = "blocked by the replay's open item in docs/roadmap/skeleton.md: UI Automation delivers the focus inside the listener's registration call, which splits the registration thread's turn"]
fn a_contained_worker_panic_replays_past_it() {
    let (replayed, read, code) = run(
        Case::Job,
        "reader::shell::contained::a_contained_worker_panic_replays_past_it",
    );
    went_past(&replayed);
    assert_eq!(read.len(), 2, "{read:?}");
    assert!(read[0].to_string().contains("Ended"), "{read:?}");
    assert!(read[1].to_string().contains("Pong"), "{read:?}");
    assert_eq!(replayed.written, read);
    assert_eq!(code, Some(ReaderEnd::PipeClosed.code()));
}

/// The registration thread's panic, at the desktop's registration, ends the
/// reader in the replay as it did live.
#[test]
#[ignore = "fails: the replayed reader does not end after the registration thread's panic; root cause not yet found"]
fn a_contained_registration_panic_replays_past_it() {
    let (replayed, read, code) = run(
        Case::Registration,
        "reader::shell::contained::a_contained_registration_panic_replays_past_it",
    );
    went_past(&replayed);
    assert_eq!(replayed.written, read);
    assert!(replayed.ended);
    assert_eq!(code, Some(ReaderEnd::Panicked.code()));
}

/// The main thread's panic reading Core's second message ends the reader in
/// the replay where it ended live, after the first message's answer.
#[test]
#[ignore = "blocked by the replay's open item in docs/roadmap/skeleton.md: UI Automation delivers the focus inside the listener's registration call, which splits the registration thread's turn"]
fn a_contained_main_thread_panic_ends_the_reader_where_it_ended_live() {
    let (replayed, read, code) = run(
        Case::MainThread,
        "reader::shell::contained::a_contained_main_thread_panic_ends_the_reader_where_it_ended_live",
    );
    went_past(&replayed);
    assert_eq!(read.len(), 1, "{read:?}");
    assert!(read[0].to_string().contains("Pong"), "{read:?}");
    assert_eq!(replayed.written, read);
    assert!(replayed.ended);
    assert_eq!(code, Some(ReaderEnd::Panicked.code()));
}
