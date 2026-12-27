//! What a log's speech must hold as a whole, with a case broken for each thing it
//! may lack.

use std::num::NonZeroU32;
use std::rc::Rc;

use serde_json::json;
use verbatim_audio::Sound;
use verbatim_config::{
    Indication, IndicationSetting, Presentation, SoundSettings, SoundSource, SpellingConfig, Theme,
    ThemeOptions,
};
use verbatim_core_shell_logic::speech::UNPLAYED;
use verbatim_model::{
    Earcon, KeySeq, Role, SegmentContent, TraceId, UtteranceId, UtteranceSegment,
};
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Json, Recorded};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Carrier, Observed, SpeechLines as _, carrier};
use verbatim_speech::hosting::ToHost;
use verbatim_speech::reducer::{OutputGeneration, Say, ToSpeech};
use verbatim_speech::{ActiveTheme, IndexMark, Renderer, SpeechItem, SpeechSequence};
use verbatim_windows_calls::api::route::Route;

use crate::judge::Judge;
use crate::lost;
use crate::recording::Process;

/// A line of the log, by the number of its utterance.
#[derive(Clone, Copy)]
enum Step {
    /// Core said a button, whose role is a sound, and a word.
    Said(u64),
    /// The synthesizer was given it, whole.
    Given(u64),
    /// What it was given is to be dropped, and given again.
    Dropped,
    /// This happened to it.
    Was(&'static str, u64),
    /// Core reported its start, by a sound.
    Started,
    /// The sound of this indication was played.
    Played(&'static str),
    /// The sound of the event of this number, from the first, was not played.
    Unplayed(u64),
}
use Step::{Dropped, Given, Played, Said, Started, Unplayed, Was};

const WORDS: &str = "Save";

/// The misses of a part whose Core's log is `steps`.
fn log(steps: &[Step]) -> Vec<String> {
    let sounds = IndicationSetting {
        report: Presentation::Sound,
        sound: Some(SoundSource::File("it.wav".to_owned())),
        ..IndicationSetting::default()
    };
    let mut theme = Theme::new("one", "One");
    for sounded in [Indication::Role(Role::Button), Indication::Start] {
        theme.indications.insert(sounded, sounds.clone());
    }
    let sound = |_: &str| Some(Sound::tone(440, 1));
    let theme = ActiveTheme::new(
        theme,
        sound,
        ThemeOptions::default(),
        SoundSettings::default(),
    );
    let mut renderer = Renderer::new(theme, None);
    let trace: TraceId = "core-1:1".parse().unwrap();

    let memory = Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    let lines = Carrier::<carrier::Speech>::of(memory.recorder);
    let events = Carrier::<carrier::Start>::of(memory.recorder);
    let mut parts = 0;
    for step in steps {
        match *step {
            Said(id) => {
                let segments = vec![
                    UtteranceSegment::new(SegmentContent::Role(Role::Button)),
                    UtteranceSegment::text(WORDS),
                ];
                let id = UtteranceId(id).caller().unwrap();
                let said = (KeySeq::new(1), trace);
                let handed = renderer.say(id, segments, SpellingConfig::default(), said, None);
                let handed = handed.unwrap();
                let content = ToSpeech::Say(Box::new(Say {
                    handed,
                    measured: None,
                }));
                let _ = memory.recorder.send(Route::ToSpeech, content);
            }
            Given(id) => {
                parts += 1;
                let given = ToHost::Speak {
                    generation: OutputGeneration(parts),
                    sequence: SpeechSequence {
                        utterance: UtteranceId(id),
                        trace_id: trace,
                        language: None,
                        items: vec![
                            SpeechItem::Mark(IndexMark::Sound(0)),
                            SpeechItem::Text(WORDS.to_owned()),
                        ],
                    },
                };
                let given = Json::of(&json!({"Host": [1, given]})).unwrap();
                let _ = memory.recorder.send(Route::SpeechToHost, given);
            }
            Dropped => {
                let lowest = json!({"Control": {"Lowest": parts + 1}});
                let _ = memory.recorder.send(Route::SpeechToAudio, lowest);
            }
            Was(what, id) => lines
                .observe(|| Recorded::of(what, &json!({"utterance": id})).map(Observed::Speech)),
            Started => assert!(
                renderer
                    .event(Earcon::Start, trace, None, &events)
                    .sound
                    .is_some()
            ),
            Played(indication) => {
                let played = json!({"indication": indication});
                lines.observe(|| Recorded::of("sound", &played).map(Observed::Speech));
            }
            Unplayed(number) => {
                let unplayed = json!({
                    "utterance": UtteranceId(UtteranceId::PIPELINE_FIRST.0 + number),
                    "indication": "start",
                    "why": "the mixer's lane is full",
                });
                lines.observe(|| Recorded::of(UNPLAYED, &unplayed).map(Observed::Speech));
            }
        }
    }
    let log = memory.log().unwrap();
    let mut judge = Judge::default();
    lost(&[Rc::new(Process::of(log))], &mut judge);
    judge.misses
}

/// An utterance ends before a later one is heard, and one with words is heard only
/// from a synthesizer.
#[test]
fn an_utterance_with_no_end_or_no_synthesizer_is_noticed() {
    let first = [Said(1), Said(2), Given(1), Was("start", 1)];
    let after = |then: &[Step]| log(&[&first, then].concat());
    // The second is given again, as to a host started after the first ended.
    let sound: [&[Step]; 3] = [
        &[
            Was("end", 1),
            Given(2),
            Dropped,
            Given(2),
            Was("start", 2),
            Was("failed", 2),
        ],
        &[Was("cut", 1), Was("cut", 2)],
        &[],
    ];
    for then in sound {
        assert_eq!(after(then), Vec::<String>::new());
    }
    let differing: [(&str, &[Step]); 2] = [
        ("1 never ended", &[Given(2), Was("start", 2)]),
        ("2 was heard, but", &[Was("end", 1), Was("end", 2)]),
    ];
    for (what, then) in differing {
        let found = after(then);
        assert!(
            matches!(found.as_slice(), [only] if only.contains(what)),
            "{what}: {found:?}"
        );
    }
}

/// An event's sound that its line reports is played at once, or a fault says,
/// sooner or later, that it was not; a log that ends at the line says nothing of it.
#[test]
fn a_sound_reported_and_not_played_is_noticed() {
    let sound: [&[Step]; 4] = [
        &[Started, Played("start"), Started, Unplayed(1), Said(1)],
        &[Started, Said(1), Unplayed(0)],
        &[Said(1), Started],
        &[Started, Played("start"), Was("cut", 1)],
    ];
    for steps in sound {
        assert_eq!(log(steps), Vec::<String>::new());
    }
    let missing: [&[Step]; 4] = [
        &[Started, Said(1)],
        &[Started, Started, Played("start")],
        &[Started, Played("exit")],
        &[Started, Unplayed(1)],
    ];
    for steps in missing {
        let found = log(steps);
        assert!(
            matches!(found.as_slice(), [only] if only.contains("a sound it never played")),
            "{found:?}"
        );
    }
}
