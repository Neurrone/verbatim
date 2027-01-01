//! The volume of the voice as sounds follow it, from before a synthesizer runs
//! to a value a restart dropped.

use verbatim_model::synth::{RunningSynth, Setting, SettingId, SettingValue, SynthId};
use verbatim_protocol::speech::SpeechAnswer;
use verbatim_settings::{SoundVolume, ThemeOptions};

use super::rig::{Did, Rig};
use super::speech_settings::{last, starting};
use crate::commands::Pressed;
use crate::machinery::commands_and_events::pump::PUMP_MAX_DELAY;
use crate::{Input, Posted};

/// Speech answers the request `of`: `synthesizer` runs with `settings`, each a
/// number from 0 to 100.
fn answer(rig: &mut Rig, of: u64, synthesizer: &str, settings: &[(&str, i32)]) {
    let number =
        |(id, value): &(&str, i32)| Setting::standard_number(*id, "setting-number", *value);
    rig.step(Input::Speech(SpeechAnswer::SpeechApplied {
        request: verbatim_protocol::peer::fixtures::request(of),
        running: RunningSynth {
            synthesizer: SynthId::new(synthesizer),
            settings: settings.iter().map(number).collect(),
        },
    }))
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
    assert_eq!(rig.decided(), ["late speech 2", not]);
}

/// The loudness of what a run says and plays at `sound_volume` 90: the start's
/// sound, an error's, one's once eSpeak NG runs at 60, words before and after
/// a step to 30 in one job, and the exit's.
fn loudnesses(follows_voice: bool) -> Vec<i16> {
    let mut file = verbatim_settings::Settings::default();
    file.per_profile.audio.sound_volume = SoundVolume::new(90);
    file.per_profile.audio.sound_volume_follows_voice = follows_voice;
    let mut rig = Rig::starting_from(file);
    rig.synthesizer = super::rig::Synthesizer::Awaited;
    let mut rig = rig.pool_up("apply speech espeak, onecore");
    assert_eq!(
        rig.step(Input::Posted(Posted::ErrorLogged { line: None })),
        ["play Error"]
    );
    answer(&mut rig, 1, "espeak", &[("volume", 60)]);
    assert_eq!(
        rig.step(Input::Posted(Posted::ErrorLogged { line: None })),
        ["play Error"]
    );
    let did = rig.does(|cx| {
        cx.say("before");
        let to = SettingValue::Number(30);
        cx.ask_speech_setting(&SettingId::new("volume"), &to, &Pressed::fixture());
        cx.say("after");
    });
    let steps = [
        "say before",
        "apply speech espeak volume Number(30), onecore",
        "say after",
    ];
    assert_eq!(did, steps);
    let exits = [
        "close gone",
        "close unassigned",
        "close unassigned",
        "stop all speech",
        "exit with the exit sound",
    ];
    assert_eq!(rig.step(Input::Quit(crate::Leaving::Quit)), exits);
    // Its children, which are other tests'.
    rig.decided();
    rig.ended();
    let renderings = std::mem::take(&mut rig.renderings);
    renderings.iter().map(|it| it.loudness.get()).collect()
}

/// Each sound and utterance has the loudness of the moment it is asked in: the
/// sounds' own before a synthesizer runs and once Core exits, and the voice's
/// between, where sounds follow it. A change asked later in the same job does
/// not reach back.
#[test]
fn what_is_heard_is_as_loud_as_when_it_was_asked() {
    assert_eq!(loudnesses(true), [90, 90, 60, 60, 30, 90]);
    assert_eq!(loudnesses(false), [90; 6]);
}

/// An utterance and a sound are each rendered by the options the settings file
/// gives with its theme.
#[test]
fn what_is_heard_has_the_files_theme_options() {
    let defaults = ThemeOptions::default();
    let options = ThemeOptions {
        sounds_during_say_all: !defaults.sounds_during_say_all,
        speak_sounded_indications: !defaults.speak_sounded_indications,
    };
    let mut file = verbatim_settings::Settings::default();
    file.per_profile.theme.sounds_during_say_all = options.sounds_during_say_all;
    file.per_profile.theme.speak_sounded_indications = options.speak_sounded_indications;
    let mut rig = Rig::starting_from(file).pool_up("apply speech espeak, onecore");
    rig.renderings.clear();
    assert_eq!(rig.does(|cx| cx.say("words")), ["say words"]);
    assert_eq!(
        rig.step(Input::Posted(Posted::ErrorLogged { line: None })),
        ["play Error"]
    );
    let rendered: Vec<_> = rig.renderings.iter().map(|it| it.options).collect();
    assert_eq!(rendered, [options; 2]);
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
