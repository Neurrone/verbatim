//! Every kind of sound a theme can give, each held against its recording: one
//! that is missing, added, doubled, out of its order, another file or at another
//! volume fails the replay, which names it.

use std::rc::Rc;

use verbatim_audio::Sound;
use verbatim_config::{
    Indication, IndicationSetting, Presentation, SoundSource, Theme, ThemeOptions,
};
use verbatim_core_rewrite::Effect;
use verbatim_core_shell_logic::outside::Outside as _;
use verbatim_core_shell_logic::serve::Shell as _;
use verbatim_model::{
    BulletStyle, CallerUtteranceId, Earcon, KeySeq, LineStyle, Message, Phrase, SegmentContent,
    TextFormat, TraceId, UtteranceSegment,
};
use verbatim_protocol::peer::Time;
use verbatim_recording::line::Kind;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Carrier, carrier};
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

fn cause(indication: Indication) -> Cause {
    Cause::Span(match indication {
        Indication::Role(role) => SegmentContent::Role(role),
        Indication::State(state) => SegmentContent::State(state),
        Indication::NegatedState(state) => SegmentContent::NegatedState(state),
        Indication::Description => SegmentContent::Description("saves it".to_owned()),
        Indication::Shortcut => SegmentContent::Shortcut("Alt+S".to_owned()),
        Indication::Position => SegmentContent::Position {
            position: 2,
            set_size: Some(5),
        },
        Indication::Level => SegmentContent::Level(2),
        Indication::CellCoordinates => SegmentContent::Row(3),
        Indication::SpellingError => SegmentContent::Format(TextFormat::SpellingError),
        Indication::GrammarError => SegmentContent::Format(TextFormat::GrammarError),
        Indication::FontName => SegmentContent::Format(TextFormat::FontName("Arial".to_owned())),
        Indication::FontSize => SegmentContent::Format(TextFormat::FontSize("12 pt".to_owned())),
        Indication::Color => SegmentContent::Format(TextFormat::Color("red".to_owned())),
        Indication::BackgroundColor => {
            SegmentContent::Format(TextFormat::BackgroundColor("red".to_owned()))
        }
        Indication::FontAttributes => SegmentContent::Format(TextFormat::Bold),
        Indication::Strikethrough => {
            SegmentContent::Format(TextFormat::Strikethrough(LineStyle::Single))
        }
        Indication::UnderlineStyle => {
            SegmentContent::Format(TextFormat::UnderlineStyle(LineStyle::Double))
        }
        Indication::BulletStyle => {
            SegmentContent::Format(TextFormat::Bullet(BulletStyle::FilledRound))
        }
        Indication::Link => SegmentContent::Format(TextFormat::Link),
        Indication::Capital => SegmentContent::SpelledCapital("A".to_owned()),
        Indication::Blank => SegmentContent::Message(Message::Blank),
        Indication::SkippedLines => SegmentContent::Phrase(Phrase::SkippedLines(12)),
        Indication::AppNotResponding => return Cause::Event(Earcon::AppNotResponding),
        Indication::Start => return Cause::Event(Earcon::Start),
        Indication::Exit => return Cause::Event(Earcon::Exit),
        Indication::Error => return Cause::Event(Earcon::Error),
        Indication::BrowseMode => return Cause::Event(Earcon::BrowseMode),
        Indication::FocusMode => return Cause::Event(Earcon::FocusMode),
        Indication::SuggestionsOpened => return Cause::Event(Earcon::SuggestionsOpened),
        Indication::SuggestionsClosed => return Cause::Event(Earcon::SuggestionsClosed),
        Indication::Progress => return Cause::Event(Earcon::Progress(40)),
    })
}

/// How a theme gives `indication`: whether by a sound, by which tone in its
/// file's place, and how loud.
#[derive(Clone, Copy)]
struct By {
    sound: bool,
    tone: u32,
    gain: u16,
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
        ActiveTheme::new(theme, sound, ThemeOptions::default()),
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
    let key = KeySeq::new(1);
    unmeasured(renderer.say(CallerUtteranceId::FIRST, segments, (key, trace())))
}

/// The verdict on a replay that reports `done`, rendered by `with`, over a
/// recording of `recorded` as rendered by [`PLAYED`], each of them `indication`
/// or another.
fn judged(
    indication: Indication,
    recorded: &[Indication],
    (done, with): (&[Indication], By),
) -> Verdict {
    let of = recorded.to_vec();
    let (mut core, judge) = running_to(false, move |recorder| {
        let mut renderer = renderer(indication, PLAYED);
        let by = Carrier::<carrier::Start>::of(recorder);
        recorder.input();
        for each in of {
            let words = match cause(each) {
                Cause::Event(earcon) => renderer.event(earcon, trace(), &by).words.map(unmeasured),
                Cause::Span(content) => Some(said(&renderer, content)),
            };
            if let Some(words) = words {
                let content = serde_json::to_value(ToSpeech::Say(Box::new(words))).unwrap();
                let _ = recorder.send(Route::ToSpeech, content);
            }
        }
        recorder.input();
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
    world.borrow_mut().enter(thread, turns[1]);
    let processes = [Rc::clone(world.borrow().process())];
    let recorded = crate::recorded_speech(&processes, |_, _| true);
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

/// Has Core's shell give `indication`, by the body the live one runs.
fn does(core: &mut Core, indication: Indication) {
    match cause(indication) {
        Cause::Event(earcon) => {
            let play = Effect::Play(earcon, trace());
            let applied = core
                .shell
                .apply(play, Time(0), &core.turns, &mut Vec::new());
            assert!(applied.is_ok(), "{applied:?}");
        }
        Cause::Span(content) => {
            let said = said(&core.shell.renderer, content);
            core.shell.say(said, &core.turns);
        }
    }
}

/// Each indication of the catalogue, so that a new one is tried too.
#[test]
fn any_sound_that_differs_fails_the_replay_and_is_named() {
    for it in Indication::catalogue() {
        let other = if it == Indication::Start {
            Indication::Error
        } else {
            Indication::Start
        };
        let both = [it, other];
        let same = judged(it, &both, (&both, PLAYED));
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
        let differing: [(&str, &[Indication], &[Indication], By); 7] = [
            ("missing", &both, &[other], PLAYED),
            ("added", &[other], &both, PLAYED),
            ("doubled", &both, &[it, it, other], PLAYED),
            ("out of order", &both, &[other, it], PLAYED),
            ("another file", &both, &both, another),
            ("another volume", &both, &both, louder),
            ("words in its place", &both, &both, spoken),
        ];
        for (what, recorded, done, with) in differing {
            let Verdict::Differs(text) = judged(it, recorded, (done, with)) else {
                panic!("{it:?} {what}: nothing noticed it");
            };
            let named = format!("\"{}\"", it.id());
            assert!(text.contains(&named), "{it:?} {what}: {text}");
        }
    }
}
