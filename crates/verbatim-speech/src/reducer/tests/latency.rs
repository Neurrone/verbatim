//! The latency records, by the inputs that stamp them: the orders and
//! figures of `crates/verbatim-core-shell/src/latency_tests.rs`, whose
//! ledger this replaces.

use verbatim_log::LineKind;
use verbatim_protocol::cause::{Began, Cause, Check, SeenKey};
use verbatim_protocol::latency::{LatencyRecord, LatencyStageKind as Kind};
use verbatim_protocol::path::{Path, Unsaid};
use verbatim_protocol::peer::Worked;
use verbatim_test_log::Line;

use super::*;
use crate::hosting::HostTiming;
use crate::reducer::latency::{CAPACITY, MEASURED};

fn trace(number: u64) -> TraceId {
    format!("listener-1.1:{number}")
        .parse()
        .expect("a trace id")
}

/// A key's path: pressed at 1,000, stepped at 1,100, run at once, its one
/// ask 300 to the reader, 8,000 reading with 36 calls, 200 back, and said
/// at 9,700.
fn key_path(number: u64) -> Path {
    let cause = Cause::new(trace(number), Began::Key(Time(1_000)), Time(1_100));
    let asks = (1, 36, (300, 8_000, 200));
    let unsaid = Unsaid::fixture(cause, (Time(1_100), Time(1_100)), asks, (0, 0), [0; 4]);
    unsaid.said(Time(9_700))
}

/// A path that began as `began`, taken at 2,000: it joined at 2,000, ran at
/// 2,100, asked nothing and was said at 9,700.
fn path(number: u64, began: Began) -> Path {
    let cause = Cause::new(trace(number), began, Time(2_000));
    let times = (Time(2_000), Time(2_100));
    Unsaid::fixture(cause, times, (0, 0, (0, 0, 0)), (0, 0), [0; 4]).said(Time(9_700))
}

/// An event received at 1,000 and checked from 1,300 to 1,800, with four
/// calls.
fn checked() -> Began {
    let worked = Worked::between(Time(1_300), Time(1_800), 4).expect("in order");
    Began::Event {
        at: Time(1_000),
        check: Check::Checked(worked),
    }
}

/// A bench whose host runs, with a silent part 0 that the host still owes, so
/// that what is said next waits until it is given.
fn waiting() -> Bench {
    let mut bench = Bench::speaking();
    bench.now = Time(9_800);
    bench.say(1_000, "before");
    bench
}

fn say(bench: &mut Bench, id: u64, path: Path, last_key: SeenKey) {
    let measured = Some(Measured { path, last_key });
    bench.say_measured(id, None, vec![text("Voice combo box")], measured);
}

/// The utterance queued at 9,900 is asked for at 10,000, its audio comes at
/// 10,600 and what is audible at 10,700, and the device takes it at 12,700.
fn speaks(
    bench: &mut Bench,
    generation: u32,
    timing: Option<HostTiming>,
    clocked: bool,
) -> Vec<Effect> {
    bench.now = Time(10_000);
    bench.read(1, vec![done(generation - 1)]);
    bench.now = Time(10_600);
    let first = timing.map(|timing| FromHost::FirstAudio(part(generation), timing));
    let messages = first.into_iter().chain([pcm(generation, 60, 60)]);
    bench.read(1, messages.collect());
    bench.now = Time(10_700);
    bench.read(1, vec![pcm(generation, 60, 0)]);
    bench.now = Time(12_700);
    bench.played(Played::Started {
        generation: part(generation),
        at: Time(12_700),
        clocked,
    })
}

fn record(effects: &[Effect]) -> Option<LatencyRecord> {
    effects.iter().find_map(|effect| match effect {
        Effect::Plane(ToPlane::Latency(record)) => Some((**record).clone()),
        _ => None,
    })
}

fn line(lines: &[Line]) -> Option<(&str, Option<TraceId>)> {
    let mut lines = lines
        .iter()
        .filter(|line| line.message.contains(" ms for "));
    lines.next().map(|line| (line.message.as_str(), line.trace))
}

const LINE: &str = "11.6 ms for \"Voice combo box\": 8.9 ms to speech and 2.7 ms to sound, not counting 0.1 ms waiting behind earlier speech. Event: hook to Core 0.1, waiting in Core's queue 0.0, to the readers 0.3 (1 asks), reads 8.0 (36 calls), back from the readers 0.2, reducer 0.1, to speech 0.2. Speech: synthesis 0.6, leading silence 0.1, mixer and device 2.0.";

/// With no device clock, the line is written as the device takes the first
/// frame, on its trace, and the record given to the plane, once and ahead of
/// the start that finished it.
#[test]
fn the_line_is_written_as_the_device_takes_the_first_frame() {
    let mut bench = waiting();
    bench.now = Time(9_900);
    say(&mut bench, 1, key_path(17), SeenKey::NoneYet);
    let (effects, lines) = verbatim_test_log::logged(|| speaks(&mut bench, 1, None, false));
    assert_eq!(line(&lines), Some((LINE, Some(trace(17)))));
    let plane = effects.iter().filter_map(|effect| match effect {
        Effect::Plane(plane) => Some(plane),
        _ => None,
    });
    let plane: Vec<_> = plane.collect();
    assert!(
        matches!(plane[..], [ToPlane::Latency(_), ToPlane::Started { .. }]),
        "{plane:?}"
    );
    let record = record(&effects).expect("a record");
    let moments = [
        record.began_at,
        record.speech_queued_at,
        record.audio_started_at,
    ];
    assert_eq!(moments, [Time(1_000), Time(9_900), Time(12_700)]);
    assert_eq!((record.trace_id, record.waited_us), (trace(17), Some(100)));
    assert_eq!(bench.reducer.state.latency.live(), 0);
    assert_eq!(super::latency::record(&bench.key(1)), None);
}

/// With a device clock, the line waits for its report; one whose time cannot
/// be placed has none, with a warning; one that ends first has it then.
#[test]
fn with_a_clock_the_line_waits_for_its_report() {
    let playing = || {
        let mut bench = waiting();
        bench.now = Time(9_900);
        let last_key = SeenKey::Pressed(Time(900));
        say(&mut bench, 1, key_path(17), last_key);
        assert_eq!(record(&speaks(&mut bench, 1, None, true)), None);
        bench
    };
    let heard = |at| Played::Heard {
        generation: part(1),
        at,
    };
    let logged = |run: &mut dyn FnMut() -> Vec<Effect>| verbatim_test_log::logged(run);

    let mut bench = playing();
    let (effects, lines) = logged(&mut || bench.played(heard(Some(Time(13_000)))));
    assert!(record(&effects).is_some());
    let (line, _) = line(&lines).expect("a line");
    assert!(
        line.ends_with("mixer and device 2.0, device clock 0.3. From the last key to speech 9.0."),
        "{line}"
    );
    let mut bench = playing();
    let (effects, lines) = logged(&mut || bench.played(heard(None)));
    assert_eq!(effects, []);
    let lines: Vec<_> = lines.iter().map(|line| (line.kind, line.trace)).collect();
    assert_eq!(lines, [(LineKind::Warning, Some(trace(17)))]);
    assert_eq!(record(&bench.key(1)), None);
    let mut bench = playing();
    assert!(record(&bench.key(1)).is_some());
}

/// One cut before its first frame has no line; a trace's later utterance has
/// none of its own, and one spoken after a later trace's has.
#[test]
fn a_trace_has_one_line_of_its_first_utterance() {
    let mut bench = waiting();
    bench.now = Time(9_900);
    say(&mut bench, 1, key_path(18), SeenKey::NoneYet);
    say(&mut bench, 2, key_path(17), SeenKey::NoneYet);
    say(&mut bench, 3, key_path(17), SeenKey::NoneYet);
    say(&mut bench, 4, key_path(19), SeenKey::NoneYet);
    let traces: Vec<Option<TraceId>> = (1..=3)
        .map(|part| record(&speaks(&mut bench, part, None, false)).map(|record| record.trace_id))
        .collect();
    assert_eq!(traces, [Some(trace(18)), Some(trace(17)), None]);
    assert_eq!(record(&bench.key(1)), None);
    assert_eq!(bench.reducer.state.latency.live(), 0);
}

/// Every stage a job's waits and a host give reaches the record, in order.
/// The request is written in the step that asks, so its time is the host's.
#[test]
fn every_wait_and_the_hosts_parts_are_stages() {
    let cause = Cause::new(trace(17), checked(), Time(2_000));
    let times = (Time(2_050), Time(2_100));
    let unsaid = Unsaid::fixture(
        cause,
        times,
        (2, 36, (10, 20, 30)),
        (3, 50),
        [40, 60, 70, 80],
    );
    let mut bench = waiting();
    bench.now = Time(9_900);
    say(&mut bench, 1, unsaid.said(Time(9_700)), SeenKey::NoneYet);
    let timing = HostTiming {
        received_at_us: 10_002,
        first_chunk_us: 3,
        sent_at_us: 10_596,
    };
    speaks(&mut bench, 1, Some(timing), true);
    let at = Some(Time(13_000));
    let heard = Played::Heard {
        generation: part(1),
        at,
    };
    let record = record(&bench.played(heard)).expect("a record");
    let stages = record
        .stages
        .iter()
        .map(|stage| (stage.kind, stage.duration_us));
    let stages: Vec<_> = stages.collect();
    assert_eq!(
        stages,
        [
            (Kind::ListenerQueue, 300),
            (Kind::ListenerCheck { calls: 4 }, 500),
            (Kind::ReaderToCore, 200),
            (Kind::EarlierInTrace, 50),
            (Kind::CoreQueue, 50),
            (Kind::ReaderStarting, 40),
            (Kind::ToReaders { asks: 2 }, 10),
            (Kind::Reads { calls: 36 }, 20),
            (Kind::FromReaders, 30),
            (Kind::AsksNeverAnswered { asks: 3 }, 50),
            (Kind::BlockingWork, 60),
            (Kind::Sleeping, 70),
            (Kind::RunningOtherJobs, 80),
            (Kind::Reducer, 7_240),
            (Kind::ToSpeech, 200),
            (Kind::ToHost, 2),
            (Kind::HostFirstChunk, 3),
            (Kind::HostReturn, 4),
            (Kind::LeadingSilence, 100),
            (Kind::MixerAndDevice, 2_000),
            (Kind::DeviceClock, 300),
        ]
    );
    let to_speech: u64 = stages[..15].iter().map(|(_, us)| us).sum();
    assert_eq!(
        Ok(to_speech),
        record.speech_queued_at.since(record.began_at)
    );
}

/// An utterance with only a sound is measured from its cause to the sound's first
/// frame, with no synthesis: a start is told of it, and its line has the mixer's
/// and the device's time.
#[test]
fn an_utterance_with_only_a_sound_has_a_start_and_a_line() {
    let mut bench = waiting();
    bench.now = Time(9_900);
    let measured = Some(Measured {
        path: key_path(17),
        last_key: SeenKey::NoneYet,
    });
    let items = vec![mark(0), SpeechItem::Sound(sound())];
    bench.say_measured(1, None, items, measured);
    bench.now = Time(10_000);
    bench.read(1, vec![done(0)]);
    bench.now = Time(12_000);
    let (effects, lines) = verbatim_test_log::logged(|| bench.started(1));
    let start = Effect::Plane(ToPlane::Started {
        utterance: UtteranceId(1),
        trace: TRACE,
        at: Time(12_000),
    });
    assert!(effects.contains(&start), "{effects:?}");
    let record = record(&effects).expect("a record");
    assert_eq!(record.audio_started_at, Time(12_000));
    let (line, _) = line(&lines).expect("a line");
    assert!(
        line.starts_with(
            "10.9 ms for \"sound: spelling-error\": 8.9 ms to speech and 2.0 ms to sound"
        ),
        "{line}"
    );
    assert!(line.ends_with("Speech: mixer and device 2.0."), "{line}");
}

/// Each other cause begins with its own stage, and one of Core's own inputs
/// with none.
#[test]
fn each_other_cause_has_its_own_first_stage() {
    let first = |path| {
        let mut bench = waiting();
        bench.now = Time(9_900);
        say(&mut bench, 1, path, SeenKey::NoneYet);
        let record = record(&speaks(&mut bench, 1, None, false)).expect("a record");
        (record.stages[0].kind, record.stages[0].duration_us)
    };
    assert_eq!(first(key_path(17)), (Kind::HookToCore, 100));
    let mark = path(17, Began::Mark(Time(1_000)));
    assert_eq!(first(mark), (Kind::MarkToCore, 1_000));
    let core = path(17, Began::Core(Time(2_000)));
    assert_eq!(first(core), (Kind::CoreQueue, 100));
    let unchecked = Began::Event {
        at: Time(1_000),
        check: Check::Unchecked,
    };
    assert_eq!(first(path(17, unchecked)), (Kind::ReaderToCore, 1_000));
}

/// A stamp out of order leaves neither line nor record, with a defect.
#[test]
fn a_stamp_out_of_order_leaves_neither() {
    let mut bench = waiting();
    // Taken before Core said it.
    bench.now = Time(9_000);
    say(&mut bench, 1, key_path(17), SeenKey::NoneYet);
    let (effects, lines) = verbatim_test_log::logged(|| speaks(&mut bench, 1, None, false));
    assert_eq!((record(&effects), line(&lines)), (None, None));
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.kind == LineKind::Defect)
            .count(),
        1
    );
}

/// The records and the traces remembered are bounded, the oldest leaving.
#[test]
fn the_records_and_the_traces_measured_are_bounded() {
    let mut bench = waiting();
    bench.now = Time(9_900);
    for number in 1..=(CAPACITY as u64 + 1) {
        say(&mut bench, number, key_path(number), SeenKey::NoneYet);
    }
    let latency = &bench.reducer.state.latency;
    assert_eq!((latency.live(), latency.traces()), (CAPACITY, MEASURED));
    let first = speaks(&mut bench, 1, None, false);
    assert_eq!(record(&first), None, "the oldest left");
    assert!(record(&speaks(&mut bench, 2, None, false)).is_some());
}

/// A character's description, said on the character's trace, has no line: its
/// second of silence is no slow answer to the key. The character has its own.
#[test]
fn a_description_has_no_latency_line() {
    let mut bench = waiting();
    bench.now = Time(9_900);
    say(&mut bench, 1, key_path(17), SeenKey::NoneYet);
    let measured = Some(Measured {
        path: key_path(17),
        last_key: SeenKey::NoneYet,
    });
    let pause = SpeechItem::Break {
        milliseconds: 1_000,
    };
    bench.say_measured(2, None, vec![pause, text("Bravo")], measured);
    let (effects, lines) = verbatim_test_log::logged(|| speaks(&mut bench, 1, None, false));
    assert!(record(&effects).is_some());
    assert_eq!(line(&lines), Some((LINE, Some(trace(17)))));
    bench.read(1, vec![done(1)]);
    let (effects, lines) = verbatim_test_log::logged(|| {
        bench.read(1, vec![pcm(2, 100, 100)]);
        bench.now = Time(1_100_000);
        bench.read(1, vec![pcm(2, 300, 0), done(2)]);
        bench.started(2)
    });
    assert_eq!((record(&effects), line(&lines)), (None, None));
}
