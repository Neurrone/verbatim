use std::num::NonZeroU64;

use verbatim_model::{Bounded, KeyboardLayout, ModifierKeys};

use super::*;
use crate::dialog::ExtensionId;
use crate::{PitchChange, SpellingConfig, VerbatimKeys};

fn change(name: &str, value: impl Into<Given>) -> Change {
    let Given(value) = value.into();
    Change {
        setting: SettingAt::own(name),
        value,
    }
}

/// A value as a test writes it.
struct Given(ConfigValue);

impl From<bool> for Given {
    fn from(flag: bool) -> Self {
        Self(ConfigValue::Flag(flag))
    }
}

impl From<i64> for Given {
    fn from(number: i64) -> Self {
        Self(ConfigValue::Integer(number))
    }
}

impl From<&str> for Given {
    fn from(text: &str) -> Self {
        Self(ConfigValue::Text(text.to_owned()))
    }
}

fn not_allowed(name: &str) -> Problem {
    Problem::NotAllowed(SettingAt::own(name))
}

/// The dialog is shown the setting of each control, once and at the value in use,
/// and no setting without one.
#[test]
fn the_setting_of_each_control_is_shown_and_no_other() {
    let shown = Settings::default().shown("espeak");
    let mut names: Vec<String> = shown.iter().map(|(at, _)| at.name.clone()).collect();
    let windows = windows(&SynthId::new("espeak"));
    let controls = windows.iter().flat_map(Page::controls);
    let mut expected: Vec<String> = controls.map(|one| one.setting.name.clone()).collect();
    names.sort();
    expected.sort();
    // Two windows show the synthesizer in use.
    expected.dedup();
    assert_eq!(names, expected);
    let in_use = Settings::default().in_use("espeak");
    assert!(shown.iter().all(|one| in_use.contains(one)), "{shown:?}");
}

/// Every key of the file has a value in use, but for the two that have none in a
/// file with nothing changed, and each is one that can be kept, which changes
/// nothing in use.
#[test]
fn every_setting_is_in_use_by_its_name_at_a_value_it_takes() {
    let file = Settings::default();
    let in_use = file.in_use("my.synth");
    let names: Vec<&str> = in_use.iter().map(|(at, _)| at.name.as_str()).collect();
    let keys = SETTINGS
        .iter()
        .map(|(key, _)| key.replace(MANY, "my.synth"));
    let keys: Vec<String> = keys
        .filter(|key| !["locale", OF_SYNTHESIZERS].contains(&key.as_str()))
        .collect();
    assert_eq!(names, keys);
    for (setting, value) in in_use.clone() {
        let kept = file.with(&[Change { setting, value }]);
        assert_eq!(kept.map(|file| file.in_use("my.synth")), Ok(in_use.clone()));
    }
}

/// What is in use is a value its setting can have, whatever the file holds.
#[test]
fn for_a_value_the_file_has_no_use_for_another_is_in_use() {
    let mut file = Settings::default();
    file.keyboard.layout = KeyboardLayout::Laptop;
    file.audio.sound_volume = Bounded::new(500);
    file.log_level = LevelSetting::from("loud".to_owned());
    let spelling = SpellingConfig {
        capital_pitch_change: PitchChange::new(-500),
        ..SpellingConfig::default()
    };
    file.speech.spelling.insert("espeak".to_owned(), spelling);
    let in_use = file.in_use("espeak");
    for (name, value) in [
        ("audio.sound_volume", 100.into()),
        (
            "log_level",
            String::from(LevelSetting::default()).as_str().into(),
        ),
        ("speech.synthesizer", "espeak".into()),
        (
            "speech.spelling.espeak.capital_pitch_change",
            Given::from(-100),
        ),
        ("verbatim_keys.caps_lock", true.into()),
    ] {
        let Change { setting, value } = change(name, value);
        assert!(in_use.contains(&(setting, value)), "{name}: {in_use:?}");
    }
}

/// A synthesizer's id is what stands between the known start and the known end,
/// so one with dots, or one that is itself such an end, is read right.
#[test]
fn an_id_with_a_dot_names_its_own_synthesizer() {
    for id in ["my.synth", "a.say_cap_for_capitals", "."] {
        let name = format!("speech.spelling.{id}.say_cap_for_capitals");
        let file = Settings::default().with(&[change(&name, true)]).unwrap();
        let sections: Vec<&String> = file.speech.spelling.keys().collect();
        assert_eq!(sections, [id]);
        assert!(file.speech.spelling_of(id).say_cap_for_capitals);
    }
}

/// Every name that is no setting's, those of parts of one among them.
#[test]
fn a_name_of_no_setting_is_told_of() {
    let extension = SettingAt {
        owner: Owner::Extension(ExtensionId("one".to_owned())),
        name: "reader.follow_caret".to_owned(),
    };
    let names = [
        "",
        "reader",
        "follow_caret",
        "reader.follow_caret.",
        "reader.followcaret",
        "speech.synth_settingsespeak",
        "speech.spelling",
        "speech.spelling.espeak",
        "speech.spelling..say_cap_for_capitals",
        "speech.spelling.say_cap_for_capitals",
        "speech.spelling.espeak.rate",
    ];
    let names = names.map(SettingAt::own).into_iter().chain([extension]);
    for setting in names {
        assert_eq!(setting.judge(), None, "{setting:?}");
        let value = ConfigValue::Flag(true);
        let refused = Settings::default().with(&[Change {
            setting: setting.clone(),
            value,
        }]);
        assert_eq!(refused, Err(vec![Problem::NoSuchSetting(setting)]));
    }
}

/// A value of the wrong kind, of no such choice, or past each end of a number.
#[test]
fn a_value_a_setting_cannot_have_is_not_allowed() {
    for refused in [
        change("reader.follow_caret", "true"),
        change("reader.speak_typed_words", "seldom"),
        change("keyboard.layout", "round"),
        change("log_level", "loud"),
        change("audio.sound_volume", "50"),
        change("audio.sound_volume", -1),
        change("audio.sound_volume", 101),
        change("speech.spelling.espeak.capital_pitch_change", 101),
        change("speech.synth_settings", "espeak"),
        change("speech.synth_settings.espeak.rate", 50),
    ] {
        let name = refused.setting.name.clone();
        let judged = Settings::default().with(&[refused]);
        assert_eq!(judged, Err(vec![not_allowed(&name)]));
    }
}

/// One bad value has nothing taken, and each is told of, not the good ones.
#[test]
fn every_bad_value_is_told_of_and_none_is_taken() {
    let changes = [
        change("audio.sound_volume", 101),
        change("reader.follow_caret", false),
        change("reader.follow", true),
        change("audio.awake_seconds", "long"),
    ];
    let mut problems = Settings::default().with(&changes).unwrap_err();
    problems.sort_by_key(|problem| format!("{problem:?}"));
    let expected = [
        Problem::NoSuchSetting(SettingAt::own("reader.follow")),
        not_allowed("audio.awake_seconds"),
        not_allowed("audio.sound_volume"),
    ];
    let mut expected = expected.to_vec();
    expected.sort_by_key(|problem| format!("{problem:?}"));
    assert_eq!(problems, expected);
}

/// The Verbatim keys are judged as all the changes leave them, so one may take
/// another's place, and none may be the last to go.
#[test]
fn the_verbatim_keys_are_judged_together() {
    let file = Settings {
        verbatim_keys: VerbatimKeys {
            keys: KeysChoice::Chosen(ModifierKeys::new(true, false, false).unwrap()),
            share_modifier: false,
        },
        ..Settings::default()
    };
    let off = change("verbatim_keys.caps_lock", false);
    let refused = file.with(std::slice::from_ref(&off));
    assert_eq!(refused, Err(vec![not_allowed("verbatim_keys.caps_lock")]));
    let kept = file.with(&[off, change("verbatim_keys.insert", true)]);
    let keys = ModifierKeys::new(false, true, false).unwrap();
    let kept = kept.unwrap().verbatim_keys.keys;
    assert_eq!(kept, KeysChoice::Chosen(keys));
}

/// A number the file already holds beyond its range stands in no other change's
/// way, and is kept as it was written; no change at all leaves the file alike.
#[test]
fn what_no_change_names_stays_as_it_is_written() {
    let mut file = Settings::for_e2e("my.synth");
    file.audio.sound_volume = Bounded::new(500);
    assert_eq!(file.with(&[]), Ok(file.clone()));
    let kept = file.with(&[change("reader.follow_caret", false)]).unwrap();
    let mut expected = file;
    expected.reader.follow_caret = false;
    assert_eq!(kept, expected);
}

/// The numbers of changes are never 0, and a message reads back as it was.
#[test]
fn a_message_reads_back_as_it_was_written() {
    use crate::dialog::{ChangeNumber, FromDialog, How};
    let told = FromDialog::Change {
        number: ChangeNumber(NonZeroU64::MIN),
        changes: vec![change("audio.sound_volume", 5), change("theme.id", "calm")],
        how: How::Keep,
    };
    let text = serde_json::to_string(&told).unwrap();
    assert_eq!(serde_json::from_str::<FromDialog>(&text).unwrap(), told);
    let none = text.replace("\"number\":1", "\"number\":0");
    assert!(serde_json::from_str::<FromDialog>(&none).is_err());
}

/// A synthesizer's own setting is found whole by the synthesizer's id, dots and
/// all, and never as another's.
#[test]
fn a_synthesizers_own_setting_is_found_among_its_own() {
    let rate = SettingAt::own("speech.synth_settings.my.synth.rate");
    let synthesizer = SynthId::new("my.synth");
    let made = SettingAt::of_synthesizer(&synthesizer, &SettingId::new("rate"));
    assert_eq!(made, rate);
    assert_eq!(rate.among(&synthesizer), Some("rate"));
    assert_eq!(rate.among(&SynthId::new("my.syn")), None);
    assert_eq!(rate.among(&SynthId::new("espeak")), None);
    let other = SettingAt::own("speech.synthesizer");
    assert_eq!(other.among(&SynthId::new("espeak")), None);
}

/// A setting the file has for each synthesizer is another's by that one's id, and
/// no other setting is.
#[test]
fn a_setting_of_each_synthesizer_is_moved_to_another() {
    let of = |id: &str| SettingAt::own(format!("speech.spelling.{id}.say_cap_for_capitals"));
    let to = SynthId::new("onecore");
    assert_eq!(of("my.synth").moved_to(&to), Some(of("onecore")));
    assert_eq!(SettingAt::own("log_level").moved_to(&to), None);
    let rate = SettingAt::of_synthesizer(&to, &SettingId::new("rate"));
    assert_eq!(rate.moved_to(&to), None);
}
