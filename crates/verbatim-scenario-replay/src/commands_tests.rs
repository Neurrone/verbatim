//! What Core's log says of its synthesizer, held against what Core said, with a
//! case broken for each way they may differ.

use std::num::NonZeroU32;
use std::rc::Rc;

use serde_json::json;
use verbatim_audio::Sound;
use verbatim_config::{
    Indication, IndicationSetting, Presentation, SoundSource, Theme, ThemeOptions,
};
use verbatim_model::{
    Earcon, KeySeq, Role, SegmentContent, TraceId, UtteranceId, UtteranceSegment,
};
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Json, Recorded};
use verbatim_recording::load::Lacks;
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Carrier, Observed, SpeechLines as _, carrier};
use verbatim_speech::hosting::ToHost;
use verbatim_speech::reducer::{OutputGeneration, Say, ToSpeech};
use verbatim_speech::{ActiveTheme, IndexMark, Renderer, SpeechFault, SpeechItem, SpeechSequence};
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
    /// Speech told Core that it ended.
    Told(u64),
    /// Core reported its start, by a sound.
    Started,
    /// The sound of this indication was played.
    Played(&'static str),
    /// The sound of the event of this number, from the first, was not played.
    Unplayed(u64),
}
use Step::{Given, Played, Said, Started, Told, Unplayed, Was};

const WORDS: &str = "Save";

/// The misses of a part whose Core's log is `steps`.
fn log(steps: &[Step]) -> Vec<String> {
    log_lacking(steps, 0)
}

/// The misses of a part whose Core's log is `steps` but the first `count`, which
/// it lacks, as one begun in mid-run lacks what followed its process's first line.
fn log_lacking(steps: &[Step], count: usize) -> Vec<String> {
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
    let theme = ActiveTheme::new(theme, sound, ThemeOptions::default());
    let mut renderer = Renderer::new(theme, None);
    let trace: TraceId = "core-1:1".parse().unwrap();

    let memory = Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    let lines = Carrier::<carrier::Speech>::of(memory.recorder);
    let events = Carrier::<carrier::Start>::of(memory.recorder);
    for step in steps {
        match *step {
            Said(id) => {
                let segments = vec![
                    UtteranceSegment::new(SegmentContent::Role(Role::Button)),
                    UtteranceSegment::text(WORDS),
                ];
                let id = UtteranceId(id).caller().unwrap();
                let handed = renderer.say(id, segments, (KeySeq::new(1), trace));
                let content = ToSpeech::Say(Box::new(Say {
                    handed,
                    measured: None,
                }));
                let _ = memory.recorder.send(Route::ToSpeech, content);
            }
            Given(id, place) => {
                let given = ToHost::Speak {
                    generation: OutputGeneration(1),
                    sequence: SpeechSequence {
                        utterance: UtteranceId(id),
                        trace_id: trace,
                        language: None,
                        items: vec![
                            SpeechItem::Mark(IndexMark::Sound(place)),
                            SpeechItem::Text(WORDS.to_owned()),
                        ],
                    },
                };
                let given = Json::of(&json!({"Host": [1, given]})).unwrap();
                let _ = memory.recorder.send(Route::SpeechToHost, given);
            }
            Was(what, id) => lines
                .observe(|| Recorded::of(what, &json!({"utterance": id})).map(Observed::Speech)),
            Told(id) => {
                let told = Json::of(&json!({"Spoke": {"Ended": {"utterance": id}}})).unwrap();
                let _ = memory.recorder.send(Route::SpeechToCore, told);
            }
            Started => assert!(
                renderer
                    .event(Earcon::Start, trace, &events)
                    .sound
                    .is_some()
            ),
            Played(indication) => {
                let played = json!({"indication": indication});
                lines.observe(|| Recorded::of("sound", &played).map(Observed::Speech));
            }
            Unplayed(number) => {
                let fault = SpeechFault::SoundUnplayed {
                    utterance: UtteranceId(UtteranceId::PIPELINE_FIRST.0 + number),
                    indication: "start",
                    why: "the mixer's lane is full".to_owned(),
                };
                lines.observe(|| Recorded::of("fault", &fault).map(Observed::Speech));
            }
        }
    }
    let mut log = memory.log().unwrap();
    if count > 0 {
        let first = log.lines.len() - steps.len();
        log.lacks = Some(Lacks {
            first: log.lines[first].n,
            count: u64::try_from(count).unwrap(),
        });
        log.lines.drain(first..first + count);
    }
    let mut judge = Judge::default();
    lost(&[Rc::new(Process::of(log))], &mut judge);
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

/// An ending told to Core has its line just before it, though what Core said was
/// before the log; a log that begins between the two says nothing of it.
#[test]
fn an_ending_told_to_core_without_its_line_is_noticed() {
    let sound: [&[Step]; 2] = [
        &[Was("start", 1), Was("end", 1), Told(1)],
        &[Was("cut", 1), Told(1), Was("cut", 2), Told(2)],
    ];
    for steps in sound {
        assert_eq!(log(steps), Vec::<String>::new());
        assert_eq!(log_lacking(steps, 1), Vec::<String>::new());
    }
    assert_eq!(log_lacking(&sound[0][1..], 1), Vec::<String>::new());
    let missing: [&[Step]; 3] = [
        &[Was("start", 1), Told(1)],
        &[Was("end", 2), Told(1)],
        &[Was("end", 1), Told(1), Told(2)],
    ];
    for steps in missing {
        let found = log(steps);
        assert!(
            matches!(found.as_slice(), [only] if only.contains("ended, by no line")),
            "{found:?}"
        );
    }
}
