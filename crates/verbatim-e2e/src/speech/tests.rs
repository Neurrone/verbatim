//! The collector over a scripted connection.

use std::panic::{AssertUnwindSafe, catch_unwind};

use verbatim_control::protocol::StatusInfo;
use verbatim_model::{Pid, TraceId};

use super::*;

/// Hands the reader thread the frames a test feeds it, in order,
/// waiting for each, until the sink shuts it down (`None`), which ends
/// the connection. Each time it is asked for a frame while it has
/// none, it reports how many fed frames it has handed out, every one
/// of which the reader has then passed on.
struct Scripted {
    frames: mpsc::Receiver<Option<Frame>>,
    handed: usize,
    idle: mpsc::Sender<usize>,
}

impl FrameSource for Scripted {
    fn next_frame(&mut self) -> io::Result<Frame> {
        let next = if let Ok(next) = self.frames.try_recv() {
            next
        } else {
            let _ = self.idle.send(self.handed);
            self.frames
                .recv()
                .map_err(|_| io::Error::from(io::ErrorKind::UnexpectedEof))?
        };
        let frame = next.ok_or_else(|| io::Error::from(io::ErrorKind::ConnectionAborted))?;
        if !matches!(frame, Frame::Reply { .. }) {
            self.handed += 1;
        }
        Ok(frame)
    }
}

/// Answers `AwaitIdle` at once, after the frames fed before it.
struct ScriptedSink {
    frames: mpsc::Sender<Option<Frame>>,
    next_id: u64,
}

impl RequestSink for ScriptedSink {
    fn send(&mut self, _request: Request) -> io::Result<u64> {
        self.next_id += 1;
        self.frames
            .send(Some(Frame::Reply {
                to: self.next_id,
                payload: ReplyPayload::Idle,
            }))
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
        Ok(self.next_id)
    }

    fn shutdown(&mut self) -> io::Result<()> {
        self.frames
            .send(None)
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))
    }
}

/// Feeds a collector's reader thread.
struct Script {
    feed: mpsc::Sender<Option<Frame>>,
    idle: mpsc::Receiver<usize>,
    fed: usize,
}

impl Script {
    /// Feeds `frames` and waits until the reader thread has passed
    /// every one on, so each is on the timeline and waiting for the
    /// collector. A reply is not counted, so not waited for.
    fn feed(&mut self, frames: Vec<Frame>) {
        let reply = |frame: &&Frame| matches!(frame, Frame::Reply { .. });
        self.fed += frames.len() - frames.iter().filter(reply).count();
        for frame in frames {
            self.feed.send(Some(frame)).expect("the reader is running");
        }
        while self.idle.recv().expect("the reader is running") < self.fed {}
    }
}

const SHORT: Duration = Duration::from_millis(50);

/// The collector's bound on each wait in a test whose waits are met by
/// frames fed: a bound on a hang, never reached. A test whose wait is
/// to run out uses [`SHORT`].
const HANG: Duration = Duration::from_secs(10);

/// A collector on `timeline` with nothing fed yet, which waits up to
/// `end` for the connection's end, and what feeds it.
fn scripted(timeline: Timeline, end: Duration) -> (SpeechCollector, Script) {
    let (feed, frames) = mpsc::channel();
    let (idle, handed) = mpsc::channel();
    let speech = SpeechCollector::from_source(
        Box::new(Scripted {
            frames,
            handed: 0,
            idle,
        }),
        Box::new(ScriptedSink {
            frames: feed.clone(),
            next_id: 0,
        }),
        timeline,
        end,
    )
    .expect("starts the reader thread");
    let script = Script {
        feed,
        idle: handed,
        fed: 0,
    };
    (speech, script)
}

pub(crate) fn queued(id: u64, text: &str) -> Frame {
    Frame::SpeechQueued {
        utterance: UtteranceId(id),
        trace_id: "core-1:1".parse().expect("a trace id"),
        text: text.to_owned(),
        event_observed_at: Some(Time(1_000_000)),
        queued_at: Time(1_005_000),
    }
}

pub(crate) fn started(id: u64) -> Frame {
    Frame::SpeechStarted {
        utterance: UtteranceId(id),
        at: Time(1_050_000),
    }
}

pub(crate) fn ended(id: u64, ending: UtteranceEnding) -> Frame {
    Frame::SpeechEnded {
        utterance: UtteranceId(id),
        ending,
    }
}

/// A collector whose reader has passed `frames` on, for a test whose
/// wait is to run out.
pub(crate) fn waited_out(frames: Vec<Frame>) -> SpeechCollector {
    let (speech, mut script) = scripted(Timeline::new(), SHORT);
    script.feed(frames);
    speech
}

fn collector(frames: Vec<Frame>) -> SpeechCollector {
    collector_on(Timeline::new(), frames)
}

/// A collector on `timeline` whose reader has passed `frames` on.
fn collector_on(timeline: Timeline, frames: Vec<Frame>) -> SpeechCollector {
    let (speech, mut script) = scripted(timeline, HANG);
    script.feed(frames);
    speech
}

fn traced(id: u64, text: &str, trace: TraceId) -> Frame {
    Frame::SpeechQueued {
        utterance: UtteranceId(id),
        trace_id: trace,
        text: text.to_owned(),
        event_observed_at: Some(Time(1_000_000)),
        queued_at: Time(1_005_000),
    }
}

/// `report` with each timeline line's elapsed time removed, which
/// varies from run to run.
fn without_times(report: &str) -> String {
    report
        .lines()
        .map(|line| match line.strip_prefix('+') {
            Some(rest) => rest.split_once("ms ").map_or(line, |(_, text)| text),
            None => line,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn failure(run: impl FnOnce()) -> SpeechFailure {
    let payload = catch_unwind(AssertUnwindSafe(run)).expect_err("the assertion fails");
    *payload
        .downcast::<SpeechFailure>()
        .expect("the assertion fails with a SpeechFailure")
}

fn fails(run: impl FnOnce()) -> String {
    failure(run).message
}

/// Each wait on Verbatim that runs out marks its failure waited out, so
/// the run dumps Verbatim; speech that differs, an utterance that ended
/// otherwise than expected, a resume where a pause was, or a question
/// refused or given another's answer does not.
#[test]
fn every_wait_that_runs_out_is_marked_waited_out() {
    type Wait = Box<dyn FnOnce(&mut SpeechCollector)>;
    let busy = Outstanding {
        awaited_input: None,
        handled_input: None,
        unanswered: Vec::new(),
        queue: 1,
        front: None,
        requests: 0,
        unsettled: 0,
        utterances: 0,
        dues: 0,
    };
    let waits: Vec<(&str, Vec<Frame>, Wait)> = vec![
        (
            "expect, not queued",
            vec![],
            Box::new(|speech| speech.expect_sequence(&["a"])),
        ),
        (
            "expect, not ended",
            vec![queued(1, "a")],
            Box::new(|speech| speech.expect_sequence(&["a"])),
        ),
        (
            "take_next",
            vec![],
            Box::new(|speech| {
                speech.take_next(SHORT);
            }),
        ),
        (
            "await_started, not started",
            vec![queued(1, "a")],
            Box::new(|speech| {
                let heard = speech.take_next(HANG);
                speech.await_started(&heard);
            }),
        ),
        (
            "await_started, ended without playing",
            vec![queued(1, "a"), ended(1, UtteranceEnding::Cancelled)],
            Box::new(|speech| {
                let heard = speech.take_next(HANG);
                speech.await_started(&heard);
            }),
        ),
        ("no pause", vec![], Box::new(SpeechCollector::expect_paused)),
        (
            "no resume",
            vec![],
            Box::new(SpeechCollector::expect_resumed),
        ),
        (
            "a resume for a pause",
            vec![Frame::SpeechPaused {
                paused: false,
                at: Time(0),
            }],
            Box::new(SpeechCollector::expect_paused),
        ),
        (
            "idle, never answered",
            vec![],
            Box::new(|speech| speech.await_idle_answer(1, Instant::now() + SHORT)),
        ),
        (
            "idle, answered that it is not",
            vec![Frame::Reply {
                to: 1,
                payload: ReplyPayload::NotIdle(busy),
            }],
            Box::new(|speech| speech.await_idle_answer(1, Instant::now() + HANG)),
        ),
        (
            "idle, refused",
            vec![Frame::Error {
                to: 1,
                message: "no".to_owned(),
            }],
            Box::new(|speech| speech.await_idle_answer(1, Instant::now() + HANG)),
        ),
        (
            "idle, answered with its status",
            vec![Frame::Reply {
                to: 1,
                payload: ReplyPayload::Status(StatusInfo {
                    pid: Pid::of::<1>(),
                    version: String::new(),
                    active_synth: None,
                    outposts: Vec::new(),
                    ready: true,
                }),
            }],
            Box::new(|speech| speech.await_idle_answer(1, Instant::now() + HANG)),
        ),
        (
            "a mismatch",
            vec![queued(1, "b")],
            Box::new(|speech| speech.expect_sequence(&["a"])),
        ),
        (
            "an ending otherwise than expected",
            vec![queued(1, "a"), ended(1, UtteranceEnding::Cancelled)],
            Box::new(|speech| speech.expect_sequence(&["a"])),
        ),
    ];
    let marked: Vec<(&str, bool)> = waits
        .into_iter()
        .map(|(name, frames, wait)| {
            let mut speech = waited_out(frames);
            let kind = failure(move || wait(&mut speech)).kind;
            (name, kind == FailureKind::WaitedOut)
        })
        .collect();
    assert_eq!(
        marked,
        [
            ("expect, not queued", true),
            ("expect, not ended", true),
            ("take_next", true),
            ("await_started, not started", true),
            ("await_started, ended without playing", false),
            ("no pause", true),
            ("no resume", true),
            ("a resume for a pause", false),
            ("idle, never answered", true),
            ("idle, answered that it is not", true),
            ("idle, refused", false),
            ("idle, answered with its status", false),
            ("a mismatch", false),
            ("an ending otherwise than expected", false),
        ]
    );
}

#[test]
fn an_exact_sequence_heard_in_full_passes() {
    let mut speech = collector(vec![
        queued(1, "first"),
        queued(2, ""),
        ended(1, UtteranceEnding::Completed),
        ended(2, UtteranceEnding::Completed),
    ]);
    speech.expect_sequence(&["first", ""]);
    speech.expect_nothing_more(None);
}

#[test]
fn an_utterance_in_between_fails_naming_where() {
    let mut speech = collector(vec![
        queued(1, "first"),
        queued(2, "stray"),
        queued(3, "second"),
    ]);
    let message = fails(move || speech.expect_sequence(&["first", "second"]));
    assert!(
        message.contains("first difference: utterance 1, character 1"),
        "{message}"
    );
}

/// A text is the expected one only whole: not one that holds it, one that it
/// holds, or one that differs in a character of it.
#[test]
fn a_text_that_only_contains_the_expected_text_fails() {
    for (expected, character) in [
        ("Rate slider 1", 13),
        ("Rate slider 1190", 15),
        ("Rate slider 19", 13),
    ] {
        let mut speech = collector(vec![queued(1, "Rate slider 119")]);
        let message = fails(move || speech.expect_sequence(&[expected]));
        assert!(
            message.contains(&format!("character {character}:")),
            "{message}"
        );
    }
}

#[test]
fn every_utterance_must_be_heard_in_full_not_only_the_last() {
    let mut speech = collector(vec![
        queued(1, "first"),
        queued(2, "second"),
        ended(1, UtteranceEnding::Cancelled),
        ended(2, UtteranceEnding::Completed),
    ]);
    let message = fails(move || speech.expect_sequence(&["first", "second"]));
    assert_eq!(
        message,
        "the utterance \"first\" was expected to be heard in full, but ended Cancelled"
    );
}

#[test]
fn an_utterance_is_waited_for_until_it_plays_and_until_it_ends() {
    let (mut speech, mut script) = scripted(Timeline::new(), HANG);
    script.feed(vec![queued(1, "long line")]);
    let playing = speech.take_next(HANG);
    script.feed(vec![started(1)]);
    speech.await_started(&playing);
    script.feed(vec![ended(1, UtteranceEnding::Cancelled)]);
    assert_eq!(
        speech.ending_of(&playing, HANG),
        Some(UtteranceEnding::Cancelled)
    );
    speech.expect_nothing_more(None);
}

#[test]
fn anything_said_after_the_last_step_fails_the_scenario() {
    let mut speech = collector(vec![
        queued(1, "expected"),
        ended(1, UtteranceEnding::Completed),
        queued(2, "extra"),
        ended(2, UtteranceEnding::Completed),
    ]);
    speech.expect_sequence(&["expected"]);
    let message = fails(move || speech.expect_nothing_more(Some(7)));
    assert_eq!(message, "said after the last step: [\"extra\"]");
}

/// A connection that failed once everything was taken fails the end's check,
/// where [`SpeechCollector::take_until_the_end`] takes it for a normal end.
#[test]
fn a_connection_that_failed_after_the_last_step_fails_the_scenario() {
    let failed = || {
        let (mut speech, script) = scripted(Timeline::new(), HANG);
        script.feed.send(None).expect("the reader is running");
        speech
            .reader
            .take()
            .expect("the reader is running")
            .join()
            .expect("the reader ends cleanly");
        speech
    };
    assert_eq!(failed().take_until_the_end(), Ok(()));
    let message = fails(move || failed().expect_nothing_more(None));
    assert!(
        message.starts_with("could not ask Verbatim whether it is idle"),
        "{message}"
    );
}

#[test]
fn speech_not_taken_before_an_input_is_collected_for_its_step_and_fails_the_end_if_left() {
    let mut speech = collector(vec![queued(1, "first"), queued(2, "second")]);
    speech.collect_arrived();
    let taken: Vec<String> = speech
        .take_collected()
        .into_iter()
        .map(|heard| heard.text)
        .collect();
    assert_eq!(taken, ["first", "second"]);
    speech.expect_nothing_more(Some(3));

    let mut speech = collector(vec![queued(1, "left")]);
    speech.collect_arrived();
    let message = fails(move || speech.expect_nothing_more(Some(3)));
    assert_eq!(message, "said after the last step: [\"left\"]");
}

#[test]
fn a_pause_and_a_resume_are_asserted_in_order_apart_from_speech() {
    let paused = |paused| Frame::SpeechPaused {
        paused,
        at: Time(0),
    };
    let mut speech = collector(vec![
        queued(1, "held"),
        paused(true),
        paused(false),
        ended(1, UtteranceEnding::Completed),
    ]);
    speech.expect_paused();
    speech.expect_resumed();
    speech.expect_sequence(&["held"]);
    speech.expect_nothing_more(None);
    let mut speech = collector(vec![paused(false)]);
    let message = fails(move || speech.expect_paused());
    assert!(message.contains("expected to be paused"), "{message}");
}

#[test]
fn a_pause_no_step_asserted_is_left_behind_at_the_next_input() {
    let mut speech = waited_out(vec![Frame::SpeechPaused {
        paused: true,
        at: Time(0),
    }]);
    speech.collect_arrived();
    let message = fails(move || speech.expect_paused());
    assert!(message.contains("was not paused"), "{message}");
}

#[test]
fn an_utterance_that_begins_with_a_sound_is_no_sound_played_at_once() {
    let played = Frame::Sound {
        indication: "blank".to_owned(),
        at: Time(0),
    };
    let mut speech = collector(vec![
        played,
        queued(1, "sound: blank"),
        queued(2, "sound: role-editable-text Alt+ n"),
    ]);
    let bound = speech.bound();
    let heard = [(); 3].map(|()| speech.take_next(bound));
    let sounds = heard.each_ref().map(|heard| speech.sound_of(heard));
    assert_eq!(sounds, [Some("blank"), None, None]);
}

/// A sound played at once is an utterance of its own, heard in full; the one
/// that says a window does not respond is noted once it is read.
#[test]
fn the_not_responding_sound_is_noted_once_read() {
    let mut speech = collector(vec![
        Frame::Sound {
            indication: "exit".to_owned(),
            at: Time(0),
        },
        Frame::Sound {
            indication: "app-not-responding".to_owned(),
            at: Time(1),
        },
    ]);
    assert!(!speech.not_responding_heard());
    speech.expect_sequence(&["sound: exit"]);
    assert!(!speech.not_responding_heard());
    speech.expect_sequence(&["sound: app-not-responding"]);
    assert!(speech.not_responding_heard());
}

/// An utterance is filed under the step its event answers, wherever the run's
/// clock stands against the harness's: hours behind it, as here at first, or
/// hours ahead. Its event's place is told by how long before its arrival it
/// was, not by its stamp.
#[test]
fn an_utterance_is_filed_under_its_step_whatever_the_runs_clock_reads() {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("after 1970");
    let now = u64::try_from(now.as_micros()).expect("a time");
    let hour = 60 * 60 * 1_000_000;
    for clock in [now - 3 * hour, now + 3 * hour] {
        let timeline = Timeline::new();
        let (mut speech, mut script) = scripted(timeline.clone(), HANG);
        timeline.push_keys(&["downarrow"]);
        let frame = |id, text: &str, observed| Frame::SpeechQueued {
            utterance: UtteranceId(id),
            trace_id: "core-1:1".parse().expect("a trace id"),
            text: text.to_owned(),
            event_observed_at: Some(Time(observed)),
            queued_at: Time(clock),
        };
        script.feed(vec![
            frame(1, "before the key", clock - hour),
            frame(2, "after the key", clock),
            ended(1, UtteranceEnding::Completed),
            ended(2, UtteranceEnding::Completed),
        ]);
        speech.expect_sequence(&["before the key", "after the key"]);
        let steps: Vec<Option<String>> = speech
            .latency_rows()
            .into_iter()
            .map(|row| row.step)
            .collect();
        assert_eq!(steps, [None, Some("keys downarrow".to_owned())]);
    }
}

/// Stamps out of order are told as that, never as no time at all.
#[test]
fn a_latency_row_tells_stamps_out_of_order() {
    let mut speech = collector(vec![
        Frame::SpeechQueued {
            utterance: UtteranceId(1),
            trace_id: "core-1:1".parse().expect("a trace id"),
            text: "first".to_owned(),
            event_observed_at: Some(Time(1_000_000)),
            queued_at: Time(999_990),
        },
        started(1),
        ended(1, UtteranceEnding::Completed),
    ]);
    speech.expect_sequence(&["first"]);
    assert_eq!(
        speech.latency_rows(),
        [LatencyRow {
            step: None,
            text: "first".to_owned(),
            event_to_queue_us: Err(Backwards {
                earlier: Time(1_000_000),
                later: Time(999_990),
            }),
            event_to_audio_us: Some(Ok(50_000)),
        }]
    );
}

/// Every frame sent before the connection's end is taken, though the
/// reader has not passed it on when the wait begins: the last
/// utterance's audio start counts in the latency rows.
#[test]
fn the_speech_up_to_the_connections_end_is_taken() {
    let (mut speech, script) = scripted(Timeline::new(), HANG);
    for frame in [queued(1, "last"), started(1)] {
        script
            .feed
            .send(Some(frame))
            .expect("the reader is running");
    }
    script.feed.send(None).expect("the reader is running");
    assert_eq!(speech.take_until_the_end(), Ok(()));
    assert_eq!(
        speech.latency_rows(),
        vec![LatencyRow {
            step: None,
            text: "last".to_owned(),
            event_to_queue_us: Ok(5_000),
            event_to_audio_us: Some(Ok(50_000)),
        }]
    );
}

/// Once the connection's end has been taken, the reader's channel
/// closing after it is not a failure: collecting what has arrived passes.
#[test]
fn the_readers_end_after_the_connections_end_is_not_a_failure() {
    let (mut speech, mut script) = scripted(Timeline::new(), HANG);
    script.feed(vec![
        queued(1, "last"),
        ended(1, UtteranceEnding::Completed),
    ]);
    speech.expect_sequence(&["last"]);
    script.feed.send(None).expect("the reader is running");
    assert_eq!(speech.take_until_the_end(), Ok(()));
    speech
        .reader
        .take()
        .expect("the reader is running")
        .join()
        .expect("the reader ends cleanly");
    speech.collect_arrived();
}

/// A connection that does not end within the step timeout is reported
/// as a problem of the run, not waited on further.
#[test]
fn a_connection_that_does_not_end_is_reported() {
    let (mut speech, _script) = scripted(Timeline::new(), SHORT);
    assert_eq!(
        speech.take_until_the_end(),
        Err(format!(
            "the speech connection did not end within {SHORT:?} after Verbatim quit, so its last frames may be missing from the latency report"
        ))
    );
}

#[test]
fn a_failure_prints_the_sequences_the_steps_trace_and_the_failed_step_in_full() {
    let timeline = Timeline::new();
    let stray: TraceId = "listener-1.2:7".parse().expect("a trace id");
    let (mut speech, mut script) = scripted(timeline.clone(), HANG);
    script.feed(vec![
        queued(1, "first"),
        ended(1, UtteranceEnding::Completed),
    ]);
    speech.expect_sequence(&["first"]);
    timeline.push_keys(&["downarrow"]);
    script.feed(vec![traced(2, "stray", stray)]);
    let failed = failure(move || speech.expect_sequence(&["second"]));
    assert_eq!(failed.point.trace, Some(stray));

    let lines = [format!(
        "verbatim.log: 2026-10-09T10:00:00.300000Z core-1 input-output keyboard [{stray}] input"
    )];
    assert_eq!(
        without_times(&failed.point.report(&failed.message, &timeline, Ok(&lines))),
        format!(
            "speech did not match\n\
                 expected: [\"second\"]\n\
                 actual:   [\"stray\"]\n\
                 first difference: utterance 0, character 1: expected \"second\", got \"stray\"\n\
                 \n\
                 the failing step's trace, {stray}; the lines carrying it in Verbatim's log and the outposts' logs, in time order:\n\
                 verbatim.log: 2026-10-09T10:00:00.300000Z core-1 input-output keyboard [{stray}] input\n\
                 \n\
                 timeline, each earlier step on one line and the failing step in full:\n\
                 start, said \"first\"\n\
                 keys [downarrow]\n\
                 speech \"stray\""
        )
    );
}

#[test]
fn an_utterance_never_queued_is_traced_by_the_steps_newest_utterance_or_by_none() {
    let timeline = Timeline::new();
    let heard_first: TraceId = "listener-1.2:7".parse().expect("a trace id");
    let (mut speech, mut script) = scripted(timeline.clone(), SHORT);
    timeline.push_keys(&["downarrow"]);
    script.feed(vec![
        traced(1, "first", heard_first),
        ended(1, UtteranceEnding::Completed),
    ]);
    let failed = failure(move || speech.expect_sequence(&["first", "second"]));
    assert_eq!(failed.point.trace, Some(heard_first));
    assert_eq!(
        trace_lines_in(&failed.point.report(&failed.message, &timeline, Ok(&[]))),
        [format!(
            "the failing step's trace, {heard_first}; no log line carries it"
        )]
    );

    let timeline = Timeline::new();
    let (mut speech, mut script) = scripted(timeline.clone(), SHORT);
    script.feed(vec![
        queued(1, "before"),
        ended(1, UtteranceEnding::Completed),
    ]);
    speech.expect_sequence(&["before"]);
    timeline.push_keys(&["downarrow"]);
    let failed = failure(move || speech.expect_sequence(&["after"]));
    assert_eq!(failed.point.trace, None);
    assert_eq!(
        trace_lines_in(&failed.point.report(&failed.message, &timeline, Ok(&[]))),
        ["the failing step's trace: none, since the step heard nothing that carries a trace ID"]
    );
}

/// The lines of a failure's report that say the failing step's trace.
fn trace_lines_in(report: &str) -> Vec<String> {
    report
        .lines()
        .filter(|line| line.starts_with("the failing step's trace"))
        .map(str::to_owned)
        .collect()
}
