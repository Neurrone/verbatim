//! The settings dialog's messages: what it is shown, and what becomes of each
//! change it sends.

use std::num::NonZeroU64;

use verbatim_model::synth::{SettingDescriptor, SettingId, SettingValue};
use verbatim_protocol::peer::NonEmpty;
use verbatim_settings::ConfigValue::{self, Flag, Integer};
use verbatim_settings::dialog::{
    Change, ChangeNumber, FromDialog, How, Owner, PageId, SettingAt, Words,
};
use verbatim_settings::{Settings, SpeechConfig};

use super::rig::{Did, Rig, Synthesizer};
use super::speech_settings::{AT_START, answer, answered, asks, but, runs, starting};
use crate::Input;
use crate::machinery::pump::PUMP_MAX_DELAY;

/// What the dialog says, and what its job does in the queue's next round.
fn says(rig: &mut Rig, said: FromDialog) -> Did {
    rig.step(Input::Dialog(said)).nothing();
    rig.pass(PUMP_MAX_DELAY)
}

fn opens(rig: &mut Rig, page: &str) -> Did {
    let (owner, name) = (Owner::Verbatim, page.to_owned());
    let page = PageId { owner, name };
    says(rig, FromDialog::Open { page })
}

fn number(number: u64) -> ChangeNumber {
    ChangeNumber(NonZeroU64::new(number).expect("counted from 1"))
}

fn changes(rig: &mut Rig, of: u64, how: How, named: &[(&str, ConfigValue)]) -> Did {
    let change = |(name, value): &(&str, ConfigValue)| Change {
        setting: SettingAt::own(*name),
        value: value.clone(),
    };
    let changes = named.iter().map(change).collect();
    let number = number(of);
    says(
        rig,
        FromDialog::Change {
            number,
            changes,
            how,
        },
    )
}

fn keeps(rig: &mut Rig, of: u64, named: &[(&str, ConfigValue)]) -> Did {
    changes(rig, of, How::Keep, named)
}

/// The saver's word on what `keeps` waited for.
fn saver_says(rig: &mut Rig, keeps: &[u64], written: bool) -> Did {
    let keeps = keeps.iter().map(|keep| number(*keep)).collect();
    let keeps = NonEmpty::new(keeps).expect("one waited");
    rig.step(Input::Saved { keeps, written })
}

fn file(rig: &mut Rig) -> Settings {
    rig.read(|core| core.settings.file().clone())
}

/// What the dialog was last told to show of `name`.
fn shown(rig: &Rig, name: &str) -> Option<ConfigValue> {
    let shown = rig.dialog.as_ref().expect("told");
    let mut values = shown.values.iter();
    let of = values.find(|(setting, _)| *setting == SettingAt::own(name));
    of.map(|(_, value)| value.clone())
}

/// An open shows the page with everything in use: the file's values, the
/// synthesizers Core knows, and the one that runs, with each of its settings as
/// speech described it, at the value a command reads, the asked one too.
#[test]
fn an_open_shows_the_page_with_all_that_is_in_use() {
    let mut rig = runs(None, &[], &AT_START);
    asks(&mut rig, "rate", "55");
    assert_eq!(opens(&mut rig, "audio"), ["dialog show audio"]);
    assert_eq!(shown(&rig, "audio.sound_volume"), Some(Integer(100)));
    let speaks = shown(&rig, "speech.synthesizer");
    assert_eq!(speaks, Some(ConfigValue::Text("espeak".to_owned())));
    let told = rig.dialog.as_ref().expect("told");
    let [(listed, choices)] = &told.choices[..] else {
        panic!("{:?}", told.choices);
    };
    assert_eq!(*listed, SettingAt::synthesizer());
    let choices = choices
        .iter()
        .map(|choice| (choice.value.as_str(), &choice.label));
    let label = |id: &'static str| Words::Message(id.into());
    assert_eq!(
        choices.collect::<Vec<_>>(),
        [
            ("espeak", &label("synth-name-espeak")),
            ("onecore", &label("synth-name-onecore")),
        ]
    );
    let running = told.synthesizer.as_ref().expect("one runs");
    assert_eq!(running.synthesizer.0, "espeak");
    let ids = running
        .settings
        .iter()
        .map(|setting| setting.id().0.as_str());
    assert_eq!(ids.collect::<Vec<_>>(), AT_START.map(|(id, _)| id));
    let rate = SettingDescriptor::standard_numeric("rate", "setting-number");
    assert!(running.settings.contains(&rate));
    let value = |id, value| (SettingId::new(id), value);
    assert!(
        running
            .values
            .contains(&value("rate", SettingValue::Number(55)))
    );
    assert!(
        running
            .values
            .contains(&value("pitch", SettingValue::Number(50)))
    );
}

/// A synthesizer that only the user's file names is one of the list, by its id.
#[test]
fn a_synthesizer_verbatim_lacks_is_listed_by_its_id() {
    let speech = SpeechConfig {
        synthesizer: Some("gone".to_owned()),
        ..SpeechConfig::default()
    };
    let mut rig = Rig::starting_pooled(speech);
    rig.synthesizer = Synthesizer::Awaited;
    let mut rig = rig.pool_up("apply speech gone, espeak, onecore");
    answer(&mut rig, 1, &AT_START).nothing();
    assert_eq!(opens(&mut rig, "speech"), ["dialog show speech"]);
    let told = rig.dialog.as_ref().expect("told");
    let (_, choices) = &told.choices[0];
    let [_, _, gone] = &choices[..] else {
        panic!("{choices:?}");
    };
    assert_eq!(gone.label, Words::Text("gone".to_owned()));
    // The one that runs is shown, though the file names another.
    let speaks = shown(&rig, "speech.synthesizer");
    assert_eq!(speaks, Some(ConfigValue::Text("espeak".to_owned())));
}

/// No window opens before a synthesizer runs, since it would lack its controls:
/// the page last asked for shows as one does, and no page after that.
#[test]
fn an_open_before_a_synthesizer_runs_waits_for_it() {
    let mut rig = starting(None, &[]);
    opens(&mut rig, "general").nothing();
    opens(&mut rig, "audio").nothing();
    assert_eq!(answer(&mut rig, 1, &AT_START), ["dialog show audio"]);
    let told = rig.dialog.take().expect("told");
    assert!(told.synthesizer.is_some());
    let of = asks(&mut rig, "rate", "55");
    assert_eq!(answered(&mut rig, of, &but(&[("rate", "55")])), ["save"]);
    assert!(rig.dialog.is_none());
}

/// A keep is in use and saved in one step with all its changes, and answered
/// only by the saver's word, with what is in use then.
#[test]
fn a_keep_is_answered_once_its_save_is_written() {
    let mut rig = runs(None, &[], &AT_START);
    let named = [
        ("audio.sound_volume", Integer(40)),
        ("reader.follow_caret", Flag(false)),
    ];
    assert_eq!(keeps(&mut rig, 1, &named), ["save for 1"]);
    let mut expected = Settings::for_e2e("espeak");
    expected.speech = file(&mut rig).speech;
    expected.audio.sound_volume = verbatim_settings::SoundVolume::new(40);
    expected.reader.follow_caret = false;
    assert_eq!(rig.saved, [expected.clone()]);
    assert_eq!(file(&mut rig), expected);
    assert_eq!(saver_says(&mut rig, &[1], true), ["dialog answer 1"]);
    assert_eq!(shown(&rig, "audio.sound_volume"), Some(Integer(40)));
}

/// A failed save is told of; what was kept is in use, and the next keep, though
/// it names nothing, saves again.
#[test]
fn a_keep_whose_save_failed_is_told_so_and_the_next_tries_again() {
    let mut rig = runs(None, &[], &AT_START);
    let named = [("audio.sound_volume", Integer(40))];
    assert_eq!(keeps(&mut rig, 1, &named), ["save for 1"]);
    let failed = saver_says(&mut rig, &[1], false);
    assert_eq!(failed, ["dialog answer 1, not saved"]);
    assert_eq!(shown(&rig, "audio.sound_volume"), Some(Integer(40)));
    assert_eq!(keeps(&mut rig, 2, &[]), ["save for 2"]);
    let [first, second] = &rig.saved[..] else {
        panic!("{:?}", rig.saved);
    };
    assert_eq!(first, second);
}

/// One write may have been waited for by several: each is answered, once.
#[test]
fn every_keep_that_one_write_covers_is_answered() {
    let mut rig = runs(None, &[], &AT_START);
    for (of, volume) in [(1, 40), (2, 50), (3, 60)] {
        let named = [("audio.sound_volume", Integer(volume))];
        assert_eq!(keeps(&mut rig, of, &named), [format!("save for {of}")]);
    }
    let answers = ["dialog answer 1", "dialog answer 2", "dialog answer 3"];
    assert_eq!(saver_says(&mut rig, &[1, 2, 3], true), answers);
}

/// With one bad value nothing is taken or saved, and the answer comes at once and
/// names what is wrong alone.
#[test]
fn a_keep_with_one_bad_value_takes_nothing() {
    let mut rig = runs(None, &[], &AT_START);
    let before = file(&mut rig);
    let good = ("reader.follow_caret", Flag(false));
    for (bad, problem) in [
        (
            ("audio.sound_volume", Integer(101)),
            "not allowed audio.sound_volume",
        ),
        (
            ("reader.follow", Flag(true)),
            "no such setting reader.follow",
        ),
    ] {
        let did = keeps(&mut rig, 1, &[good.clone(), bad]);
        assert_eq!(did, [format!("dialog answer 1, {problem}")]);
        assert_eq!(rig.decided(), [format!("refused change 1: {problem}")]);
        assert_eq!(file(&mut rig), before);
        assert_eq!(rig.saved, []);
    }
}

/// A volume of sounds that is kept is the one the next sound is played at, with no
/// word to whoever renders.
#[test]
fn the_next_sound_is_played_at_a_volume_just_kept() {
    let mut rig = runs(None, &[], &AT_START);
    let did = keeps(&mut rig, 1, &[("audio.sound_volume", Integer(35))]);
    assert_eq!(did, ["save for 1"]);
    assert_eq!(rig.step(Input::ErrorLogged(None)), ["play Error"]);
    let sound = rig.renderings.pop().expect("the error sound");
    assert_eq!(sound.loudness.get(), 35);
}

/// The file never takes a synthesizer, a setting of one or an audio device that
/// has not run, whatever the dialog sends.
#[test]
fn what_has_to_run_first_is_not_kept_untried() {
    let mut rig = runs(None, &[], &AT_START);
    let before = file(&mut rig);
    let text = |text: &str| ConfigValue::Text(text.to_owned());
    for (named, problem) in [
        (("speech.synthesizer", text("onecore")), "not running"),
        (("audio.output_device", text("speakers")), "not running"),
        (
            ("speech.synth_settings.espeak.rate", Integer(60)),
            "not allowed",
        ),
    ] {
        let name = named.0;
        let good = ("reader.follow_caret", Flag(false));
        let did = keeps(&mut rig, 1, &[good, named]);
        assert_eq!(did, [format!("dialog answer 1, {problem} {name}")]);
        assert_eq!(file(&mut rig), before);
    }
    assert_eq!(rig.saved, []);
    let misrouted = "misrouted speech.synth_settings.espeak.rate Keep".to_owned();
    assert!(rig.decided().contains(&misrouted));
}

/// Nothing can be tried yet: a synthesizer's setting cannot be changed now, and
/// any other is never tried. A cancel has nothing to undo, and no answer.
#[test]
fn a_try_is_refused_and_a_cancel_does_nothing() {
    let mut rig = runs(None, &[], &AT_START);
    let before = file(&mut rig);
    for (name, problem) in [
        ("speech.synth_settings.espeak.rate", "not running"),
        ("reader.follow_caret", "not allowed"),
        ("reader.follow", "no such setting"),
    ] {
        let did = changes(&mut rig, 4, How::Try, &[(name, Integer(1))]);
        assert_eq!(did, [format!("dialog answer 4, {problem} {name}")]);
    }
    let refused = [
        "refused change 4: not running speech.synth_settings.espeak.rate",
        "misrouted reader.follow_caret Try",
        "refused change 4: not allowed reader.follow_caret",
        "refused change 4: no such setting reader.follow",
    ];
    assert_eq!(rig.decided(), refused);
    says(&mut rig, FromDialog::Cancel).nothing();
    assert_eq!((file(&mut rig), &rig.saved[..]), (before, &[][..]));
}
