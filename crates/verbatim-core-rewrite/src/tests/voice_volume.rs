//! The volume of the voice as sounds follow it, from before a synthesizer runs
//! to a value a restart dropped.

use verbatim_model::synth::{RunningSynth, SettingDescriptor, SettingId, SettingValue, SynthId};
use verbatim_settings::SoundVolume;

use super::rig::{Did, Rig};
use super::speech_settings::{last, starting};
use crate::Input;
use crate::commands::Pressed;
use crate::machinery::pump::PUMP_MAX_DELAY;

/// Speech answers the request `of`: `synthesizer` runs with `settings`, each a
/// number from 0 to 100.
fn answer(rig: &mut Rig, of: u64, synthesizer: &str, settings: &[(&str, i32)]) {
    let number = |(id, _): &(&str, i32)| SettingDescriptor::standard_numeric(*id, "setting-number");
    let value = |(id, value): &(&str, i32)| (SettingId::new(*id), SettingValue::Number(*value));
    rig.step(Input::SpeechApplied {
        request: verbatim_protocol::peer::fixtures::request(of),
        running: RunningSynth {
            synthesizer: SynthId::new(synthesizer),
            settings: settings.iter().map(number).collect(),
            values: settings.iter().map(value).collect(),
        },
    })
    .nothing();
}

/// The same to a later request, once its job has run: what that did.
fn answered(rig: &mut Rig, of: u64, settings: &[(&str, i32)]) -> Did {
    answer(rig, of, "espeak", settings);
    rig.pass(PUMP_MAX_DELAY)
}

/// A command's step of the setting `id` to `value`, and its request's number.
fn step(rig: &mut Rig, id: &'static str, value: i32) -> u64 {
    let asked = rig.does(move |cx| {
        let asked = SettingValue::Number(value);
        cx.ask_speech_setting(&SettingId::new(id), &asked, &Pressed::fixture());
    });
    assert_eq!(
        asked,
        [format!("apply speech espeak {id} Number({value}), onecore")]
    );
    last(rig)
}

fn volume(rig: &mut Rig) -> Option<i16> {
    rig.read(|core| core.voice_volume()).map(SoundVolume::get)
}

/// There is none until a synthesizer runs, and none of one that has no volume;
/// one that runs in the chosen one's place gives its own.
#[test]
fn the_voices_volume_is_the_running_synthesizers() {
    let mut rig = starting(Some("onecore"), &[]);
    assert_eq!(volume(&mut rig), None);
    answer(&mut rig, 1, "espeak", &[("rate", 50), ("volume", 80)]);
    assert_eq!(volume(&mut rig), Some(80));
    let mut rig = starting(None, &[]);
    answer(&mut rig, 1, "plain", &[("rate", 50)]);
    assert_eq!(volume(&mut rig), None);
}

/// It is the volume a step asks for at once, through a second step and the late
/// answer to the first, and what speech answers from then: the value asked, or
/// the one that runs where a crash dropped that.
#[test]
fn a_step_of_the_volume_is_followed_before_its_answer() {
    let mut rig = starting(None, &[]);
    answer(&mut rig, 1, "espeak", &[("volume", 80)]);
    let first = step(&mut rig, "volume", 75);
    assert_eq!(volume(&mut rig), Some(75));
    let second = step(&mut rig, "volume", 70);
    assert_eq!(volume(&mut rig), Some(70));
    answered(&mut rig, first, &[("volume", 75)]).nothing();
    assert_eq!(volume(&mut rig), Some(70));
    let own = [("volume", 70)];
    assert_eq!(answered(&mut rig, second, &own), ["save"]);
    assert_eq!(volume(&mut rig), Some(70));
    let dropped = step(&mut rig, "volume", 65);
    answered(&mut rig, dropped, &[("volume", 100)]).nothing();
    assert_eq!(volume(&mut rig), Some(100));
    let not = "not taken espeak volume Number(65), runs Some(Number(100))";
    assert_eq!(rig.decided(), [format!("late {first}").as_str(), not]);
}

/// A volume that a restart dropped with nothing asked is known from the next
/// answer, that of another setting: until then it is the older one.
#[test]
fn a_volume_a_restart_dropped_is_known_from_the_next_answer() {
    let mut rig = starting(None, &[]);
    answer(&mut rig, 1, "espeak", &[("rate", 50), ("volume", 80)]);
    let of = step(&mut rig, "rate", 55);
    assert_eq!(volume(&mut rig), Some(80));
    let now = [("rate", 55), ("volume", 100)];
    assert_eq!(answered(&mut rig, of, &now), ["save"]);
    assert_eq!(volume(&mut rig), Some(100));
}
