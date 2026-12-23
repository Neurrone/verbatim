//! What speech's thread does with each input, live and replayed: one step of
//! the speech reducer at the input's time, then what the step gives, in order,
//! each written to the recording before it is carried out.
//!
//! What it reaches is [`Outside`], which has no default method: the live shell
//! implements it over the hosts' pipes, the mixer and the plane, and the replay
//! over a recording.

use serde_json::json;
use verbatim_core_rewrite::SpeechProgress;
use verbatim_log::{self as log, Category};
use verbatim_model::{UtteranceEnding, UtteranceId};
use verbatim_protocol::peer::Time;
use verbatim_recording_line::line::Recorded;
use verbatim_speech::SpeechFault;
use verbatim_speech::hosting::ToHost;
use verbatim_speech::reducer::{
    Control, Effect, HostNumber, Input, Record, SpeechReducer, ToCore, ToHosts, ToPlane, ToSpeech,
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
fn core<O: Outside>(outside: &mut O, told: ToCore, by: &impl Hands) {
    let item = match told {
        ToCore::Mark {
            utterance,
            mark,
            reached,
        } => {
            log::debug!(Category::Speech, utterance = %utterance.id(), mark = mark.0, "a mark was reached");
            let line = json!({"utterance": utterance, "mark": mark, "at": reached.0});
            outside.observe(|| Recorded::of("mark", &line));
            Item::Spoke(SpeechProgress::Mark {
                utterance: utterance.id(),
                mark,
                reached,
            })
        }
        ToCore::Ended(utterance) => Item::Spoke(SpeechProgress::Ended {
            utterance: utterance.id(),
        }),
        ToCore::SpeechApplied { request, running } => Item::SpeechApplied { request, running },
        ToCore::NoSpeech(tried) => Item::NoSpeech(tried),
    };
    outside.core(by.send(item));
}

/// The `speech` line of what the plane is told.
fn line(told: &ToPlane) -> Result<Recorded, serde_json::Error> {
    match told {
        ToPlane::Started { utterance, at, .. } => {
            Recorded::of("start", &json!({"utterance": utterance, "at": at.0}))
        }
        ToPlane::Ended {
            utterance,
            ending,
            at,
            ..
        } => {
            let what = match ending {
                UtteranceEnding::Completed => "end",
                UtteranceEnding::Cancelled => "cut",
                UtteranceEnding::Failed(_) => "failed",
            };
            let line = json!({"utterance": utterance, "ending": ending, "at": at.0});
            Recorded::of(what, &line)
        }
        ToPlane::Paused { paused, at } => {
            Recorded::of("paused", &json!({"paused": paused, "at": at.0}))
        }
        ToPlane::Latency(record) => Recorded::of("latency", record),
        ToPlane::Synthesizer(synthesizer) => Recorded::of("synthesizer", synthesizer),
        ToPlane::Unstarted(unstarted) => fault(&SpeechFault::Unstarted {
            synth: &unstarted.synthesizer,
            step: &unstarted.step,
            why: unstarted.why.clone(),
        }),
        ToPlane::SettingRefused {
            synthesizer,
            setting,
            why,
        } => fault(&SpeechFault::SettingRefused {
            synth: synthesizer.clone(),
            setting,
            why: why.clone(),
        }),
    }
}

/// The `speech` line of `fault`.
///
/// # Errors
///
/// Its `Serialize` failed.
pub fn fault(fault: &SpeechFault<'_>) -> Result<Recorded, serde_json::Error> {
    Recorded::of(FAULT, fault)
}

const FAULT: &str = "fault";

/// Whether `line`, a `speech` line of speech's thread, is its live shell's own,
/// which no step gives: that a sound was not played ([`SpeechFault::SoundUnplayed`]),
/// which only the mixer says.
#[must_use]
pub fn is_shells(line: &Recorded) -> bool {
    #[derive(serde::Deserialize)]
    enum Shells {
        SoundUnplayed {},
    }
    line.what == FAULT && serde_json::from_str::<Shells>(line.item.text()).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Of the faults, only a sound's is the shell's own; and nothing else is.
    #[test]
    fn only_an_unplayed_sound_is_the_shells_own() {
        let why = || "on purpose".to_owned();
        let synth = verbatim_speech::SynthId::new("espeak");
        let unplayed = SpeechFault::SoundUnplayed {
            utterance: UtteranceId(1),
            indication: "focus",
            why: why(),
        };
        let unstarted = SpeechFault::Unstarted {
            synth: &synth,
            step: "SoundUnplayed",
            why: why(),
        };
        assert!(is_shells(&fault(&unplayed).unwrap()));
        assert!(!is_shells(&fault(&unstarted).unwrap()));
        assert!(!is_shells(&Recorded::of("end", &unplayed).unwrap()));
    }
}
