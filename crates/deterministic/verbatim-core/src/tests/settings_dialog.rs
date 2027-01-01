//! The settings dialog's messages: what it is shown, and what becomes of each
//! change it sends.

use std::num::NonZeroU64;

use verbatim_model::synth::Setting;
use verbatim_model::{GestureId, OutputChoice, OutputDevice};
use verbatim_protocol::peer::NonEmpty;
use verbatim_settings::ConfigValue::{self, Flag, Integer};
use verbatim_settings::dialog::{
    Change, ChangeNumber, FromDialog, How, Notice, Owner, PageId, Problem, SaveFailure,
    SaveOutcome, SavingCommand, SettingAt, WaitingKeep, Words,
};
use verbatim_settings::{AwakeSeconds, Settings};

use super::rig::{Did, Rig, Synthesizer};
use super::speech_settings::{AT_START, answer, asks, runs, runs_as};
use crate::commands::{Gate, Help, Session, Sleep, UserMap, resolve_in};
use crate::machinery::commands_and_events::pump::PUMP_MAX_DELAY;
use crate::sim::Key;
use crate::{Input, KeySpeech, Posted, ReducerStart, ShellAct, ToAudio};

/// What the dialog says, and what its job does in the queue's next round.
pub(super) fn says(rig: &mut Rig, said: FromDialog) -> Did {
    rig.step(Input::Posted(Posted::Dialog(said))).nothing();
    rig.pass(PUMP_MAX_DELAY)
}

pub(super) fn opens(rig: &mut Rig, page: &str) -> Did {
    let (owner, name) = (Owner::Verbatim, page.to_owned());
    let page = PageId { owner, name };
    says(rig, FromDialog::Open { page })
}

fn number(number: u64) -> ChangeNumber {
    ChangeNumber(NonZeroU64::new(number).expect("counted from 1"))
}

pub(super) fn changes(rig: &mut Rig, of: u64, how: How, named: &[(&str, ConfigValue)]) -> Did {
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

pub(super) fn keeps(rig: &mut Rig, of: u64, named: &[(&str, ConfigValue)]) -> Did {
    changes(rig, of, How::Keep, named)
}

/// The saver's word on what `keeps` waited for.
pub(super) fn saver_says(rig: &mut Rig, keeps: &[u64], written: SaveOutcome) -> Did {
    let keeps = keeps.iter().map(|keep| WaitingKeep::Whole(number(*keep)));
    let keeps = NonEmpty::new(keeps.collect()).expect("one waited");
    rig.step(Input::Posted(Posted::Saved { keeps, written }))
}

/// The saver's word on the keep `of`, whose device could not be used.
fn saver_says_of_device(rig: &mut Rig, of: u64, written: SaveOutcome) -> Did {
    let (setting, value) = (SettingAt::output_device(), text("speakers"));
    let kept = WaitingKeep::ButDevice {
        number: number(of),
        device: Box::new(Problem::CouldNotUse(Change { setting, value })),
    };
    let keeps = NonEmpty::one(kept);
    rig.step(Input::Posted(Posted::Saved { keeps, written }))
}

pub(super) fn file(rig: &mut Rig) -> Settings {
    rig.read(|core| core.settings.file().clone())
}

/// What the dialog was last told to show of `name`.
pub(super) fn shown(rig: &Rig, name: &str) -> Option<ConfigValue> {
    let shown = rig.dialog.as_ref().expect("told");
    let mut values = shown.values.iter();
    let of = values.find(|(setting, _)| *setting == SettingAt::own(name));
    of.map(|(_, value)| value.clone())
}

/// An open shows the page with what is in use: the values of its controls, the
/// synthesizers Core knows, and the one that runs, with each of its settings as
/// speech described it, at the value a command reads, the asked one too.
#[test]
fn an_open_shows_the_page_with_all_that_is_in_use() {
    let mut rig = runs(None, &[], &AT_START);
    asks(&mut rig, "rate", "55");
    assert_eq!(opens(&mut rig, "audio"), ["dialog show audio"]);
    assert_eq!(shown(&rig, "audio.sound_volume"), Some(Integer(100)));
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
        .map(|setting| setting.which().0.as_str());
    assert_eq!(ids.collect::<Vec<_>>(), AT_START.map(|(id, _)| id));
    let number = |id, value| Setting::standard_number(id, "setting-number", value);
    assert!(running.settings.contains(&number("rate", 55)));
    assert!(running.settings.contains(&number("pitch", 50)));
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
    expected.per_profile.speech = file(&mut rig).per_profile.speech;
    expected.per_profile.audio.sound_volume = verbatim_settings::SoundVolume::new(40);
    expected.per_profile.reader.follow_caret = false;
    assert_eq!(rig.saved, [expected.clone()]);
    assert_eq!(file(&mut rig), expected);
    assert_eq!(
        saver_says(&mut rig, &[1], SaveOutcome::Written),
        ["dialog answer 1"]
    );
    assert_eq!(shown(&rig, "audio.sound_volume"), Some(Integer(40)));
}

/// A failed save is told of; what was kept is in use, and the next keep, though
/// it names nothing, saves again.
#[test]
fn a_keep_whose_save_failed_is_told_so_and_the_next_tries_again() {
    let mut rig = runs(None, &[], &AT_START);
    let named = [("audio.sound_volume", Integer(40))];
    assert_eq!(keeps(&mut rig, 1, &named), ["save for 1"]);
    let failed = saver_says(&mut rig, &[1], SaveOutcome::Failed(SaveFailure::Denied));
    assert_eq!(failed, ["dialog answer 1, not saved"]);
    assert_eq!(shown(&rig, "audio.sound_volume"), Some(Integer(40)));
    assert_eq!(keeps(&mut rig, 2, &[]), ["save for 2"]);
    let [first, second] = &rig.saved[..] else {
        panic!("{:?}", rig.saved);
    };
    assert_eq!(first, second);
}

/// A volume of sounds that is kept is the one the next sound is played at, with no
/// word to whoever renders.
#[test]
fn the_next_sound_is_played_at_a_volume_just_kept() {
    let mut rig = runs(None, &[], &AT_START);
    let did = keeps(&mut rig, 1, &[("audio.sound_volume", Integer(35))]);
    assert_eq!(did, ["save for 1"]);
    assert_eq!(
        rig.step(Input::Posted(Posted::ErrorLogged { line: None })),
        ["play Error"]
    );
    let sound = rig.renderings.pop().expect("the error sound");
    assert_eq!(sound.loudness.get(), 35);
}

/// What an act of the audio thread's shows as.
fn audio(told: ToAudio) -> String {
    format!("{:?}", ShellAct::Audio(told))
}

/// What a keep of 5 as the awake time has it do.
fn keeps_awake() -> String {
    audio(ToAudio::KeepAwake(AwakeSeconds::new(5)))
}

/// A keep that changes how long the audio device is kept awake has the audio thread
/// told, and saves it; one that leaves it as it is tells it nothing, whatever else it
/// changes.
#[test]
fn a_changed_awake_time_is_told_to_the_audio_thread_and_saved() {
    let mut rig = runs(None, &[], &AT_START);
    let awake = ("audio.awake_seconds", Integer(5));
    let did = keeps(&mut rig, 1, std::slice::from_ref(&awake));
    assert_eq!(did, [keeps_awake().as_str(), "save for 1"]);
    assert_eq!(file(&mut rig).per_profile.audio.awake_seconds.get(), 5);
    let volume = ("audio.sound_volume", Integer(40));
    assert_eq!(keeps(&mut rig, 2, &[awake, volume]), ["save for 2"]);
    let refused = [
        ("audio.awake_seconds", Integer(6)),
        ("audio.sound_volume", Integer(101)),
    ];
    let did = keeps(&mut rig, 3, &refused);
    assert_eq!(did, ["dialog answer 3, not allowed audio.sound_volume"]);
    let refused = "refused change 3: not allowed audio.sound_volume";
    assert_eq!(rig.decided(), [refused]);
}

const DEVICE: &str = "audio.output_device";
const EFFECTS: &str = "audio.skip_audio_effects";

fn text(text: &str) -> ConfigValue {
    ConfigValue::Text(text.to_owned())
}

/// The audio thread's answer to the last ask for a device, and what its job does.
pub(super) fn device_answered(rig: &mut Rig, opened: bool) -> Did {
    let request = rig.device_asked.expect("a device was asked for");
    rig.step(Input::Posted(Posted::DeviceOpened { request, opened }))
        .nothing();
    rig.pass(PUMP_MAX_DELAY)
}

/// A rig whose keep 1 names the audio device "speakers".
pub(super) fn a_device_is_out() -> Rig {
    let mut rig = runs(None, &[], &AT_START);
    let named = [
        ("audio.sound_volume", Integer(40)),
        (DEVICE, text("speakers")),
    ];
    let did = keeps(&mut rig, 1, &named);
    assert_eq!(did, ["save", r#"open device Chosen("speakers")"#]);
    rig
}

/// The audio device in effect.
fn device(rig: &mut Rig) -> String {
    file(rig).per_profile.audio.output_device.into()
}

/// The audio device each save so far wrote.
fn devices_saved(rig: &Rig) -> Vec<String> {
    let devices = rig.saved.iter();
    let devices = devices.map(|file| file.per_profile.audio.output_device.clone());
    devices.map(String::from).collect()
}

/// A keep of another audio device is saved at once without it. Only once the device
/// has opened is it in effect and saved, and the keep answered by that save.
#[test]
fn a_device_is_written_only_once_it_opened() {
    let mut rig = a_device_is_out();
    assert_eq!(rig.saved[0].per_profile.audio.sound_volume.get(), 40);
    assert_eq!(devices_saved(&rig), ["default"]);
    assert_eq!(device(&mut rig), "default");
    assert_eq!(device_answered(&mut rig, true), ["save for 1"]);
    assert_eq!(devices_saved(&rig), ["default", "speakers"]);
    assert_eq!(
        saver_says(&mut rig, &[1], SaveOutcome::Written),
        ["dialog answer 1"]
    );
    assert_eq!(device(&mut rig), "speakers");
    // It is the one in effect now, so a keep that names it asks for nothing.
    let did = keeps(&mut rig, 2, &[(DEVICE, text("speakers"))]);
    assert_eq!(did, ["save for 2"]);
}

/// A device that does not open is never written: the dialog is told so, with whether
/// the rest was saved, and the one before stays in effect, which the next keep may
/// name.
#[test]
fn a_device_that_does_not_open_is_never_written() {
    let could_not = "could not use audio.output_device Text(\"speakers\")";
    for (written, not_saved) in [
        (SaveOutcome::Written, ""),
        (SaveOutcome::Failed(SaveFailure::Denied), ", not saved"),
    ] {
        let mut rig = a_device_is_out();
        let did = device_answered(&mut rig, false);
        assert_eq!(did, [format!("save for 1, {could_not}")]);
        assert_eq!(rig.decided(), [format!("refused change 1: {could_not}")]);
        let did = saver_says_of_device(&mut rig, 1, written);
        assert_eq!(did, [format!("dialog answer 1, {could_not}{not_saved}")]);
        assert_eq!(device(&mut rig), "default");
        assert_eq!(shown(&rig, "audio.sound_volume"), Some(Integer(40)));
        let did = keeps(&mut rig, 2, &[(DEVICE, text("default"))]);
        assert_eq!(did, ["save for 2"]);
        assert_eq!(devices_saved(&rig), ["default"; 3]);
    }
}

/// While one device is out no other can be named, the one in effect no more than
/// another: that alone is refused, the rest is kept, and the first answer still
/// counts. A second answer to it does not.
#[test]
fn a_device_named_while_one_is_out_is_refused_alone() {
    for second in ["headset", "default", "speakers"] {
        let mut rig = a_device_is_out();
        let named = [
            (DEVICE, text(second)),
            ("reader.follow_caret", Flag(false)),
            ("audio.awake_seconds", Integer(5)),
        ];
        let refused = "not running audio.output_device";
        let did = keeps(&mut rig, 2, &named);
        assert_eq!(did, [keeps_awake(), format!("save for 2, {refused}")]);
        assert_eq!(rig.decided(), [format!("refused change 2: {refused}")]);
        assert!(!file(&mut rig).per_profile.reader.follow_caret);
        assert_eq!(devices_saved(&rig), ["default"; 2]);
        assert_eq!(device_answered(&mut rig, true), ["save for 1"]);
        assert_eq!(devices_saved(&rig), ["default", "default", "speakers"]);
        device_answered(&mut rig, false).nothing();
        assert_eq!(rig.decided(), ["late device 1"]);
        // Nothing is out any more.
        let did = keeps(&mut rig, 3, &[(DEVICE, text("headset"))]);
        assert_eq!(did, ["save", r#"open device Chosen("headset")"#]);
    }
}

/// The device and whether its effects are left out are one choice: a keep of the second
/// alone, or of both, asks for it once, and it is written whole or not at all. A keep that
/// names both as they are in effect asks for nothing.
#[test]
fn the_effects_and_the_device_are_one_choice() {
    let output = |rig: &mut Rig| file(rig).per_profile.audio.output();
    let without = [(EFFECTS, Flag(true))];
    let both = [(DEVICE, text("speakers")), (EFFECTS, Flag(true))];
    for (named, device) in [
        (&without[..], OutputDevice::Default),
        (&both[..], OutputDevice::Chosen("speakers".to_owned())),
    ] {
        for opened in [true, false] {
            let mut rig = runs(None, &[], &AT_START);
            let before = output(&mut rig);
            let asked = format!("open device {device:?} without effects");
            assert_eq!(keeps(&mut rig, 1, named), ["save".to_owned(), asked]);
            assert_eq!(output(&mut rig), before, "not yet in effect");
            let did = keeps(&mut rig, 2, &[(EFFECTS, Flag(false))]);
            let refused = "not running audio.output_device";
            assert_eq!(did, [format!("save for 2, {refused}")]);
            assert_eq!(rig.decided(), [format!("refused change 2: {refused}")]);
            let did = device_answered(&mut rig, opened);
            let named = ConfigValue::Text(device.clone().into());
            let could_not = format!("could not use {DEVICE} {named:?}");
            if opened {
                assert_eq!(did, ["save for 1"]);
            } else {
                assert_eq!(did, [format!("save for 1, {could_not}")]);
                assert_eq!(rig.decided(), [format!("refused change 1: {could_not}")]);
            }
            let asked = OutputChoice {
                device: device.clone(),
                skip_effects: true,
            };
            let in_effect = if opened { asked } else { before };
            assert_eq!(output(&mut rig), in_effect);
            let again = [
                (DEVICE, ConfigValue::Text(in_effect.device.into())),
                (EFFECTS, Flag(in_effect.skip_effects)),
            ];
            assert_eq!(keeps(&mut rig, 3, &again), ["save for 3"]);
        }
    }
}

/// A device's value of the wrong type refuses the whole keep, one out or not, and a
/// device beside a bad value is not asked for.
#[test]
fn a_keep_that_is_refused_asks_for_no_device() {
    let good = ("reader.follow_caret", Flag(false));
    let bad = ("audio.sound_volume", Integer(101));
    let not_a_device = [good, (DEVICE, Integer(3))];
    let beside_a_bad_one = [(DEVICE, text("speakers")), bad];
    let fresh = || runs(None, &[], &AT_START);
    for (mut rig, named, of) in [
        (fresh(), &not_a_device, DEVICE),
        (a_device_is_out(), &not_a_device, DEVICE),
        (fresh(), &beside_a_bad_one, "audio.sound_volume"),
    ] {
        let before = (file(&mut rig), rig.saved.len());
        let did = keeps(&mut rig, 2, named);
        assert_eq!(did, [format!("dialog answer 2, not allowed {of}")]);
        let refused = format!("refused change 2: not allowed {of}");
        assert_eq!(rig.decided(), [refused]);
        assert_eq!((file(&mut rig), rig.saved.len()), before);
    }
}

/// Only a synthesizer's own setting is tried (`speech_tries.rs`), and none of those is
/// kept without it, whatever is beside it. A cancel then has nothing to undo, and no
/// answer.
#[test]
fn a_try_of_any_other_setting_is_refused_and_a_cancel_does_nothing() {
    let mut rig = runs(None, &[], &AT_START);
    let before = file(&mut rig);
    for (name, problem) in [
        ("reader.follow_caret", "not allowed"),
        ("reader.follow", "no such setting"),
    ] {
        let did = changes(&mut rig, 4, How::Try, &[(name, Integer(1))]);
        assert_eq!(did, [format!("dialog answer 4, {problem} {name}")]);
    }
    let rate = "speech.synth_settings.espeak.rate";
    let untried = [("reader.follow_caret", Flag(false)), (rate, Integer(60))];
    let did = keeps(&mut rig, 5, &untried);
    assert_eq!(did, [format!("dialog answer 5, not allowed {rate}")]);
    let refused = [
        "misrouted reader.follow_caret Try",
        "refused change 4: not allowed reader.follow_caret",
        "refused change 4: no such setting reader.follow",
        "misrouted speech.synth_settings.espeak.rate Keep",
        "refused change 5: not allowed speech.synth_settings.espeak.rate",
    ];
    assert_eq!(rig.decided(), refused);
    says(&mut rig, FromDialog::Cancel).nothing();
    assert_eq!((file(&mut rig), &rig.saved[..]), (before, &[][..]));
}

/// Core whose settings file could not be used, before speech has answered.
pub(super) fn started_without_its_file() -> Rig {
    let mut rig = Rig::starting(ReducerStart {
        notice: Some(Notice::SettingsFileFailed),
        ..ReducerStart::of_test()
    });
    rig.synthesizer = Synthesizer::Awaited;
    rig.pool_up("apply speech espeak, onecore")
}

/// The box of a settings file that failed to load waits for a synthesizer to say it,
/// also for one that runs in the first one's place, and is told of once, after the
/// page that waited too, the last one asked for, which its box would refuse.
#[test]
fn a_settings_file_that_failed_is_told_of_once_a_synthesizer_runs() {
    let told = "dialog notice SettingsFileFailed";
    let mut rig = started_without_its_file();
    opens(&mut rig, "general").nothing();
    opens(&mut rig, "audio").nothing();
    assert_eq!(answer(&mut rig, 1, &AT_START), ["dialog show audio", told]);
    assert_eq!(opens(&mut rig, "audio"), ["dialog show audio"]);
    assert_eq!(keeps(&mut rig, 1, &[]), ["save for 1"]);
    let mut rig = started_without_its_file();
    assert_eq!(runs_as(&mut rig, 1, "onecore", &AT_START), [told]);
}

/// The user presses NVDA's key of `script_saveConfiguration`.
fn saves_by_key(rig: &mut Rig) -> Did {
    let gate = Gate::new(Session::Unlocked, Sleep::Awake, Help::Off);
    let key = GestureId::parse("kb:c+control+verbatim");
    let runs = resolve_in(
        &rig.reducer.core(),
        &key.expect("a gesture"),
        crate::features::COMMANDS,
        &UserMap::default(),
        gate,
    );
    let press = Key::at(rig.now).speech(KeySpeech::Cancels).press();
    rig.step(Input::Pressed(press, runs))
}

/// The saver's word on a write that the command waited for, twice, and the keep `of`
/// between.
fn saver_says_of_command(rig: &mut Rig, of: u64, written: SaveOutcome) -> Did {
    let command = WaitingKeep::Command(SavingCommand::SaveConfiguration);
    let others = [WaitingKeep::Whole(number(of)), command.clone()];
    let keeps = NonEmpty::of(command, others);
    rig.step(Input::Posted(Posted::Saved { keeps, written }))
}

/// The command saves the file though nothing changed, and says nothing until the
/// saver has written it: then NVDA's words for each press, or a box for each where the
/// write failed, by its cause. A keep that the same write covered has its own answer.
#[test]
fn the_command_that_saves_tells_of_the_savers_word() {
    let mut rig = runs(None, &[], &AT_START);
    let asked = file(&mut rig);
    assert_eq!(saves_by_key(&mut rig), ["save for SaveConfiguration"]);
    assert_eq!(rig.saved, [asked]);
    let did = saver_says_of_command(&mut rig, 3, SaveOutcome::Written);
    assert_eq!(did, ["dialog answer 3"]);
    let said = ["say ConfigurationSaved"; 2];
    assert_eq!(rig.pass(PUMP_MAX_DELAY), said);
    for why in [SaveFailure::Denied, SaveFailure::Other] {
        let did = saver_says_of_command(&mut rig, 4, SaveOutcome::Failed(why));
        let notice = format!("dialog notice NotSaved({why:?})");
        assert_eq!(did, [&*notice, "dialog answer 4, not saved", &notice]);
    }
    rig.pass(PUMP_MAX_DELAY).nothing();
}
