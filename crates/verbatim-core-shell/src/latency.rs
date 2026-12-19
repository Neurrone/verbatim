//! The latency ledger (`books/dev/src/reference/adr/0011-logging-and-latency.md`, "Decisions"): the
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
//!
//! Its line is made from its [`LatencyRecord`], with its text and the last
//! key beside it; the last [`FINISHED`] records are kept, for the control
//! plane's `Latency` ([`Ledger::reader`]).

use std::collections::VecDeque;
use std::fmt::{self, Write as _};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use verbatim_control::plane::LatencyReader;
use verbatim_control::protocol::{LatencyRecord, LatencyStage, LatencyStageKind as Kind};
use verbatim_core_rewrite::Path;
use verbatim_input_windows::{LastKey, SeenKey};
use verbatim_live::core_shell::door::run::Unplaced;
use verbatim_log::{self as log, Category, SpanKind};
use verbatim_model::{Tenths, TraceId, UtteranceId};
use verbatim_protocol::cause::{Began, Check};
use verbatim_protocol::peer::{Backwards, Time};
use verbatim_speech::SynthTiming;

/// The most live records kept: utterances said and not yet ended.
pub const CAPACITY: usize = 256;

/// The most traces remembered as measured: far more than are still speaking
/// when a later trace speaks.
const MEASURED: usize = 256;

/// The most finished records kept.
pub const FINISHED: usize = 100;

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
    Unmeasured { observed: Option<Time> },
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

/// The live records, the traces measured and the finished records, each
/// oldest first.
#[derive(Debug, Default)]
struct Records {
    live: VecDeque<(UtteranceId, Record)>,
    /// The newest [`MEASURED`] traces that had their first utterance, whose
    /// later ones are not measured. Each reader numbers its own, so no order
    /// of their numbers tells which spoke first.
    measured: VecDeque<TraceId>,
    /// The newest [`FINISHED`] utterances that played and had their line.
    finished: VecDeque<LatencyRecord>,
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
    /// observed, for a key's or a reader's event, as the frame gives it.
    pub fn queued(&self, utterance: UtteranceId, text: &str, queued: Time) -> Option<Time> {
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

    /// The control plane's reader of the finished records.
    #[must_use]
    pub fn reader(self: &Arc<Self>) -> LatencyReader {
        let ledger = Arc::clone(self);
        LatencyReader::new(move |last_n| ledger.latest(last_n))
    }

    /// The last finished records, at most `last_n`, newest first, copied
    /// out under the lock, which Core's thread takes in [`Ledger::said`] and
    /// speech's threads in their callbacks: each waits for at most the copy
    /// of [`FINISHED`] records.
    fn latest(&self, last_n: u32) -> Vec<LatencyRecord> {
        let last_n = usize::try_from(last_n).unwrap_or(usize::MAX);
        let records = self.records();
        let newest = records.finished.iter().rev().take(last_n);
        newest.cloned().collect()
    }

    /// Keeps `record` as the newest finished one; past [`FINISHED`], the
    /// oldest leaves.
    fn keep(&self, record: LatencyRecord) {
        let mut records = self.records();
        records.finished.push_back(record);
        if records.finished.len() > FINISHED {
            records.finished.pop_front();
        }
    }

    /// Writes `utterance`'s line, if it is playing, with the device clock's
    /// time `heard_at` when there is one, and keeps its finished record; its
    /// live one leaves. Both are made outside the lock.
    fn write(&self, utterance: UtteranceId, heard_at: Option<Time>) {
        let Some((heard, speech, played)) = self.take_playing(utterance) else {
            return;
        };
        let trace = heard.path.cause().trace();
        match finish(&heard, speech, played, heard_at) {
            Ok((line, record)) => {
                (self.lines)(trace, &line);
                self.keep(record);
            }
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

/// When the event of `path`'s trace was observed, for a key's or a reader's
/// event.
const fn observed(path: &Path) -> Option<Time> {
    match path.cause().began() {
        Began::Key(at) | Began::Event { at, .. } => Some(at),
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

/// A stage of `kind` that took `duration_us`.
const fn stage(kind: Kind, duration_us: u64) -> LatencyStage {
    LatencyStage { kind, duration_us }
}

/// The stages listed, joined as the line lists them.
fn listed(stages: &[LatencyStage]) -> String {
    let mut list = String::new();
    for (index, stage) in stages.iter().enumerate() {
        if index > 0 {
            list.push_str(", ");
        }
        let _ = write!(list, "{} {}", stage.kind.label(), Tenths(stage.duration_us));
        if let Some((count, unit)) = stage.kind.count() {
            let _ = write!(list, " ({count} {unit})");
        }
    }
    list
}

/// The event side's stages, from the cause to speech's queue, each a
/// difference of two stamps on the run's one clock
/// (`books/dev/src/reference/adr/0011-logging-and-latency.md`, "Decisions").
fn event_stages(heard: &Heard) -> Result<Vec<LatencyStage>, Backwards> {
    let path = &heard.path;
    let cause = path.cause();
    let stepped = cause.stepped();
    let mut stages = Vec::new();
    match cause.began() {
        Began::Key(at) => stages.push(stage(Kind::HookToCore, stepped.since(at)?)),
        Began::Event { at, check } => {
            let sent = match check {
                Check::Checked(worked) => {
                    let calls = worked.calls();
                    stages.push(stage(Kind::ListenerQueue, worked.began().since(at)?));
                    stages.push(stage(Kind::ListenerCheck { calls }, worked.took_us()));
                    worked.ended()
                }
                Check::Unchecked => at,
            };
            stages.push(stage(Kind::ReaderToCore, stepped.since(sent)?));
        }
        Began::Mark(at) => stages.push(stage(Kind::MarkToCore, stepped.since(at)?)),
        Began::Core(_) => {}
    }
    let earlier = path.joined().since(stepped)?;
    if earlier > 0 {
        stages.push(stage(Kind::EarlierInTrace, earlier));
    }
    stages.push(stage(Kind::CoreQueue, path.ran().since(path.joined())?));
    let asks = path.asks()?;
    let mut waited: u64 = 0;
    let mut wait = |kind: Kind, us: u64, present: bool| {
        if present {
            waited = waited.saturating_add(us);
            stages.push(stage(kind, us));
        }
    };
    let starting = asks.starting_us();
    wait(Kind::ReaderStarting, starting, starting > 0);
    let answered = asks.answered();
    let to_readers = Kind::ToReaders { asks: answered };
    wait(to_readers, asks.to_readers_us(), answered > 0);
    let calls = asks.calls();
    wait(Kind::Reads { calls }, asks.reads_us(), answered > 0);
    wait(Kind::FromReaders, asks.from_readers_us(), answered > 0);
    let unanswered = asks.unanswered();
    let never = Kind::AsksNeverAnswered { asks: unanswered };
    wait(never, asks.unanswered_us(), unanswered > 0);
    let work = asks.work_us();
    wait(Kind::BlockingWork, work, work > 0);
    let slept = asks.sleeping_us();
    wait(Kind::Sleeping, slept, slept > 0);
    let others = asks.running_others_us();
    wait(Kind::RunningOtherJobs, others, others > 0);
    let job = path.said().since(path.ran())?;
    let reducer = job.checked_sub(waited).ok_or(Backwards {
        earlier: path.said(),
        later: Time(path.ran().0.saturating_add(waited)),
    })?;
    stages.push(stage(Kind::Reducer, reducer));
    stages.push(stage(Kind::ToSpeech, heard.queued.since(path.said())?));
    Ok(stages)
}

/// The speech side's stages, from synthesis to the device's clock.
fn speech_stages(
    speech: Option<Synthesis>,
    played: Time,
    heard: Option<Time>,
) -> Result<Vec<LatencyStage>, Backwards> {
    let mut stages = Vec::new();
    if let Some(speech) = speech {
        match (speech.timing, speech.audio) {
            (Some(timing), _) => stages.extend([
                stage(Kind::SynthRequest, timing.request_us),
                stage(Kind::ToHost, timing.to_host_us),
                stage(Kind::HostFirstChunk, timing.first_chunk_us),
                stage(Kind::HostReturn, timing.return_us),
            ]),
            (None, Some(audio)) => {
                stages.push(stage(Kind::Synthesis, audio.since(speech.began)?));
            }
            (None, None) => {}
        }
        if let (Some(audio), Some(to_mixer)) = (speech.audio, speech.to_mixer) {
            stages.push(stage(Kind::LeadingSilence, to_mixer.since(audio)?));
        }
        if let Some(to_mixer) = speech.to_mixer {
            stages.push(stage(Kind::MixerAndDevice, played.since(to_mixer)?));
        }
    }
    if let Some(heard) = heard {
        stages.push(stage(Kind::DeviceClock, heard.since(played)?));
    }
    Ok(stages)
}

/// The utterance's record, and its line made from the record, or the two
/// stamps out of order that leave it neither.
fn finish(
    heard: &Heard,
    speech: Option<Synthesis>,
    played: Time,
    heard_at: Option<Time>,
) -> Result<(String, LatencyRecord), Backwards> {
    let cause = heard.path.cause();
    let waited_us = match speech {
        Some(speech) => Some(speech.began.since(heard.queued)?),
        None => None,
    };
    let mut stages = event_stages(heard)?;
    stages.extend(speech_stages(speech, played, heard_at)?);
    let record = LatencyRecord {
        trace_id: cause.trace(),
        began_at: cause.began().at(),
        speech_queued_at: heard.queued,
        audio_started_at: played,
        waited_us,
        stages,
    };
    let line = line(&record, &heard.text, heard.last_key)?;
    Ok((line, record))
}

/// The line of `record`, with the text spoken and the last key, which the
/// record does not hold, or the two of its moments out of order.
fn line(record: &LatencyRecord, text: &str, last_key: SeenKey) -> Result<String, Backwards> {
    let queued = record.speech_queued_at;
    let to_speech = queued.since(record.began_at)?;
    let to_sound = record
        .audio_started_at
        .since(Time(queued.0.saturating_add(record.waited_us.unwrap_or(0))))?;
    let waited = match record.waited_us {
        Some(waited) => format!(
            "not counting {} ms waiting behind earlier speech",
            Tenths(waited)
        ),
        // Its synthesis never started: its wait is not known, and is in
        // the time to sound.
        None => "counting a wait behind earlier speech of unknown length".to_owned(),
    };
    // The event side's stages end at the speech queue.
    let mut sides = record
        .stages
        .split_inclusive(|stage| stage.kind == Kind::ToSpeech);
    let event = sides.next().unwrap_or_default();
    let speech = sides.next().unwrap_or_default();
    let last_key = match last_key {
        SeenKey::Pressed { at, typed } if at <= queued => {
            let kind = if typed { "typed text" } else { "typed nothing" };
            let from = Tenths(queued.since(at)?);
            format!(" From the last key to speech {from}, a key that {kind}.")
        }
        SeenKey::Pressed { .. } | SeenKey::NoneYet => String::new(),
    };
    Ok(format!(
        "{} ms for {text:?}: {} ms to speech and {} ms to sound, {waited}. Event: {}. Speech: {}.{last_key}",
        Tenths(to_speech.saturating_add(to_sound)),
        Tenths(to_speech),
        Tenths(to_sound),
        listed(event),
        listed(speech),
    ))
}

#[cfg(test)]
#[path = "latency_tests.rs"]
mod tests;
