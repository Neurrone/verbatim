//! What Core's log says of its synthesizer, held against what Core said, with a
//! case broken for each way they may differ.

use std::num::NonZeroU32;
use std::rc::Rc;

use serde_json::json;
use verbatim_audio::Sound;
use verbatim_config::{
    Indication, IndicationSetting, Presentation, SoundSource, Theme, ThemeOptions,
};
use verbatim_model::{KeySeq, Role, SegmentContent, TraceId, UtteranceId, UtteranceSegment};
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Json, Recorded, Synth};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Carrier, Observed, SpeechLines as _, carrier};
use verbatim_speech::hosting::ToHost;
use verbatim_speech::{ActiveTheme, CoreCommand, IndexMark, Renderer, SpeechItem, SpeechSequence};
use verbatim_windows_calls::api::route::Route;

use crate::judge::Judge;
use crate::lost;
use crate::recording::Process;

/// A line of the log, by the number of its utterance.
#[derive(Clone, Copy)]
enum Step {
    /// Core said a button, whose role is a sound, and a word.
    Said(u64),
    /// The synthesizer was given it, its sound's mark at this place.
    Given(u64, u32),
    /// This happened to it.
    Was(&'static str, u64),
}
use Step::{Given, Said, Was};

const WORDS: &str = "Save";

/// The misses of a part whose Core's log is `steps`.
fn log(steps: &[Step]) -> Vec<String> {
    let sounds = IndicationSetting {
        report: Presentation::Sound,
        sound: Some(SoundSource::File("it.wav".to_owned())),
        ..IndicationSetting::default()
    };
    let mut theme = Theme::new("one", "One");
    let button = Indication::Role(Role::Button);
    theme.indications.insert(button, sounds);
    let sound = |_: &str| Some(Sound::tone(440, 1));
    let theme = ActiveTheme::new(theme, sound, ThemeOptions::default());
    let renderer = Renderer::new(theme, None);
    let trace: TraceId = "core-1:1".parse().unwrap();

    let memory = Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    let lines = Carrier::<carrier::Speech>::of(memory.recorder);
    for step in steps {
        match *step {
            Said(id) => {
                let segments = vec![
                    UtteranceSegment::new(SegmentContent::Role(Role::Button)),
                    UtteranceSegment::text(WORDS),
                ];
                let id = UtteranceId(id).caller().unwrap();
                let said = renderer.say(id, segments, (KeySeq::new(1), trace));
                let content = CoreCommand::speak(said).content().unwrap();
                let _ = memory.recorder.send(Route::ToSpeech, content);
            }
            Given(id, place) => {
                let given = ToHost::Speak(SpeechSequence {
                    utterance: UtteranceId(id),
                    trace_id: trace,
                    language: None,
                    items: vec![
                        SpeechItem::Mark(IndexMark::Sound(place)),
                        SpeechItem::Text(WORDS.to_owned()),
                    ],
                });
                lines.observe(|| Json::of(&given).map(|it| Observed::Synth(Synth::Command(it))));
            }
            Was(what, id) => lines
                .observe(|| Recorded::of(what, &json!({"utterance": id})).map(Observed::Speech)),
        }
    }
    let mut judge = Judge::default();
    lost(&[Rc::new(Process::of(memory.log().unwrap()))], &mut judge);
    judge.misses
}

#[test]
fn a_command_or_an_end_that_is_not_of_what_core_said_is_noticed() {
    let first = [Said(1), Said(2), Given(1, 0), Was("start", 1)];
    let after = |then: &[Step]| log(&[&first, then].concat());
    // The second is given twice, as to a host started after the first ended.
    let sound: [&[Step]; 3] = [
        &[
            Was("end", 1),
            Given(2, 0),
            Given(2, 0),
            Was("start", 2),
            Was("failed", 2),
        ],
        &[Was("cut", 1), Was("cut", 2)],
        &[],
    ];
    for then in sound {
        assert_eq!(after(then), Vec::<String>::new());
    }
    let differing: [(&str, &[Step]); 6] = [
        ("where Core said", &[Was("end", 1), Given(2, 1)]),
        ("out of its order", &[Given(2, 0), Given(1, 0)]),
        ("what Core never said", &[Given(3, 0)]),
        ("1 never ended", &[Given(2, 0), Was("start", 2)]),
        ("1 ended more than once", &[Was("cut", 1), Was("end", 1)]),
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
