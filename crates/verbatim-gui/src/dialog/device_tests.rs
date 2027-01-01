//! The control of the audio output device: the list Windows gives, an answer that
//! refuses it alone, and one that waits for it while others come.

use verbatim_audio::{ListedOutput, ListedOutputs};
use verbatim_config::Settings;
use verbatim_config::pages::pages;
use verbatim_model::synth::{RunningSynth, SynthId};
use verbatim_test_log::logged;

use super::tests::{answer, at, view};
use super::*;

const DEVICE: &str = "audio.output_device";
const VOLUME: &str = "audio.sound_volume";
const EFFECTS: &str = "audio.skip_audio_effects";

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
        skips_effects: id == "speakers",
    });
    dialog.devices_listed(Some(&ListedOutputs {
        devices: outputs.to_vec(),
        default_skips_effects: false,
    }))
}

/// The window over `device`, with its Audio page.
fn open(device: &str) -> Dialog {
    let mut dialog = opened(device);
    listed(&mut dialog).expect("the page has the devices");
    dialog
}

fn available(position: i32) -> View {
    View {
        position: Some(position),
        available: true,
        shown: true,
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

/// OK pressed again names nothing more, and closes once that is kept.
fn a_second_ok_closes(dialog: &mut Dialog, shown: Shown) {
    let number = keeps(dialog.ok(), &[]);
    let taken = dialog.take(&[answer(number, shown, &[])]);
    assert_eq!(taken.next, Next::Close);
}

/// On a machine with none it is offered alone.
#[test]
fn the_default_device_comes_before_those_windows_has() {
    let mut dialog = opened("speakers");
    let named = |name: &str| Words::Text(name.to_owned());
    let default = Words::Message("audio-output-device-default".into());
    let names = vec![default.clone(), named("Speakers"), named("nameless")];
    assert_eq!(listed(&mut dialog), Some(DevicesShown::Listed(names)));
    assert_eq!(view(&dialog, DEVICE), available(1));
    dialog.edited(at(DEVICE), 2);
    keeps(dialog.ok(), &[to(DEVICE, text("nameless"))]);

    let mut dialog = opened("default");
    let shown = dialog.devices_listed(Some(&ListedOutputs::default()));
    assert_eq!(shown, Some(DevicesShown::Listed(vec![default])));
    assert_eq!(view(&dialog, DEVICE), available(0));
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
        shown: true,
    };
    assert_eq!(view(&dialog, DEVICE), unavailable);
    keeps(dialog.ok(), &[]);
}

/// The check box that leaves out the effects is there only while the device its page shows
/// can do so, chosen by the user or by Core, and what the user made of it is kept and sent
/// while it is not.
#[test]
fn skipping_the_effects_is_offered_by_the_device_shown() {
    let mut dialog = opened("speakers");
    let offered = |dialog: &Dialog| view(dialog, EFFECTS).shown;
    assert!(!offered(&dialog), "no device is listed yet");
    listed(&mut dialog).expect("the page has the devices");
    assert!(offered(&dialog));
    dialog.edited(at(EFFECTS), 1);
    dialog.edited(at(DEVICE), 2);
    assert!(!offered(&dialog), "the nameless one cannot");
    dialog.edited(at(DEVICE), 0);
    assert!(!offered(&dialog), "nor can the default one");
    let device = to(DEVICE, text("default"));
    let skips = to(EFFECTS, ConfigValue::Flag(true));
    let number = keeps(dialog.ok(), &[device.clone(), skips]);
    let problems = [Problem::CouldNotUse(device)];
    let taken = dialog.take(&[answer(number, shown("speakers", 100), &problems)]);
    assert_eq!(taken.failures, [Failure::DeviceNotOpened]);
    let as_core_has_it = View {
        position: Some(0),
        available: true,
        shown: true,
    };
    assert_eq!(view(&dialog, EFFECTS), as_core_has_it);

    let mut dialog = opened("speakers");
    dialog.devices_listed(None);
    assert!(!offered(&dialog), "none could be listed");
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
        let taken = dialog.take(&[answer(number, shown(original, 40), &problems)]);
        assert_eq!(taken.next, Next::Stay);
        let told = [Failure::DeviceNotOpened, Failure::NotSaved];
        assert_eq!(taken.failures, told);
        assert_eq!(view(&dialog, DEVICE), available(position));
        assert_eq!(view(&dialog, VOLUME), available(40));
        a_second_ok_closes(&mut dialog, shown(original, 40));
    }
}

#[test]
fn a_device_that_does_not_open_after_escape_is_told_of_with_no_window() {
    let mut dialog = open("default");
    dialog.edited(at(DEVICE), 1);
    let device = to(DEVICE, text("speakers"));
    let number = keeps(dialog.ok(), std::slice::from_ref(&device));
    dialog.cancel().expect("it was open");
    let problems = vec![Problem::CouldNotUse(device)];
    let taken = dialog.take(&[answer(number, shown("default", 100), &problems)]);
    assert_eq!(taken.failures, [Failure::DeviceNotOpened]);
}
