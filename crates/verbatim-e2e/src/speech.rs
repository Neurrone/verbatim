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

mod comparing;
mod expected;
mod failure;
mod moments;
mod sequence;
mod taking;

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::io;
use std::sync::mpsc::{self, RecvTimeoutError, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use verbatim_control::client::{self as control, Client as ControlClient, ok_or_error};
use verbatim_control::protocol::{Frame, ReplyPayload, Request};
use verbatim_model::{TraceId, UtteranceEnding, UtteranceId};
use verbatim_protocol::peer::{Backwards, Time};

use crate::compare::CompareStep;
use crate::timeline::Timeline;
pub use expected::{
    Ending, Expected, OptionalOutcome, Said, cut_off, heard, optional, optional_up_to,
};
pub use failure::{FailurePoint, SpeechFailure};

/// How long a run waits for each expected utterance to be queued, then for
/// each to end, and for Verbatim to become idle: a bound on a hang, not a
/// latency expectation. A step that passes waits only for its evidence; the
/// bound covers the worst step a slow application can make. Each of the
/// rewrite's jobs runs its asks as one chain under one handling deadline
/// from its start
/// (`docs/design/live-focus.md`, section 13.8): an MSAA step's worst is the
/// job running when its event arrives, the drain's chain and the drawn
/// focus's own, three chains; a UI Automation focus's, the listener's
/// checks under one transaction timeout, the job running and its own job.
pub const REWRITE_BOUND: Duration = Duration::from_secs(40);

/// How long a comparison waits for each of NVDA's utterances: a bound on a
/// hang in NVDA, whose steps Verbatim's deadlines do not bound.
pub const NVDA_BOUND: Duration = Duration::from_secs(75);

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
        > verbatim_model::READER_CALL_LIMIT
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
    /// When its [`Frame::Speech`] arrived, on the harness's clock; the
    /// other times are on the run's.
    arrived: Instant,
    event_observed_at: Option<Time>,
    queued_at: Time,
    audio_started_at: Option<Time>,
}

/// How long after an utterance's event something came, in whole
/// milliseconds, or the two stamps when they are out of order.
pub type AfterEvent = Result<u64, Backwards>;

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
    /// From the event to the utterance being queued.
    pub event_to_queue_ms: AfterEvent,
    /// From the event to its audio starting; `None` when it never played.
    pub event_to_audio_ms: Option<AfterEvent>,
}

/// A frame, and when the reader thread read it, on the harness's clock.
struct Arrived {
    frame: Frame,
    at: Instant,
}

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
    frames: mpsc::Receiver<io::Result<Arrived>>,
    /// The reader thread, joined when the collector is dropped, once the
    /// connection is shut down.
    reader: Option<JoinHandle<()>>,
    /// The scenario's shared action-and-speech log (see [`crate::timeline`]).
    timeline: Timeline,
    /// How long an assertion or the idle wait waits outside unit tests:
    /// [`REWRITE_BOUND`] against Verbatim, [`NVDA_BOUND`] in compare mode.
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
        let mut collector = Self::from_source(source, sink, timeline, NVDA_BOUND)?;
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
    fn absorb(&mut self, arrived: Arrived) -> Absorbed {
        match arrived.frame {
            Frame::Speech {
                utterance,
                trace_id,
                text,
                event_observed_at,
                queued_at,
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
                        arrived: arrived.at,
                        event_observed_at,
                        queued_at,
                        audio_started_at: None,
                    },
                );
                self.order.push(utterance);
                Absorbed::Utterance(Utterance { utterance, text })
            }
            Frame::SpeechStarted { utterance, at } => {
                self.started.insert(utterance);
                if let Some(timing) = self.timings.get_mut(&utterance) {
                    timing.audio_started_at = Some(at);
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
    fn take(&mut self, received: io::Result<Arrived>) -> io::Result<Absorbed> {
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
                let observed = timing.event_observed_at?;
                Some(LatencyRow {
                    step: happened(timing.arrived, observed, timing.queued_at)
                        .and_then(|at| self.timeline.step_at(at)),
                    text: timing.text.clone(),
                    event_to_queue_ms: millis_between(observed, timing.queued_at),
                    event_to_audio_ms: timing
                        .audio_started_at
                        .map(|audio| millis_between(observed, audio)),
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
            verbatim_log::debug!(verbatim_log::Category::Control, %error, "the speech connection was already closed");
        }
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

/// The whole milliseconds from the event `observed` to `later`.
fn millis_between(observed: Time, later: Time) -> AfterEvent {
    later.since(observed).map(|us| us / 1_000)
}

/// When the event `observed` happened on the harness's clock, its utterance
/// `queued` and the frame saying so `arrived`: as long before the arrival as
/// it was before the queueing. The run's clock and the harness's are never
/// compared, only a length of time on one taken from a moment on the other,
/// so it is late by the frame's time on the wire. `None` for a moment before
/// any this clock has, which is before every step.
fn happened(arrived: Instant, observed: Time, queued: Time) -> Option<Instant> {
    match queued.since(observed) {
        Ok(us) => arrived.checked_sub(Duration::from_micros(us)),
        Err(stamps) => arrived.checked_add(Duration::from_micros(micros_backwards(stamps))),
    }
}

/// How far out of order two stamps are, in microseconds.
pub(crate) const fn micros_backwards(stamps: Backwards) -> u64 {
    stamps.earlier.0 - stamps.later.0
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
    passed: &mpsc::Sender<io::Result<Arrived>>,
) {
    let mut texts: HashMap<UtteranceId, String> = HashMap::new();
    loop {
        match source.next_frame() {
            Ok(frame) => {
                let at = Instant::now();
                record(timeline, &mut texts, &frame);
                if passed.send(Ok(Arrived { frame, at })).is_err() {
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
            ..
        } => {
            timeline.push_utterance(text, Some(*trace_id));
            texts.insert(*utterance, text.clone());
        }
        Frame::SpeechStarted { utterance, .. } => {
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

#[cfg(test)]
mod tests;
