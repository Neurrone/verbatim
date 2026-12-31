//! The recorder's logs read back by the loader and finalized, and what they may
//! say of each other.

mod finalizing;
mod loading;
mod pairs;
mod recording;
mod spans;

use std::collections::{BTreeMap, VecDeque};
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::blob::Hash;
use crate::ids::{Dir, LogId, PipeId, PipePlace, ReaderRole, ThreadNo};
use crate::line::{
    Apartment, Clock, Header, Json, Kind, Line, Origin, ProcessStart, Profile, ThreadRole,
    ThreadStart, VERSION, VideoStart, Windows, header_text,
};
use crate::load::{LoadError, Log, load_log};
use crate::memory::MemoryStore;
use crate::recorder::{Appended, Offered, Placed, Recorder, Sink};

/// A line a sink that keeps no ring wrote; this test's sink keeps every
/// line, so no checkpoint counts its bytes.
const WRITTEN: Appended = Appended::Written {
    at: Placed::NotInRing,
    took: 0,
};
use crate::utf16::Utf16;

/// What a [`Buffer`] does with the line it is offered: written, lost or
/// failed by its script, in turn, and written once the script is done;
/// or a call back into the test before it writes.
enum Step {
    /// As the sink answers.
    Answer(Appended),
    /// Runs the test's closure, then writes the line.
    Then(Box<dyn FnOnce() + Send>),
}

/// A sink into a shared buffer, following its script, which also records
/// every line it was offered.
struct Buffer {
    bytes: Arc<Mutex<Vec<u8>>>,
    offered: Arc<Mutex<Vec<String>>>,
    script: VecDeque<Step>,
    abandoned: Arc<std::sync::atomic::AtomicBool>,
}

impl Sink for Buffer {
    fn append(&mut self, line: Offered<'_>) -> Appended {
        let line = line.text();
        self.offered
            .lock()
            .unwrap()
            .push(String::from_utf8(line.to_vec()).unwrap());
        let outcome = match self.script.pop_front() {
            Some(Step::Answer(outcome)) => outcome,
            Some(Step::Then(then)) => {
                then();
                WRITTEN
            }
            None => WRITTEN,
        };
        if outcome == WRITTEN {
            self.bytes.lock().unwrap().extend_from_slice(line);
        }
        outcome
    }

    fn abandon(&mut self) {
        self.abandoned.store(true, Ordering::Relaxed);
    }

    fn window(&self) -> crate::recorder::Window {
        crate::recorder::Window::Whole
    }
}

fn header() -> Header {
    Header {
        version: VERSION,
        commit: "abc".to_owned(),
        profile: Profile::Debug,
        windows: Windows {
            build: 26300,
            revision: 1,
            display_version: Utf16::from("25H2"),
            uia_core: Utf16::from("10.0.26300.1"),
        },
        frequency: NonZeroU64::new(10_000_000).unwrap(),
        offset: 1_000,
        video: VideoStart::None,
    }
}

fn core_id(pid: u32) -> LogId {
    LogId::Core {
        pid: NonZeroU32::new(pid).unwrap(),
        generation: NonZeroU32::MIN,
    }
}

fn outpost_id(pid: u32) -> LogId {
    LogId::Reader {
        role: ReaderRole::Outpost,
        pid: NonZeroU32::new(pid).unwrap(),
        generation: NonZeroU32::MIN,
        peer: std::num::NonZeroU64::MIN,
    }
}

fn main_thread() -> ThreadStart {
    ThreadStart {
        name: Some("main".to_owned()),
        role: ThreadRole::Named("main".to_owned()),
        apartment: Apartment::None,
    }
}

fn process_start<C>() -> ProcessStart<C> {
    ProcessStart {
        pid: NonZeroU32::MIN,
        image: Utf16::from("core.exe"),
        created: 1,
        start: crate::start::Start::Unreplayed,
    }
}

/// A recorder's log and what its sink was offered.
struct Recorded {
    recorder: Recorder,
    bytes: Arc<Mutex<Vec<u8>>>,
    offered: Arc<Mutex<Vec<String>>>,
}

/// A recorder for `log` over a buffer with `script`, its clock counting
/// one microsecond a read from `from`.
fn recorder(log: LogId, script: Vec<Step>, from: u64) -> Recorded {
    let bytes = Arc::new(Mutex::new(Vec::new()));
    let offered = Arc::new(Mutex::new(Vec::new()));
    let sink = Buffer {
        bytes: Arc::clone(&bytes),
        offered: Arc::clone(&offered),
        script: script.into(),
        abandoned: Arc::default(),
    };
    let clock = Arc::new(AtomicU64::new(from));
    let recorder = Recorder::start(
        Box::new(sink),
        Box::new(MemoryStore::default()),
        log,
        &header(),
        process_start(),
        main_thread(),
        (
            Box::new(move || clock.fetch_add(1, Ordering::Relaxed)),
            || Apartment::None,
        ),
    )
    .unwrap();
    Recorded {
        recorder,
        bytes,
        offered,
    }
}

/// The header, the process line and the main thread's line written, then
/// `rest`.
fn opened(rest: Vec<Appended>) -> Vec<Step> {
    [WRITTEN, WRITTEN, WRITTEN]
        .into_iter()
        .chain(rest)
        .map(Step::Answer)
        .collect()
}

fn load(log: LogId, bytes: &Arc<Mutex<Vec<u8>>>) -> Result<Log, LoadError> {
    let bytes = bytes.lock().unwrap().clone();
    load_log(log, &bytes, &empty())
}

/// A blob store that holds nothing, for a log that names no blob.
fn empty() -> BTreeMap<Hash, Vec<u8>> {
    BTreeMap::new()
}

fn kinds(log: &Log) -> Vec<(u64, &'static str)> {
    log.lines
        .iter()
        .map(|line| (line.n.get(), line.line.kind.name()))
        .collect()
}

fn pipe(child: LogId, dir: Dir, place: u32) -> PipePlace {
    PipePlace {
        pipe: PipeId { child, dir },
        place: NonZeroU32::new(place).unwrap(),
    }
}

/// A process API recorded into `recorder`, whose calls a test makes: process 1
/// opens, as an object, and any other is refused with -1.
fn typed(recorder: &Recorder) -> verbatim_windows_calls::api::Recorded<crate::api_tests::Fake> {
    let recorder: &'static Recorder = Box::leak(Box::new(recorder.clone()));
    verbatim_windows_calls::api::Recorded::new(crate::api_tests::Fake, recorder)
}

fn json(item: &serde_json::Value) -> Json {
    Json::of(item).unwrap()
}

/// `lines`, written as one log after `header`.
fn log_text_with(header: &Header, lines: &[Line]) -> String {
    let mut text = header_text(header).unwrap();
    for line in lines {
        text.push_str(&line.text().unwrap());
    }
    text
}

/// `lines`, written as one log after the header.
fn log_text(lines: &[Line]) -> String {
    log_text_with(&header(), lines)
}

fn line(p: LogId, th: u32, t: u64, kind: Kind) -> Line {
    Line {
        p,
        th: Origin::Thread(ThreadNo(NonZeroU32::new(th).unwrap())),
        t,
        kind,
    }
}

fn finalizer(p: LogId, kind: Kind) -> Line {
    Line {
        p,
        th: Origin::Finalizer,
        t: 9,
        kind,
    }
}

fn opening(p: LogId) -> Vec<Line> {
    vec![
        line(p, 1, 0, Kind::Process(Box::new(process_start()))),
        line(p, 1, 0, Kind::Thread(main_thread())),
    ]
}

fn thread_line(p: LogId, th: u32) -> Line {
    line(p, th, 1, Kind::Thread(main_thread()))
}

fn clock_line(p: LogId, th: u32) -> Line {
    line(p, th, 1, Kind::Clock(Clock { us: 1 }))
}

/// Loads `lines` as `log`, and returns the rule it broke.
fn refused(log: LogId, lines: &[Line]) -> String {
    match load_log(log, log_text(lines).as_bytes(), &empty()) {
        Err(LoadError::Rule { why, .. }) => why,
        other => panic!("not refused by a rule: {other:?}"),
    }
}

/// `opening(log)` followed by `rest`.
fn opened_with(log: LogId, rest: Vec<Line>) -> Vec<Line> {
    let mut lines = opening(log);
    lines.extend(rest);
    lines
}
