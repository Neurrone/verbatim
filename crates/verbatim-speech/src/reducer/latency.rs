//! The latency records in progress (ADR 0011, "Logging and latency"): one of
//! each trace's first utterance, from its `Say` until its line is written or
//! it ends.
//!
//! The line is written once the utterance's stages are known: when the
//! device's clock passes its first frame, or, with no clock, when the device
//! takes it, or when it ends first. One that ends before its first frame has
//! none. A record leaves at its line or its end; past [`CAPACITY`], the
//! oldest leaves unwritten.

use std::collections::VecDeque;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use verbatim_log::{self as log, Category, SpanKind};
use verbatim_model::{Tenths, TraceId, UtteranceId};
use verbatim_protocol::cause::{Began, Check, SeenKey};
use verbatim_protocol::latency::{LatencyRecord, LatencyStage, LatencyStageKind as Kind};
use verbatim_protocol::peer::{Backwards, Time};

use super::messages::Measured;
use crate::hosting::HostTiming;

/// The most records kept: utterances said and not yet ended.
pub(super) const CAPACITY: usize = 256;

/// The most traces remembered as measured: far more than are still speaking
/// when a later trace speaks.
pub(super) const MEASURED: usize = 256;

/// One utterance's record: its life is one value, each stage's stamps in
/// the variant reached.
#[derive(Debug, Serialize, Deserialize)]
enum Record {
    /// It waits.
    Queued { heard: Heard },
    /// Its first part was handed on.
    Started { heard: Heard, speech: Synthesis },
    /// The device took its first frame at `played`.
    Playing {
        heard: Heard,
        speech: Option<Synthesis>,
        played: Time,
    },
}

/// What an utterance's line needs from before speech: its way there, its
/// text, and when it was queued.
#[derive(Debug, Serialize, Deserialize)]
struct Heard {
    measured: Measured,
    text: String,
    queued: Time,
}

/// The synthesis stamps of an utterance, from when it was asked for.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Synthesis {
    began: Time,
    audio: Option<Time>,
    timing: Option<Timing>,
    to_mixer: Option<Time>,
}

/// How long the parts of a synthesizer's start took, in microseconds. Its
/// request is made and written in the step that asks for it, so that stage is
/// in the time to the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Timing {
    to_host: u64,
    first_chunk: u64,
    back: u64,
}

/// The records in progress and the traces measured, each oldest first.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct Records {
    live: VecDeque<(UtteranceId, Record)>,
    /// The newest [`MEASURED`] traces that had their first utterance, whose
    /// later ones are not measured. Each reader numbers its own, so no order
    /// of their numbers tells which spoke first.
    measured: VecDeque<TraceId>,
}

/// What a finished record's line is written from.
type Playing = (Heard, Option<Synthesis>, Time);

impl Records {
    /// `utterance`, whose text is `text`, was queued at `queued`: its record
    /// begins, unless its trace was measured already.
    pub(super) fn queued(
        &mut self,
        utterance: UtteranceId,
        measured: Measured,
        text: String,
        queued: Time,
    ) {
        let trace = measured.path.cause().trace();
        if self.measured.contains(&trace) {
            return;
        }
        self.measured.push_back(trace);
        if self.measured.len() > MEASURED {
            self.measured.pop_front();
        }
        let heard = Heard {
            measured,
            text,
            queued,
        };
        self.live.push_back((utterance, Record::Queued { heard }));
        if self.live.len() > CAPACITY {
            self.live.pop_front();
        }
    }

    /// Takes the record of `utterance` out.
    fn take(&mut self, utterance: UtteranceId) -> Option<(usize, Record)> {
        let at = self.live.iter().position(|(id, _)| *id == utterance)?;
        self.live.remove(at).map(|(_, record)| (at, record))
    }

    /// The stamps of `utterance`, while its synthesis is on its way.
    fn synthesis(&mut self, utterance: UtteranceId) -> Option<&mut Synthesis> {
        let mut live = self.live.iter_mut();
        match live.find(|(id, _)| *id == utterance)? {
            (_, Record::Started { speech, .. }) => Some(speech),
            (_, Record::Queued { .. } | Record::Playing { .. }) => None,
        }
    }

    /// A part of `utterance` was asked for at `began`: the first counts.
    pub(super) fn synthesis_started(&mut self, utterance: UtteranceId, began: Time) {
        let Some((at, record)) = self.take(utterance) else {
            return;
        };
        let record = match record {
            Record::Queued { heard } => Record::Started {
                heard,
                speech: Synthesis {
                    began,
                    audio: None,
                    timing: None,
                    to_mixer: None,
                },
            },
            later @ (Record::Started { .. } | Record::Playing { .. }) => later,
        };
        self.live.insert(at, (utterance, record));
    }

    /// The host's own account of a part's start, taken at `now`: the first
    /// counts.
    pub(super) fn timing(&mut self, utterance: UtteranceId, host: HostTiming, now: Time) {
        if let Some(speech) = self.synthesis(utterance) {
            speech.timing.get_or_insert(Timing {
                to_host: host.received_at_us.saturating_sub(speech.began.0),
                first_chunk: host.first_chunk_us,
                back: now.0.saturating_sub(host.sent_at_us),
            });
        }
    }

    /// The host gave audio of `utterance` at `at`, `audible` where some of it
    /// goes to the mixer: the first of each counts.
    pub(super) fn audio(&mut self, utterance: UtteranceId, audible: bool, at: Time) {
        if let Some(speech) = self.synthesis(utterance) {
            speech.audio.get_or_insert(at);
            if audible {
                speech.to_mixer.get_or_insert(at);
            }
        }
    }

    /// The device took `utterance`'s first frame at `played`: with no clock,
    /// its record is finished.
    pub(super) fn started(
        &mut self,
        utterance: UtteranceId,
        clocked: bool,
        played: Time,
    ) -> Option<LatencyRecord> {
        let (at, record) = self.take(utterance)?;
        let record = match record {
            Record::Queued { heard } => Record::Playing {
                heard,
                speech: None,
                played,
            },
            Record::Started { heard, speech } => Record::Playing {
                heard,
                speech: Some(speech),
                played,
            },
            playing @ Record::Playing { .. } => playing,
        };
        self.live.insert(at, (utterance, record));
        if clocked { None } else { self.ended(utterance) }
    }

    /// The device's clock passed `utterance`'s first frame at `at`; one that
    /// could not be placed on the run's clock leaves it no line, which is a
    /// warning and no defect: the two clocks disagreeing is the device's
    /// doing, and only the measurement is lost.
    pub(super) fn heard(
        &mut self,
        utterance: UtteranceId,
        at: Option<Time>,
    ) -> Option<LatencyRecord> {
        let (heard, speech, played) = self.take_playing(utterance)?;
        if at.is_none() {
            log::under(
                SpanKind::Speech,
                heard.measured.path.cause().trace(),
                || {
                    log::warning!(
                        Category::Speech,
                        ?utterance,
                        "the device clock's time could not be placed on the run's clock; the utterance has no latency line"
                    );
                },
            );
            return None;
        }
        written(utterance, &(heard, speech, played), at)
    }

    /// `utterance` ended, or has all it will: its record leaves, finished if
    /// it played.
    pub(super) fn ended(&mut self, utterance: UtteranceId) -> Option<LatencyRecord> {
        let playing = self.take_playing(utterance);
        // One not playing leaves too.
        let _ = self.take(utterance);
        written(utterance, &playing?, None)
    }

    /// Takes `utterance`'s record out if it is playing.
    fn take_playing(&mut self, utterance: UtteranceId) -> Option<Playing> {
        let (at, record) = self.take(utterance)?;
        match record {
            Record::Playing {
                heard,
                speech,
                played,
            } => Some((heard, speech, played)),
            other @ (Record::Queued { .. } | Record::Started { .. }) => {
                self.live.insert(at, (utterance, other));
                None
            }
        }
    }

    /// How many records are in progress.
    #[cfg(test)]
    pub(super) fn live(&self) -> usize {
        self.live.len()
    }

    /// How many traces are remembered as measured.
    #[cfg(test)]
    pub(super) fn traces(&self) -> usize {
        self.measured.len()
    }
}

/// The finished record of an utterance that played, its line written to the
/// log, with the device clock's time `heard_at` when there is one.
fn written(
    utterance: UtteranceId,
    (heard, speech, played): &Playing,
    heard_at: Option<Time>,
) -> Option<LatencyRecord> {
    let trace = heard.measured.path.cause().trace();
    log::under(SpanKind::Speech, trace, || {
        match finish(heard, *speech, *played, heard_at) {
            Ok((line, record)) => {
                log::latency!("{line}");
                Some(record)
            }
            Err(backwards) => {
                log::defect!(
                    Category::Speech,
                    ?utterance,
                    ?backwards,
                    "two stamps of an utterance's path came out of order; it has no latency line"
                );
                None
            }
        }
    })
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
/// (ADR 0011, "Logging and latency").
fn event_stages(heard: &Heard) -> Result<Vec<LatencyStage>, Backwards> {
    let path = &heard.measured.path;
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
                stage(Kind::ToHost, timing.to_host),
                stage(Kind::HostFirstChunk, timing.first_chunk),
                stage(Kind::HostReturn, timing.back),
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
    let cause = heard.measured.path.cause();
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
    let line = line(&record, &heard.text, heard.measured.last_key)?;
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
