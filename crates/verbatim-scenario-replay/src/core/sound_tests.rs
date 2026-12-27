//! An event's sound and that of a span of an utterance, the two ways a theme's
//! sound plays, each held against its recording: one that is missing, added, doubled, out of its order, another file or at another
//! volume fails the replay, which names it.

use std::rc::Rc;

use verbatim_audio::Sound;
use verbatim_config::{
    Indication, IndicationSetting, Presentation, SoundSettings, SoundSource, SpellingConfig, Theme,
    ThemeOptions,
};
use verbatim_core_rewrite::Effect;
use verbatim_core_shell_logic::outside::Outside as _;
use verbatim_core_shell_logic::serve::Shell as _;
use verbatim_model::{
    CallerUtteranceId, Earcon, KeySeq, SegmentContent, TextFormat, TraceId, UtteranceSegment,
};
use verbatim_protocol::peer::Time;
use verbatim_recording::line::{Backtrace, Kind, PanicCatch};
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Carrier, Waits, carrier};
use verbatim_speech::reducer::{Say, ToSpeech};
use verbatim_speech::{ActiveTheme, Renderer};
use verbatim_windows_calls::api::route::Route;

use super::Core;
use super::stop_tests::running_to;
use crate::Replayed;
use crate::report::{Verdict, verdict};

/// What gives an indication: an event, or a span of an utterance.
enum Cause {
    Event(Earcon),
    Span(SegmentContent),
}

/// The indications the test uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Given {
    Link,
    Start,
    Error,
}

impl Given {
    const fn indication(self) -> Indication {
        match self {
            Self::Link => Indication::Link,
            Self::Start => Indication::Start,
            Self::Error => Indication::Error,
        }
    }

    const fn cause(self) -> Cause {
        match self {
            Self::Link => Cause::Span(SegmentContent::Format(TextFormat::Link)),
            Self::Start => Cause::Event(Earcon::Start),
            Self::Error => Cause::Event(Earcon::Error),
        }
    }
}

/// How a theme gives `indication`: whether by a sound, by which tone in its
/// file's place, and how loud.
#[derive(Clone, Copy)]
struct By {
    sound: bool,
    tone: u32,
    gain: u64,
}

const PLAYED: By = By {
    sound: true,
    tone: 440,
    gain: 100,
};

/// A renderer that gives `indication` as `by` says, by its sound alone or by its
/// words, and each other one by its words.
fn renderer(indication: Indication, by: By) -> Renderer {
    let mut theme = Theme::new("one", "One");
    for each in Indication::catalogue() {
        let sounds = each == indication && by.sound;
        let setting = IndicationSetting {
            report: if sounds {
                Presentation::Sound
            } else {
                Presentation::Speech
            },
            sound: sounds.then(|| SoundSource::File("it.wav".to_owned())),
            gain: by.gain,
            ..IndicationSetting::default()
        };
        theme.indications.insert(each, setting);
    }
    let sound = |_: &str| Some(Sound::tone(by.tone, 1));
    Renderer::new(
        ActiveTheme::new(
            theme,
            sound,
            ThemeOptions::default(),
            SoundSettings::default(),
        ),
        None,
    )
}

fn trace() -> TraceId {
    "core-1:1".parse().unwrap()
}

/// `handed` as an event's words are said.
const fn unmeasured(handed: verbatim_speech::Handed) -> Say {
    Say {
        handed,
        measured: None,
    }
}

fn said(renderer: &Renderer, content: SegmentContent) -> Say {
    let segments = vec![UtteranceSegment::new(content), UtteranceSegment::text("it")];
    let (spelling, said) = (SpellingConfig::default(), (KeySeq::new(1), trace()));
    let handed = renderer.say(CallerUtteranceId::FIRST, segments, spelling, said, None);
    unmeasured(handed.expect("it has words"))
}

/// What the live thread did after what a test's recording holds.
#[derive(Clone, Copy, Debug)]
enum Then {
    /// It went on to its next turn.
    WentOn,
    /// Its turn panicked.
    Panicked,
    /// Its log ends.
    Ended,
}

/// The verdict on a replay that reports `done`, rendered by `with`, over a
/// recording of `recorded` as rendered by [`PLAYED`], each of them `it` or
/// another, and of what came `then`.
fn judged(it: Given, (recorded, then): (&[Given], Then), (done, with): (&[Given], By)) -> Verdict {
    let indication = it.indication();
    let of = recorded.to_vec();
    let (mut core, judge) = running_to(false, move |recorder| {
        let mut renderer = renderer(indication, PLAYED);
        let by = Carrier::<carrier::Start>::of(recorder);
        recorder.input();
        for each in of {
            let words = match each.cause() {
                Cause::Event(earcon) => renderer
                    .event(earcon, trace(), None, &by)
                    .words
                    .map(unmeasured),
                Cause::Span(content) => Some(said(&renderer, content)),
            };
            if let Some(words) = words {
                let content = serde_json::to_value(ToSpeech::Say(Box::new(words))).unwrap();
                let _ = recorder.send(Route::ToSpeech, content);
            }
        }
        match then {
            Then::WentOn => recorder.input(),
            Then::Panicked => recorder.panic(
                ("a defect", "a.rs:1:1"),
                PanicCatch::Uncaught,
                || Backtrace::NotCaptured,
                Waits::ForTheLock,
            ),
            Then::Ended => {}
        }
    });
    core.shell.renderer = renderer(indication, with);
    let world = Rc::clone(core.world());
    let turns: Vec<usize> = {
        let world = world.borrow();
        let lines = world.process().lines.iter().enumerate();
        let takes = lines.filter(|(_, line)| matches!(line.kind, Kind::Take(_)));
        takes.map(|(place, _)| place).collect()
    };
    let thread = world.borrow().process().thread_of(turns[0]).unwrap();
    core.shell.begin(thread, turns[0]);
    for each in done {
        does(&mut core, *each);
    }
    match then {
        Then::WentOn => drop(world.borrow_mut().enter(thread, turns[1])),
        // It did not unwind where the replay left a line before the panic unused.
        Then::Panicked => drop(world.borrow_mut().unwound(None)),
        Then::Ended => {}
    }
    world.borrow_mut().every_line_used();
    let processes = [Rc::clone(world.borrow().process())];
    let recorded = crate::recorded_speech(&processes, |_, _| true);
    let recorded = recorded.into_iter().map(|(_, spoken)| spoken).collect();
    let (spoken_at, spoken) = core.spoken().into_iter().unzip();
    let judge = std::mem::take(&mut *judge.borrow_mut());
    verdict(&Replayed {
        speech_restored: 0,
        spoken,
        spoken_at,
        recorded,
        judge,
        answered: Vec::new(),
        restored: 0,
        readers_restored: 0,
        readers_from_recorded: 0,
    })
}

/// Has Core's shell give `it`, by the body the live one runs.
fn does(core: &mut Core, it: Given) {
    match it.cause() {
        Cause::Event(earcon) => {
            let play = Effect::Play(earcon, trace());
            let applied = core
                .shell
                .apply(play, Time(0), None, &core.turns, &mut Vec::new());
            assert!(applied.is_ok(), "{applied:?}");
        }
        Cause::Span(content) => {
            let said = said(&core.shell.renderer, content);
            core.shell.say(said, &core.turns);
        }
    }
}

/// A span's sound and an event's, for the two ways that Core's shell gives an
/// indication.
#[test]
fn any_sound_that_differs_fails_the_replay_and_is_named() {
    for (it, other) in [(Given::Link, Given::Start), (Given::Start, Given::Error)] {
        let both = [it, other];
        let same = judged(it, (&both, Then::WentOn), (&both, PLAYED));
        assert_eq!(same, Verdict::Same, "{it:?}");
        let louder = By { gain: 50, ..PLAYED };
        let another = By {
            tone: 880,
            ..PLAYED
        };
        let spoken = By {
            sound: false,
            ..PLAYED
        };
        let differing: [(&str, &[Given], &[Given], By); 7] = [
            ("missing", &both, &[other], PLAYED),
            ("added", &[other], &both, PLAYED),
            ("doubled", &both, &[it, it, other], PLAYED),
            ("out of order", &both, &[other, it], PLAYED),
            ("another file", &both, &both, another),
            ("another volume", &both, &both, louder),
            ("words in its place", &both, &both, spoken),
        ];
        for (what, recorded, done, with) in differing {
            let Verdict::Differs(text) = judged(it, (recorded, Then::WentOn), (done, with)) else {
                panic!("{it:?} {what}: nothing noticed it");
            };
            let named = format!("\"{}\"", it.indication().id());
            assert!(text.contains(&named), "{it:?} {what}: {text}");
        }
    }
}

/// A sound that the replay plays past its live turn's panic, or past the log's end, is
/// a note, as an utterance there is. One that the live turn gave before it, and the
/// replay does not, still fails the replay.
#[test]
fn a_sound_past_the_live_turns_last_line_is_a_note() {
    for (it, other) in [(Given::Link, Given::Start), (Given::Start, Given::Error)] {
        for then in [Then::Panicked, Then::Ended] {
            let (both, first) = ([other, it], [other]);
            let past = judged(it, (&first, then), (&both, PLAYED));
            assert_eq!(past, Verdict::Same, "{it:?}, {then:?}");
            let lacked = judged(it, (&both, then), (&first, PLAYED));
            assert_ne!(lacked, Verdict::Same, "{it:?}, {then:?}");
        }
    }
}
