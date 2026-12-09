//! The recorder's logs read back by the loader, finalized and sealed.

use std::collections::VecDeque;
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::finalize::{FinalizeError, Finalized, finalize};
use crate::ids::{Dir, LogId, PipeId, PipePlace, Role, ThreadNo};
use crate::line::{
    Answer, Apartment, Call, End, Header, Kind, Line, Origin, ProcessStart, Receive, Sent, StopWhy,
    Take, ThreadRole, ThreadStart, VERSION, Windows, header_text,
};
use crate::load::{Ending, Folder, LoadError, Log, load_folder, load_log, load_sealed};
use crate::raw::Raw;
use crate::recorder::{Appended, ObjectRef, Recorder, Registered, Sink, Stamp};
use crate::seal::{SealError, seal};
use crate::utf16::Utf16;

/// A sink into a shared buffer, which loses or fails the lines its script
/// says, in turn, and writes the rest.
struct Buffer {
    bytes: Arc<Mutex<Vec<u8>>>,
    script: VecDeque<Appended>,
}

impl Sink for Buffer {
    fn append(&mut self, line: &[u8]) -> Appended {
        let outcome = self.script.pop_front().unwrap_or(Appended::Written);
        if outcome == Appended::Written {
            self.bytes.lock().unwrap().extend_from_slice(line);
        }
        outcome
    }
}

fn header() -> Header {
    Header {
        version: VERSION,
        commit: "abc".to_owned(),
        profile: "debug".to_owned(),
        windows: Windows {
            build: 26300,
            revision: 1,
            display_version: Utf16::from("25H2"),
            uia_core: Utf16::from("10.0.26300.1"),
        },
        frequency: NonZeroU64::new(10_000_000).unwrap(),
        offset: 1_000,
    }
}

fn id(role: Role, pid: u32) -> LogId {
    LogId {
        role,
        pid: NonZeroU32::new(pid).unwrap(),
        generation: NonZeroU32::MIN,
    }
}

fn main_thread() -> ThreadStart {
    ThreadStart {
        name: Some("main".to_owned()),
        role: ThreadRole::Named("main".to_owned()),
        apartment: Apartment::None,
    }
}

/// A recorder for `log` over a buffer with `script`, its clock counting
/// one microsecond a read from `from`.
fn recorder(log: LogId, script: Vec<Appended>, from: u64) -> (Recorder, Arc<Mutex<Vec<u8>>>) {
    let bytes = Arc::new(Mutex::new(Vec::new()));
    let sink = Buffer {
        bytes: Arc::clone(&bytes),
        script: script.into(),
    };
    let clock = Arc::new(AtomicU64::new(from));
    let recorder = Recorder::start(
        Box::new(sink),
        log,
        &header(),
        ProcessStart {
            image: Utf16::from("verbatim.exe"),
        },
        main_thread(),
        Box::new(move || clock.fetch_add(1, Ordering::Relaxed)),
    )
    .unwrap();
    (recorder, bytes)
}

fn load(log: LogId, bytes: &Arc<Mutex<Vec<u8>>>) -> Result<Log, LoadError> {
    let bytes = bytes.lock().unwrap().clone();
    load_log(log, &[(NonZeroU32::MIN, &bytes)])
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

#[test]
fn a_recorded_process_reads_back_whole_and_in_order() {
    let core = id(Role::Core, 10);
    let outpost = id(Role::Outpost, 20);
    let (recorder, bytes) = recorder(core, Vec::new(), 100);
    let worker = {
        let recorder = recorder.clone();
        std::thread::spawn(move || {
            assert_eq!(
                recorder.thread("worker", "worker", Apartment::Mta),
                Registered::Now
            );
            assert_eq!(
                recorder.thread("worker", "worker", Apartment::Mta),
                Registered::Before
            );
            let element = recorder.mint();
            let answer = recorder.call(
                "IUIAutomation::GetFocusedElement",
                Vec::new,
                || 7_u32,
                |_| match element {
                    ObjectRef::Id(object) => Raw::Object(object),
                    ObjectRef::Off => Raw::Null,
                },
            );
            assert_eq!(answer, 7);
            recorder.send("done".to_owned())
        })
    };
    let done = worker.join().unwrap();
    assert!(matches!(done.stamp(), Stamp::Line(_)));
    assert_eq!(recorder.take(done), "done");
    recorder.pipe_send(pipe(outpost, Dir::ToChild, 1));
    let message = recorder.receive(pipe(outpost, Dir::ToCore, 1), 42_u32);
    recorder.clock(5);
    assert_eq!(recorder.take(message), 42);
    recorder.quit();
    assert_eq!(recorder.stopped(), Some(StopWhy::Quit));
    recorder.clock(6);

    let log = load(core, &bytes).unwrap();
    assert_eq!(
        kinds(&log),
        [
            (1, "process"),
            (2, "thread"),
            (3, "thread"),
            (4, "call"),
            (5, "answer"),
            (6, "send"),
            (7, "take"),
            (8, "send"),
            (9, "receive"),
            (10, "clock"),
            (11, "take"),
            (12, "stopped"),
        ]
    );
    assert_eq!(log.ending, Ending::Unfinalized { torn: None });
    let line = |n: usize| &log.lines[n - 1].line;
    assert_eq!(
        line(7).kind,
        Kind::Take(Take::Line(NonZeroU64::new(6).unwrap()))
    );
    assert_eq!(
        line(11).kind,
        Kind::Take(Take::Line(NonZeroU64::new(9).unwrap()))
    );
    assert_eq!(
        line(5).kind,
        Kind::Answer(Answer {
            call: NonZeroU64::new(4).unwrap(),
            result: Raw::Object("o2.1".parse().unwrap()),
        })
    );
    let worker = Origin::Thread(ThreadNo(NonZeroU32::new(2).unwrap()));
    assert_eq!(
        [line(3).th, line(4).th, line(5).th, line(6).th],
        [worker; 4]
    );
    let times: Vec<u64> = log.lines.iter().map(|line| line.line.t).collect();
    assert!(times.is_sorted(), "{times:?}");
}

#[test]
fn a_recorder_that_is_off_writes_nothing_and_stamps_off() {
    let recorder = Recorder::off();
    assert_eq!(
        recorder.thread("a", "b", Apartment::Sta),
        Registered::NotRecording
    );
    assert_eq!(recorder.mint(), ObjectRef::Off);
    let item = recorder.send(1_u8);
    assert_eq!(item.stamp(), Stamp::Off);
    assert_eq!(
        recorder.call(
            "x",
            || panic!("arguments read"),
            || 3,
            |_| panic!("answer read")
        ),
        3
    );
    assert_eq!(recorder.take(item), 1);
}

#[test]
fn a_lost_line_is_counted_in_a_gap_and_its_take_is_accepted() {
    let core = id(Role::Core, 11);
    // The header, the process line and the thread line are written; the
    // send is lost; the gap and the take are written.
    let (recorder, bytes) = recorder(
        core,
        vec![
            Appended::Written,
            Appended::Written,
            Appended::Written,
            Appended::Lost,
        ],
        0,
    );
    let item = recorder.send(1_u8);
    assert_eq!(item.stamp(), Stamp::Line(NonZeroU64::new(3).unwrap()));
    recorder.take(item);
    let log = load(core, &bytes).unwrap();
    assert_eq!(
        kinds(&log),
        [(1, "process"), (2, "thread"), (4, "gap"), (5, "take")]
    );
}

#[test]
fn a_take_of_a_stamp_no_line_holds_is_refused() {
    let core = id(Role::Core, 12);
    let (recorder, bytes) = recorder(core, Vec::new(), 0);
    recorder.take(recorder.send(1_u8));
    // Broken on purpose: the send line is removed, so the take names
    // nothing.
    let text = String::from_utf8(bytes.lock().unwrap().clone()).unwrap();
    let broken: String = text
        .lines()
        .filter(|line| !line.contains("\"send\""))
        .flat_map(|line| {
            [
                line, "
",
            ]
        })
        .collect();
    let error = load_log(core, &[(NonZeroU32::MIN, broken.as_bytes())]).unwrap_err();
    assert!(
        matches!(&error, LoadError::Rule { why, .. } if why.contains("no send or receive line")),
        "{error}"
    );
    // The unbroken log loads.
    load(core, &bytes).unwrap();
}

#[test]
fn a_sink_that_fails_stops_recording() {
    let core = id(Role::Core, 13);
    let (recorder, bytes) = recorder(
        core,
        vec![
            Appended::Written,
            Appended::Written,
            Appended::Written,
            Appended::Failed("disk full".to_owned()),
        ],
        0,
    );
    let item = recorder.send(1_u8);
    assert_eq!(item.stamp(), Stamp::Off);
    assert_eq!(
        recorder.stopped(),
        Some(StopWhy::Failed("disk full".to_owned()))
    );
    recorder.clock(1);
    let log = load(core, &bytes).unwrap();
    assert_eq!(kinds(&log), [(1, "process"), (2, "thread")]);
}

#[test]
fn a_thread_that_records_unnamed_gets_its_line_first() {
    let core = id(Role::Core, 14);
    let (recorder, bytes) = recorder(core, Vec::new(), 0);
    let object = recorder.mint();
    recorder.call(
        "Get",
        Vec::new,
        || (),
        |()| match object {
            ObjectRef::Id(object) => Raw::Object(object),
            ObjectRef::Off => Raw::Null,
        },
    );
    let releaser = recorder.clone();
    std::thread::Builder::new()
        .name("uia-callback".to_owned())
        .spawn(move || releaser.release(object))
        .unwrap()
        .join()
        .unwrap();
    let log = load(core, &bytes).unwrap();
    assert_eq!(
        kinds(&log),
        [
            (1, "process"),
            (2, "thread"),
            (3, "call"),
            (4, "answer"),
            (5, "thread"),
            (6, "release")
        ]
    );
    let Kind::Thread(start) = &log.lines[4].line.kind else {
        panic!("{:?}", log.lines[4]);
    };
    assert_eq!(start.role, ThreadRole::Unnamed);
    assert_eq!(start.name.as_deref(), Some("uia-callback"));
}

/// `lines`, written as one log after the header.
fn log_text(lines: &[Line]) -> String {
    let mut text = header_text(&header()).unwrap();
    for line in lines {
        text.push_str(&line.text().unwrap());
    }
    text
}

fn line(p: LogId, th: u32, t: u64, kind: Kind) -> Line {
    Line {
        p,
        th: Origin::Thread(ThreadNo(NonZeroU32::new(th).unwrap())),
        t,
        kind,
    }
}

fn opening(p: LogId) -> Vec<Line> {
    vec![
        line(
            p,
            1,
            0,
            Kind::Process(ProcessStart {
                image: Utf16::from("x"),
            }),
        ),
        line(p, 1, 0, Kind::Thread(main_thread())),
    ]
}

#[test]
fn an_answer_to_no_call_and_an_object_never_given_are_refused() {
    let core = id(Role::Core, 15);
    let mut answered = opening(core);
    answered.push(line(
        core,
        1,
        1,
        Kind::Answer(Answer {
            call: NonZeroU64::new(2).unwrap(),
            result: Raw::Null,
        }),
    ));
    let error = load_log(core, &[(NonZeroU32::MIN, log_text(&answered).as_bytes())]).unwrap_err();
    assert!(
        matches!(&error, LoadError::Rule { why, .. } if why.contains("no call")),
        "{error}"
    );

    let mut called = opening(core);
    called.push(line(
        core,
        1,
        1,
        Kind::Call(Call {
            kind: "Get".to_owned(),
            args: vec![Raw::Object("o1.1".parse().unwrap())],
        }),
    ));
    let error = load_log(core, &[(NonZeroU32::MIN, log_text(&called).as_bytes())]).unwrap_err();
    assert!(
        matches!(&error, LoadError::Rule { why, .. } if why.contains("no answer or callback gave")),
        "{error}"
    );
}

#[test]
fn a_torn_last_line_is_the_cut_and_a_torn_line_elsewhere_is_refused() {
    let core = id(Role::Core, 16);
    let whole = log_text(&opening(core));
    let mut last = whole.clone().into_bytes();
    last.extend_from_slice(b"{\"p\":\"core-16-1\",\"th\":1");
    last.extend_from_slice(&[0; 64]);
    let log = load_log(core, &[(NonZeroU32::MIN, &last)]).unwrap();
    assert_eq!(
        log.ending,
        Ending::Unfinalized {
            torn: NonZeroU64::new(23)
        }
    );
    assert_eq!(log.lines.len(), 2);

    let second = NonZeroU32::new(2).unwrap();
    let error = load_log(core, &[(NonZeroU32::MIN, &last), (second, b"")]).unwrap_err();
    assert!(
        matches!(error, LoadError::Torn { segment, .. } if segment == NonZeroU32::MIN),
        "{error}"
    );

    let mut stray = whole.into_bytes();
    stray.extend_from_slice(&[0, 0, b'x']);
    let error = load_log(core, &[(NonZeroU32::MIN, &stray)]).unwrap_err();
    assert!(matches!(error, LoadError::Torn { .. }), "{error}");
}

#[test]
fn finalizing_cuts_a_torn_line_and_writes_the_end_once() {
    let folder = verbatim_test_temp::TempFolder::new("recording-finalize");
    let core = id(Role::Core, 17);
    let mut first = log_text(&opening(core)).into_bytes();
    first.extend_from_slice(&[0; 16]);
    let mut second = line(core, 1, 5, Kind::Clock(crate::line::Clock { us: 5 }))
        .text()
        .unwrap()
        .into_bytes();
    second.extend_from_slice(b"{\"p\":\"core-1");
    second.extend_from_slice(&[0; 32]);
    std::fs::write(folder.path().join("core-17-1-1.jsonl"), &first).unwrap();
    std::fs::write(folder.path().join("core-17-1-2.jsonl"), &second).unwrap();

    let unfinalized = load_folder(folder.path()).unwrap();
    assert_eq!(
        unfinalized.logs[0].ending,
        Ending::Unfinalized {
            torn: NonZeroU64::new(12)
        }
    );

    assert_eq!(
        finalize(folder.path(), core, 0xC000_0005, 9).unwrap(),
        Finalized::Cut(NonZeroU64::new(12).unwrap())
    );
    let finalized = load_folder(folder.path()).unwrap();
    let log = &finalized.logs[0];
    assert_eq!(log.ending, Ending::Finalized { exit: 0xC000_0005 });
    assert_eq!(
        kinds(log),
        [
            (1, "process"),
            (2, "thread"),
            (3, "clock"),
            (4, "cut"),
            (5, "end")
        ]
    );
    assert_eq!(log.lines[4].line.th, Origin::Finalizer);
    assert_eq!(log.lines[4].line.kind, Kind::End(End { exit: 0xC000_0005 }));

    assert!(matches!(
        finalize(folder.path(), core, 0, 10),
        Err(FinalizeError::Again(_))
    ));
}

#[test]
fn a_folder_entry_that_is_no_part_of_a_recording_is_refused() {
    let folder = verbatim_test_temp::TempFolder::new("recording-stray");
    std::fs::write(folder.path().join("notes.txt"), b"").unwrap();
    assert!(matches!(
        load_folder(folder.path()),
        Err(LoadError::Stray(_))
    ));
}

/// Core's and an outpost's logs, where the outpost receives Core's message
/// at an earlier time than Core sent it, and answers.
fn exchange(core_send_t: u64, outpost_receive_t: u64) -> Folder {
    let core = id(Role::Core, 30);
    let outpost = id(Role::Outpost, 31);
    let mut core_lines = opening(core);
    core_lines.extend([
        line(
            core,
            1,
            core_send_t,
            Kind::Send(Sent::Pipe(pipe(outpost, Dir::ToChild, 1))),
        ),
        line(
            core,
            1,
            200,
            Kind::Receive(Receive {
                at: pipe(outpost, Dir::ToCore, 1),
                item: serde_json::json!("pong"),
            }),
        ),
    ]);
    let mut outpost_lines = opening(outpost);
    outpost_lines.extend([
        line(
            outpost,
            1,
            outpost_receive_t,
            Kind::Receive(Receive {
                at: pipe(outpost, Dir::ToChild, 1),
                item: serde_json::json!("ping"),
            }),
        ),
        line(
            outpost,
            1,
            150,
            Kind::Send(Sent::Pipe(pipe(outpost, Dir::ToCore, 1))),
        ),
    ]);
    let core_text = log_text(&core_lines);
    let outpost_text = log_text(&outpost_lines);
    Folder {
        logs: vec![
            load_log(core, &[(NonZeroU32::MIN, core_text.as_bytes())]).unwrap(),
            load_log(outpost, &[(NonZeroU32::MIN, outpost_text.as_bytes())]).unwrap(),
        ],
    }
}

#[test]
fn sealing_orders_by_the_pipes_before_the_clock() {
    let sealed = seal(&exchange(100, 90)).unwrap();
    let order: Vec<(String, &str)> = sealed
        .text
        .lines()
        .skip(1)
        .map(|text| {
            let line: Line = serde_json::from_str(text).unwrap();
            (line.p.to_string(), line.kind.name())
        })
        .collect();
    let names: Vec<(&str, &str)> = order.iter().map(|(p, kind)| (p.as_str(), *kind)).collect();
    assert_eq!(
        names,
        [
            ("core-30-1", "process"),
            ("core-30-1", "thread"),
            ("outpost-31-1", "process"),
            ("outpost-31-1", "thread"),
            ("core-30-1", "send"),
            ("outpost-31-1", "receive"),
            ("outpost-31-1", "send"),
            ("core-30-1", "receive"),
        ]
    );
    assert_eq!(sealed.unfinalized.len(), 2);
    // The sealed file loads back to the same logs.
    let loaded = load_sealed(sealed.text.as_bytes()).unwrap();
    let original = exchange(100, 90);
    for (back, log) in loaded.logs.iter().zip(&original.logs) {
        assert_eq!(back.lines, log.lines);
    }
}

#[test]
fn sealing_refuses_a_message_received_but_never_sent() {
    let mut folder = exchange(100, 90);
    // Broken on purpose: Core's send is removed.
    folder.logs[0]
        .lines
        .retain(|line| !matches!(line.line.kind, Kind::Send(_)));
    assert!(
        matches!(seal(&folder), Err(SealError::Unsent { .. })),
        "{:?}",
        seal(&folder)
    );
}
