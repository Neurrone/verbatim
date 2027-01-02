//! How loud each sound Core plays is, over a real reducer and renderer, from
//! Core's first step to its exit sound: `[audio] sound_volume`, or the voice's
//! volume where sounds follow it.

use verbatim_core::commands::Pressed;
use verbatim_core::{Posted, Span, probe};
use verbatim_model::synth::{RunningSynth, Setting, SettingId, SettingValue, SynthId};
use verbatim_model::{Earcon, Message};
use verbatim_protocol::peer::RequestNumber;
use verbatim_protocol::peer::fixtures::request;
use verbatim_protocol::speech::SpeechAnswer;
use verbatim_recording::recorder::testing::by;
use verbatim_settings::Settings;
use verbatim_speech::{ActiveTheme, Renderer};
use verbatim_themes::{Indication, IndicationSetting, Presentation, SoundSource, Theme, Tone};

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
    let volume = volume.map(|volume| Setting::standard_number("volume", "setting-volume", volume));
    Input::Speech(SpeechAnswer::SpeechApplied {
        request: of,
        running: RunningSynth {
            synthesizer: SynthId::new(synthesizer),
            settings: volume.into_iter().collect(),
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

/// The gain of each sound of a run at `sound_volume` 90: the start's, an
/// error's before any synthesizer runs, one's after `answer`, those of
/// `inputs`, and the exit's.
fn gains(follows_voice: bool, answer: Input, inputs: Vec<Input>) -> Vec<f64> {
    heard(follows_voice, answer, inputs).0
}

/// The same, and what the shell did, in order.
fn heard(follows_voice: bool, answer: Input, inputs: Vec<Input>) -> (Vec<f64>, Vec<String>) {
    let mut settings = Settings::default();
    settings.per_profile.audio.sound_volume = verbatim_settings::SoundVolume::new(90);
    settings.per_profile.audio.sound_volume_follows_voice = follows_voice;
    let mut shell = Noting::new(ExitRead::Code(0), false);
    shell.renderer = renderer();
    shell.given = Given::InSteps;
    let mut reducer = crate::items::tests::reducer_of(settings);
    let error = || Input::Posted(Posted::ErrorLogged { line: None });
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
    let inputs = || {
        vec![
            step_volume(30),
            Input::Posted(Posted::ErrorLogged { line: None }),
        ]
    };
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

/// The words of an event that a job reports carry the job's key, by which a later key cuts
/// them, as all that it says. Those of an event that no job reports carry none.
#[test]
fn the_words_of_an_event_that_a_job_reports_carry_its_key() {
    let mut theme = Theme::new("words", "Words");
    let words = IndicationSetting {
        report: Presentation::Speech,
        ..IndicationSetting::default()
    };
    for earcon in [Earcon::Start, Earcon::Error, Earcon::AppNotResponding] {
        let indication = Indication::of_earcon(earcon);
        theme.indications.insert(indication, words.clone());
    }
    let mut shell = Noting::new(ExitRead::Code(0), false);
    shell.renderer = Renderer::new(ActiveTheme::new(theme, |_| None), None);
    shell.given = Given::InSteps;
    let mut reducer = crate::items::tests::reducer_of(Settings::default());
    let reports = probe::Job::new("reports", |mut cx| async move {
        cx.indicate(Earcon::AppNotResponding);
        Ok(())
    });
    let run = vec![
        Input::Time,
        Input::Posted(Posted::ErrorLogged { line: None }),
        Input::Probe(reports),
    ];
    let went_on = started(|mut turn| steps(&mut reducer, &mut shell, &mut turn, run));
    assert!(went_on.is_ok());
    let none = serde_json::Value::Null;
    let key = serde_json::to_value(verbatim_model::KeySeq::NONE_YET).expect("plain data");
    assert_eq!(shell.keys, [none.clone(), none, key]);
}
