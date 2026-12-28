//! Select Synthesizer's state, over the settings dialog's.

use verbatim_config::Settings;
use verbatim_config::pages::{pages, select_synthesizer};
use verbatim_model::synth::{RunningSynth, SynthId};

use super::*;

/// What Core shows where `value` is in use, and runs or is being switched to.
fn shown(value: &str, runs: bool) -> Shown {
    let choice = |id: &str| Choice {
        value: id.to_owned(),
        label: Words::Text(id.to_owned()),
    };
    Shown {
        values: Settings::default().shown(value),
        choices: vec![(
            SettingAt::synthesizer(),
            ["espeak", "onecore"].map(choice).into(),
        )],
        synthesizer: runs.then(|| RunningSynth {
            synthesizer: SynthId::new(value),
            settings: Vec::new(),
        }),
    }
}

/// Select Synthesizer opened over the settings dialog while eSpeak NG runs.
fn open() -> Dialog {
    let mut dialog = Dialog::new();
    let runs = shown("espeak", true);
    dialog.open(&pages(&SynthId::new("espeak")), &runs);
    assert!(dialog.open_select(&select_synthesizer(), &runs));
    dialog
}

fn view(position: i32, switching: bool) -> SelectView {
    SelectView {
        position: Some(position),
        switching,
    }
}

/// The number of the keep `said` is, which names `synthesizer` alone.
fn chooses(said: Option<FromDialog>, synthesizer: &str) -> ChangeNumber {
    let Some(FromDialog::Change {
        number,
        changes,
        how: How::Keep,
    }) = said
    else {
        panic!("not a keep: {said:?}");
    };
    assert_eq!(changes, [choice(synthesizer)]);
    number
}

fn choice(synthesizer: &str) -> Change {
    Change {
        setting: SettingAt::synthesizer(),
        value: ConfigValue::Text(synthesizer.to_owned()),
    }
}

fn answer(number: ChangeNumber, shown: Shown, problems: &[Problem]) -> ToDialog {
    ToDialog::Answer {
        number,
        shown,
        problems: problems.to_vec(),
    }
}

fn failed() -> Failure {
    Failure::CouldNotStart(Words::Message("synth-name-onecore".into()))
}

/// OK sends the choice and leaves the window open, which says so and takes neither
/// another choice nor another OK until Core answers, and then closes.
#[test]
fn an_ok_waits_for_the_switch_and_closes_once_it_is_kept() {
    let mut dialog = open();
    assert_eq!(dialog.select_view(), Some(view(0, false)));
    dialog.select_edited(1);
    let number = chooses(dialog.select_ok(), "onecore");
    dialog.select_edited(0);
    assert_eq!(dialog.select_view(), Some(view(1, true)));
    assert_eq!(dialog.select_ok(), None);
    // What Core shows meanwhile ends nothing.
    let other = ChangeNumber(NonZeroU64::MAX);
    let taken = dialog.take(&[answer(other, shown("onecore", true), &[])]);
    assert!(!taken.select_closes);
    assert_eq!(dialog.select_view(), Some(view(1, true)));

    let taken = dialog.take(&[answer(number, shown("onecore", true), &[])]);
    assert!(taken.select_closes);
    assert_eq!((taken.next, taken.failures.len()), (Next::Stay, 0));
    assert_eq!(dialog.select_view(), None);
}

/// The one that runs may be a fallback, so OK sends it though nothing was chosen.
#[test]
fn an_ok_with_nothing_chosen_sends_the_one_that_runs() {
    chooses(open().select_ok(), "espeak");
}

/// The window stays with the choice as the user set it, as NVDA's does, and the next
/// OK asks for it again.
#[test]
fn a_synthesizer_that_did_not_start_leaves_the_window_open() {
    let mut dialog = open();
    dialog.select_edited(1);
    let first = chooses(dialog.select_ok(), "onecore");
    let problems = [Problem::CouldNotUse(choice("onecore"))];
    let taken = dialog.take(&[answer(first, shown("espeak", true), &problems)]);
    assert!(!taken.select_closes);
    assert_eq!(taken.failures, [failed()]);
    assert_eq!(dialog.select_view(), Some(view(1, false)));
    let second = chooses(dialog.select_ok(), "onecore");
    assert!(second > first);

    let taken = dialog.take(&[answer(second, shown("onecore", true), &[Problem::NotSaved])]);
    assert_eq!(taken.failures, [Failure::NotSaved]);
    assert_eq!(dialog.select_view(), Some(view(1, false)));
}

/// Escape in a switch closes the window and tells Core nothing. Opened again, it
/// says that one is being switched to until Core shows one that runs. What became
/// of the first window's choice is told.
#[test]
fn a_window_opened_again_in_a_switch_waits_for_it() {
    let mut dialog = open();
    dialog.select_edited(1);
    let number = chooses(dialog.select_ok(), "onecore");
    assert!(dialog.select_cancel());
    assert!(!dialog.select_cancel());
    dialog.select_edited(0);
    assert_eq!(dialog.select_ok(), None);

    assert!(dialog.open_select(&select_synthesizer(), &shown("onecore", false)));
    assert_eq!(dialog.select_view(), Some(view(1, true)));
    dialog.select_edited(0);
    assert_eq!(dialog.select_view(), Some(view(1, true)));
    assert_eq!(dialog.select_ok(), None);
    let problems = [
        Problem::CouldNotUse(choice("onecore")),
        Problem::NotAllowed(SettingAt::synthesizer()),
    ];
    let taken = dialog.take(&[answer(number, shown("espeak", true), &problems)]);
    assert_eq!(taken.failures, [failed()]);
    assert_eq!(dialog.select_view(), Some(view(0, false)));
    chooses(dialog.select_ok(), "espeak");
}

/// OK's keep waits, as for an audio device, and the user goes on to Change...: the
/// settings dialog stays, as after an Apply, each window's answer ends its own wait
/// alone, and what was changed since OK waits in the dialog.
#[test]
fn a_dialog_whose_ok_waits_stays_under_select_synthesizer() {
    let mut dialog = Dialog::new();
    let runs = shown("espeak", true);
    dialog.open(&pages(&SynthId::new("espeak")), &runs);
    let Some(Asked::Keep(FromDialog::Change { number, .. })) = dialog.ok() else {
        panic!("not a keep");
    };
    dialog.edited(ControlAt(0), 0);
    assert!(dialog.open_select(&select_synthesizer(), &runs));
    dialog.select_edited(1);
    let switch = chooses(dialog.select_ok(), "onecore");
    let taken = dialog.take(&[answer(number, shown("onecore", false), &[])]);
    assert_eq!((taken.next, taken.select_closes), (Next::Applied, false));
    assert_eq!(dialog.select_view(), Some(view(1, true)));
    let taken = dialog.take(&[answer(switch, shown("onecore", true), &[])]);
    assert_eq!((taken.next, taken.select_closes), (Next::Stay, true));
    let Some(Asked::Keep(FromDialog::Change { changes, .. })) = dialog.ok() else {
        panic!("not a keep");
    };
    assert_eq!(changes.len(), 1, "what was changed since OK");
}

/// One is open at a time, which goes with the settings dialog.
#[test]
fn select_synthesizer_is_one_and_needs_the_settings_dialog() {
    let mut dialog = open();
    let runs = shown("espeak", true);
    assert!(!dialog.open_select(&select_synthesizer(), &runs));
    dialog.shut_down();
    assert_eq!(dialog.select_view(), None);
    assert!(!dialog.open_select(&select_synthesizer(), &runs));
}
