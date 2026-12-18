//! The ledger, its callbacks called by hand in each order speech's threads
//! allow, with the times each callback reads.

use std::cell::RefCell;
use std::sync::Arc;

use verbatim_control::protocol::{LatencyRecord, LatencyStageKind as Kind};
use verbatim_core_rewrite::{Path, Unsaid};
use verbatim_input_windows::LastKey;
use verbatim_live::core_shell::door::run::Unplaced;
use verbatim_log::LineKind;
use verbatim_model::{TraceId, UtteranceId};
use verbatim_protocol::cause::{Began, Cause, Check};
use verbatim_protocol::peer::{Time, Worked};
use verbatim_speech::SynthTiming;

use super::{CAPACITY, FINISHED, Ledger, MEASURED, Record};

thread_local! {
    static LINES: RefCell<Vec<(TraceId, String)>> = const { RefCell::new(Vec::new()) };
}

fn record_line(trace: TraceId, line: &str) {
    LINES.with_borrow_mut(|lines| lines.push((trace, line.to_owned())));
}

fn lines() -> Vec<(TraceId, String)> {
    LINES.take()
}

fn ledger() -> (Ledger, Arc<LastKey>) {
    let last_key = Arc::new(LastKey::new());
    let ledger = Ledger::with(Arc::clone(&last_key), record_line);
    (ledger, last_key)
}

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

/// Speech queues `utterance` at 9,900, synthesizes it from 10,000 to
/// 10,600, gives the mixer its audio at 10,700 and the device takes it at
/// 12,700.
fn speaks(ledger: &Ledger, utterance: UtteranceId, clocked: bool) {
    let observed = ledger.queued(utterance, "Voice combo box", Time(9_900));
    assert_eq!(observed, Some(Time(1_000)));
    ledger.synthesis_started(utterance, Time(10_000));
    ledger.synthesizer_audio(utterance, Time(10_600));
    ledger.audio_to_mixer(utterance, Time(10_700));
    ledger.audio_started(utterance, clocked, Time(12_700));
}

const LINE: &str = "11.6 ms for \"Voice combo box\": 8.9 ms to speech and 2.7 ms to sound, not counting 0.1 ms waiting behind earlier speech. Event: hook to Core 0.1, waiting in Core's queue 0.0, to the readers 0.3 (1 asks), reads 8.0 (36 calls), back from the readers 0.2, reducer 0.1, to speech 0.2. Speech: synthesis 0.6, leading silence 0.1, mixer and device 2.0.";

/// The defect lines `run` logs.
fn defects(run: impl FnOnce()) -> usize {
    crate::tests::defect_lines(run).len()
}

/// With no device clock, the line is written as the device takes the
/// first frame, its stages adding up from the key to the sound, and the
/// record leaves.
#[test]
fn the_line_is_written_as_the_device_takes_the_first_frame() {
    let (ledger, _) = ledger();
    let utterance = UtteranceId(1);
    ledger.said(utterance, key_path(17));
    speaks(&ledger, utterance, false);
    assert_eq!(lines(), [(trace(17), LINE.to_owned())]);
    assert_eq!(ledger.records().live.len(), 0);
    ledger.ended(utterance);
    assert_eq!(lines(), []);
}

/// With a device clock, the line waits for its report, and lists it.
#[test]
fn with_a_clock_the_line_waits_for_its_report() {
    let (ledger, _) = ledger();
    let utterance = UtteranceId(1);
    ledger.said(utterance, key_path(17));
    speaks(&ledger, utterance, true);
    assert_eq!(lines(), []);
    ledger.audio_heard(utterance, Ok(Time(13_000)));
    let [(_, line)] = &lines()[..] else {
        panic!("one line")
    };
    assert!(
        line.ends_with("mixer and device 2.0, device clock 0.3."),
        "{line}"
    );
}

/// A device clock's time that cannot be placed leaves the utterance no
/// line, with a warning on its trace and no error.
#[test]
fn a_device_time_that_cannot_be_placed_writes_no_line() {
    let (ledger, _) = ledger();
    let utterance = UtteranceId(1);
    ledger.said(utterance, key_path(17));
    speaks(&ledger, utterance, true);
    let unplaced = || ledger.audio_heard(utterance, Err(Unplaced::Later));
    let ((), logged) = verbatim_test_log::logged(unplaced);
    let logged: Vec<_> = logged.iter().map(|line| (line.kind, line.trace)).collect();
    assert_eq!(logged, [(LineKind::Warning, Some(trace(17)))]);
    ledger.ended(utterance);
    assert_eq!(lines(), []);
}

/// An utterance that ends before the clock's report has its line at its
/// end.
#[test]
fn an_utterance_ended_before_the_clocks_report_has_its_line_then() {
    let (ledger, _) = ledger();
    let utterance = UtteranceId(1);
    ledger.said(utterance, key_path(17));
    speaks(&ledger, utterance, true);
    ledger.ended(utterance);
    assert_eq!(lines(), [(trace(17), LINE.to_owned())]);
    assert_eq!(ledger.records().live.len(), 0);
}

/// An utterance cut before its first frame writes no line.
#[test]
fn an_utterance_cut_before_its_first_frame_writes_none() {
    let (ledger, _) = ledger();
    let utterance = UtteranceId(1);
    ledger.said(utterance, key_path(17));
    ledger.queued(utterance, "cut", Time(9_900));
    ledger.ended(utterance);
    ledger.audio_started(utterance, false, Time(12_000));
    assert_eq!(lines(), []);
}

/// A trace's later utterances write no line of their own, and their frame
/// still has the trace's event time.
#[test]
fn one_line_per_trace() {
    let (ledger, _) = ledger();
    ledger.said(UtteranceId(1), key_path(17));
    ledger.said(UtteranceId(2), key_path(17));
    speaks(&ledger, UtteranceId(1), false);
    speaks(&ledger, UtteranceId(2), false);
    assert_eq!(lines().len(), 1);
}

/// A trace first spoken after a later one has its line: no order of the
/// numbers of two traces says which spoke first.
#[test]
fn a_trace_spoken_after_a_later_one_has_its_line() {
    let (ledger, _) = ledger();
    ledger.said(UtteranceId(1), key_path(18));
    ledger.said(UtteranceId(2), key_path(17));
    speaks(&ledger, UtteranceId(1), false);
    speaks(&ledger, UtteranceId(2), false);
    let traces: Vec<TraceId> = lines().into_iter().map(|(trace, _)| trace).collect();
    assert_eq!(traces, [trace(18), trace(17)]);
}

/// The traces measured are remembered to a bound, and no further.
#[test]
fn the_traces_measured_are_bounded() {
    let (ledger, _) = ledger();
    for number in 1..=(MEASURED as u64 + 1) {
        ledger.said(UtteranceId(number), key_path(number));
    }
    let records = ledger.records();
    assert_eq!(records.measured.len(), MEASURED);
    assert_eq!(records.measured[0], trace(2));
}

/// Each line the log is given is written on its utterance's trace.
#[test]
fn a_latency_line_is_written_on_its_trace() {
    let ((), logged) = verbatim_test_log::logged(|| super::log_line(trace(17), "a line"));
    let logged: Vec<_> = logged
        .iter()
        .map(|line| (line.message.as_str(), line.trace))
        .collect();
    assert_eq!(logged, [("a line", Some(trace(17)))]);
}

/// The last key before the queue ends the line with the time from it; one
/// the hook saw after the queue is left out.
#[test]
fn the_last_key_counts_only_before_the_queue() {
    let (ledger, last_key) = ledger();
    last_key.saw(900, false);
    ledger.said(UtteranceId(1), key_path(17));
    speaks(&ledger, UtteranceId(1), false);
    let [(_, line)] = &lines()[..] else {
        panic!("one line")
    };
    assert!(
        line.ends_with(" From the last key to speech 9.0, a key that typed nothing."),
        "{line}"
    );
    let (ledger, last_key) = self::ledger();
    last_key.saw(9_950, true);
    ledger.said(UtteranceId(1), key_path(18));
    speaks(&ledger, UtteranceId(1), false);
    let [(_, line)] = &lines()[..] else {
        panic!("one line")
    };
    assert!(line.ends_with("mixer and device 2.0."), "{line}");
}

/// Past its capacity of live records, the oldest leaves unwritten.
#[test]
fn past_its_capacity_the_oldest_record_leaves() {
    let (ledger, _) = ledger();
    for number in 1..=(CAPACITY as u64 + 1) {
        ledger.said(UtteranceId(number), key_path(number));
    }
    let records = ledger.records();
    assert_eq!(records.live.len(), CAPACITY);
    assert_eq!(records.live[0].0, UtteranceId(2));
    assert!(
        matches!(records.live[0].1, Record::Said { .. }),
        "{:?}",
        records.live[0]
    );
}

/// A stamp out of order leaves the line out, with a defect.
#[test]
fn a_stamp_out_of_order_writes_no_line() {
    let (ledger, _) = ledger();
    let utterance = UtteranceId(1);
    ledger.said(utterance, key_path(17));
    // Speech queues it before Core said it.
    ledger.queued(utterance, "early", Time(9_000));
    let count = defects(|| ledger.audio_started(utterance, false, Time(12_000)));
    assert_eq!(count, 1);
    assert_eq!(lines(), []);
}

/// Speech queuing an utterance of Core's the ledger was never given, a
/// callback before its `said`, is a defect, and gives no event time.
#[test]
fn a_callback_before_said_is_a_defect() {
    let (ledger, _) = ledger();
    let mut observed = Some(Time(0));
    let count = defects(|| observed = ledger.queued(UtteranceId(1), "early", Time(9_900)));
    assert_eq!((count, observed), (1, None));
}

/// A path that began as `began`, taken at 2,000: it joined at 2,000, ran at
/// 2,100, asked nothing and was said at 9,700.
fn path(number: u64, began: Began) -> Path {
    let cause = Cause::new(trace(number), began, Time(2_000));
    Unsaid::fixture(
        cause,
        (Time(2_000), Time(2_100)),
        (0, 0, (0, 0, 0)),
        (0, 0),
        [0; 4],
    )
    .said(Time(9_700))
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

/// What `path` finishes as once spoken: its line and its record.
fn finishes(path: Path) -> (String, LatencyRecord) {
    let (ledger, _) = ledger();
    ledger.said(UtteranceId(1), path);
    speaks(&ledger, UtteranceId(1), false);
    let [(_, line)] = &lines()[..] else {
        panic!("one line")
    };
    let [record] = &ledger.latest(u32::MAX)[..] else {
        panic!("one record")
    };
    (line.clone(), record.clone())
}

/// `record`'s stages, each as its kind and its time.
fn stages(record: &LatencyRecord) -> Vec<(Kind, u64)> {
    let stages = record.stages.iter();
    stages
        .map(|stage| (stage.kind, stage.duration_us))
        .collect()
}

/// Asserts that the event side's stages, all but the last `speech`, add up
/// to the time from the cause to the queue.
fn adds_up(record: &LatencyRecord, speech: usize) {
    let events = &record.stages[..record.stages.len() - speech];
    let sum: u64 = events.iter().map(|stage| stage.duration_us).sum();
    let whole = record.speech_queued_at.since(record.began_at);
    assert_eq!(Ok(sum), whole);
}

/// A checked event's wait for the listener's worker is a stage of its own,
/// in the line as in the record, and the stages still add up exactly.
#[test]
fn a_checked_event_has_its_wait_in_the_listeners_queue() {
    let (line, record) = finishes(path(17, checked()));
    assert!(
        line.contains(
            " Event: waiting in the listener's queue 0.3, the listener's check 0.5 (4 calls), reader to Core 0.2, waiting in Core's queue 0.1, reducer 7.6, to speech 0.2. Speech: "
        ),
        "{line}"
    );
    let moments = [
        record.began_at,
        record.speech_queued_at,
        record.audio_started_at,
    ];
    assert_eq!(record.trace_id, trace(17));
    assert_eq!(moments, [Time(1_000), Time(9_900), Time(12_700)]);
    assert_eq!(
        stages(&record),
        [
            (Kind::ListenerQueue, 300),
            (Kind::ListenerCheck { calls: 4 }, 500),
            (Kind::ReaderToCore, 200),
            (Kind::CoreQueue, 100),
            (Kind::Reducer, 7_600),
            (Kind::ToSpeech, 200),
            (Kind::Synthesis, 600),
            (Kind::LeadingSilence, 100),
            (Kind::MixerAndDevice, 2_000),
        ]
    );
    adds_up(&record, 3);
}

/// An event no worker checked has no listener's stage: its time to Core is
/// whole.
#[test]
fn an_unchecked_event_has_no_listeners_stage() {
    let began = Began::Event {
        at: Time(1_000),
        check: Check::Unchecked,
    };
    let (line, record) = finishes(path(17, began));
    assert!(
        line.contains(" Event: reader to Core 1.0, waiting in Core's queue 0.1, "),
        "{line}"
    );
    assert_eq!(stages(&record)[0], (Kind::ReaderToCore, 1_000));
    adds_up(&record, 3);
}

/// The wait behind earlier speech is the record's as it is the line's, and
/// counts neither to speech nor to sound.
#[test]
fn a_wait_behind_earlier_speech_is_the_records_and_the_lines() {
    let (ledger, _) = ledger();
    let utterance = UtteranceId(1);
    ledger.said(utterance, key_path(17));
    ledger.queued(utterance, "x", Time(9_900));
    ledger.synthesis_started(utterance, Time(15_000));
    ledger.audio_started(utterance, false, Time(17_000));
    let [(_, line)] = &lines()[..] else {
        panic!("one line")
    };
    assert!(
        line.starts_with(
            "10.9 ms for \"x\": 8.9 ms to speech and 2.0 ms to sound, not counting 5.1 ms waiting behind earlier speech. "
        ),
        "{line}"
    );
    let record = ledger.latest(1).remove(0);
    let moments = [
        record.began_at,
        record.speech_queued_at,
        record.audio_started_at,
    ];
    assert_eq!(moments, [Time(1_000), Time(9_900), Time(17_000)]);
    assert_eq!(record.waited_us, Some(5_100));
}

/// With no synthesis started its wait is not known, in the line or the
/// record: all the time from the queue is to sound.
#[test]
fn an_utterance_whose_synthesis_never_started_has_no_known_wait() {
    let (ledger, _) = ledger();
    let utterance = UtteranceId(1);
    ledger.said(utterance, key_path(17));
    ledger.queued(utterance, "x", Time(9_900));
    ledger.audio_started(utterance, false, Time(17_000));
    let [(_, line)] = &lines()[..] else {
        panic!("one line")
    };
    assert!(
        line.starts_with(
            "16.0 ms for \"x\": 8.9 ms to speech and 7.1 ms to sound, counting a wait behind earlier speech of unknown length. "
        ),
        "{line}"
    );
    assert!(line.ends_with(" Speech: ."), "{line}");
    assert_eq!(ledger.latest(1)[0].waited_us, None);
}

/// A synthesis started before the queue, or a first frame before the
/// synthesis, leaves neither line nor record, with a defect.
#[test]
fn speech_stamps_out_of_order_leave_neither() {
    for (started, played) in [(9_800, 12_000), (15_000, 14_000)] {
        let (ledger, _) = ledger();
        let utterance = UtteranceId(1);
        ledger.said(utterance, key_path(17));
        ledger.queued(utterance, "x", Time(9_900));
        ledger.synthesis_started(utterance, Time(started));
        let count = defects(|| ledger.audio_started(utterance, false, Time(played)));
        assert_eq!(count, 1);
        assert_eq!(lines(), []);
        assert_eq!(finished(&ledger, 1), []);
    }
}

/// Every stage a job's waits and a synthesizer host give reaches the
/// record, with its count, in the line's order.
#[test]
fn every_wait_and_the_hosts_parts_are_stages() {
    let cause = Cause::new(trace(17), checked(), Time(2_000));
    let path = Unsaid::fixture(
        cause,
        (Time(2_050), Time(2_100)),
        (2, 36, (10, 20, 30)),
        (3, 50),
        [40, 60, 70, 80],
    )
    .said(Time(9_700));
    let (ledger, _) = ledger();
    let utterance = UtteranceId(1);
    ledger.said(utterance, path);
    ledger.queued(utterance, "x", Time(9_900));
    ledger.synthesis_started(utterance, Time(10_000));
    let timing = SynthTiming {
        request_us: 1,
        to_host_us: 2,
        first_chunk_us: 3,
        return_us: 4,
    };
    ledger.synth_timing(utterance, timing);
    ledger.synthesizer_audio(utterance, Time(10_600));
    ledger.audio_to_mixer(utterance, Time(10_700));
    ledger.audio_started(utterance, true, Time(12_700));
    ledger.audio_heard(utterance, Ok(Time(13_000)));
    let [record] = &ledger.latest(1)[..] else {
        panic!("one record")
    };
    assert_eq!(
        stages(record),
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
            (Kind::SynthRequest, 1),
            (Kind::ToHost, 2),
            (Kind::HostFirstChunk, 3),
            (Kind::HostReturn, 4),
            (Kind::LeadingSilence, 100),
            (Kind::MixerAndDevice, 2_000),
            (Kind::DeviceClock, 300),
        ]
    );
    adds_up(record, 7);
}

/// A key's and a mark's trace begin with their own stage, and one of Core's
/// own inputs with none.
#[test]
fn each_other_cause_has_its_own_first_stage() {
    let first = |path| {
        let (ledger, _) = ledger();
        ledger.said(UtteranceId(1), path);
        ledger.queued(UtteranceId(1), "x", Time(9_900));
        ledger.audio_started(UtteranceId(1), false, Time(12_700));
        let record = ledger.latest(1).remove(0);
        adds_up(&record, 0);
        stages(&record)[0]
    };
    assert_eq!(first(key_path(17)), (Kind::HookToCore, 100));
    let mark = path(17, Began::Mark(Time(1_000)));
    assert_eq!(first(mark), (Kind::MarkToCore, 1_000));
    let core = path(17, Began::Core(Time(2_000)));
    assert_eq!(first(core), (Kind::CoreQueue, 100));
}

/// The traces of the last finished records, as `last_n` asks.
fn finished(ledger: &Ledger, last_n: u32) -> Vec<TraceId> {
    let records = ledger.latest(last_n);
    records.iter().map(|record| record.trace_id).collect()
}

/// The last hundred finished records are kept, and are given newest first,
/// as many as are asked for.
#[test]
fn the_last_hundred_finished_are_given_newest_first() {
    let (ledger, _) = ledger();
    for number in 1..=(FINISHED as u64 + 1) {
        ledger.said(UtteranceId(number), key_path(number));
        speaks(&ledger, UtteranceId(number), false);
    }
    assert_eq!(finished(&ledger, 0), []);
    assert_eq!(finished(&ledger, 2), [trace(101), trace(100)]);
    let all: Vec<TraceId> = (2..=101).rev().map(trace).collect();
    assert_eq!(finished(&ledger, 100), all);
    assert_eq!(finished(&ledger, u32::MAX), all);
}

/// Only an utterance that played and had its line is kept: none that was
/// cut, dropped as stale or failed before its first frame, which all end
/// there, none later of its trace, and none whose stamps are out of order
/// or whose device time cannot be placed.
#[test]
fn an_utterance_with_no_line_is_not_kept() {
    let (ledger, _) = ledger();
    let ids = [1, 2, 3, 4, 5, 6, 7].map(UtteranceId);
    for (utterance, number) in ids.into_iter().zip([1, 2, 3, 4, 4, 6, 7]) {
        ledger.said(utterance, key_path(number));
    }
    let [said, queued, started, first, later, early, unplaced] = ids;
    ledger.ended(said);
    ledger.queued(queued, "x", Time(9_900));
    ledger.ended(queued);
    ledger.queued(started, "x", Time(9_900));
    ledger.synthesis_started(started, Time(10_000));
    ledger.ended(started);
    speaks(&ledger, first, false);
    speaks(&ledger, later, false);
    // Speech queues it before Core said it.
    ledger.queued(early, "x", Time(9_000));
    let count = defects(|| ledger.audio_started(early, false, Time(12_000)));
    assert_eq!(count, 1);
    speaks(&ledger, unplaced, true);
    ledger.audio_heard(unplaced, Err(Unplaced::Later));
    ledger.ended(unplaced);
    assert_eq!(finished(&ledger, u32::MAX), [trace(4)]);
    assert_eq!(lines().len(), 1);
}
