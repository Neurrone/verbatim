//! The lines' tests: each kind's text, and what a reader refuses.

use super::*;
use crate::ids::{Dir, PipeId, ReaderRole};

fn core() -> LogId {
    "core-100-1".parse().unwrap()
}

fn thread(n: u32) -> Origin {
    Origin::Thread(ThreadNo(NonZeroU32::new(n).unwrap()))
}

fn json<T: Serialize>(item: &T) -> Json {
    Json::of(item).unwrap()
}

/// A hand-off's item holding a string from outside with an unpaired
/// surrogate is written as its own escape and read back as it was.
#[test]
fn a_hand_off_item_keeps_an_unpaired_surrogate() {
    let item = (7_u32, Utf16::new(vec![0x41, 0xD800]));
    let line = Line {
        p: core(),
        th: thread(1),
        t: 1,
        kind: Kind::Send(Sent::Hand {
            route: Route::WorkerToRoot,
            item: json(&item),
        }),
    };
    let text = line.text().unwrap();
    assert!(text.contains(r#"[7,"A\uD800"]"#), "{text}");
    let read: Line = serde_json::from_str(&text).unwrap();
    assert_eq!(read, line);
    let Kind::Send(Sent::Hand { item: back, .. }) = read.kind else {
        panic!("{read:?}");
    };
    let back: (u32, Utf16) = serde_json::from_str(back.text()).unwrap();
    assert_eq!(back, item);
}

/// A failed write's error is rebuilt of the kind std gave it, on any
/// platform, from its name; a kind this build does not name is rebuilt as
/// `Other`. Each keeps its text.
#[test]
fn an_io_failure_is_rebuilt_of_its_kind() {
    let closed = IoFailure::of(&std::io::Error::from(std::io::ErrorKind::BrokenPipe));
    assert_eq!(closed.kind, "BrokenPipe");
    assert_eq!(closed.error().kind(), std::io::ErrorKind::BrokenPipe);
    let short = IoFailure::of(&std::io::Error::new(
        std::io::ErrorKind::WriteZero,
        "a write took part of a frame",
    ));
    assert_eq!(short.error().kind(), std::io::ErrorKind::WriteZero);
    assert_eq!(short.error().to_string(), "a write took part of a frame");
    let unnamed = IoFailure {
        kind: "SomeKindToCome".to_owned(),
        code: None,
        text: "why".to_owned(),
    };
    assert_eq!(unnamed.error().kind(), std::io::ErrorKind::Other);
    assert_eq!(unnamed.error().to_string(), "why");
}

#[test]
fn an_exit_is_a_code_or_unknown_and_nothing_else() {
    for text in [
        r#"{"p":"core-100-1","h":"finalizer","t":5,"en":{"exit":"none"}}"#,
        r#"{"p":"core-100-1","h":"finalizer","t":5,"en":{"exit":4294967296}}"#,
        r#"{"p":"core-100-1","h":"finalizer","t":5,"en":{"exit":-1}}"#,
    ] {
        assert!(serde_json::from_str::<Line>(text).is_err(), "{text}");
    }
}

/// Each kind of line but a call's, its return's and a callback's, with each of
/// its variants, written and read back equal.
#[test]
fn every_kind_reads_back_as_written() {
    let pipe = PipePlace {
        pipe: PipeId {
            child: LogId::Reader {
                role: ReaderRole::Outpost,
                pid: NonZeroU32::new(7).unwrap(),
                generation: NonZeroU32::new(1).unwrap(),
                peer: std::num::NonZeroU64::new(2).unwrap(),
            },
            dir: Dir::ToChild,
        },
        place: NonZeroU32::new(3).unwrap(),
    };
    let kinds = vec![
        Kind::Process(Box::new(ProcessStart {
            pid: NonZeroU32::new(812).unwrap(),
            image: Utf16::from(r"C:\v\core.exe"),
            created: 133_800_000_000_000_000,
            start: verbatim_windows_calls::start::Start::Unreplayed,
        })),
        Kind::Thread(ThreadStart {
            name: Some("core".to_owned()),
            role: ThreadRole::Named("reducer".to_owned()),
            apartment: Apartment::Sta,
        }),
        Kind::Thread(ThreadStart {
            name: None,
            role: ThreadRole::Unnamed,
            apartment: Apartment::None,
        }),
        Kind::Copy(Copied {
            reference: "r2.1".parse().unwrap(),
            object: "o1.1".parse().unwrap(),
        }),
        Kind::Release(Release {
            reference: "r2.1".parse().unwrap(),
            object: "o1.1".parse().unwrap(),
        }),
        Kind::Released(Released(std::num::NonZeroU64::new(9).unwrap())),
        Kind::Send(Sent::Hand {
            route: Route::CallbackToRoot,
            item: json(&serde_json::json!({"focus": [1, "a"]})),
        }),
        Kind::Send(Sent::Pipe(pipe)),
        Kind::Take(Take::Line(NonZeroU64::new(9).unwrap())),
        Kind::Take(Take::Key {
            seq: 12,
            place: 1,
            item: json(&serde_json::json!("down")),
        }),
        Kind::Take(Take::Off {
            item: json(&serde_json::json!("hooked")),
        }),
        Kind::Receive(Receive {
            at: pipe,
            item: json(&serde_json::json!({"ask": 1})),
        }),
        Kind::Clock(Clock { us: 99 }),
        Kind::Unwritten(Unwritten::Sending {
            at: pipe,
            error: Box::new(IoFailure::of(&std::io::Error::from(
                std::io::ErrorKind::BrokenPipe,
            ))),
        }),
        Kind::Unwritten(Unwritten::Completing {
            error: Box::new(IoFailure {
                kind: "BrokenPipe".to_owned(),
                code: Some(232),
                text: "The pipe is being closed.".to_owned(),
            }),
        }),
        Kind::Panic(Box::new(Panic {
            message: "boom".to_owned(),
            location: "a.rs:1:1".to_owned(),
            catch: PanicCatch::Caught {
                edge: "an edge".to_owned(),
            },
            backtrace: Backtrace::NotCaptured,
            input: NonZeroU64::new(7),
        })),
        Kind::Gap(Gap {
            lost: NonZeroU64::new(2).unwrap(),
        }),
        Kind::Stopped(Stopped { why: StopWhy::Quit }),
        Kind::Cut(Cut {
            why: "it ends at 8".to_owned(),
        }),
        Kind::End(End {
            exit: Exit::Code(0xC000_0005),
        }),
        Kind::End(End {
            exit: Exit::Unknown,
        }),
        Kind::End(End { exit: Exit::RanOn }),
        Kind::Key(Box::new(KeyRecord {
            seq: Some(4),
            arrived: 10,
            message: 0x100,
            vk: 0x41,
            scan: 30,
            flags: 0x10,
            time: 99,
            extra: 0,
            decision: json(&serde_json::json!("pass")),
            speech: json(&serde_json::json!({"effect": "cancel", "post": "made"})),
            read: json(&serde_json::json!({"composing": false})),
        })),
        Kind::Speech(Recorded {
            what: "start".to_owned(),
            item: json(&serde_json::json!({"utterance": 3})),
        }),
        Kind::Device(Recorded {
            what: "open".to_owned(),
            item: json(&serde_json::json!({"rate": 48000})),
        }),
        Kind::Pass(Pass {
            n: 7,
            at: 11,
            padding: 0,
            frames: 480,
            hash: 0xABCD,
            loudest: 12_000,
            underrun: true,
            inputs: json(&serde_json::json!([])),
        }),
        Kind::Generation(GenerationLine::Start {
            n: NonZeroU32::new(1).unwrap(),
            pid: NonZeroU32::new(812).unwrap(),
            created: 5,
        }),
        Kind::Generation(GenerationLine::End {
            n: NonZeroU32::new(1).unwrap(),
            judged: json(&serde_json::json!({"asked": {"stop": "exit"}, "then": "exit"})),
        }),
        Kind::Guardian(Recorded {
            what: "leaves".to_owned(),
            item: json(&serde_json::json!("core_ended")),
        }),
        Kind::Exit(ExitLine {
            pid: NonZeroU32::new(812).unwrap(),
            created: Got::Read(5),
            code: Got::Read(0),
        }),
        Kind::Exit(ExitLine {
            pid: NonZeroU32::new(812).unwrap(),
            created: Got::Read(5),
            code: Got::Failed { os_error: Some(6) },
        }),
        Kind::Refused(Refused {
            why: Refusal::Abandoned,
        }),
        Kind::Refused(Refused {
            why: Refusal::InUse,
        }),
        Kind::Refused(Refused {
            why: Refusal::NoApartment,
        }),
        Kind::Take(Take::Timer { due: 98 }),
        Kind::Due(Due { at: 97 }),
        Kind::Halt(Halt::PipeEnded),
        Kind::Halt(Halt::PipeFailed(IoFailure::of(
            &std::io::Error::from_raw_os_error(6),
        ))),
        Kind::Halt(Halt::Wait(IoFailure::of(
            &std::io::Error::from_raw_os_error(6),
        ))),
        Kind::Halt(Halt::NotJson {
            place: NonZeroU32::MIN,
            body: vec![0xff, 0x7b],
        }),
        Kind::Halt(Halt::Unframed("a frame of no length".to_owned())),
        Kind::Ended(Ended {
            delivered: NonZeroU64::new(3).unwrap(),
        }),
        Kind::Over(Over::Ended),
        Kind::Over(Over::Reader {
            code: 0,
            why: "Core's pipe ended".to_owned(),
        }),
        Kind::Over(Over::Exit),
        Kind::Over(Over::Stopped(CoreStop::WaitFailed)),
        Kind::Over(Over::Stopped(CoreStop::ThreadLost)),
        Kind::Over(Over::Stopped(CoreStop::GuiEnded)),
        Kind::Over(Over::Stopped(CoreStop::NoSpeech)),
        Kind::Over(Over::Stopped(CoreStop::Panicked)),
        Kind::Checkpoint(Checkpoint {
            minted: 41,
            part: Part::Root {
                threads: vec![ThreadStart {
                    name: Some("core".to_owned()),
                    role: ThreadRole::Named("reducer".to_owned()),
                    apartment: Apartment::Sta,
                }],
                parts: vec![PartName::Worker { worker: 3 }, PartName::Registrations],
                state: json(&serde_json::json!({"core": [1, 2], "shell": {}})),
            },
        }),
        Kind::Checkpoint(Checkpoint {
            minted: 2,
            part: Part::Worker {
                worker: 3,
                root: NonZeroU64::MIN,
                state: json(&serde_json::json!({"slots": []})),
            },
        }),
        Kind::Checkpoint(Checkpoint {
            minted: 0,
            part: Part::Registrations {
                root: NonZeroU64::MIN,
                state: json(&serde_json::json!({"desktop": null})),
            },
        }),
    ];
    reads_back(kinds);
}

/// Each kind that opens or closes a span, or is a due or a refusal, written and
/// read back equal.
#[test]
fn what_bounds_a_span_reads_back_as_written() {
    reads_back(vec![
        Kind::Refused(Refused {
            why: Refusal::Abandoned,
        }),
        Kind::Refused(Refused {
            why: Refusal::InUse,
        }),
        Kind::Refused(Refused {
            why: Refusal::NoApartment,
        }),
        Kind::Take(Take::Timer { due: 98 }),
        Kind::Due(Due { at: 97 }),
        Kind::Halt(Halt::PipeEnded),
        Kind::Halt(Halt::PipeFailed(IoFailure::of(
            &std::io::Error::from_raw_os_error(6),
        ))),
        Kind::Halt(Halt::Wait(IoFailure::of(
            &std::io::Error::from_raw_os_error(6),
        ))),
        Kind::Halt(Halt::NotJson {
            place: NonZeroU32::MIN,
            body: vec![0xff, 0x7b],
        }),
        Kind::Halt(Halt::Unframed("a frame of no length".to_owned())),
        Kind::Ended(Ended {
            delivered: NonZeroU64::new(3).unwrap(),
        }),
        Kind::Over(Over::Ended),
        Kind::Over(Over::Reader {
            code: 0,
            why: "Core's pipe ended".to_owned(),
        }),
        Kind::Over(Over::Exit),
        Kind::Over(Over::Stopped(CoreStop::WaitFailed)),
        Kind::Over(Over::Stopped(CoreStop::ThreadLost)),
        Kind::Over(Over::Stopped(CoreStop::GuiEnded)),
        Kind::Over(Over::Stopped(CoreStop::NoSpeech)),
        Kind::Over(Over::Stopped(CoreStop::Panicked)),
    ]);
}

/// A root part reads back as it was written.
#[test]
fn a_root_part_reads_back_as_written() {
    let kinds = vec![Kind::Checkpoint(Checkpoint {
        minted: 41,
        part: Part::Root {
            threads: vec![ThreadStart {
                name: Some("core".to_owned()),
                role: ThreadRole::Named("reducer".to_owned()),
                apartment: Apartment::Sta,
            }],
            parts: vec![PartName::Worker { worker: 3 }, PartName::Registrations],
            state: json(&serde_json::json!({"core": [1, 2], "shell": {}})),
        },
    })];
    reads_back(kinds);
}

/// Each of `kinds`, written and read back equal.
fn reads_back(kinds: Vec<Kind>) {
    for kind in kinds {
        let named = Kind::named(kind.name(), &kind.content().unwrap());
        assert_eq!(named.unwrap().as_ref(), Some(&kind));
        let line = Line {
            p: core(),
            th: thread(2),
            t: 1_765_300_000_000_000,
            kind,
        };
        let text = line.text().unwrap();
        assert!(text.ends_with('\n'), "{text}");
        let read: Line = serde_json::from_str(&text).unwrap();
        assert_eq!(read, line, "{text}");
    }
}

/// A worker's and the registrations' parts, written and read back equal.
#[test]
fn a_readers_parts_read_back_as_written() {
    reads_back(vec![
        Kind::Checkpoint(Checkpoint {
            minted: 2,
            part: Part::Worker {
                worker: 3,
                root: NonZeroU64::MIN,
                state: json(&serde_json::json!({"slots": []})),
            },
        }),
        Kind::Checkpoint(Checkpoint {
            minted: 0,
            part: Part::Registrations {
                root: NonZeroU64::MIN,
                state: json(&serde_json::json!({"desktop": null})),
            },
        }),
    ]);
}

#[test]
fn a_line_is_written_with_its_envelope_first() {
    let line = Line {
        p: core(),
        th: Origin::Finalizer,
        t: 5,
        kind: Kind::End(End {
            exit: Exit::Code(1),
        }),
    };
    assert_eq!(
        line.text().unwrap(),
        "{\"p\":\"core-100-1\",\"h\":\"finalizer\",\"t\":5,\"en\":{\"exit\":1}}\n"
    );
}

#[test]
fn a_line_with_two_kinds_or_none_is_refused() {
    for text in [
        r#"{"p":"core-100-1","h":1,"t":5,"en":{"exit":1},"ck":{"us":1}}"#,
        r#"{"p":"core-100-1","h":1,"t":5}"#,
        r#"{"p":"core-100-1","h":"main","t":5,"en":{"exit":1}}"#,
        r#"{"p":"core-100-1","h":1,"t":5,"wave":{}}"#,
        r#"{"p":"core-100-1","h":1,"t":5,"en":{"exit":1,"extra":2}}"#,
    ] {
        assert!(serde_json::from_str::<Line>(text).is_err(), "{text}");
    }
}

/// A read is kept as its value, or as its failure with the Windows
/// error code it gave, when it gave one.
#[test]
fn a_read_is_its_value_or_its_failures_code() {
    assert_eq!(Got::of(&Ok(5_u64)), Got::Read(5));
    let denied: std::io::Result<u64> = Err(std::io::Error::from_raw_os_error(5));
    assert_eq!(Got::of(&denied), Got::Failed { os_error: Some(5) });
    let other: std::io::Result<u64> = Err(std::io::Error::other("odd"));
    assert_eq!(Got::of(&other), Got::Failed { os_error: None });
}

/// A line made before its time is known is the line written at once, whatever
/// digits its time has, and at each time it is given.
#[test]
fn a_line_made_before_its_time_reads_as_one_written_with_it() {
    let thread = Origin::Thread(ThreadNo(NonZeroU32::MIN));
    let (guardian, clock) = (LogId::Guardian, r#"{"us":7}"#);
    let mut line = Untimed::new(guardian, thread, "ck", clock);
    for t in [u64::MAX, 0, 9, 10, 1_234_567] {
        let whole = format!("{{\"p\":\"{guardian}\",\"h\":1,\"t\":{t},\"ck\":{clock}}}\n");
        assert_eq!(line.at(t), whole.as_bytes());
        assert_eq!(assemble(guardian, thread, t, "ck", clock), whole);
    }
    let sealed = assemble(guardian, Origin::Finalizer, 5, "ct", "{}");
    assert!(
        sealed.contains(r#","h":"finalizer","t":5,"ct":{}}"#),
        "{sealed}"
    );
}

/// A line stays small in memory, since a loaded recording holds every one: a kind that
/// makes it larger is boxed, or this figure is raised on purpose.
#[test]
fn a_line_stays_small_in_memory() {
    assert_eq!(size_of::<Line>(), 128);
}

/// A write that failed as it completed woke the live main thread, so its
/// line begins a turn; one that failed as it was made is part of the turn
/// that made it.
#[test]
fn only_a_write_failed_as_it_completed_begins_a_turn() {
    let error = Box::new(IoFailure::of(&std::io::Error::from(
        std::io::ErrorKind::BrokenPipe,
    )));
    let completing = Kind::Unwritten(Unwritten::Completing {
        error: error.clone(),
    });
    let at = PipePlace {
        pipe: PipeId {
            child: LogId::Reader {
                role: ReaderRole::Listener,
                pid: NonZeroU32::MIN,
                generation: NonZeroU32::MIN,
                peer: NonZeroU64::MIN,
            },
            dir: Dir::ToCore,
        },
        place: NonZeroU32::MIN,
    };
    let sending = Kind::Unwritten(Unwritten::Sending { at, error });
    assert!(completing.opens_a_turn());
    assert!(!sending.opens_a_turn());
}

/// A reading is placed after the offset at its frequency; a negative
/// one, and one past the clock's range, is not placed.
#[test]
fn a_counter_reading_is_placed_on_the_run_clock() {
    let ten = NonZeroU64::new(10).unwrap();
    assert_eq!(placed(30, ten, 1_000), Some(3_001_000));
    assert_eq!(placed(-1, ten, 1_000), None);
    assert_eq!(placed(30, ten, u64::MAX), None);
}
