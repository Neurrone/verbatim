//! What speech's thread does with each input, live and replayed: one step of
//! the speech reducer at the input's time, then what the step gives, in order,
//! each written to the recording before it is carried out. An input taken once
//! the reducer's timer was due writes that first, as an [`OVERDUE`] line, so that
//! a changed reducer that wants a timer the recording lacks is noticed at the
//! next input that comes after it was due, if there is one.
//!
//! What it reaches is [`Outside`], which has no default method: the live shell
//! implements it over the hosts' pipes, the mixer and the plane, and the replay
//! over a recording.

use serde::{Deserialize, Serialize};
use serde_json::json;
use verbatim_log::{self as log, Category};
use verbatim_model::synth::SynthId;
use verbatim_model::{UtteranceEnding, UtteranceId};
use verbatim_protocol::peer::Time;
use verbatim_protocol::speech::{FromSpeech, SpeechAnswer, SpeechProgress};
use verbatim_recording_line::line::Recorded;
use verbatim_speech::hosting::ToHost;
use verbatim_speech::reducer::{
    Control, Effect, HostNumber, Input, Record, SpeechReducer, ToHosts, ToPlane, ToSpeech,
};
use verbatim_windows_calls::api::{Hands, Opened, Stamped, Turn, Turns, Untaken};

use crate::inbox::{Item, Parts};

/// What is outside speech's thread. None of it waits.
pub trait Outside {
    /// The live parts of an item of Core's inbox, of which speech's have none.
    type Parts: Parts;

    /// Writes the `speech` line that `line` gives.
    fn observe(&mut self, line: impl FnOnce() -> Result<Recorded, serde_json::Error>);

    /// Gives Core's inbox `told`, whose line is written.
    fn core(&mut self, told: Stamped<Item<Self::Parts>>);

    /// Tells the control plane `told`, whose line is written.
    fn plane(&mut self, told: ToPlane);

    /// Writes `message` to `host`.
    fn host(&mut self, host: HostNumber, message: &ToHost);

    /// Issues the next read of the pipe of `host`.
    fn read_on(&mut self, host: HostNumber);

    /// Has Core's shell do `asked` for a host.
    fn hosts(&mut self, asked: ToHosts);

    /// Pushes `record` to the audio thread's lane.
    fn lane(&mut self, record: Record);

    /// Stores `control` for the audio thread.
    fn control(&mut self, control: Control);

    /// Tells who waits to quit that the utterance or sound `ended` did.
    fn ended(&mut self, ended: UtteranceId);

    /// What the step just made gave is all carried out.
    fn stepped(&mut self);
}

/// Steps `reducer` once for each input of `woken`, and carries out by
/// `outside` what each step gives.
///
/// # Errors
///
/// As [`Untaken::open`].
pub fn turn<S: Turns>(
    reducer: &mut SpeechReducer,
    outside: &mut impl Outside,
    turns: &mut S,
    mut woken: Untaken<ToSpeech>,
) -> Result<(), S::Miss> {
    while let Some(opened) = woken.open(turns)? {
        let (input, turn) = match opened {
            Opened::Item(item, turn) => (Input::Item(item), turn),
            Opened::Timer(turn) => (Input::Timer, turn),
        };
        step(reducer, outside, input, turn)?;
    }
    Ok(())
}

fn step<S: Turns>(
    reducer: &mut SpeechReducer,
    outside: &mut impl Outside,
    input: Input,
    mut turn: Turn<'_, S>,
) -> Result<(), S::Miss> {
    let now = Time(turn.next_time()?);
    let timer = matches!(input, Input::Timer);
    if let Some(due) = reducer.wake().filter(|due| !timer && *due <= now) {
        outside.observe(|| Recorded::of(OVERDUE, &json!({"due": due.0})));
    }
    for effect in reducer.step(input, now) {
        carry_out(outside, effect, &turn);
    }
    outside.stepped();
    Ok(())
}

/// Carries out `effect` by `outside`, its line written, in the turn `by`.
pub fn carry_out(outside: &mut impl Outside, effect: Effect, by: &impl Hands) {
    if let Some(carried) = effect.carried() {
        let _ = by.send(carried);
    }
    match effect {
        Effect::Core(told) => core(outside, told, by),
        Effect::Plane(told) => {
            outside.observe(|| line(&told));
            outside.plane(told);
        }
        Effect::Host(host, message) => outside.host(host, &message),
        Effect::ReadOn(host) => outside.read_on(host),
        Effect::Hosts(asked) => outside.hosts(asked),
        Effect::Lane(record) => outside.lane(record),
        Effect::Control(control) => outside.control(control),
        Effect::Told(ended) => outside.ended(ended),
    }
}

/// Tells Core `told`, a mark after its line, in the turn `by`.
fn core(outside: &mut impl Outside, told: FromSpeech, by: &impl Hands) {
    if let FromSpeech::Answer(SpeechAnswer::Spoke(SpeechProgress::Mark {
        utterance,
        mark,
        reached,
    })) = &told
    {
        log::debug!(Category::Speech, utterance = %utterance, mark = mark.0, "a mark was reached");
        let line = json!({"utterance": utterance, "mark": mark, "at": reached.0});
        outside.observe(|| Recorded::of("mark", &line));
    }
    outside.core(by.send(Item::Speech(told)));
}

/// The `speech` line of what the plane is told.
fn line(told: &ToPlane) -> Result<Recorded, serde_json::Error> {
    match told {
        ToPlane::Started { utterance, at, .. } => {
            let (at, utterance) = (*at, *utterance);
            Recorded::of(START, &Began { at, utterance })
        }
        ToPlane::Ended {
            utterance,
            ending,
            at,
            ..
        } => {
            let what = match ending {
                UtteranceEnding::Completed => END,
                UtteranceEnding::Cancelled => CUT,
                UtteranceEnding::Failed(_) => FAILED,
            };
            let line = Ended {
                at: *at,
                ending: ending.clone(),
                utterance: *utterance,
            };
            Recorded::of(what, &line)
        }
        ToPlane::Paused { paused, at } => {
            Recorded::of("paused", &json!({"paused": paused, "at": at.0}))
        }
        ToPlane::Latency(record) => Recorded::of("latency", record),
        ToPlane::Synthesizer(synthesizer) => Recorded::of("synthesizer", synthesizer),
        ToPlane::Unstarted(unstarted) => Recorded::of("unstarted", unstarted),
        ToPlane::SettingRefused {
            synthesizer,
            setting,
            why,
        } => {
            let line = json!({"synthesizer": synthesizer, "setting": setting, "why": why});
            Recorded::of("setting_refused", &line)
        }
    }
}

/// What the `speech` line says that tells that an input was taken at or after the
/// time the reducer's timer was due, which had not been stepped: its content is
/// that time.
pub const OVERDUE: &str = "overdue";

/// What the `speech` line says that tells that an utterance [`Began`].
pub const START: &str = "start";

/// The first audio of an utterance was heard.
#[derive(Debug, Serialize, Deserialize)]
pub struct Began {
    /// When.
    pub at: Time,
    /// Which.
    pub utterance: UtteranceId,
}

/// What the `speech` line says that tells that an utterance was heard to its end.
pub const END: &str = "end";

/// What the `speech` line says that tells that an utterance was cut off.
pub const CUT: &str = "cut";

/// What the `speech` line says that tells that an utterance failed.
pub const FAILED: &str = "failed";

/// An utterance ended: the content of an [`END`], a [`CUT`] and a [`FAILED`] line.
#[derive(Debug, Serialize, Deserialize)]
pub struct Ended {
    /// When.
    pub at: Time,
    /// How.
    pub ending: UtteranceEnding,
    /// Which.
    pub utterance: UtteranceId,
}

/// What the `speech` line says that tells that a sound was [`Played`], which only
/// Core's shell says.
pub const SOUND: &str = "sound";

/// The mixer took an event's sound.
#[derive(Debug, Serialize, Deserialize)]
pub struct Played {
    /// When.
    pub at: Time,
    /// The id of the indication it reports.
    pub indication: String,
}

/// What the `speech` line says that tells of a [`HostStarted`], which only Core's
/// shell says.
pub const HOST_STARTED: &str = "host_started";

/// A synthesizer host's process started.
#[derive(Debug, Serialize, Deserialize)]
pub struct HostStarted {
    /// The host's number.
    pub host: HostNumber,
    /// Its process.
    pub pid: u32,
    /// Its synthesizer.
    pub synth: SynthId,
}

/// What the `speech` line says that tells of a [`HostEnded`], which only Core's
/// shell says.
pub const HOST_ENDED: &str = "host_ended";

/// A synthesizer host's process ended.
#[derive(Debug, Serialize, Deserialize)]
pub struct HostEnded {
    /// Its exit code, where it was read.
    pub code: Option<u32>,
    /// The host's number.
    pub host: HostNumber,
    /// Its process.
    pub pid: u32,
    /// Its synthesizer.
    pub synth: SynthId,
    /// Why it ended.
    pub why: String,
}

/// What the `speech` line says that tells that a sound was [`Unplayed`], which only
/// the mixer says.
pub const UNPLAYED: &str = "unplayed";

/// A sound was not played.
#[derive(Debug, Serialize, Deserialize)]
pub struct Unplayed {
    /// The id of the indication it reports.
    pub indication: String,
    /// The utterance that held it, or an event's sound's own number.
    pub utterance: UtteranceId,
    /// Why.
    pub why: String,
}

/// What the `speech` line says that tells of a [`DroppedAudio`].
pub const AUDIO_DROPPED: &str = "audio_dropped";

/// Whether a `speech` line that says `what` tells what speech's shell could not do,
/// which no step gives: a replay plays nothing, so it makes none.
#[must_use]
pub fn is_shells(what: &str) -> bool {
    [UNPLAYED, AUDIO_DROPPED].contains(&what)
}

/// Audio of a synthesizer's that speech's shell could not give the audio thread:
/// a run of pieces of one utterance, dropped for one reason. Its line is written
/// once the run is over.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DroppedAudio {
    /// The utterance, where speech still held it.
    pub utterance: Option<UtteranceId>,
    /// Why.
    pub why: String,
    /// How many pieces.
    pub pieces: u64,
    /// How long they would have played, in microseconds; none where they were not
    /// found, so that their length is not known.
    pub audio_us: Option<u64>,
}
