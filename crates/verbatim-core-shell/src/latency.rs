//! The latency ledger (`docs/design/logging-latency.md`, section 4.4): the
//! one record of each utterance Core says, from its `Say` until its line is
//! written or it ends.
//!
//! Core's shell hands it each utterance's path as it applies the `Say`,
//! before it hands speech the utterance, so the record is there before any
//! of speech's callbacks; those come on speech's threads, each a short
//! lock. One line per trace, for its first utterance, once its stages are known: when the device's clock
//! passes its first frame, or, with no clock, when the device takes it, or
//! when the utterance ends first. An utterance that ends before its first
//! frame writes none. A record leaves at its line or its end; past
//! [`CAPACITY`] live records, the oldest leaves unwritten.

use std::collections::VecDeque;
use std::fmt::{self, Write as _};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use verbatim_core_rewrite::Path;
use verbatim_input_windows::{LastKey, SeenKey};
use verbatim_live::core_shell::door::run::Unplaced;
use verbatim_log::{self as log, Category, SpanKind};
use verbatim_model::{TraceId, UtteranceId};
use verbatim_protocol::cause::{Began, Check};
use verbatim_protocol::peer::{Backwards, Time};
use verbatim_speech::SynthTiming;

/// The most live records kept: utterances said and not yet ended.
pub const CAPACITY: usize = 256;

/// The most traces remembered as measured: far more than are still speaking
/// when a later trace speaks.
const MEASURED: usize = 256;

/// One utterance's record: its life is one value, each stage's stamps in
/// the variant reached. It leaves the ledger at its line or its end.
#[derive(Debug)]
enum Record {
    /// Core said it; speech has not queued it.
    Said { path: Path },
    /// Speech queued it.
    Queued { heard: Heard },
    /// Its synthesis began.
    Started { heard: Heard, speech: Synthesis },
    /// The device took its first frame at `played`.
    Playing {
        heard: Heard,
        speech: Option<Synthesis>,
        played: Time,
    },
    /// A later utterance of a measured trace: no line, and the trace's
    /// event time for its frame.
    Unmeasured { observed: Option<u64> },
}

/// What a queued utterance's line needs from before speech: its path, its
/// text, when speech queued it, and the last key then.
#[derive(Debug)]
struct Heard {
    path: Path,
    text: String,
    queued: Time,
    last_key: SeenKey,
}

/// The synthesis stamps of an utterance, from when synthesis began.
#[derive(Debug, Clone, Copy)]
struct Synthesis {
    began: Time,
    audio: Option<Time>,
    timing: Option<SynthTiming>,
    to_mixer: Option<Time>,
}

/// The live records and the traces measured, each oldest first.
#[derive(Debug, Default)]
struct Records {
    live: VecDeque<(UtteranceId, Record)>,
    /// The newest [`MEASURED`] traces that had their first utterance, whose
    /// later ones are not measured. Each reader numbers its own, so no order
    /// of their numbers tells which spoke first.
    measured: VecDeque<TraceId>,
}

/// The ledger: its records and the hook's last key.
///
/// Each callback hands it the time it read once for its event, on the
/// run's clock.
pub struct Ledger {
    records: Mutex<Records>,
    last_key: Arc<LastKey>,
    /// Where each line goes: the log, or a test's list.
    lines: fn(TraceId, &str),
}

impl fmt::Debug for Ledger {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Ledger")
    }
}

/// Writes a latency line to the log.
fn log_line(trace: TraceId, line: &str) {
    log::under(SpanKind::Speech, trace, || log::latency!("{line}"));
}

/// What a callback stamps a record with, and when.
enum Stamp {
    Synthesis(Time),
    Audio(Time),
    Timing(SynthTiming),
    ToMixer(Time),
}

impl Ledger {
    /// A ledger reading `last_key`, the hook's.
    #[must_use]
    pub fn new(last_key: Arc<LastKey>) -> Self {
        Self::with(last_key, log_line)
    }

    fn with(last_key: Arc<LastKey>, lines: fn(TraceId, &str)) -> Self {
        Self {
            records: Mutex::new(Records::default()),
            last_key,
            lines,
        }
    }

    /// The records, locked; one a panicking thread left is still read.
    fn records(&self) -> MutexGuard<'_, Records> {
        self.records.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Core said `utterance` with `path`: its record begins, measured
    /// unless its trace was measured already.
    pub fn said(&self, utterance: UtteranceId, path: Path) {
        let trace = path.cause().trace();
        let mut records = self.records();
        let record = if records.measured.contains(&trace) {
            Record::Unmeasured {
                observed: observed(&path),
            }
        } else {
            records.measured.push_back(trace);
            if records.measured.len() > MEASURED {
                records.measured.pop_front();
            }
            Record::Said { path }
        };
        records.live.push_back((utterance, record));
        if records.live.len() > CAPACITY {
            records.live.pop_front();
        }
    }

    /// Speech queued `utterance`, whose text is `text`, at `queued`, the
    /// time its speech frame gives too: when its trace's event was
    /// observed, in milliseconds, for a key's or a reader's event, as the
    /// frame gives it.
    pub fn queued(&self, utterance: UtteranceId, text: &str, queued: Time) -> Option<u64> {
        let last_key = self.last_key.read();
        let mut records = self.records();
        let Some(record) = find(&mut records.live, utterance) else {
            log::defect!(
                Category::Speech,
                ?utterance,
                "speech queued an utterance of Core's the ledger was not given"
            );
            return None;
        };
        match std::mem::replace(record, Record::Unmeasured { observed: None }) {
            Record::Said { path } => {
                let observed = observed(&path);
                let text = text.to_owned();
                let heard = Heard {
                    path,
                    text,
                    queued,
                    last_key,
                };
                *record = Record::Queued { heard };
                observed
            }
            unmeasured @ Record::Unmeasured { observed } => {
                *record = unmeasured;
                observed
            }
            again @ (Record::Queued { .. } | Record::Started { .. } | Record::Playing { .. }) => {
                *record = again;
                log::defect!(
                    Category::Speech,
                    ?utterance,
                    "speech queued an utterance twice"
                );
                None
            }
        }
    }

    /// Stamps the record of `utterance` as `stamp` says.
    fn stamp(&self, utterance: UtteranceId, stamp: Stamp) {
        let mut records = self.records();
        let Some(record) = find(&mut records.live, utterance) else {
            return;
        };
        match (record, stamp) {
            (record @ Record::Queued { .. }, Stamp::Synthesis(began)) => {
                let Record::Queued { heard } =
                    std::mem::replace(record, Record::Unmeasured { observed: None })
                else {
                    return;
                };
                let speech = Synthesis {
                    began,
                    audio: None,
                    timing: None,
                    to_mixer: None,
                };
                *record = Record::Started { heard, speech };
            }
            (Record::Started { speech, .. }, Stamp::Audio(at)) => {
                speech.audio.get_or_insert(at);
            }
            (Record::Started { speech, .. }, Stamp::Timing(timing)) => {
                speech.timing.get_or_insert(timing);
            }
            (Record::Started { speech, .. }, Stamp::ToMixer(at)) => {
                speech.to_mixer.get_or_insert(at);
            }
            // A stamp its stage has passed, or of an utterance unmeasured.
            (
                Record::Said { .. }
                | Record::Queued { .. }
                | Record::Started { .. }
                | Record::Playing { .. }
                | Record::Unmeasured { .. },
                Stamp::Synthesis(_) | Stamp::Audio(_) | Stamp::Timing(_) | Stamp::ToMixer(_),
            ) => {}
        }
    }

    /// Synthesis of `utterance` began at `at`.
    pub fn synthesis_started(&self, utterance: UtteranceId, at: Time) {
        self.stamp(utterance, Stamp::Synthesis(at));
    }

    /// The synthesizer gave `utterance`'s first audio at `at`.
    pub fn synthesizer_audio(&self, utterance: UtteranceId, at: Time) {
        self.stamp(utterance, Stamp::Audio(at));
    }

    /// The synthesizer's own account of its start.
    pub fn synth_timing(&self, utterance: UtteranceId, timing: SynthTiming) {
        self.stamp(utterance, Stamp::Timing(timing));
    }

    /// `utterance`'s first audio went to the mixer at `at`.
    pub fn audio_to_mixer(&self, utterance: UtteranceId, at: Time) {
        self.stamp(utterance, Stamp::ToMixer(at));
    }

    /// The device took `utterance`'s first frame at `now`; with no clock,
    /// its line is written now.
    pub fn audio_started(&self, utterance: UtteranceId, clocked: bool, now: Time) {
        let mut records = self.records();
        let Some(record) = find(&mut records.live, utterance) else {
            return;
        };
        let (heard, speech) = match std::mem::replace(record, Record::Unmeasured { observed: None })
        {
            Record::Queued { heard } => (heard, None),
            Record::Started { heard, speech } => (heard, Some(speech)),
            other @ (Record::Said { .. } | Record::Playing { .. } | Record::Unmeasured { .. }) => {
                *record = other;
                return;
            }
        };
        *record = Record::Playing {
            heard,
            speech,
            played: now,
        };
        drop(records);
        if !clocked {
            self.write(utterance, None);
        }
    }

    /// The device's clock passed `utterance`'s first frame at `at`, placed
    /// on the run's clock; one that could not be placed leaves it no line,
    /// which is a warning and no defect: the two clocks disagreeing is the
    /// device's doing, and only the measurement is lost.
    pub fn audio_heard(&self, utterance: UtteranceId, at: Result<Time, Unplaced>) {
        match at {
            Ok(heard) => self.write(utterance, Some(heard)),
            Err(unplaced) => {
                let Some((heard, ..)) = self.take_playing(utterance) else {
                    return;
                };
                log::under(SpanKind::Speech, heard.path.cause().trace(), || {
                    log::warning!(
                        Category::Speech,
                        ?utterance,
                        ?unplaced,
                        "the device clock's time could not be placed on the run's clock; the utterance has no latency line"
                    );
                });
            }
        }
    }

    /// `utterance` ended: its line, if it played and has none yet; none if
    /// it ended before its first frame. Its record leaves.
    pub fn ended(&self, utterance: UtteranceId) {
        self.write(utterance, None);
        let mut records = self.records();
        if let Some(at) = position(&records.live, utterance) {
            records.live.remove(at);
        }
    }

    /// Takes `utterance`'s record out if it is playing, its line owed.
    fn take_playing(&self, utterance: UtteranceId) -> Option<(Heard, Option<Synthesis>, Time)> {
        let mut records = self.records();
        let at = position(&records.live, utterance)?;
        let (id, record) = records.live.remove(at)?;
        match record {
            Record::Playing {
                heard,
                speech,
                played,
            } => Some((heard, speech, played)),
            other @ (Record::Said { .. }
            | Record::Queued { .. }
            | Record::Started { .. }
            | Record::Unmeasured { .. }) => {
                records.live.insert(at, (id, other));
                None
            }
        }
    }

    /// Writes `utterance`'s line, if it is playing, with the device clock's
    /// time `heard_at` when there is one; its record leaves. The line is
    /// made outside the lock.
    fn write(&self, utterance: UtteranceId, heard_at: Option<Time>) {
        let Some((heard, speech, played)) = self.take_playing(utterance) else {
            return;
        };
        let trace = heard.path.cause().trace();
        match line(&heard, speech, played, heard_at) {
            Ok(line) => (self.lines)(trace, &line),
            Err(backwards) => {
                log::under(SpanKind::Speech, trace, || {
                    log::defect!(
                        Category::Speech,
                        ?backwards,
                        "two stamps of an utterance's path came out of order; it has no latency line"
                    );
                });
            }
        }
    }
}

/// When the event of `path`'s trace was observed, in milliseconds, for a
/// key's or a reader's event.
const fn observed(path: &Path) -> Option<u64> {
    match path.cause().began() {
        Began::Key(at) | Began::Event { at, .. } => Some(at.0 / 1_000),
        Began::Mark(_) | Began::Core(_) => None,
    }
}

/// Where the live record of `utterance` is.
fn position(live: &VecDeque<(UtteranceId, Record)>, utterance: UtteranceId) -> Option<usize> {
    live.iter().position(|(id, _)| *id == utterance)
}

/// The live record of `utterance`.
fn find(live: &mut VecDeque<(UtteranceId, Record)>, utterance: UtteranceId) -> Option<&mut Record> {
    live.iter_mut()
        .find(|(id, _)| *id == utterance)
        .map(|(_, record)| record)
}

/// Microseconds as milliseconds to the nearest tenth, as the line shows
/// them, exactly, with no cap.
struct Ms(u64);

impl fmt::Display for Ms {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Tenths, rounded half up: at most a hundredth of the clock's range
        // and one more, so the sum is exact.
        let tenths = (self.0 / 100).saturating_add(u64::from(self.0 % 100 >= 50));
        write!(formatter, "{}.{}", tenths / 10, tenths % 10)
    }
}

/// Microseconds, shown as milliseconds.
const fn ms(us: u64) -> Ms {
    Ms(us)
}

/// One stage of the line: its label, its time, and a count beside it.
struct Stage {
    label: &'static str,
    us: u64,
    count: Option<(u32, &'static str)>,
}

impl Stage {
    const fn of(label: &'static str, us: u64) -> Self {
        Self {
            label,
            us,
            count: None,
        }
    }

    const fn counted(label: &'static str, us: u64, count: u32, unit: &'static str) -> Self {
        Self {
            label,
            us,
            count: Some((count, unit)),
        }
    }
}

/// The stages listed, joined as the line lists them.
fn listed(stages: &[Stage]) -> String {
    let mut list = String::new();
    for (index, stage) in stages.iter().enumerate() {
        if index > 0 {
            list.push_str(", ");
        }
        let _ = write!(list, "{} {}", stage.label, ms(stage.us));
        if let Some((count, unit)) = stage.count {
            let _ = write!(list, " ({count} {unit})");
        }
    }
    list
}

/// The event side's stages, from the cause to speech's queue, each a
/// difference of two stamps on the run's one clock
/// (`docs/design/logging-latency.md`, section 4.2).
fn event_stages(heard: &Heard) -> Result<Vec<Stage>, Backwards> {
    let path = &heard.path;
    let cause = path.cause();
    let stepped = cause.stepped();
    let mut stages = Vec::new();
    match cause.began() {
        Began::Key(at) => stages.push(Stage::of("hook to Core", stepped.since(at)?)),
        Began::Event { at, check } => {
            let whole = stepped.since(at)?;
            match check {
                Check::Checked(worked) => {
                    let to_core = whole.checked_sub(worked.took_us()).ok_or(Backwards {
                        earlier: worked.ended(),
                        later: stepped,
                    })?;
                    stages.push(Stage::of("reader to Core", to_core));
                    let check = "the listener's check";
                    stages.push(Stage::counted(
                        check,
                        worked.took_us(),
                        worked.calls(),
                        "calls",
                    ));
                }
                Check::Unchecked => stages.push(Stage::of("reader to Core", whole)),
            }
        }
        Began::Mark(at) => stages.push(Stage::of("mark to Core", stepped.since(at)?)),
        Began::Core(_) => {}
    }
    let earlier = path.joined().since(stepped)?;
    if earlier > 0 {
        stages.push(Stage::of("earlier in the trace", earlier));
    }
    stages.push(Stage::of(
        "waiting in Core's queue",
        path.ran().since(path.joined())?,
    ));
    let asks = path.asks()?;
    let mut waited: u64 = 0;
    let mut wait = |stages: &mut Vec<Stage>, stage: Stage, present: bool| {
        if present {
            waited = waited.saturating_add(stage.us);
            stages.push(stage);
        }
    };
    let starting = asks.starting_us();
    wait(
        &mut stages,
        Stage::of("waiting for a reader to start", starting),
        starting > 0,
    );
    let answered = asks.answered() > 0;
    let to_readers = Stage::counted(
        "to the readers",
        asks.to_readers_us(),
        asks.answered(),
        "asks",
    );
    wait(&mut stages, to_readers, answered);
    let reads = Stage::counted("reads", asks.reads_us(), asks.calls(), "calls");
    wait(&mut stages, reads, answered);
    let back = Stage::of("back from the readers", asks.from_readers_us());
    wait(&mut stages, back, answered);
    let unanswered = asks.unanswered();
    let never = Stage::counted(
        "asks never answered",
        asks.unanswered_us(),
        unanswered,
        "asks",
    );
    wait(&mut stages, never, unanswered > 0);
    let work = asks.work_us();
    wait(&mut stages, Stage::of("blocking work", work), work > 0);
    let slept = asks.sleeping_us();
    wait(&mut stages, Stage::of("sleeping", slept), slept > 0);
    let others = asks.running_others_us();
    wait(
        &mut stages,
        Stage::of("running other jobs", others),
        others > 0,
    );
    let job = path.said().since(path.ran())?;
    let reducer = job.checked_sub(waited).ok_or(Backwards {
        earlier: path.said(),
        later: Time(path.ran().0.saturating_add(waited)),
    })?;
    stages.push(Stage::of("reducer", reducer));
    stages.push(Stage::of("to speech", heard.queued.since(path.said())?));
    Ok(stages)
}

/// The speech side's stages, from synthesis to the device's clock.
fn speech_stages(
    speech: Option<Synthesis>,
    played: Time,
    heard: Option<Time>,
) -> Result<Vec<Stage>, Backwards> {
    let mut stages = Vec::new();
    if let Some(speech) = speech {
        match (speech.timing, speech.audio) {
            (Some(timing), _) => {
                stages.push(Stage::of("synthesizer request", timing.request_us));
                stages.push(Stage::of("to the synthesizer host", timing.to_host_us));
                stages.push(Stage::of("the host's first chunk", timing.first_chunk_us));
                stages.push(Stage::of(
                    "back from the synthesizer host",
                    timing.return_us,
                ));
            }
            (None, Some(audio)) => stages.push(Stage::of("synthesis", audio.since(speech.began)?)),
            (None, None) => {}
        }
        if let (Some(audio), Some(to_mixer)) = (speech.audio, speech.to_mixer) {
            stages.push(Stage::of("leading silence", to_mixer.since(audio)?));
        }
        if let Some(to_mixer) = speech.to_mixer {
            stages.push(Stage::of("mixer and device", played.since(to_mixer)?));
        }
    }
    if let Some(heard) = heard {
        stages.push(Stage::of("device clock", heard.since(played)?));
    }
    Ok(stages)
}

/// The utterance's line, or the two stamps out of order that leave it
/// none.
fn line(
    heard: &Heard,
    speech: Option<Synthesis>,
    played: Time,
    heard_at: Option<Time>,
) -> Result<String, Backwards> {
    let began = heard.path.cause().began().at();
    let event_side = heard.queued.since(began)?;
    let started = speech.map_or(heard.queued, |speech| speech.began);
    let waited = started.since(heard.queued)?;
    let speech_side = played.since(started)?;
    let events = listed(&event_stages(heard)?);
    let sounds = listed(&speech_stages(speech, played, heard_at)?);
    let last_key = match heard.last_key {
        SeenKey::Pressed { at, typed } if at <= heard.queued => {
            let kind = if typed { "typed text" } else { "typed nothing" };
            let from = ms(heard.queued.since(at)?);
            format!(" From the last key to speech {from}, a key that {kind}.")
        }
        SeenKey::Pressed { .. } | SeenKey::NoneYet => String::new(),
    };
    Ok(format!(
        "{} ms for {:?}: {} ms to speech and {} ms to sound, not counting {} ms waiting behind earlier speech. Event: {events}. Speech: {sounds}.{last_key}",
        ms(event_side.saturating_add(speech_side)),
        heard.text,
        ms(event_side),
        ms(speech_side),
        ms(waited),
    ))
}

#[cfg(test)]
#[path = "latency_tests.rs"]
mod tests;
