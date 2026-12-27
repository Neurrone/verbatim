//! How loud each sound Core plays is, over a real reducer and renderer, from
//! Core's first step to its exit sound: `[audio] sound_volume`, or the voice's
//! volume where sounds follow it.

use std::time::Duration;

use verbatim_config::{
    Indication, IndicationSetting, Presentation, Settings, SoundSource, Theme, Tone,
};
use verbatim_core_rewrite::commands::Pressed;
use verbatim_core_rewrite::{Span, probe};
use verbatim_model::synth::{RunningSynth, SettingDescriptor, SettingId, SettingValue, SynthId};
use verbatim_model::{Earcon, Message};
use verbatim_protocol::peer::RequestNumber;
use verbatim_protocol::peer::fixtures::request;
use verbatim_protocol::speech::SpeechAnswer;
use verbatim_recording::recorder::testing::by;
use verbatim_speech::{ActiveTheme, Renderer};

use super::*;
use crate::ExitRead;
use crate::effects::farewell;
use crate::items::tests::{Given, Noting};

/// A renderer whose start, error and exit, and whose blank within an utterance,
/// are each a tone alone.
fn renderer() -> Renderer {
    let mut theme = Theme::new("tones", "Tones");
    let tone = IndicationSetting {
        report: Presentation::Sound,
        sound: Some(SoundSource::Tone(Tone {
            frequency_hz: 880,
            duration_ms: 10,
        })),
        ..IndicationSetting::default()
    };
    let events = [Earcon::Start, Earcon::Error, Earcon::Exit].map(Indication::of_earcon);
    for indication in events.into_iter().chain([Indication::Blank]) {
        theme.indications.insert(indication, tone.clone());
    }
    let theme = ActiveTheme::new(theme, |_| None);
    Renderer::new(theme, None)
}

/// Speech's answer to `of`: `synthesizer` runs, at `volume` if it has one.
fn applied(of: RequestNumber, synthesizer: &str, volume: Option<i32>) -> Input {
    let volume = volume.map(|volume| {
        let setting = SettingDescriptor::standard_numeric("volume", "setting-volume");
        (setting, SettingValue::Number(volume))
    });
    let values = volume.iter().map(|(of, at)| (of.id().clone(), at.clone()));
    Input::Speech(SpeechAnswer::SpeechApplied {
        request: of,
        running: RunningSynth {
            synthesizer: SynthId::new(synthesizer),
            values: values.collect(),
            settings: volume.into_iter().map(|(setting, _)| setting).collect(),
        },
    })
}

/// The ring's step of the volume to `to`, and words with a sound among them.
fn step_volume(to: i32) -> Input {
    Input::Probe(probe::Job::new(
        "steps the volume",
        move |mut cx| async move {
            let volume = SettingId::new("volume");
            cx.ask_speech_setting(&volume, &SettingValue::Number(to), &Pressed::fixture());
            cx.say([Span::message(Message::Blank)]);
            Ok(())
        },
    ))
}

/// The ring's step of the volume to `to` in the step after this one's, once
/// that has taken its own input, and words with a sound among them.
fn step_volume_next(to: i32) -> Input {
    Input::Probe(probe::Job::new(
        "steps the volume next",
        move |mut cx| async move {
            cx.sleep(Duration::ZERO).await;
            let volume = SettingId::new("volume");
            cx.ask_speech_setting(&volume, &SettingValue::Number(to), &Pressed::fixture());
            cx.say([Span::message(Message::Blank)]);
            Ok(())
        },
    ))
}

/// The gain of each sound of a run at `sound_volume` 90: the start's, an
/// error's before any synthesizer runs, one's after `answer`, those of
/// `inputs`, and the exit's.
fn gains(follows_voice: bool, answer: Input, inputs: Vec<Input>) -> Vec<f64> {
    heard(follows_voice, answer, inputs).0
}

/// The same, and what the shell did, in order.
fn heard(follows_voice: bool, answer: Input, inputs: Vec<Input>) -> (Vec<f64>, Vec<String>) {
    let mut settings = Settings::default();
    settings.audio.sound_volume = verbatim_config::SoundVolume::new(90);
    settings.audio.sound_volume_follows_voice = follows_voice;
    let mut shell = Noting::new(ExitRead::Code(0), false);
    shell.renderer = renderer();
    shell.given = Given::InSteps;
    let mut reducer = crate::items::tests::reducer_of(settings);
    let error = || Input::ErrorLogged(None);
    let run = [Input::Time, error(), answer, error()];
    let run = run.into_iter().chain(inputs);
    let run = run.chain([Input::Quit(Leaving::Quit)]).collect();
    let exit = started(|mut turn| steps(&mut reducer, &mut shell, &mut turn, run));
    farewell(&mut shell, exit.expect_err("Core exits"), &by());
    let percent = |gain: &f64| (gain * 100.0).round();
    let gains = shell.gains.iter().map(percent).collect();
    (gains, shell.seen())
}

fn first() -> RequestNumber {
    request(1)
}

/// The start's sound and an error's before a synthesizer runs are at the
/// sounds' own volume, and the exit's is again, NVDA having no synthesizer
/// then either. Between them they are at the voice's, each kind alike, and at
/// the one a step asks for from the step on, before speech has answered it.
#[test]
fn sounds_follow_the_voice_while_a_synthesizer_runs() {
    let inputs = || vec![step_volume(30), Input::ErrorLogged(None)];
    let run = |follows| gains(follows, applied(first(), "espeak", Some(60)), inputs());
    assert_eq!(run(true), [90.0, 90.0, 60.0, 30.0, 30.0, 90.0]);
    assert_eq!(run(false), [90.0; 6]);
}

/// A synthesizer that runs in the chosen one's place is followed as that one
/// is, and one with no volume leaves the sounds their own.
#[test]
fn a_synthesizer_without_a_volume_is_not_followed() {
    let run = |answer| gains(true, answer, Vec::new());
    let onecore = applied(first(), "onecore", Some(20));
    assert_eq!(run(onecore), [90.0, 90.0, 20.0, 90.0]);
    assert_eq!(run(applied(first(), "plain", None)), [90.0; 4]);
}

/// A ring command gives speech the new volume first, and then its words, whose
/// sound is as loud as they are.
#[test]
fn a_step_of_the_volume_reaches_speech_before_its_words() {
    let answer = applied(first(), "espeak", Some(60));
    let (gains, seen) = heard(true, answer, vec![step_volume(30)]);
    assert_eq!(gains, [90.0, 90.0, 60.0, 30.0, 90.0]);
    let asks = |line: &&String| line.contains("Number(30)");
    let asked = seen.iter().position(|line| asks(&line));
    let said = seen
        .iter()
        .position(|line| line.starts_with("UtteranceId("));
    assert!(asked.is_some() && asked < said, "{seen:#?}");
}

/// A sound that a ring command follows in the same step keeps the volume it was
/// asked at, as NVDA sets a sound's as it opens its player (`open`,
/// `nvda/source/nvwave.py` 293 to 307).
#[test]
fn a_sound_before_a_step_of_the_volume_in_its_own_step() {
    let inputs = vec![step_volume_next(30), Input::ErrorLogged(None)];
    let run = gains(true, applied(first(), "espeak", Some(60)), inputs);
    assert_eq!(run, [90.0, 90.0, 60.0, 60.0, 30.0, 90.0]);
}
