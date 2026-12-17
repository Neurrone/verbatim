//! The ledger, its callbacks called by hand in each order speech's threads
//! allow, with the times each callback reads.

use std::cell::RefCell;
use std::sync::Arc;

use verbatim_core_rewrite::Unsaid;
use verbatim_input_windows::LastKey;
use verbatim_live::core_shell::door::run::Unplaced;
use verbatim_log::LineKind;
use verbatim_model::{TraceId, UtteranceId};
use verbatim_protocol::cause::{Began, Cause};
use verbatim_protocol::peer::Time;

use super::{CAPACITY, Ledger, MEASURED, Record};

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
fn key_path(number: u64) -> verbatim_core_rewrite::Path {
    let cause = Cause::new(trace(number), Began::Key(Time(1_000)), Time(1_100));
    let asks = (1, 36, (300, 8_000, 200));
    let unsaid = Unsaid::fixture(cause, (Time(1_100), Time(1_100)), asks);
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

/// The line's times are exact tenths, rounded half up, with no cap.
#[test]
fn milliseconds_are_shown_to_the_nearest_tenth() {
    let shown = [0, 49, 50, 149, 150, 9_950, u64::MAX].map(|us| super::ms(us).to_string());
    assert_eq!(
        shown,
        [
            "0.0",
            "0.0",
            "0.1",
            "0.1",
            "0.2",
            "10.0",
            "18446744073709551.6"
        ]
    );
}
