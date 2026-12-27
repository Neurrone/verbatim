//! The page over a host and a themes folder of the test's own.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use verbatim_model::{Role, SegmentContent, UtteranceSegment};

use super::preview::preview_of;
use super::*;

/// Each theme error with no parser's error in it is worded through
/// Fluent in the English its diagnostic text has.
#[test]
fn theme_error_text_is_worded_for_every_variant() {
    let path = std::path::PathBuf::from("t.wav");
    for error in [
        ThemeError::Io(path.clone(), std::io::Error::other("refused")),
        ThemeError::InvalidId("A".into()),
        ThemeError::Builtin,
        ThemeError::AlreadyExists("a".into()),
        ThemeError::NotFound("a".into()),
        ThemeError::NotAWav(path.clone()),
        ThemeError::Package(path, "bad".into()),
    ] {
        assert_eq!(theme_error_text(&error), error.to_string());
    }
}

/// A host over temporary folders that records what it was asked to do.
struct FakeHost {
    themes_dir: PathBuf,
    sounds_dir: PathBuf,
    configured: Mutex<(String, PageSettings)>,
    activated: Mutex<Vec<(Theme, PageSettings)>>,
    settings: Mutex<Vec<PageSettings>>,
    played: AtomicU32,
    /// The gain of each sound played.
    gains: Mutex<Vec<f32>>,
    voice_volume: Mutex<Option<SoundVolume>>,
    spoken: Mutex<Vec<Utterance>>,
    events: Mutex<Vec<Earcon>>,
    /// The folder of the test's own both folders are in.
    _root: verbatim_test_temp::TempFolder,
}

/// The page's settings with nothing changed.
fn unchanged() -> PageSettings {
    PageSettings {
        options: ThemeOptions::default(),
        sounds: SoundSettings::default(),
    }
}

impl FakeHost {
    fn new(name: &str) -> Arc<Self> {
        let root = verbatim_test_temp::TempFolder::new(&format!("gui-theme-panel-{name}"));
        let sounds_dir = root.join("sounds");
        std::fs::create_dir(&sounds_dir).expect("create the sounds folder");
        write_wav(&sounds_dir.join("textError.wav"));
        write_wav(&sounds_dir.join("start.wav"));
        Arc::new(Self {
            themes_dir: root.join("themes"),
            sounds_dir,
            configured: Mutex::new((Theme::DEFAULT_ID.to_owned(), unchanged())),
            activated: Mutex::new(Vec::new()),
            settings: Mutex::new(Vec::new()),
            played: AtomicU32::new(0),
            gains: Mutex::new(Vec::new()),
            voice_volume: Mutex::new(None),
            spoken: Mutex::new(Vec::new()),
            events: Mutex::new(Vec::new()),
            _root: root,
        })
    }

    fn last_activated(&self) -> (Theme, PageSettings) {
        self.activated
            .lock()
            .unwrap()
            .last()
            .cloned()
            .expect("a theme was activated")
    }
}

fn write_wav(path: &Path) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 8_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).expect("create the WAV");
    writer.write_sample(1_000_i16).expect("write a sample");
    writer.finalize().expect("finish the WAV");
}

impl ThemeHost for FakeHost {
    fn themes_dir(&self) -> PathBuf {
        self.themes_dir.clone()
    }
    fn sounds_dir(&self) -> PathBuf {
        self.sounds_dir.clone()
    }
    fn configured(&self) -> (String, PageSettings) {
        self.configured.lock().unwrap().clone()
    }
    fn activate(&self, theme: &LoadedTheme, settings: PageSettings) {
        self.activated
            .lock()
            .unwrap()
            .push((theme.theme.clone(), settings));
    }
    fn set_settings(&self, settings: PageSettings) {
        self.settings.lock().unwrap().push(settings);
    }
    fn persist(&self, id: &str, settings: PageSettings) {
        *self.configured.lock().unwrap() = (id.to_owned(), settings);
    }
    fn voice_volume(&self) -> Option<SoundVolume> {
        *self.voice_volume.lock().unwrap()
    }
    fn play(&self, _sound: &Sound, gain: f32) {
        self.gains.lock().unwrap().push(gain);
        self.played.fetch_add(1, Ordering::Relaxed);
    }
    fn speak(&self, utterance: Utterance) {
        self.spoken.lock().unwrap().push(utterance);
    }
    fn begin_trace(&self) -> TraceId {
        "core-1:1".parse().expect("a trace id")
    }
    fn play_earcon(&self, earcon: Earcon, _: TraceId) {
        self.events.lock().unwrap().push(earcon);
    }
}

fn catalogue_index(indication: Indication) -> usize {
    Indication::catalogue()
        .iter()
        .position(|entry| *entry == indication)
        .expect("in the catalogue")
}

const LINK: Indication = Indication::Role(Role::Link);

/// The label of `indication` in the tree.
fn label_of(panel: &ThemePanel, indication: Indication) -> String {
    let index = catalogue_index(indication);
    panel
        .tree()
        .into_iter()
        .flat_map(|category| category.items)
        .find(|item| item.indication == index)
        .map(|item| item.label)
        .expect("listed in the tree")
}

/// A panel whose selected theme is a user theme named "Mine", with the
/// link selected.
fn with_user_theme(host: &Arc<FakeHost>) -> ThemePanel {
    let mut panel = ThemePanel::open(Arc::clone(host) as Arc<dyn ThemeHost>);
    assert_eq!(panel.new_theme("Mine"), "");
    panel.select(Some(catalogue_index(LINK)));
    panel
}

#[test]
fn the_page_lists_the_default_theme_first_and_selects_the_configured_one() {
    let host = FakeHost::new("open");
    let panel = ThemePanel::open(Arc::clone(&host) as Arc<dyn ThemeHost>);
    let page = panel.page();
    assert_eq!(page.themes, [verbatim_i18n::theme_default_name()]);
    assert_eq!(page.selected, 0);
    assert!(!page.can_rename && !page.can_remove, "the built-in theme");
    assert_eq!(
        page.description,
        "Matches NVDA's speech and sounds.\n\
             No problems found."
    );
    assert_eq!(page.volume, 100);
    assert!(page.say_all && !page.speak_sounded);
    assert!(
        host.activated.lock().unwrap().is_empty(),
        "opening the page changes nothing"
    );
}

#[test]
fn the_tree_lists_each_category_and_names_each_setting() {
    let host = FakeHost::new("tree");
    let mut panel = ThemePanel::open(Arc::clone(&host) as Arc<dyn ThemeHost>);
    let tree = panel.tree();
    assert_eq!(tree.len(), IndicationCategory::ALL.len());
    assert_eq!(
        tree.iter()
            .map(|category| category.items.len())
            .sum::<usize>(),
        Indication::catalogue().len()
    );
    assert_eq!(label_of(&panel, LINK), "link: speech");
    assert_eq!(
        label_of(&panel, Indication::SpellingError),
        "spelling error: speech and sound (textError.wav)"
    );
    panel.set_filter("SPELLING");
    let filtered = panel.tree();
    assert_eq!(filtered.len(), 1, "only text formatting has a match");
    assert_eq!(filtered[0].items.len(), 1);
}

#[test]
fn a_change_to_the_built_in_theme_is_made_in_a_new_theme_once_named() {
    let host = FakeHost::new("copy");
    let mut panel = ThemePanel::open(Arc::clone(&host) as Arc<dyn ThemeHost>);
    panel.select(Some(catalogue_index(LINK)));
    let sound = Presentation::ALL
        .iter()
        .position(|presentation| *presentation == Presentation::Sound)
        .unwrap();
    let edit = panel.set_report(sound);
    assert!(edit.needs_name, "the built-in theme cannot be changed");
    assert!(host.activated.lock().unwrap().is_empty());

    let edit = panel.named("Sounds", false);
    assert!(!edit.needs_name && edit.error.is_empty());
    assert_eq!(panel.page().themes.len(), 1, "cancelled: no theme made");

    panel.set_report(sound);
    let edit = panel.named("Sounds", true);
    assert!(edit.error.is_empty(), "{}", edit.error);
    let page = panel.page();
    assert_eq!(
        page.themes[usize::try_from(page.selected).unwrap()],
        "Sounds"
    );
    assert!(page.can_rename);
    let (active, _) = host.last_activated();
    assert_eq!(active.name, "Sounds");
    assert_eq!(active.setting(LINK).report, Presentation::Sound);
    assert_eq!(label_of(&panel, LINK), "link: sound, changed");
}

#[test]
fn the_controls_follow_the_setting() {
    let host = FakeHost::new("controls");
    let mut panel = with_user_theme(&host);
    let controls = panel.controls();
    assert_eq!(controls.report, 1, "speech");
    assert!(!controls.sound_enabled, "speech plays no sound");
    assert!(controls.words_enabled && controls.voice_enabled);
    assert!(!controls.reset_enabled, "nothing changed yet");
    assert_eq!(controls.sound_options[0], "none");
    assert_eq!(
        usize::try_from(controls.sound_browse).unwrap(),
        controls.sound_options.len() - 1
    );

    panel.set_report(2);
    let controls = panel.controls();
    assert!(controls.sound_enabled);
    assert!(
        !controls.words_enabled && !controls.voice_enabled,
        "a sound alone is not spoken"
    );
    assert!(controls.reset_enabled);

    let start = controls
        .sound_options
        .iter()
        .position(|option| option == "start.wav")
        .expect("the shared sounds are offered");
    assert_eq!(panel.set_sound(start).error, "");
    assert_eq!(
        host.last_activated().0.setting(LINK).sound,
        Some(SoundSource::File("start.wav".to_owned()))
    );
    assert_eq!(
        host.played.load(Ordering::Relaxed),
        1,
        "choosing a sound plays it"
    );

    panel.reset();
    assert_eq!(
        host.last_activated().0.setting(LINK),
        LINK.default_setting()
    );
    assert!(!panel.controls().reset_enabled);
}

#[test]
fn apply_saves_the_theme_and_the_choice_and_cancel_restores_them() {
    let host = FakeHost::new("apply");
    let mut panel = with_user_theme(&host);
    panel.set_report(0);
    panel.set_volume(40);
    assert_eq!(panel.apply(), Ok(()));
    let (id, settings) = host.configured();
    assert_eq!(id, "mine");
    assert_eq!(settings.sounds.volume.get(), 40);
    let saved = themes::find_theme(&mut Disk, &host.themes_dir, "mine").unwrap();
    assert_eq!(saved.theme.setting(LINK).report, Presentation::Off);

    // Later changes, cancelled, are undone, live and on disk.
    panel.choose(0);
    panel.set_volume(10);
    panel.set_say_all(false);
    panel.cancel();
    let (active, settings) = host.last_activated();
    assert_eq!(active.id, "mine");
    assert!(settings.options.sounds_during_say_all);
    assert_eq!(settings.sounds.volume.get(), 40);
    assert_eq!(panel.page().themes[1], "Mine");
}

/// The slider's sample and an indication's sound play as loud as the voice
/// where sounds follow it, and as the slider says where they do not, or the
/// voice has no volume.
#[test]
fn previews_follow_the_voice_as_sounds_do() {
    for (follows_voice, voice, heard) in [
        (true, Some(30), 30.0),
        (true, None, 70.0),
        (false, Some(30), 70.0),
    ] {
        let host = FakeHost::new("follows");
        *host.voice_volume.lock().unwrap() = voice.map(SoundVolume::new);
        host.configured.lock().unwrap().1.sounds.follows_voice = follows_voice;
        let mut panel = with_user_theme(&host);
        panel.set_volume(70);
        panel.select(Some(catalogue_index(Indication::Start)));
        panel.play_sound();
        let gains = host.gains.lock().unwrap();
        let percent: Vec<f32> = gains.iter().map(|gain| (gain * 100.0).round()).collect();
        assert_eq!(percent, [heard; 2], "{follows_voice} {voice:?}");
    }
}

/// A configured theme that is not installed is listed as such after
/// the installed ones and selected; Apply keeps it as the
/// configuration's choice until the user chooses another.
#[test]
fn a_configured_theme_not_installed_is_listed_and_kept_until_another_is_chosen() {
    let host = FakeHost::new("missing");
    host.configured.lock().unwrap().0 = "gone".to_owned();
    let mut panel = ThemePanel::open(Arc::clone(&host) as Arc<dyn ThemeHost>);
    let page = panel.page();
    assert_eq!(page.themes, ["Default", "gone (not installed)"]);
    assert_eq!(page.selected, 1);
    assert_eq!(
        page.description,
        "The configured theme gone is not installed, so the default theme is used in its place.\n\
             Matches NVDA's speech and sounds.\n\
             No problems found."
    );
    assert!(!page.can_rename && !page.can_remove);

    panel.set_volume(40);
    assert_eq!(panel.apply(), Ok(()));
    let (id, settings) = host.configured();
    assert_eq!(id, "gone", "the configured theme is kept");
    assert_eq!(settings.sounds.volume.get(), 40);
    assert_eq!(panel.page().selected, 1);

    panel.choose(0);
    assert_eq!(panel.apply(), Ok(()));
    assert_eq!(host.configured().0, Theme::DEFAULT_ID, "the user's choice");
    assert_eq!(panel.page().themes, ["Default"]);
}

/// A theme whose save fails is reported, and its edit stays on the
/// page, unsaved, until a later Apply saves it.
#[test]
fn a_failed_theme_save_is_reported_and_keeps_the_edit() {
    let host = FakeHost::new("save-fails");
    let mut panel = with_user_theme(&host);
    panel.set_report(0);
    // The manifest's temporary file cannot be written over a folder.
    let blocker = host.themes_dir.join("mine").join("theme.toml.tmp");
    std::fs::create_dir(&blocker).expect("block the save");
    // The system's own wording for writing a file over a folder.
    let refused = std::fs::write(&blocker, b"").expect_err("a folder is not a file");
    assert_eq!(
        panel.apply(),
        Err(format!(
            "Failed to save theme\ntheme I/O error at {}: {refused}",
            blocker.display()
        ))
    );
    assert_eq!(
        label_of(&panel, LINK),
        "link: off, changed",
        "the edit stays"
    );
    let saved = themes::find_theme(&mut Disk, &host.themes_dir, "mine").unwrap();
    assert_eq!(saved.theme.setting(LINK).report, Presentation::Speech);

    std::fs::remove_dir(&blocker).expect("unblock the save");
    assert_eq!(panel.apply(), Ok(()));
    let saved = themes::find_theme(&mut Disk, &host.themes_dir, "mine").unwrap();
    assert_eq!(saved.theme.setting(LINK).report, Presentation::Off);
}

/// The sound chosen is the one the controls showed at that index, even
/// when the sounds folder changed since.
#[test]
fn a_sound_is_chosen_from_the_list_the_controls_showed() {
    let host = FakeHost::new("sound-list");
    let mut panel = with_user_theme(&host);
    panel.set_report(2);
    let controls = panel.controls();
    let start = controls
        .sound_options
        .iter()
        .position(|option| option == "start.wav")
        .expect("the shared sounds are offered");
    write_wav(&host.sounds_dir.join("added.wav"));
    assert_eq!(panel.set_sound(start).error, "");
    assert_eq!(
        host.last_activated().0.setting(LINK).sound,
        Some(SoundSource::File("start.wav".to_owned()))
    );
}

#[test]
fn the_configured_theme_cannot_be_removed_and_another_can() {
    let host = FakeHost::new("remove");
    let mut panel = with_user_theme(&host);
    assert_eq!(panel.apply(), Ok(()));
    assert!(!panel.page().can_remove);
    assert_eq!(
        panel.remove(),
        "The configuration uses Mine, so it cannot be removed.",
        "the configured theme stays"
    );

    assert_eq!(panel.new_theme("Other"), "");
    assert!(panel.page().can_remove);
    assert_eq!(panel.remove(), "");
    let page = panel.page();
    assert_eq!(page.themes.len(), 2, "the default and Mine remain");
    assert_eq!(page.selected, 0, "the default theme is selected");
}

#[test]
fn rename_export_and_import_act_on_the_themes_folder() {
    let host = FakeHost::new("files");
    let mut panel = with_user_theme(&host);
    assert_eq!(panel.rename("Renamed"), "");
    assert_eq!(panel.page().themes, ["Default", "Renamed"]);
    let package = host.themes_dir.with_file_name("mine.zip");
    assert_eq!(panel.export(&package), "");
    panel.choose(0);
    panel.cancel();
    assert_eq!(panel.page().themes.len(), 2);
    assert_eq!(
        panel.import(&package),
        "a theme with the id `mine` is installed",
        "the id is taken"
    );
    themes::remove_theme(&mut Disk, &host.themes_dir, "mine").unwrap();
    assert_eq!(panel.import(&package), "");
    let page = panel.page();
    assert_eq!(
        page.themes[usize::try_from(page.selected).unwrap()],
        "Renamed"
    );
}

#[test]
fn preview_speaks_a_sample_and_reports_an_event() {
    let host = FakeHost::new("preview");
    let mut panel = ThemePanel::open(Arc::clone(&host) as Arc<dyn ThemeHost>);
    panel.select(Some(catalogue_index(LINK)));
    panel.preview();
    let spoken: Vec<Vec<UtteranceSegment>> = host
        .spoken
        .lock()
        .unwrap()
        .iter()
        .map(|utterance| utterance.segments.clone())
        .collect();
    assert_eq!(
        spoken,
        [vec![
            UtteranceSegment::label("Sample"),
            UtteranceSegment::new(SegmentContent::Role(Role::Link)),
        ]]
    );
    panel.select(Some(catalogue_index(Indication::Exit)));
    panel.preview();
    assert_eq!(*host.events.lock().unwrap(), [Earcon::Exit]);
}

/// What `indication` previews as: an event its own sound, and the rest
/// spoken, a role or state after a sample label, text formatting around
/// a sample text.
fn expected_preview(indication: Indication) -> String {
    let segment =
        |content: &str| format!("UtteranceSegment {{ content: {content}, language: None }}");
    let speech = |contents: &[&str]| {
        let segments: Vec<String> = contents.iter().map(|content| segment(content)).collect();
        format!("Speech([{}])", segments.join(", "))
    };
    let label = "Label(\"Sample\")";
    let text = "Text(\"Sample\")";
    let around = |on: &str, off: &str| speech(&[on, text, off]);
    let before = |on: &str| speech(&[on, text]);
    if indication.category() == IndicationCategory::Events {
        return match indication {
            Indication::Progress => "Event(Progress(50))".to_owned(),
            other @ (Indication::Role(_)
            | Indication::State(_)
            | Indication::NegatedState(_)
            | Indication::Description
            | Indication::Shortcut
            | Indication::Position
            | Indication::Level
            | Indication::CellCoordinates
            | Indication::SpellingError
            | Indication::GrammarError
            | Indication::FontName
            | Indication::FontSize
            | Indication::Color
            | Indication::BackgroundColor
            | Indication::FontAttributes
            | Indication::Strikethrough
            | Indication::UnderlineStyle
            | Indication::BulletStyle
            | Indication::Link
            | Indication::Capital
            | Indication::Blank
            | Indication::SkippedLines
            | Indication::AppNotResponding
            | Indication::Start
            | Indication::Exit
            | Indication::Error
            | Indication::BrowseMode
            | Indication::FocusMode
            | Indication::SuggestionsOpened
            | Indication::SuggestionsClosed) => format!("Event({other:?})"),
        };
    }
    match indication {
        Indication::Role(_) | Indication::State(_) | Indication::NegatedState(_) => {
            speech(&[label, &format!("{indication:?}")])
        }
        Indication::Description => speech(&[label, "Description(\"a sample description\")"]),
        Indication::Shortcut => speech(&[label, "Shortcut(\"Alt+S\")"]),
        Indication::Position => speech(&[label, "Position { position: 2, set_size: Some(5) }"]),
        Indication::Level => speech(&[label, "Level(2)"]),
        Indication::CellCoordinates => speech(&[label, "Row(3)", "Column(2)"]),
        Indication::SpellingError => around("Format(SpellingError)", "Format(NotSpellingError)"),
        Indication::GrammarError => around("Format(GrammarError)", "Format(NotGrammarError)"),
        Indication::FontName => before("Format(FontName(\"Arial\"))"),
        Indication::FontSize => before("Format(FontSize(\"12 point\"))"),
        Indication::Color => before("Format(Color(\"dark red\"))"),
        Indication::BackgroundColor => before("Format(BackgroundColor(\"dark red\"))"),
        Indication::FontAttributes => around("Format(Bold)", "Format(NotBold)"),
        Indication::Strikethrough => around(
            "Format(Strikethrough(Single))",
            "Format(Strikethrough(None))",
        ),
        Indication::UnderlineStyle => around(
            "Format(UnderlineStyle(Double))",
            "Format(UnderlineStyle(None))",
        ),
        Indication::BulletStyle => before("Format(Bullet(FilledRound))"),
        Indication::Link => around("Format(Link)", "Format(NotLink)"),
        Indication::Capital => speech(&["SpelledCapital(\"A\")"]),
        Indication::Blank => speech(&["Message(Blank)"]),
        Indication::SkippedLines => speech(&["Phrase(SkippedLines(12))"]),
        other @ (Indication::AppNotResponding
        | Indication::Start
        | Indication::Exit
        | Indication::Error
        | Indication::BrowseMode
        | Indication::FocusMode
        | Indication::SuggestionsOpened
        | Indication::SuggestionsClosed
        | Indication::Progress) => panic!("{other:?} has no preview written here"),
    }
}

#[test]
fn every_event_previews_as_itself_and_everything_else_speaks() {
    for indication in Indication::catalogue() {
        let preview = format!("{:?}", preview_of(indication));
        assert_eq!(preview, expected_preview(indication), "{indication:?}");
    }
}
