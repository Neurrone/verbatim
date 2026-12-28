//! The settings dialog's messages: what it is shown, and what becomes of each
//! change it sends.

use std::num::NonZeroU64;

use verbatim_model::synth::{SettingDescriptor, SettingId, SettingValue};
use verbatim_model::{GestureId, KeySeq};
use verbatim_protocol::peer::NonEmpty;
use verbatim_settings::ConfigValue::{self, Flag, Integer};
use verbatim_settings::dialog::{
    Change, ChangeNumber, FromDialog, How, Notice, Owner, PageId, Problem, SaveFailure,
    SaveOutcome, SavingCommand, SettingAt, WaitingKeep, Words,
};
use verbatim_settings::{Settings, SpeechConfig};

use super::rig::{Did, Rig, Synthesizer};
use super::speech_settings::{AT_START, answer, answered, asks, but, runs, runs_as, starting};
use crate::commands::{Gate, Help, Session, Sleep, UserMap, resolve_in};
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::{Goes, Input, KeySpeech, Press, ReducerStart};

/// What the dialog says, and what its job does in the queue's next round.
pub(super) fn says(rig: &mut Rig, said: FromDialog) -> Did {
    rig.step(Input::Dialog(said)).nothing();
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
    rig.step(Input::Saved { keeps, written })
}

/// The saver's word on the keep `of`, whose device could not be used.
fn saver_says_of_device(rig: &mut Rig, of: u64, written: SaveOutcome) -> Did {
    let (setting, value) = (SettingAt::output_device(), text("speakers"));
    let kept = WaitingKeep::ButDevice {
        number: number(of),
        device: Box::new(Problem::CouldNotUse(Change { setting, value })),
    };
    let keeps = NonEmpty::one(kept);
    rig.step(Input::Saved { keeps, written })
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
    let running = told.synthesizer.as_ref().expect("one runs");
    assert_eq!(running.synthesizer.0, "espeak");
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

/// One write may have been waited for by several: each is answered, once.
#[test]
fn every_keep_that_one_write_covers_is_answered() {
    let mut rig = runs(None, &[], &AT_START);
    for (of, volume) in [(1, 40), (2, 50), (3, 60)] {
        let named = [("audio.sound_volume", Integer(volume))];
        assert_eq!(keeps(&mut rig, of, &named), [format!("save for {of}")]);
    }
    let answers = ["dialog answer 1", "dialog answer 2", "dialog answer 3"];
    assert_eq!(
        saver_says(&mut rig, &[1, 2, 3], SaveOutcome::Written),
        answers
    );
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

/// A keep that changes how long the audio device is kept awake has the audio thread
/// told, and saves it; one that leaves it as it is tells it nothing, whatever else it
/// changes.
#[test]
fn a_changed_awake_time_is_told_to_the_audio_thread_and_saved() {
    let mut rig = runs(None, &[], &AT_START);
    let awake = ("audio.awake_seconds", Integer(5));
    let did = keeps(&mut rig, 1, std::slice::from_ref(&awake));
    assert_eq!(did, ["keep awake 5", "save for 1"]);
    assert_eq!(file(&mut rig).audio.player.awake_seconds.get(), 5);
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

fn text(text: &str) -> ConfigValue {
    ConfigValue::Text(text.to_owned())
}

/// The audio thread's answer to `request`, and what its job does.
pub(super) fn device_answered(rig: &mut Rig, request: u64, opened: bool) -> Did {
    let request = verbatim_protocol::peer::fixtures::request(request);
    rig.step(Input::DeviceOpened { request, opened }).nothing();
    rig.pass(PUMP_MAX_DELAY)
}

/// A rig whose keep 1 names the audio device "speakers", asked for as request 9.
pub(super) fn a_device_is_out() -> Rig {
    let mut rig = runs(None, &[], &AT_START);
    let named = [
        ("audio.sound_volume", Integer(40)),
        (DEVICE, text("speakers")),
    ];
    let did = keeps(&mut rig, 1, &named);
    assert_eq!(did, ["save", "open device 9 speakers"]);
    rig
}

/// The audio device in effect.
fn device(rig: &mut Rig) -> String {
    file(rig).audio.player.output_device.into()
}

/// The audio device each save so far wrote.
fn devices_saved(rig: &Rig) -> Vec<String> {
    let devices = rig.saved.iter();
    let devices = devices.map(|file| file.audio.player.output_device.clone());
    devices.map(String::from).collect()
}

/// A keep of another audio device is saved at once without it. Only once the device
/// has opened is it in effect and saved, and the keep answered by that save.
#[test]
fn a_device_is_written_only_once_it_opened() {
    let mut rig = a_device_is_out();
    assert_eq!(rig.saved[0].audio.sound_volume.get(), 40);
    assert_eq!(devices_saved(&rig), ["default"]);
    assert_eq!(device(&mut rig), "default");
    assert_eq!(device_answered(&mut rig, 9, true), ["save for 1"]);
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
        let did = device_answered(&mut rig, 9, false);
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
        assert_eq!(did, ["keep awake 5", &format!("save for 2, {refused}")]);
        assert_eq!(rig.decided(), [format!("refused change 2: {refused}")]);
        assert!(!file(&mut rig).reader.follow_caret);
        assert_eq!(devices_saved(&rig), ["default"; 2]);
        assert_eq!(device_answered(&mut rig, 9, true), ["save for 1"]);
        assert_eq!(devices_saved(&rig), ["default", "default", "speakers"]);
        device_answered(&mut rig, 9, false).nothing();
        assert_eq!(rig.decided(), ["late 9"]);
        // Nothing is out any more.
        let did = keeps(&mut rig, 3, &[(DEVICE, text("headset"))]);
        assert_eq!(did, ["save", "open device 10 headset"]);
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

/// A quit before the audio thread has answered loses the choice, which no save holds.
#[test]
fn a_quit_before_the_device_opened_keeps_the_one_before() {
    let mut rig = a_device_is_out();
    let ended = [
        "close gone",
        "close unassigned",
        "close unassigned",
        "stop all speech",
        "exit with the exit sound",
    ];
    assert_eq!(rig.step(Input::Quit(crate::Leaving::Quit)), ended);
    assert_eq!(devices_saved(&rig), ["default"]);
    rig.decided();
    rig.ended();
}

/// The file never takes a synthesizer or a setting of one that
/// has not run, whatever the dialog sends beside another setting.
#[test]
fn what_has_to_run_first_is_not_kept_untried() {
    let mut rig = runs(None, &[], &AT_START);
    let before = file(&mut rig);
    for (named, problem) in [
        (("speech.synthesizer", text("onecore")), "not allowed"),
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

/// Only a synthesizer's own setting is tried (`speech_tries.rs`). A cancel then has
/// nothing to undo, and no answer.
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
    let refused = [
        "misrouted reader.follow_caret Try",
        "refused change 4: not allowed reader.follow_caret",
        "refused change 4: no such setting reader.follow",
    ];
    assert_eq!(rig.decided(), refused);
    says(&mut rig, FromDialog::Cancel).nothing();
    assert_eq!((file(&mut rig), &rig.saved[..]), (before, &[][..]));
}

/// Core whose settings file could not be used, before speech has answered.
fn started_without_its_file() -> Rig {
    let mut rig = Rig::starting(ReducerStart {
        notice: Some(Notice::SettingsFileFailed),
        ..ReducerStart::of_test()
    });
    rig.synthesizer = Synthesizer::Awaited;
    rig.pool_up("apply speech espeak, onecore")
}

/// The box of a settings file that failed to load waits for a synthesizer to say it,
/// also for one that runs in the first one's place, and is told of once, before the
/// page that waited too.
#[test]
fn a_settings_file_that_failed_is_told_of_once_a_synthesizer_runs() {
    let told = "dialog notice SettingsFileFailed";
    let mut rig = started_without_its_file();
    opens(&mut rig, "audio").nothing();
    assert_eq!(answer(&mut rig, 1, &AT_START), [told, "dialog show audio"]);
    assert_eq!(opens(&mut rig, "audio"), ["dialog show audio"]);
    assert_eq!(keeps(&mut rig, 1, &[]), ["save for 1"]);
    let mut rig = started_without_its_file();
    assert_eq!(runs_as(&mut rig, 1, "onecore", &AT_START), [told]);
}

/// A quit before any synthesizer runs opens no box as Core ends.
#[test]
fn a_quit_before_speech_runs_tells_of_no_failed_file() {
    let mut rig = started_without_its_file();
    let ended = [
        "close gone",
        "close unassigned",
        "close unassigned",
        "stop all speech",
        "exit with the exit sound",
    ];
    assert_eq!(rig.step(Input::Quit(crate::Leaving::Quit)), ended);
    rig.decided();
    rig.ended();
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
    let press = Press::new(
        KeySeq::new(1),
        Goes::NOT_NOW,
        rig.now,
        KeySpeech::Cancels,
        false,
    );
    rig.step(Input::Pressed(press, runs))
}

/// The saver's word on a write that the command waited for, twice, and the keep `of`
/// between.
fn saver_says_of_command(rig: &mut Rig, of: u64, written: SaveOutcome) -> Did {
    let command = WaitingKeep::Command(SavingCommand::SaveConfiguration);
    let others = [WaitingKeep::Whole(number(of)), command.clone()];
    let keeps = NonEmpty::of(command, others);
    rig.step(Input::Saved { keeps, written })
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

/// The saver's word reads back from its line: a save that worked, and one that Windows
/// denied, as the lines of a yes and a no.
#[test]
fn the_savers_word_reads_back_from_its_line() {
    for (word, line) in [
        (SaveOutcome::Written, "true"),
        (SaveOutcome::Failed(SaveFailure::Denied), "false"),
        (SaveOutcome::Failed(SaveFailure::Other), r#""Other""#),
    ] {
        assert_eq!(serde_json::to_string(&word).expect("a line"), line);
        let read: SaveOutcome = serde_json::from_str(line).expect("it reads back");
        assert_eq!(read, word);
    }
}

/// What waits for a save is read back from its line in the recording as what it was,
/// though no line says which kind it is.
#[test]
fn what_waits_for_a_save_reads_back_from_its_line() {
    let device = Box::new(Problem::NotRunning(SettingAt::output_device()));
    let number = number(7);
    for (waits, line) in [
        (WaitingKeep::Whole(number), "7"),
        (
            WaitingKeep::ButDevice { number, device },
            r#"{"number":7,"device":{"NotRunning":{"owner":"Verbatim","name":"audio.output_device"}}}"#,
        ),
        (
            WaitingKeep::Command(SavingCommand::SaveConfiguration),
            r#""SaveConfiguration""#,
        ),
    ] {
        assert_eq!(serde_json::to_string(&waits).expect("a line"), line);
        let read: WaitingKeep = serde_json::from_str(line).expect("it reads back");
        assert_eq!(read, waits);
    }
}
