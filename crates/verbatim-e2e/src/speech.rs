//! Speech assertions: collects speech frames from a dedicated, never-shared
//! control-plane connection and checks them against exact expectations.
//!
//! There is one assertion: the next utterances are exactly this list. Each
//! has its exact text, comes in the order given, ends as expected (heard
//! in full unless the step interrupts it, when it must be cancelled), and
//! nothing else comes in between. An utterance is anything Verbatim queued,
//! an empty one included, and a sound played at once for an event, which
//! reads as `sound:` and its indication. A step that interrupts speech
//! still playing first asserts, with [`SpeechCollector::expect_started`],
//! that the utterance it interrupts has started to play. A pause or resume
//! of speech, which Verbatim reports apart from utterances, is asserted
//! with [`SpeechCollector::expect_paused`] and
//! [`SpeechCollector::expect_resumed`] after the input that caused it.
//! Every Shift pressed with another key, such as Shift+Tab, pauses speech
//! and the key after it resumes it, as in NVDA, so a pause or resume no
//! step asserted is left behind, on the timeline, at the next input.
//!
//! A scenario ends with [`SpeechCollector::expect_nothing_more`]: Verbatim
//! is asked, on this same connection, to answer once it has handled the
//! scenario's last injected key and is idle (`Request::AwaitIdle`), so
//! every utterance it queued before then reaches the collector before the
//! answer does, and none may be left that no assertion matched. That is
//! evidence, never a period of silence.
//!
//! Nothing is ever skipped or discarded: an utterance an assertion did not
//! expect fails it, and an input injected while an utterance is waiting
//! that no assertion has matched is a harness error
//! ([`SpeechCollector::require_all_asserted`]).
//!
//! The dedicated connection matters. [`ControlClient::request`] discards
//! any frame that is not the reply it is waiting for, so the collector
//! never calls it after its subscribe: the connection is split
//! ([`ControlClient::split`]), its one request, `AwaitIdle`, is sent on
//! the writing half, and its reply is read among the frames.
//!
//! The reading half is read on a thread of its own, which records each
//! frame on the timeline the moment it reaches the harness and passes it
//! on to the assertions. The scenario's own thread waits on its requests
//! to the agent, such as bringing a window forward, which takes a few
//! hundred milliseconds and once took 1.4 seconds; read on that thread,
//! a frame that arrived meanwhile was recorded only once the request was
//! answered, so the timeline put it late, after the step it preceded.
//!
//! In compare mode ([`crate::compare`]), the collector reads NVDA's speech
//! through the same kind of source and sink ([`crate::nvda`]) and asserts
//! nothing: each assertion records its expected texts against the step
//! under way and waits until `AwaitIdle`, which NVDA's sink answers when
//! NVDA has been quiet for the quiet period, has been answered, so the
//! scenario does not run ahead of NVDA, except an assertion on speech the
//! next input interrupts, which that input follows once NVDA has begun to
//! speak; the check
//! before each input or action, and the one at the end, close the step,
//! waiting again only when anything has happened since.
//! [`SpeechCollector::compare_mode`] says more.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::fmt::Write as _;
use std::io;
use std::ops::Range;
use std::sync::mpsc::{self, RecvTimeoutError, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use verbatim_control::client::{self as control, Client as ControlClient, ok_or_error};
use verbatim_control::protocol::{Frame, ReplyPayload, Request};
use verbatim_model::{TraceId, UtteranceEnding, UtteranceId};

use crate::compare::CompareStep;
use crate::timeline::Timeline;

/// How long a run on the old app waits for each expected utterance to be
/// queued, then for each to end, and for Verbatim to become idle: a bound
/// on a hang, not a latency expectation. A step that passes waits only for
/// its evidence; the bound covers the worst step a slow application can
/// make: an application's events held behind its listener read's marker
/// for three focus read deadlines, its report's, and one outpost program
/// queued behind the released marker.
pub const OLD_APP_BOUND: Duration = Duration::from_secs(75);

/// The longest a step on the old app can wait before its speech: four
/// focus read deadlines and one program's handling deadline, 63 seconds.
const OLD_APP_WORST_STEP: Duration = verbatim_model::FOCUS_READ_DEADLINE
    .saturating_mul(4)
    .saturating_add(verbatim_model::HANDLING_DEADLINE);

// The old app's waits hold the longest a step can wait before its speech.
const _: () = assert!(OLD_APP_BOUND.as_micros() > OLD_APP_WORST_STEP.as_micros());

/// The same bound for a run on the rewrite, whose jobs each run their asks
/// as one chain under one handling deadline from its start
/// (`docs/design/live-focus.md`, section 13.8): an MSAA step's worst is the
/// job running when its event arrives, the drain's chain and the drawn
/// focus's own, three chains; a UI Automation focus's, the listener's
/// checks under one transaction timeout, the job running and its own job.
pub const REWRITE_BOUND: Duration = Duration::from_secs(40);

// The rewrite's waits hold three chains of asks in turn, an MSAA step's
// worst, and the listener's check with two, a UI Automation focus's.
const _: () = assert!(
    REWRITE_BOUND.as_micros()
        > verbatim_model::HANDLING_DEADLINE
            .saturating_mul(3)
            .as_micros()
);
const _: () = assert!(
    REWRITE_BOUND.as_micros()
        > verbatim_model::UIA_TRANSACTION_TIMEOUT
            .saturating_add(verbatim_model::HANDLING_DEADLINE.saturating_mul(2))
            .as_micros()
);

/// How much longer than the bound Verbatim's answer to `AwaitIdle` may
/// take to arrive: a bound on a hang.
const IDLE_ANSWER_MARGIN: Duration = Duration::from_secs(4);

/// Where a [`SpeechCollector`]'s reader thread reads frames from: the
/// reading half of the live, subscribed control connection, or a scripted
/// sequence in this module's unit tests. A read blocks until a frame
/// arrives or the connection ends, which is an error. In compare mode it
/// is NVDA's transcript ([`crate::nvda`]).
pub(crate) trait FrameSource: Send {
    fn next_frame(&mut self) -> io::Result<Frame>;
}

/// Where a [`SpeechCollector`] sends its one request, `AwaitIdle`: the
/// writing half of the same connection, the scripted sequence, or, in
/// compare mode, NVDA's transcript.
pub(crate) trait RequestSink: Send {
    fn send(&mut self, request: Request) -> io::Result<u64>;
    /// Compare mode's: the next `AwaitIdle` follows an action that opens a
    /// window or page, so NVDA's quiet period starts at its first entry.
    /// Verbatim answers `AwaitIdle` from its own idleness, which needs no
    /// such start.
    fn await_first_entry(&mut self) {}
    /// Ends the connection, so a read pending on the reader thread
    /// returns at once with an error.
    fn shutdown(&mut self) -> io::Result<()>;
}

impl FrameSource for control::Receiver {
    fn next_frame(&mut self) -> io::Result<Frame> {
        control::Receiver::next_frame(self)
    }
}

impl RequestSink for control::Sender {
    fn send(&mut self, request: Request) -> io::Result<u64> {
        control::Sender::send(self, request)
    }

    fn shutdown(&mut self) -> io::Result<()> {
        control::Sender::shutdown(self)
    }
}

/// How an expected utterance must end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// Heard in full.
    Completed,
    /// Cut off, by the step that interrupts it or by speech that replaces
    /// it.
    Cancelled,
}

/// How many times an expected utterance is said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// Exactly once, ending as [`Expected::ending`] says.
    Once,
    /// An optional utterance ([`optional`]): not at all, or up to this
    /// many times in a row, each heard in full or cut off.
    UpTo(usize),
}

/// One expected utterance: its exact text, how it must end, and how many
/// times it is said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expected {
    /// The exact text.
    pub text: String,
    /// How it must end; not checked for an optional utterance, which may
    /// end either way.
    pub ending: Ending,
    /// Once, or, for an optional utterance, up to how many times.
    pub said: Said,
}

/// An utterance heard in full, for [`SpeechCollector::expect_sequence`].
#[must_use]
pub fn heard(text: &str) -> Expected {
    Expected {
        text: text.to_owned(),
        ending: Ending::Completed,
        said: Said::Once,
    }
}

/// An utterance cut off, for [`SpeechCollector::expect_sequence`].
#[must_use]
pub fn cut_off(text: &str) -> Expected {
    Expected {
        text: text.to_owned(),
        ending: Ending::Cancelled,
        said: Said::Once,
    }
}

/// An optional utterance, for [`SpeechCollector::expect_sequence`]: speech
/// whose presence the application decides by its own timing, accepted at
/// this place in the sequence heard in full, cut off, whatever cut it
/// off, or not said at all, and nothing else in its place. Each use is approved
/// and listed in `books/dev/src/reference/testing.md` ("Optional utterances"), and what
/// became of it is reported with the run ([`OptionalOutcome`]). It must be
/// followed in the same sequence by an utterance of other text, which
/// shows that it was not said.
#[must_use]
pub fn optional(text: &str) -> Expected {
    optional_up_to(text, 1)
}

/// [`optional`] said up to `times` times in a row, for speech the
/// application may repeat.
#[must_use]
pub fn optional_up_to(text: &str, times: usize) -> Expected {
    Expected {
        text: text.to_owned(),
        ending: Ending::Completed,
        said: Said::UpTo(times),
    }
}

/// What became of one optional utterance ([`optional`]) in a run: how
/// each time it was said ended, none when it was not said, reported in the
/// run's output, timeline and summary so a change in how often it comes
/// stays visible.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionalOutcome {
    /// Its text.
    pub text: String,
    /// The input its step answers, as the timeline describes it; `None`
    /// before any input.
    pub step: Option<String>,
    /// How each time it was said ended, in order; empty when it was not
    /// said.
    pub endings: Vec<Ending>,
}

impl std::fmt::Display for OptionalOutcome {
    /// `"text" after keys enter: absent`, `in full`, `cut off`, or, said
    /// more than once, `2 times: cut off, in full`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.text)?;
        if let Some(step) = &self.step {
            write!(f, " after {step}")?;
        }
        let endings: Vec<&str> = self
            .endings
            .iter()
            .map(|ending| match ending {
                Ending::Completed => "in full",
                Ending::Cancelled => "cut off",
            })
            .collect();
        match endings.as_slice() {
            [] => f.write_str(": absent"),
            [one] => write!(f, ": {one}"),
            all => write!(f, ": {} times: {}", all.len(), all.join(", ")),
        }
    }
}

/// A queued utterance, in the order queued.
#[derive(Clone, Debug)]
struct Utterance {
    utterance: UtteranceId,
    text: String,
}

/// An utterance an assertion matched, for a later assertion about how it
/// ended ([`SpeechCollector::expect_started`] returns one).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heard {
    /// The utterance's full text at queue time.
    pub text: String,
    utterance: UtteranceId,
}

/// What the collector knows of one utterance's timing, for the latency
/// report.
#[derive(Clone, Debug)]
struct Timing {
    text: String,
    event_observed_at_ms: Option<u64>,
    queued_at_ms: u64,
    audio_started_at_ms: Option<u64>,
}

/// One row of the latency report: an utterance, the step it answered, and
/// how long it took from the event behind it to the queue and to audio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LatencyRow {
    /// The step injected last before the event: keys, typed text, or a
    /// gesture, as the timeline describes it; `None` when nothing had been
    /// injected, such as for the speech during setup.
    pub step: Option<String>,
    /// The utterance's text.
    pub text: String,
    /// From the event to the utterance being queued, in milliseconds.
    pub event_to_queue_ms: u64,
    /// From the event to its audio starting, in milliseconds; `None` when
    /// it never played.
    pub event_to_audio_ms: Option<u64>,
}

/// A failed speech assertion: the payload a [`SpeechCollector`]
/// assertion unwinds with, which [`crate::registry`] reports with
/// [`FailurePoint::report`] once the run's logs are collected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpeechFailure {
    /// What failed: the expected and heard sequences, and where they first
    /// differ, for a mismatch.
    pub message: String,
    /// Where it failed. Its trace is the trace of the utterance the
    /// assertion failed on, or, when it failed on none (an utterance never
    /// queued), of the newest utterance heard in the step.
    pub point: FailurePoint,
    /// Whether a wait for speech ran out: an utterance not queued, not
    /// started or not ended in time, rather than speech that differed. The
    /// run then dumps Verbatim ([`crate::registry`]).
    pub waited_out: bool,
}

/// Where a scenario failed, for its report: a failed speech assertion's
/// ([`SpeechFailure`]), or, for any other failure, the step under way
/// when it was found ([`FailurePoint::now`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FailurePoint {
    /// The failing step's trace ID; `None` when the step heard nothing
    /// with one.
    pub trace: Option<TraceId>,
    /// The failing step's entries on the timeline
    /// ([`Timeline::current_step`]).
    pub step: Range<usize>,
    /// When it failed.
    pub failed_at: Instant,
}

impl FailurePoint {
    /// The step under way on `timeline` now, traced by its newest
    /// utterance that has a trace.
    #[must_use]
    pub fn now(timeline: &Timeline) -> Self {
        let step = timeline.current_step();
        Self {
            trace: timeline.last_trace_in(step.clone()),
            step,
            failed_at: Instant::now(),
        }
    }

    /// The flight recorder's inputs the report shows whatever their trace,
    /// in microseconds on Verbatim's clock: from
    /// [`crate::artifacts::RECORDER_WINDOW_US`] before the failing step
    /// began to the failure, so a step that timed out shows its own
    /// inputs. `None` before any frame stamped on Verbatim's clock has
    /// arrived ([`Timeline::on_verbatim_clock`]).
    #[must_use]
    pub fn window_us(&self, timeline: &Timeline) -> Option<(u64, u64)> {
        let failed = timeline.on_verbatim_clock(self.failed_at)?;
        let began = timeline
            .step_began(&self.step)
            .and_then(|began| timeline.on_verbatim_clock(began))
            .map_or(failed, |began| began.min(failed));
        Some((
            began
                .saturating_mul(1_000)
                .saturating_sub(crate::artifacts::RECORDER_WINDOW_US),
            failed.saturating_mul(1_000),
        ))
    }

    /// The failure as printed: `message`; `trace_lines`, every log line
    /// carrying the failing step's trace and the flight recorder's inputs
    /// around the failure, in time order
    /// ([`crate::artifacts::failure_lines`], over [`Self::window_us`]), or
    /// why they could not be read; and `timeline` with each earlier step on
    /// one line and the failing step in full.
    #[must_use]
    pub fn report(
        &self,
        message: &str,
        timeline: &Timeline,
        trace_lines: Result<&[String], &str>,
    ) -> String {
        let mut out = format!("{message}\n\n");
        let trace = self.trace.map_or_else(
            || {
                "the failing step's trace: none, since the step heard nothing that carries a trace ID"
                    .to_owned()
            },
            |trace| format!("the failing step's trace, {trace}"),
        );
        let received = if self.window_us(timeline).is_some() {
            RECEIVED
        } else {
            "received by Verbatim's clock, which is unknown since no speech frame arrived"
        };
        match trace_lines {
            Err(error) => {
                let _ = writeln!(out, "{trace}; the logs could not be read: {error}");
            }
            Ok([]) if self.trace.is_some() => {
                let _ = writeln!(
                    out,
                    "{trace}; no log line carries it, and no input in Core's flight recorder carries it or was {received}"
                );
            }
            Ok([]) => {
                let _ = writeln!(
                    out,
                    "{trace}; no input in Core's flight recorder was {received}"
                );
            }
            Ok(lines) => {
                let _ = writeln!(
                    out,
                    "{trace}; {}, replayed, in time order:",
                    if self.trace.is_some() {
                        format!(
                            "the lines carrying it in Verbatim's log and the outposts' logs, and the inputs in Core's flight recorder carrying it or {received}"
                        )
                    } else {
                        format!("the inputs in Core's flight recorder {received}")
                    }
                );
                for line in lines {
                    let _ = writeln!(out, "{line}");
                }
            }
        }
        let _ = write!(
            out,
            "\ntimeline, each earlier step on one line and the failing step in full:\n{}",
            timeline.render_failed_step(self.step.clone())
        );
        out
    }
}

/// Which of the flight recorder's inputs a report shows by their time.
const RECEIVED: &str = "received from 3 seconds before the failing step began to the failure";

/// One frame, as the collector reads it.
enum Absorbed {
    Utterance(Utterance),
    Reply { to: u64, error: Option<String> },
    Other,
}

/// The indication of the sound Verbatim plays when an application does not
/// respond (`app-not-responding`), as a [`Frame::Sound`] names it.
const NOT_RESPONDING_INDICATION: &str = "app-not-responding";

/// Subscribes to and collects speech frames on its own control-plane
/// connection.
pub struct SpeechCollector {
    /// The connection's writing half.
    sink: Box<dyn RequestSink>,
    /// The frames the reader thread has read, already on the timeline, in
    /// the order they came, or the error that ended the connection.
    frames: mpsc::Receiver<io::Result<Frame>>,
    /// The reader thread, joined when the collector is dropped, once the
    /// connection is shut down.
    reader: Option<JoinHandle<()>>,
    /// The scenario's shared action-and-speech log (see [`crate::timeline`]).
    timeline: Timeline,
    /// How long an assertion or the idle wait waits: the reader's bound,
    /// [`OLD_APP_BOUND`] or [`REWRITE_BOUND`], outside unit tests.
    step_timeout: Duration,
    /// Utterances read and not yet matched by an assertion, oldest first.
    pending: VecDeque<Utterance>,
    texts: HashMap<UtteranceId, String>,
    /// The trace ID behind each utterance that has one.
    traces: HashMap<UtteranceId, TraceId>,
    endings: HashMap<UtteranceId, UtteranceEnding>,
    unended: BTreeSet<UtteranceId>,
    started: BTreeSet<UtteranceId>,
    /// Every utterance's timing, by id, and the order they came in.
    timings: HashMap<UtteranceId, Timing>,
    order: Vec<UtteranceId>,
    /// The id the next sound played at once is matched under: they count
    /// down from the top of the id space, which the pipeline's own ids,
    /// counting up from 1, never reach.
    next_sound: u64,
    /// Pauses, `true`, and resumes, `false`, read and not yet matched by
    /// an assertion, oldest first.
    pauses: VecDeque<bool>,
    /// Whether the application-not-responding sound has been read, for a
    /// failed run's record of what the windows not responding wait on
    /// ([`Self::not_responding_heard`]).
    not_responding_heard: bool,
    /// How the collector treats what it reads: assert it, collect it, or
    /// compare it with NVDA's, one at a time.
    mode: Mode,
    /// Utterances collected in collect-only mode and not yet taken, oldest
    /// first.
    collected: Vec<Heard>,
    /// Compare mode's record of the run's steps, each with the texts
    /// expected in it, for its report; empty in any other mode.
    steps: Comparison,
    /// What became of each optional utterance asserted so far, in order.
    optional_outcomes: Vec<OptionalOutcome>,
    /// Whether [`Self::take_until_the_end`] has seen the connection end:
    /// every frame has been absorbed, and the reader's channel closing
    /// after that is not a failure.
    ended: bool,
}

/// How a [`SpeechCollector`] treats what it reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// Every utterance must be matched by an assertion.
    Assert,
    /// The scenario asserts no speech, as the measurement workloads do
    /// ([`SpeechCollector::collect_only`]): unmatched utterances are
    /// collected in [`SpeechCollector::collected`] instead of failing it.
    CollectOnly,
    /// The scenario runs against NVDA ([`SpeechCollector::compare_mode`]).
    Compare,
}

/// Compare mode's record: the steps closed so far, the texts expected in
/// the step under way, the timeline entry that step begins at, how many
/// entries the timeline held when NVDA was last found quiet, and whether
/// the step under way recorded speech the next input interrupts, which
/// leaves it open.
#[derive(Default)]
struct Comparison {
    steps: Vec<CompareStep>,
    expected: Vec<String>,
    from: usize,
    settled_at: Option<usize>,
    unsettled: bool,
}

impl SpeechCollector {
    /// Subscribes to speech on `control`, which becomes exclusively owned
    /// by the collector, pushing every utterance it reads to `timeline`.
    /// The first speech subscription to a Verbatim also receives the
    /// speech it queued before anyone subscribed, its startup speech. The
    /// connection is then split, with no read timeout, and its reading
    /// half read on a thread of its own, whose read returns only when a
    /// frame arrives or the connection ends; dropping the collector shuts
    /// the connection down, which ends that read at once.
    ///
    /// # Errors
    ///
    /// Returns an error if the subscribe request fails, the read timeout
    /// cannot be cleared, the connection cannot be split, or the reader
    /// thread cannot be started.
    pub fn subscribe(
        mut control: ControlClient,
        timeline: Timeline,
        bound: Duration,
    ) -> io::Result<Self> {
        ok_or_error(control.request(Request::SubscribeSpeech)?)?;
        control.set_read_timeout(None)?;
        let (sender, receiver) = control.split()?;
        Self::from_source(Box::new(receiver), Box::new(sender), timeline, bound)
    }

    /// How long each of its waits lasts at most: the reader's bound.
    #[must_use]
    pub const fn bound(&self) -> Duration {
        self.step_timeout
    }

    /// A collector in compare mode ([`Self::compare_mode`]) reading NVDA's
    /// speech from `source` and sending on `sink`, which [`crate::nvda`]
    /// makes from the transcript, pushing every utterance to `timeline`.
    ///
    /// # Errors
    ///
    /// Returns an error if the reader thread cannot be started.
    pub(crate) fn comparing(
        source: Box<dyn FrameSource>,
        sink: Box<dyn RequestSink>,
        timeline: Timeline,
    ) -> io::Result<Self> {
        let mut collector = Self::from_source(source, sink, timeline, OLD_APP_BOUND)?;
        collector.compare_mode();
        Ok(collector)
    }

    /// A collector reading `source` on a thread it starts, and sending on
    /// `sink`.
    fn from_source(
        source: Box<dyn FrameSource>,
        sink: Box<dyn RequestSink>,
        timeline: Timeline,
        step_timeout: Duration,
    ) -> io::Result<Self> {
        let (passed, frames) = mpsc::channel();
        let reader = {
            let timeline = timeline.clone();
            thread::Builder::new()
                .name("speech reader".to_owned())
                .spawn(move || read_frames(source, &timeline, &passed))?
        };
        Ok(Self {
            sink,
            frames,
            reader: Some(reader),
            timeline,
            step_timeout,
            pending: VecDeque::new(),
            texts: HashMap::new(),
            traces: HashMap::new(),
            endings: HashMap::new(),
            unended: BTreeSet::new(),
            started: BTreeSet::new(),
            timings: HashMap::new(),
            order: Vec::new(),
            next_sound: u64::MAX,
            pauses: VecDeque::new(),
            not_responding_heard: false,
            mode: Mode::Assert,
            collected: Vec::new(),
            steps: Comparison::default(),
            optional_outcomes: Vec::new(),
            ended: false,
        })
    }

    /// Records one frame, which the reader thread has put on the timeline,
    /// in the collector's state.
    fn absorb(&mut self, frame: Frame) -> Absorbed {
        match frame {
            Frame::Speech {
                utterance,
                trace_id,
                text,
                event_observed_at_ms,
                queued_at_ms,
            } => {
                self.texts.insert(utterance, text.clone());
                self.traces.insert(utterance, trace_id);
                if !self.endings.contains_key(&utterance) {
                    self.unended.insert(utterance);
                }
                self.timings.insert(
                    utterance,
                    Timing {
                        text: text.clone(),
                        event_observed_at_ms,
                        queued_at_ms,
                        audio_started_at_ms: None,
                    },
                );
                self.order.push(utterance);
                Absorbed::Utterance(Utterance { utterance, text })
            }
            Frame::SpeechStarted { utterance, at_ms } => {
                self.started.insert(utterance);
                if let Some(timing) = self.timings.get_mut(&utterance) {
                    timing.audio_started_at_ms = Some(at_ms);
                }
                Absorbed::Other
            }
            Frame::SpeechEnded { utterance, ending } => {
                self.unended.remove(&utterance);
                self.endings.insert(utterance, ending);
                Absorbed::Other
            }
            // A sound played at once for an event is an utterance of its
            // own, `sound:` and its indication, the way a sound in an
            // utterance's text reads. It has no ending of its own, so it
            // counts as heard in full at once.
            Frame::Sound { indication, .. } => {
                if indication == NOT_RESPONDING_INDICATION {
                    self.not_responding_heard = true;
                }
                let text = format!("sound: {indication}");
                let utterance = UtteranceId(self.next_sound);
                self.next_sound -= 1;
                self.texts.insert(utterance, text.clone());
                self.started.insert(utterance);
                self.endings.insert(utterance, UtteranceEnding::Completed);
                Absorbed::Utterance(Utterance { utterance, text })
            }
            // A pause or resume is not an utterance: it is asserted on its
            // own, after the input that caused it.
            Frame::SpeechPaused { paused, .. } => {
                self.pauses.push_back(paused);
                Absorbed::Other
            }
            // Core's deadline passed with work outstanding: what was, from
            // Core's records.
            Frame::Reply {
                to,
                payload: ReplyPayload::NotIdle(outstanding),
            } => Absorbed::Reply {
                to,
                error: Some(format!("not idle: {outstanding:?}")),
            },
            Frame::Reply { to, .. } => Absorbed::Reply { to, error: None },
            Frame::Error { to, message } => Absorbed::Reply {
                to,
                error: Some(message),
            },
            Frame::Event { .. } | Frame::OutpostEnded { .. } => Absorbed::Other,
        }
    }

    /// Whether Verbatim has played the application-not-responding sound in
    /// the run so far, as read from the speech connection.
    #[must_use]
    pub fn not_responding_heard(&self) -> bool {
        self.not_responding_heard
    }

    fn text_of(&self, utterance: UtteranceId) -> &str {
        self.texts
            .get(&utterance)
            .map_or("(unknown utterance)", String::as_str)
    }

    /// Takes the next frame from the reader thread, waiting until
    /// `deadline` for one, and keeps any utterance it announces in
    /// [`Self::pending`]. No frame by then is `Ok(None)`.
    fn read_by(&mut self, deadline: Instant) -> io::Result<Option<Absorbed>> {
        let wait = deadline.saturating_duration_since(Instant::now());
        match self.frames.recv_timeout(wait) {
            Ok(received) => self.take(received).map(Some),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(reader_stopped()),
        }
    }

    /// Absorbs one frame the reader thread passed on, keeping any
    /// utterance it announces in [`Self::pending`].
    fn take(&mut self, received: io::Result<Frame>) -> io::Result<Absorbed> {
        let absorbed = self.absorb(received?);
        if let Absorbed::Utterance(utterance) = &absorbed {
            self.pending.push_back(utterance.clone());
        }
        Ok(absorbed)
    }

    /// Takes every frame that has reached the harness, which the reader
    /// thread passes on as soon as it arrives, without waiting for any:
    /// what has arrived is the evidence the caller checks. A frame still
    /// on the wire is not yet evidence of anything, and whatever it
    /// carries is checked by a later assertion, at the latest by
    /// [`Self::expect_nothing_more`].
    fn read_arrived(&mut self) {
        if self.ended {
            return;
        }
        loop {
            let received = match self.frames.try_recv() {
                Ok(received) => received,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.fail(&format!(
                    "the speech connection failed: {}",
                    reader_stopped()
                )),
            };
            if let Err(error) = self.take(received) {
                self.fail(&format!("the speech connection failed: {error}"));
            }
        }
    }

    /// The next unmatched utterance, waiting until `deadline` for one.
    fn next_utterance(&mut self, deadline: Instant) -> Option<Utterance> {
        loop {
            if let Some(utterance) = self.pending.pop_front() {
                return Some(utterance);
            }
            if Instant::now() >= deadline {
                return None;
            }
            if let Err(error) = self.read_by(deadline) {
                self.fail(&format!("the speech connection failed: {error}"));
            }
        }
    }

    /// Waits until `utterance` has ended, reading frames meanwhile, and
    /// returns how, or `None` at `deadline`.
    fn ending_by(&mut self, utterance: UtteranceId, deadline: Instant) -> Option<UtteranceEnding> {
        loop {
            if let Some(ending) = self.endings.get(&utterance) {
                return Some(ending.clone());
            }
            if Instant::now() >= deadline {
                return None;
            }
            if let Err(error) = self.read_by(deadline) {
                self.fail(&format!("the speech connection failed: {error}"));
            }
        }
    }

    /// Fails the assertion with `message`; the failing step's trace is
    /// that of the newest utterance heard in the step under way.
    fn fail(&self, message: &str) -> ! {
        self.fail_traced(message, None, false)
    }

    /// Fails the assertion with `message` because a wait for speech ran
    /// out ([`SpeechFailure::waited_out`]).
    fn fail_waited_out(&self, message: &str) -> ! {
        self.fail_traced(message, None, true)
    }

    /// Fails the assertion with `message`; the failing step's trace is
    /// that of `utterance`, the one the assertion failed on.
    fn fail_at(&self, message: &str, utterance: UtteranceId) -> ! {
        self.fail_traced(message, self.traces.get(&utterance).copied(), false)
    }

    /// Unwinds with a [`SpeechFailure`]: `message`, `trace` or else the
    /// newest trace heard in the step under way, that step, and whether a
    /// wait ran out, `waited_out`.
    ///
    /// It unwinds without the panic hook (`resume_unwind`), which would
    /// print the message at once: [`crate::registry`] catches the failure
    /// and reports it in full once the run's logs are collected, which
    /// only then hold the step's trace.
    fn fail_traced(&self, message: &str, trace: Option<TraceId>, waited_out: bool) -> ! {
        let mut point = FailurePoint::now(&self.timeline);
        point.trace = trace.or(point.trace);
        std::panic::resume_unwind(Box::new(SpeechFailure {
            message: message.to_owned(),
            point,
            waited_out,
        }))
    }

    /// Asserts that the next utterances are exactly `texts`, in order, each
    /// heard in full, with nothing else in between, each queued and ended
    /// within the reader's bound ([`Self::bound`]).
    ///
    /// # Panics
    ///
    /// Panics, printing the expected and actual sequences and the timeline,
    /// on any difference.
    pub fn expect(&mut self, texts: &[&str]) {
        let expected: Vec<Expected> = texts.iter().map(|text| heard(text)).collect();
        self.expect_sequence_within(&expected, self.step_timeout);
    }

    /// [`expect`](Self::expect) with each utterance's ending given, for a
    /// step that interrupts speech or whose speech replaces earlier speech.
    ///
    /// # Panics
    ///
    /// As [`expect`](Self::expect).
    pub fn expect_sequence(&mut self, expected: &[Expected]) {
        self.expect_sequence_within(expected, self.step_timeout);
    }

    /// [`expect`](Self::expect) waiting up to `timeout` for each utterance
    /// to be queued and to end, for a step that speaks for a long time,
    /// such as a flood of terminal output.
    ///
    /// # Panics
    ///
    /// As [`expect`](Self::expect).
    pub fn expect_within(&mut self, texts: &[&str], timeout: Duration) {
        let expected: Vec<Expected> = texts.iter().map(|text| heard(text)).collect();
        self.expect_sequence_within(&expected, timeout);
    }

    fn expect_sequence_within(&mut self, expected: &[Expected], timeout: Duration) {
        // In compare mode an optional utterance is left out: NVDA's speech
        // is compared with what is always expected.
        let required = expected.iter().filter(|want| want.said == Said::Once);
        if self.record_expected(required.map(|want| want.text.as_str())) {
            return;
        }
        Self::require_optional_followed(expected);
        // Each reading of the sequence, each optional utterance said a
        // given number of times, is matched against the speech as it
        // arrives. The first reading in order of preference whose texts
        // and endings all match is taken; a reading still short of speech
        // waits for the next utterance, and one that cannot match is ruled
        // out. An optional utterance is therefore taken only where the
        // rest of the sequence can still match.
        let readings = Self::readings(expected);
        let spoken: Vec<Vec<Expected>> = readings
            .iter()
            .map(|counts| {
                expected
                    .iter()
                    .zip(counts)
                    .flat_map(|(want, &count)| std::iter::repeat_n(want.clone(), count))
                    .collect()
            })
            .collect();
        let mut actual: Vec<Utterance> = Vec::new();
        let mut ruled_out: Vec<Option<RuledOut>> = vec![None; spoken.len()];
        let chosen = loop {
            let mut chosen = None;
            let mut waiting = false;
            for (index, said) in spoken.iter().enumerate() {
                if ruled_out[index].is_some() {
                    continue;
                }
                if let Some(at) = said
                    .iter()
                    .zip(&actual)
                    .position(|(want, got)| want.text != got.text)
                {
                    ruled_out[index] = Some(RuledOut::Differs(at));
                    continue;
                }
                // Readings come fewest utterances first, so none after
                // one still short of speech is complete.
                if said.len() > actual.len() {
                    waiting = true;
                    continue;
                }
                if let Some(ending) = self.wrong_ending(said, &actual, timeout) {
                    ruled_out[index] = Some(ending);
                    continue;
                }
                chosen = Some(index);
                break;
            }
            if let Some(index) = chosen {
                break index;
            }
            if waiting {
                if let Some(got) = self.next_utterance(Instant::now() + timeout) {
                    actual.push(got);
                    continue;
                }
                for slot in &mut ruled_out {
                    slot.get_or_insert(RuledOut::Missing(actual.len()));
                }
            }
            let ruled_out: Vec<RuledOut> = ruled_out
                .into_iter()
                .map(|slot| slot.expect("every reading is ruled out"))
                .collect();
            self.fail_reading(expected, &spoken, &ruled_out, &actual, timeout);
        };
        let mut start = 0;
        for (want, &count) in expected.iter().zip(&readings[chosen]) {
            if want.said != Said::Once {
                self.record_optional(&want.text, &actual[start..start + count], timeout);
            }
            start += count;
        }
    }

    /// Every reading of `expected`, as how many times each of its items is
    /// said, in order of preference: the fewest utterances first, so that
    /// the sequence is matched as soon as the speech so far completes it,
    /// and among as many, the earlier optional utterances said more times.
    fn readings(expected: &[Expected]) -> Vec<Vec<usize>> {
        let mut readings = vec![Vec::new()];
        for want in expected {
            let (least, most) = match want.said {
                Said::Once => (1, 1),
                Said::UpTo(times) => (0, times),
            };
            readings = readings
                .into_iter()
                .flat_map(|reading: Vec<usize>| {
                    (least..=most).rev().map(move |count| {
                        let mut reading = reading.clone();
                        reading.push(count);
                        reading
                    })
                })
                .collect();
        }
        // A stable sort keeps the order among as many utterances.
        readings.sort_by_key(|reading| reading.iter().sum::<usize>());
        readings
    }

    /// Waits for each utterance of `said`, a reading whose texts match
    /// `actual`, that is said once to end, and returns how the first whose
    /// ending is not the one expected rules the reading out.
    fn wrong_ending(
        &mut self,
        said: &[Expected],
        actual: &[Utterance],
        timeout: Duration,
    ) -> Option<RuledOut> {
        for (at, (want, got)) in said.iter().zip(actual).enumerate() {
            if want.said != Said::Once {
                continue;
            }
            let ending = self.ending_by(got.utterance, Instant::now() + timeout);
            let ok = matches!(
                (want.ending, &ending),
                (Ending::Completed, Some(UtteranceEnding::Completed))
                    | (Ending::Cancelled, Some(UtteranceEnding::Cancelled))
            );
            if !ok {
                return Some(RuledOut::Ending { at, ending });
            }
        }
        None
    }

    /// Fails the assertion of `expected` once every reading is ruled out,
    /// naming why the reading that matched the most speech was, the most
    /// preferred of those that matched as much.
    fn fail_reading(
        &self,
        expected: &[Expected],
        spoken: &[Vec<Expected>],
        ruled_out: &[RuledOut],
        actual: &[Utterance],
        timeout: Duration,
    ) -> ! {
        let reached = |index: usize| match &ruled_out[index] {
            RuledOut::Differs(at) | RuledOut::Missing(at) => *at,
            RuledOut::Ending { .. } => spoken[index].len(),
        };
        let mut best = 0;
        for index in 1..spoken.len() {
            if reached(index) > reached(best) {
                best = index;
            }
        }
        let said = &spoken[best];
        match &ruled_out[best] {
            RuledOut::Differs(at) => self.fail_at(
                &describe_mismatch(&said[..=*at], &actual[..=*at], expected),
                actual[*at].utterance,
            ),
            RuledOut::Ending { at, ending } => self.fail_traced(
                &format!(
                    "the utterance {:?} was expected to end {:?}, but {}",
                    said[*at].text,
                    said[*at].ending,
                    ending.as_ref().map_or_else(
                        || format!("had not ended after {timeout:?}"),
                        |ending| format!("ended {ending:?}")
                    )
                ),
                self.traces.get(&actual[*at].utterance).copied(),
                ending.is_none(),
            ),
            RuledOut::Missing(at) => {
                let at = *at;
                self.fail_waited_out(&format!(
                    "{}\nutterance {at} ({:?}) was not queued within {timeout:?}",
                    describe_mismatch(&said[..=at], actual, expected),
                    said[at].text
                ))
            }
        }
    }

    /// Waits for each of `said`, an optional utterance of `text` as many
    /// times as it was said, to end, heard in full or cut off, and records
    /// what became of it, on the timeline and in
    /// [`Self::optional_outcomes`].
    fn record_optional(&mut self, text: &str, said: &[Utterance], timeout: Duration) {
        let mut endings = Vec::new();
        for got in said {
            let deadline = Instant::now() + timeout;
            match self.ending_by(got.utterance, deadline) {
                Some(UtteranceEnding::Completed) => endings.push(Ending::Completed),
                Some(UtteranceEnding::Cancelled) => endings.push(Ending::Cancelled),
                ending => self.fail_at(
                    &format!(
                        "the optional utterance {:?} was expected to be heard in full or cut off, but {}",
                        got.text,
                        ending.map_or_else(
                            || format!("had not ended after {timeout:?}"),
                            |ending| format!("ended {ending:?}")
                        )
                    ),
                    got.utterance,
                ),
            }
        }
        let outcome = OptionalOutcome {
            text: text.to_owned(),
            step: self.timeline.step_at(crate::timeline::unix_ms()),
            endings,
        };
        self.timeline
            .push_note(&format!("optional utterance {outcome}"));
        self.optional_outcomes.push(outcome);
    }

    /// Fails as a harness error unless every optional utterance in
    /// `expected` is followed by an utterance said once with other text,
    /// whose arrival shows that the optional one was not said.
    fn require_optional_followed(expected: &[Expected]) {
        for (index, want) in expected.iter().enumerate() {
            if want.said != Said::Once
                && !expected[index + 1..]
                    .iter()
                    .any(|next| next.said == Said::Once && next.text != want.text)
            {
                panic!(
                    "harness error: the optional utterance {:?} is not followed by an utterance of other text that is always said",
                    want.text
                );
            }
        }
    }

    /// What became of each optional utterance asserted so far, in order.
    #[must_use]
    pub fn optional_outcomes(&self) -> &[OptionalOutcome] {
        &self.optional_outcomes
    }

    /// Asserts that the next utterance is exactly `text` and that its audio
    /// has started to play, without waiting for it to end: for a step that
    /// then interrupts it. Its ending is asserted later with
    /// [`expect_ended`](Self::expect_ended).
    ///
    /// # Panics
    ///
    /// Panics if the next utterance is anything else, if it ends without
    /// having played, or if it does not start within the reader's bound ([`Self::bound`]).
    pub fn expect_started(&mut self, text: &str) -> Heard {
        if self.record_interrupted([text]) {
            return Heard {
                text: text.to_owned(),
                utterance: COMPARED,
            };
        }
        let deadline = Instant::now() + self.step_timeout;
        let expected = [heard(text)];
        let Some(got) = self.next_utterance(deadline) else {
            self.fail_waited_out(&format!(
                "{}\nthe utterance {text:?} was not queued within {:?}",
                describe_mismatch(&expected, &[], &expected),
                self.step_timeout
            ));
        };
        if got.text != text {
            self.fail_at(
                &describe_mismatch(&expected, std::slice::from_ref(&got), &expected),
                got.utterance,
            );
        }
        while !self.started.contains(&got.utterance) {
            if let Some(ending) = self.endings.get(&got.utterance) {
                self.fail_at(
                    &format!("{text:?} ended {ending:?} without playing"),
                    got.utterance,
                );
            }
            if Instant::now() >= deadline {
                self.fail_at(
                    &format!(
                        "{text:?} did not start playing within {:?}",
                        self.step_timeout
                    ),
                    got.utterance,
                );
            }
            if let Err(error) = self.read_by(deadline) {
                self.fail(&format!("the speech connection failed: {error}"));
            }
        }
        Heard {
            text: got.text,
            utterance: got.utterance,
        }
    }

    /// Asserts that the next utterances are exactly `texts`, in order,
    /// queued, without waiting for them to end: for a step that then
    /// interrupts them, whose endings are asserted afterwards with
    /// [`expect_ended`](Self::expect_ended).
    ///
    /// # Panics
    ///
    /// As [`expect`](Self::expect), apart from the endings.
    pub fn expect_queued(&mut self, texts: &[&str]) -> Vec<Heard> {
        if self.record_interrupted(texts.iter().copied()) {
            return texts
                .iter()
                .map(|text| Heard {
                    text: (*text).to_owned(),
                    utterance: COMPARED,
                })
                .collect();
        }
        let expected: Vec<Expected> = texts.iter().map(|text| heard(text)).collect();
        let mut actual: Vec<Utterance> = Vec::new();
        for (index, want) in expected.iter().enumerate() {
            let deadline = Instant::now() + self.step_timeout;
            let Some(got) = self.next_utterance(deadline) else {
                self.fail_waited_out(&format!(
                    "{}\nutterance {index} ({:?}) was not queued within {:?}",
                    describe_mismatch(&expected, &actual, &expected),
                    want.text,
                    self.step_timeout
                ));
            };
            actual.push(got.clone());
            if got.text != want.text {
                self.fail_at(
                    &describe_mismatch(&expected, &actual, &expected),
                    got.utterance,
                );
            }
        }
        actual
            .into_iter()
            .map(|utterance| Heard {
                text: utterance.text,
                utterance: utterance.utterance,
            })
            .collect()
    }

    /// Asserts that `heard`, matched by
    /// [`expect_started`](Self::expect_started), ended as `ending` says,
    /// waiting up to the reader's bound ([`Self::bound`]) for it to end.
    ///
    /// # Panics
    ///
    /// Panics if it ended otherwise, or had not ended in time.
    pub fn expect_ended(&mut self, heard: &Heard, ending: Ending) {
        if self.mode == Mode::Compare {
            return;
        }
        let deadline = Instant::now() + self.step_timeout;
        let ended = self.ending_by(heard.utterance, deadline);
        let ok = matches!(
            (ending, &ended),
            (Ending::Completed, Some(UtteranceEnding::Completed))
                | (Ending::Cancelled, Some(UtteranceEnding::Cancelled))
        );
        if !ok {
            self.fail_at(
                &format!(
                    "the utterance {:?} was expected to end {ending:?}, but {}",
                    heard.text,
                    ended.map_or_else(
                        || "had not ended".to_owned(),
                        |ended| format!("ended {ended:?}")
                    )
                ),
                heard.utterance,
            );
        }
    }

    /// Requires, for a step meant to cut `heard` off while it plays, that
    /// `heard` had not been heard in full when the step's action had
    /// completed, which is now: every frame already on its way is read
    /// first. Its having been cut off already passes, as Verbatim may act
    /// on the change before the harness sees the action complete. An
    /// action that completes only after the utterance has played to its
    /// end did not test what the step was meant to, so that fails as a
    /// harness error, not as Verbatim's: the action was too slow, which
    /// `when` describes.
    ///
    /// # Panics
    ///
    /// Panics if `heard` had been heard in full.
    pub fn require_not_completed(&mut self, heard: &Heard, when: &str) {
        if self.mode == Mode::Compare {
            return;
        }
        self.read_arrived();
        if matches!(
            self.endings.get(&heard.utterance),
            Some(UtteranceEnding::Completed)
        ) {
            self.fail_at(
                &format!(
                    "harness error: {:?} had been heard in full {when}, so the step meant to cut it off came too late",
                    heard.text
                ),
                heard.utterance,
            );
        }
    }

    /// Asserts that speech was paused next, waiting up to the reader's bound ([`Self::bound`])
    /// for Verbatim to report it: the evidence that Shift's pause has been
    /// applied.
    ///
    /// # Panics
    ///
    /// Panics if speech was resumed instead, or no pause is reported in
    /// time.
    pub fn expect_paused(&mut self) {
        self.expect_pause(true);
    }

    /// Asserts that speech was resumed next, waiting up to
    /// the reader's bound ([`Self::bound`]) for Verbatim to report it.
    ///
    /// # Panics
    ///
    /// Panics if speech was paused instead, or no resume is reported in
    /// time.
    pub fn expect_resumed(&mut self) {
        self.expect_pause(false);
    }

    fn expect_pause(&mut self, paused: bool) {
        if self.mode == Mode::Compare {
            return;
        }
        let what = |paused: bool| if paused { "paused" } else { "resumed" };
        let deadline = Instant::now() + self.step_timeout;
        loop {
            if let Some(got) = self.pauses.pop_front() {
                if got != paused {
                    self.fail(&format!(
                        "speech was expected to be {}, but was {}",
                        what(paused),
                        what(got)
                    ));
                }
                return;
            }
            if Instant::now() >= deadline {
                self.fail(&format!(
                    "speech was not {} within {:?}",
                    what(paused),
                    self.step_timeout
                ));
            }
            if let Err(error) = self.read_by(deadline) {
                self.fail(&format!("the speech connection failed: {error}"));
            }
        }
    }

    /// The utterances queued from now until one whose text is exactly
    /// `until`, inclusive, each waited for up to `timeout`, for a step whose
    /// speech cannot be known before it runs. The caller asserts on every
    /// one returned; none of them is matched otherwise.
    ///
    /// # Panics
    ///
    /// Panics if `until` is not queued, or a gap between utterances is
    /// longer than `timeout`.
    pub fn take_until(&mut self, until: &str, timeout: Duration) -> Vec<Heard> {
        self.refuse_in_compare_mode("take_until");
        let mut taken = Vec::new();
        loop {
            let deadline = Instant::now() + timeout;
            let Some(got) = self.next_utterance(deadline) else {
                self.fail_waited_out(&format!(
                    "{until:?} was not queued; nothing was queued for {timeout:?} after {} utterances",
                    taken.len()
                ));
            };
            let last = got.text == until;
            taken.push(Heard {
                text: got.text,
                utterance: got.utterance,
            });
            if last {
                return taken;
            }
        }
    }

    /// The next utterance queued, whatever its text, waited for up to
    /// `timeout`, for a measurement step whose speech cannot be known
    /// before it runs. The caller asserts on it; it is matched otherwise
    /// by nothing.
    ///
    /// # Panics
    ///
    /// Panics if nothing is queued within `timeout`.
    pub fn take_next(&mut self, timeout: Duration) -> Heard {
        self.refuse_in_compare_mode("take_next");
        let Some(got) = self.next_utterance(Instant::now() + timeout) else {
            self.fail_waited_out(&format!("nothing was queued for {timeout:?}"));
        };
        Heard {
            text: got.text,
            utterance: got.utterance,
        }
    }

    /// Waits up to the reader's bound ([`Self::bound`]) until an utterance no assertion has
    /// matched yet is queued, without matching it: evidence that Verbatim
    /// has spoken for a change, after which the scenario reads state it
    /// fixes its expectation from, then asserts the utterance exactly. In
    /// compare mode it returns at once, since the step before waited for
    /// NVDA to be quiet.
    ///
    /// # Panics
    ///
    /// Panics if nothing is queued in time.
    pub fn await_next_queued(&mut self) {
        if self.mode == Mode::Compare {
            return;
        }
        let deadline = Instant::now() + self.step_timeout;
        while self.pending.is_empty() {
            if Instant::now() >= deadline {
                self.fail_waited_out(&format!("nothing was queued for {:?}", self.step_timeout));
            }
            if let Err(error) = self.read_by(deadline) {
                self.fail(&format!("the speech connection failed: {error}"));
            }
        }
    }

    /// How `heard` ended, waiting up to `timeout` for it to end; `None`
    /// when it had not.
    pub fn ending_of(&mut self, heard: &Heard, timeout: Duration) -> Option<UtteranceEnding> {
        if self.mode == Mode::Compare {
            return None;
        }
        self.ending_by(heard.utterance, Instant::now() + timeout)
    }

    /// Asserts that nothing more was said: Verbatim is asked, on this
    /// connection, to answer once it has handled the input numbered
    /// `after_input` (the last key or character the scenario injected, if
    /// any) and everything before it, and is idle; every utterance queued
    /// before the answer arrives first, and every one must already have
    /// been matched. Every matched utterance must also have ended.
    ///
    /// # Panics
    ///
    /// Panics, naming the unexpected utterances, if anything was queued
    /// that no assertion matched, or if Verbatim does not become idle.
    pub fn expect_nothing_more(&mut self, after_input: Option<u64>) {
        if self.mode == Mode::Compare {
            self.close_step();
            return;
        }
        self.await_idle(after_input, self.step_timeout);
        if self.mode == Mode::CollectOnly {
            // Collected, never failed on: the timeline keeps every
            // utterance with its time, and Verbatim's log its latency.
            self.require_all_asserted("after the scenario's last step");
            return;
        }
        self.require_all_asserted("after the scenario's last assertion");
        let unended: Vec<UtteranceId> = self.unended.iter().copied().collect();
        for utterance in unended {
            let deadline = Instant::now() + self.step_timeout;
            if self.ending_by(utterance, deadline).is_none() {
                self.fail_at(
                    &format!(
                        "{:?} had not ended {:?} after the scenario's last assertion",
                        self.text_of(utterance),
                        self.step_timeout
                    ),
                    utterance,
                );
            }
        }
        self.require_all_asserted("while the last utterances ended");
    }

    /// Every utterance not yet matched that was queued before Verbatim
    /// reports it has handled the input numbered `after_input` and
    /// everything before it, and is idle, in order: for the one step whose
    /// speech cannot be known before it runs (`books/dev/src/reference/testing.md`, "Exact
    /// assertions"). The caller asserts on every one returned; each counts
    /// as matched.
    ///
    /// # Panics
    ///
    /// Panics if Verbatim does not become idle.
    pub fn take_until_idle(&mut self, after_input: Option<u64>) -> Vec<Heard> {
        self.refuse_in_compare_mode("take_until_idle");
        self.await_idle(after_input, self.step_timeout);
        let taken: Vec<Heard> = self
            .pending
            .drain(..)
            .map(|utterance| Heard {
                text: utterance.text,
                utterance: utterance.utterance,
            })
            .collect();
        taken
    }

    /// For the measurement workloads, which assert no speech: every
    /// utterance collected or not yet matched once Verbatim is idle after
    /// the input numbered `after_input`, and every frame that has reached
    /// the harness since, each counted as matched without its content
    /// being asserted. Taken just before an input, it leaves nothing for
    /// that input's own check, including speech that comes after Verbatim
    /// reports itself idle, such as an application's event after a key.
    ///
    /// # Panics
    ///
    /// Panics if Verbatim does not become idle or the connection fails.
    pub fn take_all_queued(&mut self, after_input: Option<u64>) -> Vec<Heard> {
        self.take_all_queued_within(after_input, self.step_timeout)
    }

    /// [`Self::take_all_queued`], letting Verbatim take up to `bound` to
    /// become idle: for a measurement whose keys Verbatim is known to keep
    /// waiting longer than the reader's bound ([`Self::bound`]). A bound on a hang.
    ///
    /// # Panics
    ///
    /// Panics if Verbatim does not become idle within `bound` or the
    /// connection fails.
    pub fn take_all_queued_within(
        &mut self,
        after_input: Option<u64>,
        bound: Duration,
    ) -> Vec<Heard> {
        self.refuse_in_compare_mode("take_all_queued");
        let mut taken = std::mem::take(&mut self.collected);
        self.await_idle(after_input, bound);
        self.read_arrived();
        self.pauses.clear();
        taken.extend(self.pending.drain(..).map(|utterance| Heard {
            text: utterance.text,
            utterance: utterance.utterance,
        }));
        taken
    }

    /// From now on this scenario asserts no speech, as the measurement
    /// workloads do. Every utterance is still read, timed and kept on the
    /// timeline, and unmatched ones are collected for
    /// [`Self::take_all_queued`] rather than failing the scenario, before
    /// an input or at its end. Only the registry's `measure` group sets it,
    /// and a scenario file's live run, which holds all it heard to its
    /// snapshot ([`Self::take_collected`]).
    pub fn collect_only(&mut self) {
        self.mode = Mode::CollectOnly;
    }

    /// What was said before the last input and is not yet taken, once this
    /// scenario asserts no speech ([`Self::collect_only`]).
    pub(crate) fn take_collected(&mut self) -> Vec<Heard> {
        std::mem::take(&mut self.collected)
    }

    /// From now on this scenario runs against NVDA and asserts nothing
    /// ([`crate::compare`]). [`expect`](Self::expect),
    /// [`expect_sequence`](Self::expect_sequence) and
    /// [`expect_within`](Self::expect_within) record their texts against
    /// the step under way and wait for `AwaitIdle`'s answer, which NVDA's
    /// sink gives once NVDA has queued nothing for the quiet period, so
    /// what the scenario does next, input or not, does not run ahead of
    /// NVDA. [`expect_started`](Self::expect_started) and
    /// [`expect_queued`](Self::expect_queued) record their texts and return
    /// placeholders without waiting for the quiet period, only until NVDA
    /// has queued speech in the step, since they assert speech the next
    /// input interrupts, which follows at once, as the second press of a
    /// key pressed twice does. The assertions on endings, pauses and
    /// resumes return at once, and [`ending_of`](Self::ending_of) answers
    /// `None`. [`require_all_asserted`](Self::require_all_asserted), before
    /// every input and every action that changes what is in front, and
    /// [`expect_nothing_more`](Self::expect_nothing_more) close the step:
    /// they wait for `AwaitIdle`'s answer in the same way, unless NVDA was
    /// found quiet and the timeline has had nothing since, and record the
    /// step as a [`CompareStep`] from what the timeline holds since the
    /// step before and the texts expected. A step whose speech the next
    /// input interrupts is closed without waiting and without being
    /// recorded: it stays open, and its expectations and what NVDA queued
    /// are recorded with the next step's, as one unit with both inputs,
    /// since NVDA's speech for a rapid double press cannot be told apart
    /// press by press. [`take_until`](Self::take_until),
    /// [`take_until_idle`](Self::take_until_idle) and
    /// [`take_all_queued`](Self::take_all_queued) cannot keep their
    /// promises without Verbatim, and fail as a harness error.
    pub fn compare_mode(&mut self) {
        self.mode = Mode::Compare;
    }

    /// Whether the collector is in compare mode.
    #[must_use]
    pub fn is_comparing(&self) -> bool {
        self.mode == Mode::Compare
    }

    /// Every step compare mode has recorded, the one under way included
    /// when anything is recorded for it, closed without waiting, after
    /// absorbing what NVDA said that has arrived: for the report, once the
    /// scenario has ended, passed or failed. Empty outside compare mode.
    pub fn take_steps(&mut self) -> Vec<CompareStep> {
        if self.mode != Mode::Compare {
            return Vec::new();
        }
        self.take_remaining();
        self.record_step();
        std::mem::take(&mut self.steps.steps)
    }

    /// In compare mode, records `texts` as expected in the step under way,
    /// waits for NVDA to be quiet ([`Self::settle`]), and returns `true`;
    /// otherwise returns `false`.
    fn record_expected<'a>(&mut self, texts: impl IntoIterator<Item = &'a str>) -> bool {
        if self.mode != Mode::Compare {
            return false;
        }
        self.steps
            .expected
            .extend(texts.into_iter().map(str::to_owned));
        self.settle();
        true
    }

    /// In compare mode, records `texts`, speech the next input interrupts,
    /// as expected in the step under way without waiting for NVDA to be
    /// quiet, which leaves the step open ([`Self::close_step`]), and
    /// returns `true`; otherwise returns `false`. It waits only until NVDA
    /// has queued speech in the step, if it has not yet: the evidence that
    /// the speech to interrupt has started, as
    /// [`expect_started`](Self::expect_started) waits for Verbatim's
    /// utterance to start playing, so the interrupting input comes when it
    /// does in a run against Verbatim, and never before NVDA has spoken.
    /// When NVDA queues nothing within the step timeout, a note says so.
    fn record_interrupted<'a>(&mut self, texts: impl IntoIterator<Item = &'a str>) -> bool {
        if self.mode != Mode::Compare {
            return false;
        }
        self.steps
            .expected
            .extend(texts.into_iter().map(str::to_owned));
        self.steps.unsettled = true;
        let deadline = Instant::now() + self.step_timeout;
        while self.pending.is_empty() {
            if Instant::now() >= deadline {
                self.timeline.push_note(&format!(
                    "NVDA queued no speech within {:?} for the next input to interrupt",
                    self.step_timeout
                ));
                break;
            }
            if let Err(error) = self.read_by(deadline) {
                self.fail(&format!("the speech connection failed: {error}"));
            }
        }
        true
    }

    /// In compare mode, waits for NVDA to be quiet (`AwaitIdle`), reads
    /// what has arrived, and marks how many entries the timeline then
    /// held, as they were when the answer came.
    fn settle(&mut self) {
        self.await_idle(None, self.step_timeout);
        let count = self.timeline.entry_count();
        self.read_arrived();
        self.steps.settled_at = Some(count);
        self.steps.unsettled = false;
    }

    /// In compare mode, makes the next wait for NVDA's speech start its
    /// quiet period at NVDA's first entry ([`RequestSink::await_first_entry`]).
    pub(crate) fn await_first_entry(&mut self) {
        self.sink.await_first_entry();
    }

    /// Closes compare mode's step under way, before an input or an action
    /// or at the end. A step whose speech the next input interrupts
    /// ([`Self::record_interrupted`]) is left open, without waiting: what
    /// it expected and what NVDA queued are recorded with the next step's,
    /// as one unit. Any other step waits for NVDA to be quiet, unless NVDA
    /// was found quiet and the timeline has had no entry since, which
    /// rules out an input or an action since, as each puts an entry on
    /// the timeline as it starts its step; then the step is recorded.
    fn close_step(&mut self) {
        if self.mode != Mode::Compare {
            return;
        }
        if std::mem::take(&mut self.steps.unsettled) {
            self.timeline.push_note(
                "the next input or action follows at once and cuts this speech off, so the two are compared as one",
            );
        } else {
            if self.steps.settled_at != Some(self.timeline.entry_count()) {
                self.settle();
            }
            self.record_step();
        }
        self.pending.clear();
        self.pauses.clear();
    }

    /// Records compare mode's step under way from the timeline's entries
    /// since the step before and the texts expected, unless it has nothing
    /// at all to report.
    fn record_step(&mut self) {
        let comparison = &mut self.steps;
        let (entries, next) = self.timeline.step_since(comparison.from);
        let step = CompareStep::new(
            entries,
            std::mem::take(&mut comparison.expected),
            comparison.from == 0,
        );
        comparison.from = next;
        comparison.steps.extend(step);
    }

    /// Fails as a harness error in compare mode, naming `method`, which
    /// needs Verbatim's own speech to keep its promise.
    fn refuse_in_compare_mode(&self, method: &str) {
        if self.mode == Mode::Compare {
            self.fail(&format!(
                "harness error: SpeechCollector::{method} needs Verbatim's speech and has no NVDA equivalent, so this scenario cannot be compared"
            ));
        }
    }

    /// Asks Verbatim, on this connection, to answer once it has handled
    /// the input numbered `after_input` and everything before it, and is
    /// idle, and reads every frame until the answer: every utterance
    /// queued before it is then read. `bound` bounds the wait for idleness.
    fn await_idle(&mut self, after_input: Option<u64>, bound: Duration) {
        let id = match self.sink.send(Request::AwaitIdle {
            after_input,
            timeout_ms: u64::try_from(bound.as_millis()).unwrap_or(u64::MAX),
        }) {
            Ok(id) => id,
            Err(error) => self.fail(&format!(
                "could not ask Verbatim whether it is idle: {error}"
            )),
        };
        let deadline = Instant::now() + bound + IDLE_ANSWER_MARGIN;
        loop {
            match self.read_by(deadline) {
                Ok(Some(Absorbed::Reply { to, error })) if to == id => {
                    if let Some(error) = error {
                        self.fail(&format!("Verbatim did not become idle: {error}"));
                    }
                    break;
                }
                Ok(_) => {}
                Err(error) => self.fail(&format!("the speech connection failed: {error}")),
            }
            if Instant::now() >= deadline {
                self.fail("Verbatim did not answer whether it is idle");
            }
        }
    }

    /// Reads every frame already on its way, without waiting for any to
    /// happen, and fails if any utterance read so far is unmatched: a
    /// scenario never moves on past speech it has not asserted. Pauses and
    /// resumes no step asserted are left behind. Called before every input
    /// the harness injects.
    ///
    /// # Panics
    ///
    /// Panics, naming the unmatched utterances, if there are any.
    pub fn require_all_asserted(&mut self, when: &str) {
        self.require_asserted_before(when, &[]);
    }

    /// [`require_all_asserted`](Self::require_all_asserted) before the input
    /// of a step whose speech is `expected`, whose leading optional
    /// utterances ([`optional`]) may have arrived before the input: the
    /// unmatched utterances may be exactly those, in order, each up to the
    /// times it declares, and are then left for the step's assertion of
    /// `expected` to match (`books/dev/src/reference/testing.md`, "Optional utterances").
    /// Any other unmatched utterance fails as it does there.
    ///
    /// # Panics
    ///
    /// As [`require_all_asserted`](Self::require_all_asserted).
    pub fn require_asserted_before(&mut self, when: &str, expected: &[Expected]) {
        if self.mode == Mode::Compare {
            self.close_step();
            return;
        }
        self.read_arrived();
        // A pause or resume no step asserted is left behind here, on the
        // timeline: every Shift pressed with another key pauses speech,
        // which the key after it resumes, as in NVDA, and only a step
        // about pausing asserts it. So a pause asserted after an input
        // is one that input caused.
        self.pauses.clear();
        if self.mode == Mode::CollectOnly {
            let pending = self.pending.drain(..).map(|utterance| Heard {
                text: utterance.text,
                utterance: utterance.utterance,
            });
            self.collected.extend(pending);
            return;
        }
        let mut admitted = 0;
        for want in expected {
            let Said::UpTo(times) = want.said else {
                break;
            };
            admitted += self
                .pending
                .iter()
                .skip(admitted)
                .take(times)
                .take_while(|got| got.text == want.text)
                .count();
        }
        if admitted < self.pending.len()
            && let Some(first) = self.pending.front()
        {
            let unmatched: Vec<&str> = self.pending.iter().map(|u| u.text.as_str()).collect();
            self.fail_at(
                &format!(
                    "harness error: utterances no assertion matched were waiting {when}: {unmatched:?}"
                ),
                first.utterance,
            );
        }
    }

    /// Absorbs every frame that has already reached the harness, without
    /// waiting for any and without failing on a connection that has gone,
    /// since the run may have failed for that: for compare mode's report
    /// ([`Self::take_steps`]), and once a run whose quit of Verbatim
    /// failed has ended, when the connection's end may never come.
    pub fn take_remaining(&mut self) {
        while let Ok(Ok(frame)) = self.frames.try_recv() {
            self.absorb(frame);
        }
    }

    /// Absorbs every frame Verbatim sent, waiting for the speech
    /// connection's end, for at most the step timeout: called once Verbatim
    /// has quit cleanly. When Verbatim's pipe closes, the agent shuts the
    /// connection down, and the reader thread passes that end on after
    /// every frame it read, so the end, or the reader's channel closing
    /// after it, is the evidence that every frame has been absorbed. The
    /// latency rows then cover every utterance that started to play, the
    /// last one included, which a run that asserts no endings (the measure
    /// set) or that failed has not waited for. The reader records each
    /// frame on the timeline and then passes it on, so the timeline can
    /// hold a frame the collector has not yet absorbed; the end covers
    /// both.
    ///
    /// # Errors
    ///
    /// Returns the problem, for the run's report, when the connection has
    /// not ended within the step timeout.
    pub fn take_until_the_end(&mut self) -> Result<(), String> {
        let deadline = Instant::now() + self.step_timeout;
        loop {
            let wait = deadline.saturating_duration_since(Instant::now());
            match self.frames.recv_timeout(wait) {
                Ok(Ok(frame)) => {
                    self.absorb(frame);
                }
                Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => {
                    self.ended = true;
                    return Ok(());
                }
                Err(RecvTimeoutError::Timeout) => {
                    return Err(format!(
                        "the speech connection did not end within {:?} after Verbatim quit, so its last frames may be missing from the latency report",
                        self.step_timeout
                    ));
                }
            }
        }
    }

    /// Once Verbatim has exited by itself, at a step that makes it exit:
    /// takes every frame up to the speech connection's end, waiting at
    /// most the step timeout, and asserts that the last utterance is
    /// exactly `last`. The utterances before it, said between the step's
    /// input and the exit, are taken unasserted: which come depends on when
    /// the exit overtakes the application's events (`books/dev/src/reference/testing.md`,
    /// "Exact assertions").
    ///
    /// # Panics
    ///
    /// Panics if the connection does not end in time, or the last
    /// utterance is not `last`.
    pub fn expect_last_at_the_end(&mut self, last: &str) {
        self.refuse_in_compare_mode("expect_last_at_the_end");
        let deadline = Instant::now() + self.step_timeout;
        loop {
            let wait = deadline.saturating_duration_since(Instant::now());
            match self.frames.recv_timeout(wait) {
                Ok(Ok(frame)) => {
                    let _ = self.take(Ok(frame));
                }
                Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => self.fail(&format!(
                    "the speech connection did not end within {:?} after Verbatim exited",
                    self.step_timeout
                )),
            }
        }
        self.ended = true;
        let taken: Vec<Utterance> = self.pending.drain(..).collect();
        if taken.last().is_none_or(|utterance| utterance.text != last) {
            let texts: Vec<&str> = taken
                .iter()
                .map(|utterance| utterance.text.as_str())
                .collect();
            self.fail(&format!(
                "expected {last:?} to be the last thing said before Verbatim exited; after the step came {texts:?}"
            ));
        }
    }

    /// Once the reader has exited at a scenario file's step, which holds
    /// all it heard to its snapshot: every utterance collected or not yet
    /// matched, up to the speech connection's end, waiting at most the step
    /// timeout, each counted as matched.
    ///
    /// # Errors
    ///
    /// Returns the problem when the connection does not end in time.
    pub(crate) fn take_to_the_end(&mut self) -> Result<Vec<Heard>, String> {
        self.refuse_in_compare_mode("take_to_the_end");
        let deadline = Instant::now() + self.step_timeout;
        loop {
            let wait = deadline.saturating_duration_since(Instant::now());
            match self.frames.recv_timeout(wait) {
                Ok(Ok(frame)) => {
                    let _ = self.take(Ok(frame));
                }
                // The connection's end, as the agent shuts it once the
                // reader's pipe closes.
                Ok(Err(end)) if end.kind() == io::ErrorKind::UnexpectedEof => break,
                Ok(Err(error)) => return Err(format!("the speech connection failed: {error}")),
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    return Err(format!(
                        "the speech connection did not end within {:?} after the reader exited",
                        self.step_timeout
                    ));
                }
            }
        }
        self.ended = true;
        self.pauses.clear();
        let mut taken = std::mem::take(&mut self.collected);
        taken.extend(self.pending.drain(..).map(|utterance| Heard {
            text: utterance.text,
            utterance: utterance.utterance,
        }));
        Ok(taken)
    }

    /// One row per utterance heard so far that carries the time of the
    /// event behind it, in the order they were queued: the latency report
    /// a run's artifacts keep. An utterance's time to audio includes any
    /// time it waited while the speech queued before it played.
    #[must_use]
    pub fn latency_rows(&self) -> Vec<LatencyRow> {
        self.order
            .iter()
            .filter_map(|utterance| self.timings.get(utterance))
            .filter_map(|timing| {
                let observed = timing.event_observed_at_ms?;
                Some(LatencyRow {
                    step: self.timeline.step_at(observed),
                    text: timing.text.clone(),
                    event_to_queue_ms: timing.queued_at_ms.saturating_sub(observed),
                    event_to_audio_ms: timing
                        .audio_started_at_ms
                        .map(|audio| audio.saturating_sub(observed)),
                })
            })
            .collect()
    }
}

impl Drop for SpeechCollector {
    /// Shuts the connection down, which ends the reader thread's pending
    /// read at once, and joins the thread, so none outlives the collector.
    fn drop(&mut self) {
        if let Err(error) = self.sink.shutdown() {
            // A connection that cannot be shut down has already ended, and
            // the reader's read with it.
            tracing::debug!(%error, "the speech connection was already closed");
        }
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

/// The utterance a compare-mode assertion's placeholder [`Heard`] names,
/// which no frame carries: Verbatim's pipeline and NVDA's transcript count
/// their ids up from 1, and sounds count down from the top.
const COMPARED: UtteranceId = UtteranceId(0);

/// The error a read gets once the reader thread has stopped.
fn reader_stopped() -> io::Error {
    io::Error::new(
        io::ErrorKind::BrokenPipe,
        "the speech connection's reader has stopped",
    )
}

/// The reader thread: reads every frame from `source` as it arrives,
/// records it on `timeline` at once, and passes it on through `passed`,
/// until the connection ends, as dropping the collector ends it, whose
/// error is passed on last.
fn read_frames(
    mut source: Box<dyn FrameSource>,
    timeline: &Timeline,
    passed: &mpsc::Sender<io::Result<Frame>>,
) {
    let mut texts: HashMap<UtteranceId, String> = HashMap::new();
    loop {
        match source.next_frame() {
            Ok(frame) => {
                record(timeline, &mut texts, &frame);
                if passed.send(Ok(frame)).is_err() {
                    return;
                }
            }
            Err(error) => {
                let _ = passed.send(Err(error));
                return;
            }
        }
    }
}

/// Records `frame` on `timeline` as it arrives; `texts` holds every
/// utterance's text so far, by id, which an audio start or an ending is
/// recorded with.
fn record(timeline: &Timeline, texts: &mut HashMap<UtteranceId, String>, frame: &Frame) {
    let text_of = |texts: &HashMap<UtteranceId, String>, utterance: &UtteranceId| {
        texts
            .get(utterance)
            .map_or("(unknown utterance)", String::as_str)
            .to_owned()
    };
    match frame {
        Frame::Speech {
            utterance,
            trace_id,
            text,
            queued_at_ms,
            ..
        } => {
            timeline.mark_verbatim_clock(*queued_at_ms, Instant::now());
            timeline.push_utterance(text, Some(*trace_id));
            texts.insert(*utterance, text.clone());
        }
        Frame::SpeechStarted { utterance, at_ms } => {
            timeline.mark_verbatim_clock(*at_ms, Instant::now());
            timeline.push_audio_started(&text_of(texts, utterance));
        }
        Frame::SpeechEnded { utterance, ending } => {
            timeline.push_ended(&text_of(texts, utterance), ending);
        }
        Frame::Sound { indication, .. } => {
            timeline.push_utterance(&format!("sound: {indication}"), None);
        }
        Frame::SpeechPaused { paused, .. } => timeline.push_paused(*paused),
        Frame::Reply { .. }
        | Frame::Error { .. }
        | Frame::Event { .. }
        | Frame::OutpostEnded { .. } => {}
    }
}

/// Why one reading of an expected sequence, each optional utterance said
/// a given number of times, does not match the speech.
#[derive(Clone, Debug)]
enum RuledOut {
    /// Its utterance at this index differs from the one said there.
    Differs(usize),
    /// Its utterance at `at` ended otherwise than expected, or, `None`,
    /// had not ended by the deadline.
    Ending {
        at: usize,
        ending: Option<UtteranceEnding>,
    },
    /// Its utterance at this index was not queued by the deadline.
    Missing(usize),
}

/// The expected sequence as `declared`, and the actual one, `{:?}`
/// escaped, with the index of the first utterance that differs between
/// `resolved`, the expected sequence as matched so far, each optional
/// utterance as many times as it was said, and `actual`, and, when both
/// have one there, the first character that differs in it.
fn describe_mismatch(resolved: &[Expected], actual: &[Utterance], declared: &[Expected]) -> String {
    let declared_texts: Vec<String> = declared
        .iter()
        .map(|item| match item.said {
            Said::Once => format!("{:?}", item.text),
            Said::UpTo(1) => format!("{:?} (optional)", item.text),
            Said::UpTo(times) => format!("{:?} (optional, up to {times} times)", item.text),
        })
        .collect();
    let expected_texts: Vec<&str> = resolved.iter().map(|item| item.text.as_str()).collect();
    let actual_texts: Vec<&str> = actual.iter().map(|item| item.text.as_str()).collect();
    let mut out = String::new();
    let _ = writeln!(out, "speech did not match");
    let _ = writeln!(out, "expected: [{}]", declared_texts.join(", "));
    let _ = writeln!(out, "actual:   {actual_texts:?}");
    let first = expected_texts
        .iter()
        .zip(&actual_texts)
        .position(|(want, got)| want != got);
    match first {
        Some(index) => {
            let want = expected_texts[index];
            let got = actual_texts[index];
            let character = want
                .chars()
                .zip(got.chars())
                .position(|(a, b)| a != b)
                .unwrap_or_else(|| want.chars().count().min(got.chars().count()));
            let _ = write!(
                out,
                "first difference: utterance {index}, character {character}: expected {want:?}, got {got:?}"
            );
        }
        None => {
            let _ = write!(
                out,
                "first difference: utterance {} is missing",
                actual_texts.len()
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use verbatim_model::TraceId;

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

    /// Answers `AwaitIdle` at once, after the frames fed before it,
    /// counting the requests in `sent`.
    struct ScriptedSink {
        frames: mpsc::Sender<Option<Frame>>,
        next_id: u64,
        sent: std::sync::Arc<std::sync::atomic::AtomicU64>,
    }

    impl RequestSink for ScriptedSink {
        fn send(&mut self, _request: Request) -> io::Result<u64> {
            self.next_id += 1;
            self.sent
                .store(self.next_id, std::sync::atomic::Ordering::SeqCst);
            self.frames
                .send(Some(Frame::Reply {
                    to: self.next_id,
                    payload: verbatim_control::protocol::ReplyPayload::Idle,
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
        sent: std::sync::Arc<std::sync::atomic::AtomicU64>,
    }

    impl Script {
        /// How many requests the collector has sent its sink.
        fn requests_sent(&self) -> u64 {
            self.sent.load(std::sync::atomic::Ordering::SeqCst)
        }

        /// Feeds `frames` and waits until the reader thread has passed
        /// every one on, so each is on the timeline and waiting for the
        /// collector.
        fn feed(&mut self, frames: Vec<Frame>) {
            self.fed += frames.len();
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
    const HANG: Duration = Duration::from_secs(60);

    /// A collector on `timeline` with nothing fed yet, which waits up to
    /// `end` for the connection's end, and what feeds it.
    fn scripted(timeline: Timeline, end: Duration) -> (SpeechCollector, Script) {
        let (feed, frames) = mpsc::channel();
        let (idle, handed) = mpsc::channel();
        let sent = std::sync::Arc::default();
        let speech = SpeechCollector::from_source(
            Box::new(Scripted {
                frames,
                handed: 0,
                idle,
            }),
            Box::new(ScriptedSink {
                frames: feed.clone(),
                next_id: 0,
                sent: std::sync::Arc::clone(&sent),
            }),
            timeline,
            end,
        )
        .expect("starts the reader thread");
        let script = Script {
            feed,
            idle: handed,
            fed: 0,
            sent,
        };
        (speech, script)
    }

    fn queued(id: u64, text: &str) -> Frame {
        Frame::Speech {
            utterance: UtteranceId(id),
            trace_id: TraceId::mint(),
            text: text.to_owned(),
            event_observed_at_ms: Some(1_000),
            queued_at_ms: 1_005,
        }
    }

    fn started(id: u64) -> Frame {
        Frame::SpeechStarted {
            utterance: UtteranceId(id),
            at_ms: 1_050,
        }
    }

    fn ended(id: u64, ending: UtteranceEnding) -> Frame {
        Frame::SpeechEnded {
            utterance: UtteranceId(id),
            ending,
        }
    }

    /// A collector whose reader has passed `frames` on, for a test whose
    /// wait is to run out.
    fn waited_out(frames: Vec<Frame>) -> SpeechCollector {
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
        Frame::Speech {
            utterance: UtteranceId(id),
            trace_id: trace,
            text: text.to_owned(),
            event_observed_at_ms: Some(1_000),
            queued_at_ms: 1_005,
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

    /// Each wait for speech that runs out marks its failure waited out, so
    /// the run dumps Verbatim; speech that differs, or an utterance that
    /// ended otherwise than expected, does not.
    #[test]
    fn every_wait_that_runs_out_is_marked_waited_out() {
        type Wait = Box<dyn FnOnce(&mut SpeechCollector)>;
        let waits: Vec<(&str, Vec<Frame>, Wait)> = vec![
            (
                "expect, not queued",
                vec![],
                Box::new(|speech| speech.expect(&["a"])),
            ),
            (
                "expect, not ended",
                vec![queued(1, "a")],
                Box::new(|speech| speech.expect(&["a"])),
            ),
            (
                "expect_started",
                vec![],
                Box::new(|speech| {
                    speech.expect_started("a");
                }),
            ),
            (
                "expect_queued",
                vec![],
                Box::new(|speech| {
                    speech.expect_queued(&["a"]);
                }),
            ),
            (
                "take_until",
                vec![],
                Box::new(|speech| {
                    speech.take_until("a", SHORT);
                }),
            ),
            (
                "take_next",
                vec![],
                Box::new(|speech| {
                    speech.take_next(SHORT);
                }),
            ),
            (
                "await_next_queued",
                vec![],
                Box::new(SpeechCollector::await_next_queued),
            ),
            (
                "a mismatch",
                vec![queued(1, "b")],
                Box::new(|speech| speech.expect(&["a"])),
            ),
            (
                "an ending otherwise than expected",
                vec![queued(1, "a"), ended(1, UtteranceEnding::Cancelled)],
                Box::new(|speech| speech.expect(&["a"])),
            ),
        ];
        let marked: Vec<(&str, bool)> = waits
            .into_iter()
            .map(|(name, frames, wait)| {
                let mut speech = waited_out(frames);
                (name, failure(move || wait(&mut speech)).waited_out)
            })
            .collect();
        assert_eq!(
            marked,
            [
                ("expect, not queued", true),
                ("expect, not ended", true),
                ("expect_started", true),
                ("expect_queued", true),
                ("take_until", true),
                ("take_next", true),
                ("await_next_queued", true),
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
        speech.expect(&["first", ""]);
        speech.expect_nothing_more(None);
    }

    #[test]
    fn waiting_for_the_next_utterance_leaves_it_to_be_matched() {
        let (mut speech, mut script) = scripted(Timeline::new(), HANG);
        script.feed(vec![queued(1, "first")]);
        speech.await_next_queued();
        script.feed(vec![ended(1, UtteranceEnding::Completed)]);
        speech.expect(&["first"]);
        speech.expect_nothing_more(None);
    }

    #[test]
    fn an_utterance_in_between_fails_naming_where() {
        let mut speech = collector(vec![
            queued(1, "first"),
            queued(2, "stray"),
            queued(3, "second"),
        ]);
        let message = fails(move || speech.expect(&["first", "second"]));
        assert!(
            message.contains("first difference: utterance 1, character 1"),
            "{message}"
        );
    }

    #[test]
    fn a_text_that_only_contains_the_expected_text_fails() {
        let mut speech = collector(vec![queued(1, "Rate slider 119")]);
        let message = fails(move || speech.expect(&["Rate slider 19"]));
        assert!(message.contains("character 13"), "{message}");
    }

    #[test]
    fn every_utterance_must_end_as_expected_not_only_the_last() {
        let mut speech = collector(vec![
            queued(1, "first"),
            queued(2, "second"),
            ended(1, UtteranceEnding::Cancelled),
            ended(2, UtteranceEnding::Completed),
        ]);
        fails(move || speech.expect(&["first", "second"]));

        let mut speech = collector(vec![
            queued(1, "first"),
            queued(2, "second"),
            ended(1, UtteranceEnding::Cancelled),
            ended(2, UtteranceEnding::Completed),
        ]);
        speech.expect_sequence(&[cut_off("first"), heard("second")]);
    }

    #[test]
    fn an_optional_utterance_not_said_passes_and_is_reported_absent() {
        let mut speech = collector(vec![
            queued(1, "list"),
            ended(1, UtteranceEnding::Completed),
        ]);
        speech.expect_sequence(&[optional("Working on it..."), heard("list")]);
        speech.expect_nothing_more(None);
        let outcomes: Vec<String> = speech
            .optional_outcomes()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(outcomes, ["\"Working on it...\": absent"]);
    }

    #[test]
    fn an_optional_utterance_heard_in_full_passes_and_is_reported_in_full() {
        let mut speech = collector(vec![
            queued(1, "Working on it..."),
            ended(1, UtteranceEnding::Completed),
            queued(2, "list"),
            ended(2, UtteranceEnding::Completed),
        ]);
        speech.expect_sequence(&[optional("Working on it..."), heard("list")]);
        speech.expect_nothing_more(None);
        assert_eq!(
            speech.optional_outcomes()[0].to_string(),
            "\"Working on it...\": in full"
        );
    }

    #[test]
    fn an_optional_repeat_cut_off_by_the_utterance_it_repeats_passes_and_is_reported_cut_off() {
        let mut speech = collector(vec![
            queued(1, "title window"),
            queued(2, "title terminal"),
            queued(3, "title terminal"),
            queued(4, "blank"),
            ended(1, UtteranceEnding::Completed),
            ended(2, UtteranceEnding::Cancelled),
            ended(3, UtteranceEnding::Completed),
            ended(4, UtteranceEnding::Completed),
        ]);
        speech.expect_sequence(&[
            heard("title window"),
            optional("title terminal"),
            heard("title terminal"),
            heard("blank"),
        ]);
        speech.expect_nothing_more(None);
        assert_eq!(
            speech.optional_outcomes()[0].to_string(),
            "\"title terminal\": cut off"
        );
    }

    /// A step whose speech may begin with a second suggestions-closed
    /// sound, which may arrive before its keys are sent.
    fn tab_after_escape() -> [Expected; 2] {
        [
            optional("sound: suggestions-closed"),
            heard("account button"),
        ]
    }

    #[test]
    fn a_leading_optional_utterance_arrived_before_the_keys_is_matched_by_the_step() {
        let (mut speech, mut script) = scripted(Timeline::new(), HANG);
        script.feed(vec![
            queued(1, "sound: suggestions-closed"),
            ended(1, UtteranceEnding::Completed),
        ]);
        speech.require_asserted_before("before the keys [\"tab\"]", &tab_after_escape());
        script.feed(vec![
            queued(2, "account button"),
            ended(2, UtteranceEnding::Completed),
        ]);
        speech.expect_sequence(&tab_after_escape());
        speech.expect_nothing_more(None);
        assert_eq!(
            speech.optional_outcomes()[0].to_string(),
            "\"sound: suggestions-closed\": in full"
        );
    }

    #[test]
    fn other_speech_arrived_before_the_keys_fails_the_check_despite_a_leading_optional() {
        let mut speech = collector(vec![
            queued(1, "sound: suggestions-closed"),
            queued(2, "Search box"),
        ]);
        let message = fails(move || {
            speech.require_asserted_before("before the keys [\"tab\"]", &tab_after_escape());
        });
        assert_eq!(
            message,
            "harness error: utterances no assertion matched were waiting before the keys [\"tab\"]: [\"sound: suggestions-closed\", \"Search box\"]"
        );
    }

    #[test]
    fn a_leading_optional_utterance_arrived_after_the_keys_is_matched_in_sequence() {
        let (mut speech, mut script) = scripted(Timeline::new(), HANG);
        speech.require_asserted_before("before the keys [\"tab\"]", &tab_after_escape());
        script.feed(vec![
            queued(1, "sound: suggestions-closed"),
            queued(2, "account button"),
            ended(1, UtteranceEnding::Completed),
            ended(2, UtteranceEnding::Completed),
        ]);
        speech.expect_sequence(&tab_after_escape());
        speech.expect_nothing_more(None);
        assert_eq!(
            speech.optional_outcomes()[0].to_string(),
            "\"sound: suggestions-closed\": in full"
        );
    }

    #[test]
    fn a_leading_optional_utterance_never_said_passes_the_check_and_the_step() {
        let (mut speech, mut script) = scripted(Timeline::new(), HANG);
        speech.require_asserted_before("before the keys [\"tab\"]", &tab_after_escape());
        script.feed(vec![
            queued(1, "account button"),
            ended(1, UtteranceEnding::Completed),
        ]);
        speech.expect_sequence(&tab_after_escape());
        speech.expect_nothing_more(None);
        assert_eq!(
            speech.optional_outcomes()[0].to_string(),
            "\"sound: suggestions-closed\": absent"
        );
    }

    #[test]
    fn more_repeats_than_an_optional_utterance_declares_fail() {
        let mut speech = collector(vec![
            queued(1, "title window"),
            queued(2, "title terminal"),
            queued(3, "title terminal"),
            queued(4, "title terminal"),
            queued(5, "blank"),
        ]);
        let message = fails(move || {
            speech.expect_sequence(&[
                heard("title window"),
                optional("title terminal"),
                heard("title terminal"),
                heard("blank"),
            ]);
        });
        assert!(
            message.contains("first difference: utterance 3, character 0"),
            "{message}"
        );
    }

    #[test]
    fn two_repeats_of_an_optional_utterance_declared_twice_pass_and_are_reported() {
        let mut speech = collector(vec![
            queued(1, "title window"),
            queued(2, "title terminal"),
            queued(3, "title terminal"),
            queued(4, "title terminal"),
            queued(5, "blank"),
            ended(1, UtteranceEnding::Completed),
            ended(2, UtteranceEnding::Cancelled),
            ended(3, UtteranceEnding::Cancelled),
            ended(4, UtteranceEnding::Completed),
            ended(5, UtteranceEnding::Completed),
        ]);
        speech.expect_sequence(&[
            heard("title window"),
            optional_up_to("title terminal", 2),
            heard("title terminal"),
            heard("blank"),
        ]);
        speech.expect_nothing_more(None);
        assert_eq!(
            speech.optional_outcomes()[0].to_string(),
            "\"title terminal\": 2 times: cut off, cut off"
        );
    }

    #[test]
    fn an_optional_utterance_followed_only_by_its_own_text_is_a_harness_error() {
        let mut speech = collector(Vec::new());
        let payload = catch_unwind(AssertUnwindSafe(move || {
            speech.expect_sequence(&[optional("title terminal"), heard("title terminal")]);
        }))
        .expect_err("the assertion fails");
        assert_eq!(
            payload.downcast_ref::<String>().map(String::as_str),
            Some(
                "harness error: the optional utterance \"title terminal\" is not followed by an utterance of other text that is always said"
            )
        );
    }

    #[test]
    fn an_absent_optional_repeat_leaves_its_one_required_copy_to_be_heard_in_full() {
        let mut speech = collector(vec![
            queued(1, "title window"),
            queued(2, "title terminal"),
            queued(3, "blank"),
            ended(1, UtteranceEnding::Completed),
            ended(2, UtteranceEnding::Cancelled),
            ended(3, UtteranceEnding::Completed),
        ]);
        let message = fails(move || {
            speech.expect_sequence(&[
                heard("title window"),
                optional("title terminal"),
                heard("title terminal"),
                heard("blank"),
            ]);
        });
        assert_eq!(
            message,
            "the utterance \"title terminal\" was expected to end Completed, but ended Cancelled"
        );
    }

    /// A Windows Terminal window's launch: its terminal repeated, and the
    /// repeat's line, are optional before the terminal heard in full.
    fn launch() -> [Expected; 5] {
        [
            heard("title window"),
            optional_up_to("title terminal", 1),
            optional("blank"),
            heard("title terminal"),
            heard("blank"),
        ]
    }

    /// The outcomes of the launch's two optional utterances.
    fn launch_outcomes(speech: &SpeechCollector) -> Vec<String> {
        speech
            .optional_outcomes()
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    #[test]
    fn a_launch_said_once_leaves_both_optional_utterances_absent() {
        let mut speech = collector(vec![
            queued(1, "title window"),
            queued(2, "title terminal"),
            queued(3, "blank"),
            ended(1, UtteranceEnding::Completed),
            ended(2, UtteranceEnding::Completed),
            ended(3, UtteranceEnding::Completed),
        ]);
        speech.expect_sequence(&launch());
        speech.expect_nothing_more(None);
        assert_eq!(
            launch_outcomes(&speech),
            ["\"title terminal\": absent", "\"blank\": absent"]
        );
    }

    #[test]
    fn a_launch_repeat_without_its_line_is_matched_as_the_optional_terminal() {
        let mut speech = collector(vec![
            queued(1, "title window"),
            queued(2, "title terminal"),
            queued(3, "title terminal"),
            queued(4, "blank"),
            ended(1, UtteranceEnding::Completed),
            ended(2, UtteranceEnding::Cancelled),
            ended(3, UtteranceEnding::Completed),
            ended(4, UtteranceEnding::Completed),
        ]);
        speech.expect_sequence(&launch());
        speech.expect_nothing_more(None);
        assert_eq!(
            launch_outcomes(&speech),
            ["\"title terminal\": cut off", "\"blank\": absent"]
        );
    }

    #[test]
    fn a_launch_repeat_with_its_line_cut_off_waits_for_the_terminal_heard_in_full() {
        let mut speech = collector(vec![
            queued(1, "title window"),
            queued(2, "title terminal"),
            queued(3, "blank"),
            ended(1, UtteranceEnding::Completed),
            ended(2, UtteranceEnding::Completed),
            queued(4, "title terminal"),
            ended(3, UtteranceEnding::Cancelled),
            queued(5, "blank"),
            ended(4, UtteranceEnding::Completed),
            ended(5, UtteranceEnding::Completed),
        ]);
        speech.expect_sequence(&launch());
        speech.expect_nothing_more(None);
        assert_eq!(
            launch_outcomes(&speech),
            ["\"title terminal\": in full", "\"blank\": cut off"]
        );
    }

    #[test]
    fn a_launch_line_with_no_repeat_before_it_is_refused() {
        let mut speech = collector(vec![
            queued(1, "title window"),
            queued(2, "blank"),
            queued(3, "title terminal"),
            queued(4, "blank"),
            ended(1, UtteranceEnding::Completed),
            ended(2, UtteranceEnding::Cancelled),
            ended(3, UtteranceEnding::Completed),
            ended(4, UtteranceEnding::Completed),
        ]);
        speech.expect_sequence(&launch());
        speech.expect_nothing_more(None);
        let payload = catch_unwind(AssertUnwindSafe(|| {
            crate::scenarios::terminal::require_launch_blank_after_repeat(
                speech.optional_outcomes(),
                "title terminal",
            );
        }))
        .expect_err("the launch is refused");
        assert_eq!(
            payload.downcast_ref::<String>().map(String::as_str),
            Some(
                "\"blank\" was said before the terminal heard in full with no repeat of \"title terminal\" before it"
            )
        );
    }

    #[test]
    fn other_text_in_an_optional_utterance_s_place_fails() {
        let mut speech = collector(vec![
            queued(1, "Working on it"),
            queued(2, "list"),
            ended(1, UtteranceEnding::Completed),
            ended(2, UtteranceEnding::Completed),
        ]);
        let message =
            fails(move || speech.expect_sequence(&[optional("Working on it..."), heard("list")]));
        assert!(
            message.contains("first difference: utterance 0, character 0"),
            "{message}"
        );
    }

    #[test]
    fn an_utterance_interrupted_once_it_has_started_is_asserted_in_two_steps() {
        let mut speech = collector(vec![
            queued(1, "long line"),
            started(1),
            ended(1, UtteranceEnding::Cancelled),
        ]);
        let playing = speech.expect_started("long line");
        speech.expect_ended(&playing, Ending::Cancelled);
        speech.expect_nothing_more(None);
    }

    #[test]
    fn anything_said_after_the_last_assertion_fails_the_scenario() {
        let mut speech = collector(vec![
            queued(1, "expected"),
            ended(1, UtteranceEnding::Completed),
            queued(2, "extra"),
            ended(2, UtteranceEnding::Completed),
        ]);
        speech.expect(&["expected"]);
        let message = fails(move || speech.expect_nothing_more(Some(7)));
        assert!(message.contains("\"extra\""), "{message}");
    }

    #[test]
    fn collect_only_collects_unasserted_speech_for_the_measure_set_instead_of_failing() {
        let mut speech = collector(vec![queued(1, "first"), queued(2, "second")]);
        speech.collect_only();
        speech.require_all_asserted("before keys tab");
        let taken: Vec<String> = speech
            .take_all_queued(Some(3))
            .into_iter()
            .map(|heard| heard.text)
            .collect();
        assert_eq!(taken, vec!["first", "second"]);
        speech.expect_nothing_more(Some(3));
    }

    #[test]
    fn an_input_injected_past_unmatched_speech_is_a_harness_error() {
        let mut speech = collector(vec![queued(1, "unread")]);
        let message = fails(move || speech.require_all_asserted("before keys tab"));
        assert!(message.contains("harness error"), "{message}");
    }

    #[test]
    fn an_utterance_heard_in_full_before_the_step_meant_to_cut_it_off_is_a_harness_error() {
        let mut speech = collector(vec![
            queued(1, "long line"),
            started(1),
            ended(1, UtteranceEnding::Cancelled),
        ]);
        let playing = speech.expect_started("long line");
        speech.require_not_completed(&playing, "when the window was in front");
        speech.expect_ended(&playing, Ending::Cancelled);

        let mut speech = collector(vec![
            queued(1, "long line"),
            started(1),
            ended(1, UtteranceEnding::Completed),
        ]);
        let playing = speech.expect_started("long line");
        let message = fails(move || {
            speech.require_not_completed(&playing, "when the window was in front");
        });
        assert!(
            message.starts_with(
                "harness error: \"long line\" had been heard in full when the window was in front"
            ),
            "{message}"
        );
    }

    #[test]
    fn a_pause_and_a_resume_are_asserted_in_order_apart_from_speech() {
        let paused = |paused| Frame::SpeechPaused { paused, at_ms: 0 };
        let mut speech = collector(vec![
            queued(1, "held"),
            paused(true),
            paused(false),
            ended(1, UtteranceEnding::Completed),
        ]);
        speech.expect_paused();
        speech.expect_resumed();
        speech.expect(&["held"]);
        speech.require_all_asserted("after the resume");
        let mut speech = collector(vec![paused(false)]);
        let message = fails(move || speech.expect_paused());
        assert!(message.contains("expected to be paused"), "{message}");
    }

    #[test]
    fn a_pause_no_step_asserted_is_left_behind_at_the_next_input() {
        let mut speech = waited_out(vec![Frame::SpeechPaused {
            paused: true,
            at_ms: 0,
        }]);
        speech.require_all_asserted("before keys tab");
        let message = fails(move || speech.expect_paused());
        assert!(message.contains("was not paused"), "{message}");
    }

    #[test]
    fn a_sound_played_at_once_is_an_utterance_of_its_own() {
        let mut speech = collector(vec![Frame::Sound {
            indication: "exit".to_owned(),
            at_ms: 0,
        }]);
        speech.expect(&["sound: exit"]);
    }

    #[test]
    fn the_not_responding_sound_is_noted_once_read() {
        let mut speech = collector(vec![
            Frame::Sound {
                indication: "exit".to_owned(),
                at_ms: 0,
            },
            Frame::Sound {
                indication: "app-not-responding".to_owned(),
                at_ms: 1,
            },
        ]);
        assert!(!speech.not_responding_heard());
        speech.expect(&["sound: exit"]);
        assert!(!speech.not_responding_heard());
        speech.expect(&["sound: app-not-responding"]);
        assert!(speech.not_responding_heard());
    }

    #[test]
    fn latency_rows_measure_from_the_event() {
        let mut speech = collector(vec![
            queued(1, "first"),
            started(1),
            ended(1, UtteranceEnding::Completed),
        ]);
        speech.expect(&["first"]);
        assert_eq!(
            speech.latency_rows(),
            vec![LatencyRow {
                step: None,
                text: "first".to_owned(),
                event_to_queue_ms: 5,
                event_to_audio_ms: Some(50),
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
                event_to_queue_ms: 5,
                event_to_audio_ms: Some(50),
            }]
        );
    }

    /// Once the connection's end has been taken, the reader's channel
    /// closing after it is not a failure: a check that every utterance was
    /// asserted, as a replaced Verbatim's exit makes, passes.
    #[test]
    fn the_readers_end_after_the_connections_end_is_not_a_failure() {
        let (mut speech, mut script) = scripted(Timeline::new(), HANG);
        script.feed(vec![
            queued(1, "last"),
            ended(1, UtteranceEnding::Completed),
        ]);
        speech.expect(&["last"]);
        script.feed.send(None).expect("the reader is running");
        assert_eq!(speech.take_until_the_end(), Ok(()));
        speech
            .reader
            .take()
            .expect("the reader is running")
            .join()
            .expect("the reader ends cleanly");
        speech.require_all_asserted("after the connection ended");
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
        let stray = TraceId::mint();
        let (mut speech, mut script) = scripted(timeline.clone(), HANG);
        script.feed(vec![
            queued(1, "first"),
            ended(1, UtteranceEnding::Completed),
        ]);
        speech.expect(&["first"]);
        timeline.push_keys(&["downarrow"]);
        script.feed(vec![traced(2, "stray", stray)]);
        let failed = failure(move || speech.expect(&["second"]));
        assert_eq!(failed.point.trace, Some(stray));

        let lines = [format!(
            "stderr.log: 2026-10-09T10:00:00.300000Z  INFO verbatim: gesture trace_id={stray}"
        )];
        assert_eq!(
            without_times(&failed.point.report(&failed.message, &timeline, Ok(&lines))),
            format!(
                "speech did not match\n\
                 expected: [\"second\"]\n\
                 actual:   [\"stray\"]\n\
                 first difference: utterance 0, character 1: expected \"second\", got \"stray\"\n\
                 \n\
                 the failing step's trace, {stray}; the lines carrying it in Verbatim's log and the outposts' logs, and the inputs in Core's flight recorder carrying it or received from 3 seconds before the failing step began to the failure, replayed, in time order:\n\
                 stderr.log: 2026-10-09T10:00:00.300000Z  INFO verbatim: gesture trace_id={stray}\n\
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
        let heard_first = TraceId::mint();
        let (mut speech, mut script) = scripted(timeline.clone(), SHORT);
        timeline.push_keys(&["downarrow"]);
        script.feed(vec![
            traced(1, "first", heard_first),
            ended(1, UtteranceEnding::Completed),
        ]);
        let failed = failure(move || speech.expect(&["first", "second"]));
        assert_eq!(failed.point.trace, Some(heard_first));
        assert_eq!(
            trace_lines_in(&failed.point.report(&failed.message, &timeline, Ok(&[]))),
            [format!(
                "the failing step's trace, {heard_first}; no log line carries it, and no input in Core's flight recorder carries it or was received from 3 seconds before the failing step began to the failure"
            )]
        );

        let timeline = Timeline::new();
        let (mut speech, mut script) = scripted(timeline.clone(), SHORT);
        script.feed(vec![
            queued(1, "before"),
            ended(1, UtteranceEnding::Completed),
        ]);
        speech.expect(&["before"]);
        timeline.push_keys(&["downarrow"]);
        let failed = failure(move || speech.expect(&["after"]));
        assert_eq!(failed.point.trace, None);
        assert_eq!(
            trace_lines_in(&failed.point.report(&failed.message, &timeline, Ok(&[]))),
            [
                "the failing step's trace: none, since the step heard nothing that carries a trace ID; no input in Core's flight recorder was received from 3 seconds before the failing step began to the failure"
            ]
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

    #[test]
    fn compare_mode_records_each_step_s_expectations_beside_what_was_said() {
        use crate::compare::Verdict;
        use crate::timeline::Said;

        let timeline = Timeline::new();
        let (mut speech, mut script) = scripted(timeline.clone(), HANG);
        speech.compare_mode();
        // Before any input: the desktop, not compared.
        script.feed(vec![
            queued(1, "Desktop list"),
            ended(1, UtteranceEnding::Completed),
        ]);
        speech.expect(&["Desktop list"]);
        speech.require_all_asserted("before the keys");
        // A step declared different, whose assertion on a pause returns at
        // once.
        timeline.push_keys(&["numpad2"]);
        timeline.push_deviation("docs/parity/review.md", "Review cursor columns");
        script.feed(vec![queued(2, "A"), ended(2, UtteranceEnding::Completed)]);
        speech.expect(&["3"]);
        speech.expect_paused();
        speech.require_all_asserted("before the gesture");
        // A gesture with the Verbatim modifier, pressed for NVDA and
        // compared, then the end, where NVDA said nothing.
        timeline.push_gesture("kb:verbatim+v");
        speech.expect(&["Verbatim", "Context menu"]);
        speech.expect_nothing_more(None);
        let steps = speech.take_steps();

        let verdicts: Vec<(&str, Verdict)> = steps
            .iter()
            .map(|step| (step.input.as_str(), step.verdict()))
            .collect();
        assert_eq!(
            verdicts,
            [
                ("start", Verdict::NotCompared),
                (
                    "keys [numpad2]",
                    Verdict::Declared("Review cursor columns".to_owned())
                ),
                ("gesture kb:verbatim+v", Verdict::Differs),
            ]
        );
        assert_eq!(steps[1].expected, ["3"]);
        assert_eq!(steps[1].heard, [Said::Speech("A".to_owned())]);
        assert_eq!(steps[2].expected, ["Verbatim", "Context menu"]);
        assert_eq!(steps[2].heard, []);
    }

    #[test]
    fn a_double_press_in_compare_mode_is_one_unit_its_first_press_not_waited_for() {
        use crate::compare::{QuietPeriod, ReportHeader, Verdict, render_report};

        let timeline = Timeline::new();
        let (mut speech, mut script) = scripted(timeline.clone(), HANG);
        speech.compare_mode();
        // The first press's speech is asserted to start, for the second
        // press to cut off: neither it nor the check before the second
        // press waits for NVDA to be quiet, since NVDA counts the second
        // press as a repeat only within its multi-press timeout. The
        // assertion waits only for NVDA's first speech of the step, here
        // already queued.
        timeline.push_keys(&["insert+f10"]);
        script.feed(vec![queued(1, "Name selected")]);
        let selected = speech.expect_started("Name selected");
        speech.require_all_asserted("before the second press");
        assert_eq!(script.requests_sent(), 0, "nothing waited for NVDA");
        timeline.push_keys(&["insert+f10"]);
        script.feed(vec![queued(2, "Copied to clipboard: Name")]);
        speech.expect_ended(&selected, Ending::Cancelled);
        speech.expect(&["Copied to clipboard: Name"]);
        assert_eq!(script.requests_sent(), 1, "the second press's speech waits");
        speech.expect_nothing_more(None);
        let steps = speech.take_steps();

        assert_eq!(steps.len(), 1, "{steps:?}");
        assert_eq!(steps[0].input, "keys [insert+f10]; keys [insert+f10]");
        assert_eq!(steps[0].verdict(), Verdict::Same);
        let header = ReportHeader {
            scenario: "text_box_review_cursor".to_owned(),
            date: "2026-10-15".to_owned(),
            nvda_version: "alpha-58022,732d1ce2".to_owned(),
            pin: "732d1ce2f".to_owned(),
            pin_matches: Some(true),
            quiet: QuietPeriod::from_asked(Duration::from_secs(1)),
        };
        assert_eq!(
            render_report(&header, &steps),
            "Comparing text_box_review_cursor with NVDA\n\
             Date: 2026-10-15\n\
             NVDA: alpha-58022,732d1ce2\n\
             Submodule pin: 732d1ce2f\n\
             The pin is the installed build.\n\
             Quiet period: 1000 ms\n\
             \n\
             Step 1: keys [insert+f10]; keys [insert+f10]\n\
             Verbatim:\n\
             \x20 Name selected\n\
             \x20 Copied to clipboard: Name\n\
             NVDA:\n\
             \x20 Name selected\n\
             \x20 Copied to clipboard: Name\n\
             Note: the next input or action follows at once and cuts this speech off, so the two are compared as one\n\
             Verdict: same\n\
             \n\
             Summary of 1 steps:\n\
             \x20 same: 1\n\
             \x20 differs: 0\n\
             \x20 declared deviation: 0\n\
             \x20 declared, but NVDA agrees: 0\n\
             \x20 not compared: 0\n"
        );
    }

    #[test]
    fn speech_to_interrupt_in_compare_mode_waits_for_nvda_s_first_speech_or_notes_none() {
        let timeline = Timeline::new();
        let (mut speech, mut script) = scripted(timeline.clone(), SHORT);
        speech.compare_mode();
        timeline.push_keys(&["insert+f10"]);
        // Nothing queued: the assertion gives up after the step timeout,
        // with a note, and asks NVDA nothing.
        let _ = speech.expect_started("Name selected");
        assert_eq!(script.requests_sent(), 0);
        speech.require_all_asserted("before the second press");
        timeline.push_keys(&["insert+f10"]);
        script.feed(vec![queued(1, "Copied to clipboard: Name")]);
        speech.expect(&["Copied to clipboard: Name"]);
        let steps = speech.take_steps();
        assert_eq!(steps.len(), 1, "{steps:?}");
        assert_eq!(
            steps[0].notes,
            [
                "NVDA queued no speech within 50ms for the next input to interrupt",
                "the next input or action follows at once and cuts this speech off, so the two are compared as one",
            ]
        );
    }

    #[test]
    fn an_action_in_compare_mode_starts_a_step_and_the_check_before_it_waits() {
        let timeline = Timeline::new();
        let (mut speech, mut script) = scripted(timeline.clone(), HANG);
        speech.compare_mode();
        speech.expect(&[]);
        assert_eq!(script.requests_sent(), 1);
        speech.require_all_asserted("before the action");
        assert_eq!(script.requests_sent(), 1, "NVDA was already quiet");
        timeline.push_action("bring a window forward", "titled \"second\"");
        script.feed(vec![queued(1, "second window")]);
        speech.require_all_asserted("before the keys");
        assert_eq!(
            script.requests_sent(),
            2,
            "the action came since, so the check waits"
        );
        let steps = speech.take_steps();
        assert_eq!(steps.len(), 1, "{steps:?}");
        assert_eq!(steps[0].input, "bring a window forward");
        assert_eq!(steps[0].details, ["titled \"second\""]);
        assert_eq!(
            steps[0].heard,
            [crate::timeline::Said::Speech("second window".to_owned())]
        );
    }

    #[test]
    fn a_compare_mode_expectation_waits_for_nvda_and_the_input_after_it_does_not_wait_again() {
        let timeline = Timeline::new();
        let (mut speech, mut script) = scripted(timeline.clone(), HANG);
        speech.compare_mode();
        script.feed(vec![
            queued(1, "Desktop list"),
            ended(1, UtteranceEnding::Completed),
        ]);
        speech.expect(&["Desktop list"]);
        assert_eq!(script.requests_sent(), 1, "the expectation waits for NVDA");
        speech.require_all_asserted("before the keys");
        assert_eq!(script.requests_sent(), 1, "NVDA was already quiet");
        timeline.push_keys(&["tab"]);
        speech.require_all_asserted("before the keys");
        assert_eq!(script.requests_sent(), 2, "the keys came since");
    }

    #[test]
    fn compare_mode_refuses_what_needs_verbatim_s_own_speech() {
        let (mut speech, _script) = scripted(Timeline::new(), HANG);
        speech.compare_mode();
        let message = fails(move || {
            speech.take_until("flood line 100", SHORT);
        });
        assert_eq!(
            message,
            "harness error: SpeechCollector::take_until needs Verbatim's speech and has no NVDA equivalent, so this scenario cannot be compared"
        );
    }
}
