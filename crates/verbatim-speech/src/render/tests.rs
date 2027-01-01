//! What a renderer hands on, and one read from a folder and read back.

use std::convert::Infallible;
use std::fs;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::Path;

use verbatim_audio::{Sound, SoundId};
use verbatim_config::{Presentation, SoundSource, SoundVolume, Theme};
use verbatim_model::{Message, Origin, Role, SegmentContent, TextFormat};
use verbatim_recording::files::Disk;
use verbatim_recording::recorder::testing::by;
use verbatim_test_temp::TempFolder;
use verbatim_windows_calls::api::{FilesObjects, FolderRead, Misses};
use verbatim_windows_calls::start::FileRead;
use verbatim_windows_calls::utf16::Utf16;

use super::*;
use crate::reducer::{FromCore, Say};

const TRACE: TraceId = TraceId::new(Origin::Core(NonZeroU32::MIN), NonZeroU64::MIN);

/// A folder of the test's own, with `strings` for German, and the theme
/// "marked" that reports a spelling error by its own sound alone.
fn folder(name: &str, strings: &str) -> TempFolder {
    let folder = TempFolder::new(&format!("speech-render-{name}"));
    let german = folder.join(LOCALE_DIR).join("de");
    fs::create_dir_all(&german).expect("the test's folder is made");
    fs::write(german.join("verbatim.ftl"), strings).expect("the strings are written");
    let mut theme = Theme::new("marked", "Marked");
    theme
        .indications
        .entry(Indication::SpellingError)
        .or_insert_with(|| {
            let mut setting = Indication::SpellingError.default_setting();
            setting.report = Presentation::Sound;
            setting.sound = Some(SoundSource::File("ding.wav".to_owned()));
            setting
        });
    themes::save_theme(&folder.join(ConfigStore::THEMES_DIR), &theme).expect("saves");
    folder
}

/// A WAV file with one sample of `value` at `path`.
fn wav(path: &Path, value: i16) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 8_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).expect("create the WAV");
    writer.write_sample(value).expect("write a sample");
    writer.finalize().expect("finish the WAV");
}

fn settings() -> Settings {
    let mut settings = Settings::default();
    settings.global.locale = Some("de".to_owned());
    settings.per_profile.theme.id = "marked".to_owned();
    settings
}

/// The text and the line of an utterance of a message, a role and a spelling
/// error, as `renderer` hands it on.
fn said(renderer: &Renderer) -> (String, serde_json::Value) {
    let segments = vec![
        UtteranceSegment::new(SegmentContent::Message(Message::NoCaret)),
        UtteranceSegment::new(SegmentContent::Role(Role::List)),
        UtteranceSegment::new(SegmentContent::Format(TextFormat::SpellingError)),
    ];
    let rendering = Rendering {
        loudness: SoundVolume::new(40),
        ..Rendering::fixture()
    };
    let said = (KeySeq::new(3), TRACE);
    let handed = renderer.say(CallerUtteranceId::FIRST, segments, rendering, said);
    let handed = handed.expect("it has words");
    let text = handed.sequence.text();
    let said = FromCore::Say(Box::new(Say {
        handed,
        measured: None,
    }));
    let line = serde_json::to_value(said).expect("plain data");
    (text, line)
}

/// The words of the locale folder's language, with English for the message it
/// lacks, and the theme's own sound, are what the renderer hands on, and its
/// line names the sound by its file's bytes, at the volume given.
#[test]
fn a_renderer_speaks_the_folders_language_and_theme() {
    let folder = folder("reads", "message-no-caret = Keine Einfügemarke\n");
    let file = folder
        .join(ConfigStore::THEMES_DIR)
        .join("marked")
        .join("ding.wav");
    wav(&file, 7);
    let renderer = Renderer::read(&mut Disk, &folder, &settings());
    let (text, line) = said(&renderer);
    assert_eq!(text, "Keine Einfügemarke list sound: spelling-error");
    let bytes = fs::read(&file).expect("the sound");
    let id = SoundId::File(verbatim_recording::recorder::hash_of(&bytes));
    assert_eq!(
        line.pointer("/Say/sequence/items/1/Sound"),
        Some(&serde_json::json!({
            "indication": "spelling-error", "sound": id, "gain": 0.4_f32
        }))
    );
    assert_eq!(
        line.pointer("/Say/utterance/segments/1/content"),
        Some(&serde_json::json!({"Role": "List"}))
    );
}

/// A sound is as loud as it is asked to be, in an utterance and of an event, in
/// a renderer read back too.
#[test]
fn a_sound_is_as_loud_as_its_rendering_says() {
    let folder = folder("follows", "message-no-caret = Kein\n");
    let sounds = folder.join(ConfigStore::SOUNDS_DIR);
    fs::create_dir(&sounds).expect("the shared sounds");
    for name in ["ding.wav", "start.wav"] {
        wav(&sounds.join(name), 7);
    }
    let gains = |renderer: &mut Renderer, loudness: i64| {
        let rendering = Rendering {
            loudness: SoundVolume::new(loudness),
            ..Rendering::fixture()
        };
        let error = SegmentContent::Format(TextFormat::SpellingError);
        let segments = vec![UtteranceSegment::new(error)];
        let said = renderer.say(
            CallerUtteranceId::FIRST,
            segments,
            rendering,
            (KeySeq::new(3), TRACE),
        );
        let said = said.expect("it has a sound");
        let [crate::driver::SpeechItem::Sound(within)] = &said.sequence.items[..] else {
            panic!("one sound: {said:?}");
        };
        let start = renderer.event(Earcon::Start, TRACE, rendering, &by());
        let start = start.sound.expect("it has a sound");
        [within.gain, start.cue().gain].map(|gain| (gain * 100.0).round())
    };
    let mut renderer = Renderer::read(&mut Disk, &folder, &settings());
    let saved = serde_json::to_string(&renderer).expect("plain data");
    let mut back: Renderer = serde_json::from_str(&saved).expect("reads back");
    for renderer in [&mut renderer, &mut back] {
        assert_eq!(gains(renderer, 70), [70.0; 2]);
        assert_eq!(gains(renderer, 0), [0.0; 2]);
    }
}

/// An utterance is told of as say-all's where its rendering says so, which is
/// what the theme's option for say-all's sounds is judged by.
#[test]
fn say_alls_reading_is_told_of_in_the_utterance_and_heard_by_the_option() {
    let folder = folder("say-all", "message-no-caret = Kein\n");
    let sounds = folder.join(ConfigStore::SOUNDS_DIR);
    fs::create_dir(&sounds).expect("the shared sounds");
    wav(&sounds.join("ding.wav"), 7);
    let renderer = Renderer::read(&mut Disk, &folder, &settings());
    for (say_all, during, text) in [
        (false, false, "sound: spelling-error"),
        (true, true, "sound: spelling-error"),
        (true, false, "spelling error"),
    ] {
        let error = SegmentContent::Format(TextFormat::SpellingError);
        let segments = vec![UtteranceSegment::new(error)];
        let options = verbatim_config::ThemeOptions {
            sounds_during_say_all: during,
            speak_sounded_indications: false,
        };
        let rendering = Rendering {
            options,
            say_all,
            ..Rendering::fixture()
        };
        let said = (KeySeq::new(3), TRACE);
        let handed = renderer.say(CallerUtteranceId::FIRST, segments, rendering, said);
        let handed = handed.expect("it is told of");
        assert_eq!(handed.utterance.say_all, say_all);
        assert_eq!(handed.text(), text);
    }
}

/// A locale that is no tag, one whose folder is missing and a theme that is
/// not installed leave English and the built-in theme, whose missing sounds are
/// spoken.
#[test]
fn what_cannot_be_read_leaves_english_and_the_default_theme() {
    let empty = TempFolder::new("speech-render-empty");
    for locale in ["not a tag", "de"] {
        let mut settings = settings();
        settings.global.locale = Some(locale.to_owned());
        let mut renderer = Renderer::read(&mut Disk, &empty, &settings);
        assert_eq!(renderer.language(), None, "{locale}");
        assert!(renderer.theme().theme().is_builtin());
        let start = renderer.event(Earcon::Start, TRACE, Rendering::fixture(), &by());
        assert_eq!(start.sound, None);
        let words = start.words.expect("it is spoken");
        assert_eq!(words.sequence.text(), "Verbatim started");
        assert_eq!(words.id(), UtteranceId::PIPELINE_FIRST);
    }
}

/// What the locale folder holds that is not used, and a language asked for
/// that is not loaded, are one warning; a folder used whole has none, and
/// neither has a renderer read back.
#[test]
fn what_the_locale_folder_holds_unused_is_one_warning() {
    let folder = folder("left-out", "message-no-caret = Kein\n");
    let read = |locale: &str| {
        let mut settings = settings();
        settings.global.locale = Some(locale.to_owned());
        verbatim_test_log::logged(|| Renderer::read(&mut Disk, &folder, &settings))
    };
    let warnings = |lines: Vec<verbatim_test_log::Line>| -> Vec<_> {
        lines
            .into_iter()
            .filter(|line| line.kind == log::LineKind::Warning && line.category == "general")
            .map(|line| line.fields)
            .collect()
    };
    assert_eq!(warnings(read("de").1), Vec::<Vec<_>>::new());
    fs::create_dir(folder.join(LOCALE_DIR).join("backup of de")).expect("a folder of no tag");
    let backup = "backup of de: its name is not a language tag";
    let (german, lines) = read("de");
    assert_eq!(warnings(lines), [[("left_out", backup.to_owned())]]);
    let french = "fr: no translation of this language is loaded, only en";
    assert_eq!(
        warnings(read("fr").1),
        [[("left_out", format!("{backup}; {french}"))]]
    );
    let saved = serde_json::to_string(&german).expect("plain data");
    let (back, lines) = verbatim_test_log::logged(|| serde_json::from_str::<Renderer>(&saved));
    assert!(back.is_ok());
    assert_eq!(warnings(lines), Vec::<Vec<_>>::new());
}

/// A renderer read back from its saved form hands on what the first would, in
/// the same language, of the same sounds and with the next number.
#[test]
fn a_renderer_read_back_renders_alike() {
    let folder = folder("saved", "message-no-caret = Keine Einfügemarke\n");
    fs::create_dir(folder.join(ConfigStore::SOUNDS_DIR)).expect("the shared sounds");
    for (at, name) in ["ding.wav", "start.wav", "exit.wav"].iter().enumerate() {
        let value = i16::try_from(at).expect("few");
        wav(&folder.join(ConfigStore::SOUNDS_DIR).join(name), value);
    }
    let mut renderer = Renderer::read(&mut Disk, &folder, &settings());
    let started = renderer.event(Earcon::Start, TRACE, Rendering::fixture(), &by());
    assert!(started.sound.is_some() && started.words.is_none());

    let saved = serde_json::to_string(&renderer).expect("plain data");
    let mut back: Renderer = serde_json::from_str(&saved).expect("reads back");
    assert_eq!(said(&back), said(&renderer));
    // Its sound, by which file it is, the default theme's missing one's words, and
    // a tone.
    for earcon in [Earcon::Exit, Earcon::Error, Earcon::Progress(40)] {
        assert_eq!(
            back.event(earcon, TRACE, Rendering::fixture(), &by()),
            renderer.event(earcon, TRACE, Rendering::fixture(), &by())
        );
    }
}

/// The disk, but that another program holds the file at this path, so that it
/// cannot be opened.
struct Held<'a>(&'a Path);

impl Misses for Held<'_> {
    type Miss = Infallible;
}

impl FilesObjects for Held<'_> {
    type Blob = Vec<u8>;
}

impl FilesApi for Held<'_> {
    fn read(&mut self, path: &Utf16) -> Result<FileRead<Vec<u8>>, Infallible> {
        if Utf16::of_path(self.0).as_ref() == Some(path) {
            // ERROR_SHARING_VIOLATION.
            return Ok(FileRead::Code(32));
        }
        Disk.read(path)
    }

    fn list(&mut self, folder: &Utf16) -> Result<FolderRead, Infallible> {
        Disk.list(folder)
    }
}

/// The shared sound plays where the theme's folder has no file of the name, a
/// folder of that name among them. A file there that cannot be read, or is no
/// sound, is the theme's own all the same: its indication is spoken.
#[test]
fn the_shared_sound_plays_only_where_the_theme_has_no_such_file() {
    let folder = folder("own-or-shared", "message-no-caret = Kein\n");
    let shared = folder.join(ConfigStore::SOUNDS_DIR);
    fs::create_dir_all(&shared).expect("the shared folder is made");
    wav(&shared.join("ding.wav"), 9);
    let own = folder
        .join(ConfigStore::THEMES_DIR)
        .join("marked")
        .join("ding.wav");
    let sounds = || {
        let (text, _) = said(&Renderer::read(&mut Disk, &folder, &settings()));
        text.contains("sound: spelling-error")
    };
    assert!(sounds(), "the theme has none");
    fs::create_dir(&own).expect("a folder of its name");
    assert!(sounds(), "a folder is no file");
    fs::remove_dir(&own).expect("it goes");
    fs::write(&own, b"no sound").expect("written");
    assert!(!sounds(), "a file that is no sound");
    wav(&own, 7);
    let held = said(&Renderer::read(&mut Held(&own), &folder, &settings())).0;
    assert!(
        !held.contains("sound: spelling-error"),
        "a file another program holds"
    );
    assert!(sounds(), "the theme's own");
}

/// An event the theme turns off has no sound and no words, though it has both to give.
#[test]
fn an_event_the_theme_turns_off_is_told_by_nothing() {
    let mut theme = Theme::new("silent", "Silent");
    let mut setting = Indication::Exit.default_setting();
    setting.report = Presentation::Off;
    theme.indications.insert(Indication::Exit, setting);
    let theme = ActiveTheme::new(theme, |_| Some(Sound::tone(440, 1)));
    let exit = Renderer::new(theme, None).event(Earcon::Exit, TRACE, Rendering::fixture(), &by());
    assert!(exit.sound.is_none() && exit.words.is_none(), "{exit:?}");
}
