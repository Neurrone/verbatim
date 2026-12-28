//! The control of the audio output device: the list Windows gives, an answer that
//! refuses it alone, and one that waits for it while others come.

use verbatim_audio::ListedOutput;
use verbatim_config::Settings;
use verbatim_config::pages::{pages, select_synthesizer};
use verbatim_model::synth::{RunningSynth, SynthId};
use verbatim_test_log::logged;

use super::*;

const DEVICE: &str = "audio.output_device";
const VOLUME: &str = "audio.sound_volume";

/// The settings with `device` and `volume`, as Core shows them.
fn shown(device: &str, volume: i64) -> Shown {
    let changes = [
        to(DEVICE, text(device)),
        to(VOLUME, ConfigValue::Integer(volume)),
    ];
    let settings = Settings::default().with(&changes).expect("each is allowed");
    let espeak = Choice {
        value: "espeak".to_owned(),
        label: Words::Message("synth-name-espeak".into()),
    };
    Shown {
        values: settings.shown("espeak"),
        choices: vec![(SettingAt::synthesizer(), vec![espeak])],
        synthesizer: Some(RunningSynth {
            synthesizer: SynthId::new("espeak"),
            settings: Vec::new(),
            values: Vec::new(),
        }),
    }
}

fn text(device: &str) -> ConfigValue {
    ConfigValue::Text(device.to_owned())
}

fn to(name: &str, value: ConfigValue) -> Change {
    Change {
        setting: SettingAt::own(name),
        value,
    }
}

/// The dialog's window over `device`, whose Audio page is not shown yet.
fn opened(device: &str) -> Dialog {
    let mut dialog = Dialog::new();
    dialog.open(&pages(&SynthId::new("espeak")), &shown(device, 100));
    dialog
}

/// The Audio page is shown, where Windows has `speakers` and one with no name.
fn listed(dialog: &mut Dialog) -> Option<DevicesShown> {
    let outputs = [("speakers", Some("Speakers")), ("nameless", None)];
    let outputs = outputs.map(|(id, name)| ListedOutput {
        id: id.to_owned(),
        name: name.map(str::to_owned),
    });
    dialog.devices_listed(Some(&outputs))
}

/// The window over `device`, with its Audio page.
fn open(device: &str) -> Dialog {
    let mut dialog = opened(device);
    listed(&mut dialog).expect("the page has the devices");
    dialog
}

fn at(name: &str) -> ControlAt {
    let pages = pages(&SynthId::new("espeak"));
    let mut controls = pages.iter().flat_map(Page::controls);
    let place = controls.position(|control| control.setting == SettingAt::own(name));
    ControlAt(place.expect("a page has it"))
}

/// What the control of the setting `name` shows.
fn view(dialog: &Dialog, name: &str) -> View {
    let ControlAt(place) = at(name);
    dialog.views()[place]
}

fn available(position: i32) -> View {
    View {
        position: Some(position),
        available: true,
    }
}

/// The number of the keep that `said` is, which has `changes`.
fn keeps(said: Option<Asked>, changes: &[Change]) -> ChangeNumber {
    match said {
        Some(Asked::Keep(FromDialog::Change {
            number,
            changes: sent,
            how: How::Keep,
        })) => {
            assert_eq!(sent, changes);
            number
        }
        other => panic!("not a keep: {other:?}"),
    }
}

/// Core's answer to the change `number`.
fn answer(number: ChangeNumber, shown: Shown, problems: Vec<Problem>) -> ToDialog {
    ToDialog::Answer {
        number,
        shown,
        problems,
    }
}

/// OK pressed again names nothing more, and closes once that is kept.
fn a_second_ok_closes(dialog: &mut Dialog, shown: Shown) {
    let number = keeps(dialog.ok(), &[]);
    let taken = dialog.take(&[answer(number, shown, Vec::new())]);
    assert_eq!(taken.next, Next::Close);
}

#[test]
fn the_default_device_comes_before_those_windows_has() {
    let mut dialog = opened("speakers");
    let named = |name: &str| Words::Text(name.to_owned());
    let default = Words::Message("audio-output-device-default".into());
    let names = vec![default, named("Speakers"), named("nameless")];
    assert_eq!(listed(&mut dialog), Some(DevicesShown::Listed(names)));
    assert_eq!(view(&dialog, DEVICE), available(1));
    dialog.edited(at(DEVICE), 2);
    keeps(dialog.ok(), &[to(DEVICE, text("nameless"))]);
}

#[test]
fn a_machine_with_no_device_offers_the_default() {
    let mut dialog = opened("default");
    let default = Words::Message("audio-output-device-default".into());
    let shown = dialog.devices_listed(Some(&[]));
    assert_eq!(shown, Some(DevicesShown::Listed(vec![default])));
    assert_eq!(view(&dialog, DEVICE), available(0));
    keeps(dialog.ok(), &[]);
}

/// An error of Windows' leaves the user's device alone.
#[test]
fn ok_keeps_the_device_where_none_could_be_listed() {
    let mut dialog = opened("speakers");
    let why = Words::Message("audio-output-devices-not-listed".into());
    let shown = dialog.devices_listed(None);
    assert_eq!(shown, Some(DevicesShown::NotListed(why)));
    let unavailable = View {
        position: None,
        available: false,
    };
    assert_eq!(view(&dialog, DEVICE), unavailable);
    keeps(dialog.ok(), &[]);
}

/// As NVDA saves only the pages it has made.
#[test]
fn ok_takes_the_default_for_an_absent_device_only_once_its_page_was_shown() {
    let (mut unseen, lines) = logged(|| opened("gone"));
    assert_eq!(lines.len(), 0, "{lines:?}");
    keeps(unseen.ok(), &[]);
    let mut seen = open("gone");
    assert_eq!(view(&seen, DEVICE), available(0));
    keeps(seen.ok(), &[to(DEVICE, text("default"))]);
}

/// Sequence 8, with a failed save beside it: the volume was taken, so the next OK
/// names neither, and the device shown is the original.
#[test]
fn a_device_that_does_not_open_is_told_of_and_the_original_shown() {
    for (original, position) in [("speakers", 1), ("gone", 0)] {
        let mut dialog = open(original);
        let (nameless, volume) = (text("nameless"), ConfigValue::Integer(40));
        dialog.edited(at(DEVICE), 2);
        dialog.edited(at(VOLUME), 40);
        let device = to(DEVICE, nameless);
        let sent = [device.clone(), to(VOLUME, volume)];
        let number = keeps(dialog.ok(), &sent);
        let problems = vec![Problem::CouldNotUse(device), Problem::NotSaved];
        let taken = dialog.take(&[answer(number, shown(original, 40), problems)]);
        assert_eq!(taken.next, Next::Stay);
        let asker = Asker::Settings;
        let told = [Failure::DeviceNotOpened(asker), Failure::NotSaved(asker)];
        assert_eq!(taken.failures, told);
        assert_eq!(view(&dialog, DEVICE), available(position));
        assert_eq!(view(&dialog, VOLUME), available(40));
        a_second_ok_closes(&mut dialog, shown(original, 40));
    }
}

/// Sequence 9, once the dialog is opened again with a device still on its way: the
/// rest was taken, and the answer to the first choice sets the control.
#[test]
fn a_device_chosen_while_one_is_out_is_refused_alone() {
    let mut dialog = open("default");
    dialog.edited(at(DEVICE), 1);
    let first = keeps(dialog.apply(), &[to(DEVICE, text("speakers"))]);
    dialog.cancel().expect("it was open");
    dialog.open(&pages(&SynthId::new("espeak")), &shown("default", 100));
    listed(&mut dialog).expect("the page has the devices");
    dialog.edited(at(DEVICE), 2);
    dialog.edited(at(VOLUME), 40);
    let volume = to(VOLUME, ConfigValue::Integer(40));
    let number = keeps(dialog.ok(), &[to(DEVICE, text("nameless")), volume]);
    let problems = vec![
        Problem::NotRunning(SettingAt::output_device()),
        Problem::NotSaved,
    ];
    let taken = dialog.take(&[answer(number, shown("default", 40), problems)]);
    let not_saved = Failure::NotSaved(Asker::Settings);
    assert_eq!(taken.failures, [Failure::DeviceStillChanging, not_saved]);
    assert_eq!(view(&dialog, DEVICE), available(0));
    let taken = dialog.take(&[answer(first, shown("speakers", 40), Vec::new())]);
    assert_eq!((taken.next, taken.failures), (Next::Stay, Vec::new()));
    assert_eq!(view(&dialog, DEVICE), available(1));
    a_second_ok_closes(&mut dialog, shown("speakers", 40));
}

#[test]
fn a_device_that_does_not_open_after_escape_is_told_of_with_no_window() {
    let mut dialog = open("default");
    dialog.edited(at(DEVICE), 1);
    let device = to(DEVICE, text("speakers"));
    let number = keeps(dialog.ok(), std::slice::from_ref(&device));
    dialog.cancel().expect("it was open");
    let problems = vec![Problem::CouldNotUse(device)];
    let taken = dialog.take(&[answer(number, shown("default", 100), problems)]);
    assert_eq!(taken.failures, [Failure::DeviceNotOpened(Asker::Closed)]);
}

/// The dialog is opened again while the device chosen in place of an absent one is
/// still being opened: once it is in use, OK asks for no other.
#[test]
fn a_device_that_opens_ends_the_fallback_to_the_default() {
    let mut dialog = open("gone");
    dialog.edited(at(DEVICE), 1);
    let first = keeps(dialog.apply(), &[to(DEVICE, text("speakers"))]);
    dialog.cancel().expect("it was open");
    dialog.open(&pages(&SynthId::new("espeak")), &shown("gone", 100));
    listed(&mut dialog).expect("the page has the devices");
    assert_eq!(view(&dialog, DEVICE), available(0));
    dialog.take(&[answer(first, shown("speakers", 100), Vec::new())]);
    assert_eq!(view(&dialog, DEVICE), available(1));
    a_second_ok_closes(&mut dialog, shown("speakers", 100));
}

/// Select Synthesizer's keep, the later one, is answered while the device of the
/// settings dialog's is still being opened.
#[test]
fn another_windows_answer_leaves_a_device_on_its_way_shown() {
    let mut dialog = open("default");
    dialog.edited(at(DEVICE), 1);
    let device = keeps(dialog.apply(), &[to(DEVICE, text("speakers"))]);
    let before = shown("default", 100);
    dialog.open_select(&select_synthesizer(), &before);
    let Some(FromDialog::Change { number, .. }) = dialog.select_ok() else {
        panic!("a synthesizer is chosen");
    };
    assert!(number > device);
    let taken = dialog.take(&[answer(number, before, Vec::new())]);
    assert!(taken.select_closes);
    assert_eq!(view(&dialog, DEVICE), available(1));
    let taken = dialog.take(&[answer(device, shown("speakers", 100), Vec::new())]);
    assert_eq!(taken.next, Next::Applied);
    assert_eq!(view(&dialog, DEVICE), available(1));
}
