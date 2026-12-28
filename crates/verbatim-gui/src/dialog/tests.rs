//! The design's sequences, over the pages Verbatim has and Core's own list of
//! what is shown.

use std::borrow::Cow;

use verbatim_config::Settings;
use verbatim_config::dialog::{ExtensionId, Owner};
use verbatim_config::pages::{Part, pages};
use verbatim_model::synth::SynthId;

use super::*;

const SOUNDS: &str = "general.play_start_and_exit_sounds";
const LEVEL: &str = "log_level";
const FOLLOWS: &str = "audio.sound_volume_follows_voice";
const VOLUME: &str = "audio.sound_volume";

/// What Core shows of the defaults with `changes`.
pub(super) fn shown(changes: &[(&str, ConfigValue)]) -> Shown {
    let changes: Vec<Change> = changes.iter().map(|(name, to)| change(name, to)).collect();
    let settings = Settings::default().with(&changes).expect("each is allowed");
    Shown {
        values: settings.shown("espeak"),
        choices: Vec::new(),
        synthesizer: None,
    }
}

pub(super) fn change(name: &str, value: &ConfigValue) -> Change {
    Change {
        setting: SettingAt::own(name),
        value: value.clone(),
    }
}

/// A control of Verbatim's pages by its setting's name.
pub(super) fn at(name: &str) -> ControlAt {
    let pages = pages(&SynthId::new("espeak"));
    let mut controls = pages.iter().flat_map(Page::controls);
    let place = controls.position(|control| control.setting == SettingAt::own(name));
    ControlAt(place.expect("a page has it"))
}

/// The dialog with a window of Verbatim's pages, showing the defaults.
pub(super) fn open() -> Dialog {
    let mut dialog = Dialog::new();
    dialog.open(&pages(&SynthId::new("espeak")), &shown(&[]));
    dialog
}

pub(super) fn view(dialog: &Dialog, name: &str) -> View {
    let ControlAt(place) = at(name);
    dialog.views()[place]
}

/// The number of the keep `said` is, and its changes.
pub(super) fn keep(said: Option<Asked>) -> (ChangeNumber, Vec<Change>) {
    match said {
        Some(Asked::Keep(FromDialog::Change {
            number,
            changes,
            how: How::Keep,
        })) => (number, changes),
        other => panic!("not a keep: {other:?}"),
    }
}

pub(super) fn answer(number: ChangeNumber, shown: Shown, problems: &[Problem]) -> ToDialog {
    ToDialog::Answer {
        number,
        shown,
        problems: problems.to_vec(),
    }
}

fn quiet(next: Next) -> Taken {
    Taken {
        next,
        own_anew: false,
        select_closes: false,
        shows: None,
        shows_select: false,
        failures: Vec::new(),
    }
}

/// The settings dialog is to show `page`, and nothing else is to be done.
fn shows(page: PageId) -> Taken {
    Taken {
        shows: Some(page),
        ..quiet(Next::Stay)
    }
}

pub(super) const ON: ConfigValue = ConfigValue::Flag(true);
pub(super) const OFF: ConfigValue = ConfigValue::Flag(false);

#[test]
fn a_window_shows_what_core_has() {
    let mut dialog = open();
    assert_eq!(view(&dialog, SOUNDS).position, Some(1));
    let two = [
        (VOLUME, ConfigValue::Integer(40)),
        (LEVEL, ConfigValue::Text("debug".to_owned())),
    ];
    let page = PageId::audio();
    let show = ToDialog::Show {
        page,
        shown: shown(&two),
    };
    assert_eq!(dialog.take(&[show]), shows(PageId::audio()));
    assert_eq!(view(&dialog, VOLUME).position, Some(40));
    assert_eq!(view(&dialog, LEVEL).position, Some(4));
}

#[test]
fn ok_sends_the_changes_and_a_good_answer_closes() {
    let mut dialog = open();
    dialog.edited(at(SOUNDS), 0);
    let (number, changes) = keep(dialog.ok());
    assert_eq!(changes, [change(SOUNDS, &OFF)]);
    assert_eq!(dialog.ok(), None, "it is under way");
    let good = answer(number, shown(&[(SOUNDS, OFF)]), &[]);
    assert_eq!(dialog.take(&[good]), quiet(Next::Close));
    assert_eq!(dialog.cancel(), None, "its state has ended");
}

#[test]
fn apply_stays_open_and_an_ok_meanwhile_closes() {
    let mut dialog = open();
    dialog.edited(at(SOUNDS), 0);
    let (first, _) = keep(dialog.apply());
    let kept = || shown(&[(SOUNDS, OFF)]);
    assert_eq!(
        dialog.take(&[answer(first, kept(), &[])]),
        quiet(Next::Applied)
    );
    let (second, changes) = keep(dialog.apply());
    assert_eq!(changes, [], "what was kept is not sent again");
    assert_eq!(dialog.ok(), None);
    assert_eq!(
        dialog.take(&[answer(second, kept(), &[])]),
        quiet(Next::Close)
    );
}

/// With a refusal nothing of a keep is taken, so all of it is sent again.
#[test]
fn a_refused_keep_waits_again_whole_and_the_window_stays() {
    let mut dialog = open();
    dialog.edited(at(SOUNDS), 0);
    dialog.edited(at(VOLUME), 40);
    let (number, changes) = keep(dialog.ok());
    let refusal = Problem::NotAllowed(SettingAt::own(VOLUME));
    let taken = dialog.take(&[answer(number, shown(&[]), &[refusal])]);
    let label = Words::Message(Cow::Borrowed("audio-sound-volume"));
    assert_eq!(taken.next, Next::Stay);
    assert_eq!(
        taken.failures,
        [Failure::NotTaken(vec![label], Asker::Settings)]
    );
    assert_eq!(view(&dialog, SOUNDS).position, Some(0));
    assert_eq!(view(&dialog, VOLUME).position, Some(40));
    let (again, resent) = keep(dialog.ok());
    assert!(again > number);
    assert_eq!(resent, changes);
}

#[test]
fn a_setting_that_is_no_more_is_unavailable_and_the_next_ok_takes_the_rest() {
    let mut dialog = open();
    dialog.edited(at(SOUNDS), 0);
    dialog.edited(at(VOLUME), 40);
    let (number, _) = keep(dialog.ok());
    let mut without = shown(&[]);
    without
        .values
        .retain(|(setting, _)| *setting != SettingAt::own(VOLUME));
    let gone = Problem::NoSuchSetting(SettingAt::own(VOLUME));
    let taken = dialog.take(&[answer(number, without, &[gone])]);
    assert_eq!(taken.failures.len(), 1);
    assert_eq!(
        view(&dialog, VOLUME),
        View {
            position: None,
            available: false
        }
    );
    let (_, changes) = keep(dialog.ok());
    assert_eq!(changes, [change(SOUNDS, &OFF)]);
}

/// What was kept is in use, though its file was not written: the window stays to
/// say so, and the next OK has it written again.
#[test]
fn a_failed_save_keeps_the_window_and_the_next_ok_saves_again() {
    let mut dialog = open();
    dialog.edited(at(SOUNDS), 0);
    let (number, _) = keep(dialog.ok());
    let kept = shown(&[(SOUNDS, OFF)]);
    let taken = dialog.take(&[answer(number, kept, &[Problem::NotSaved])]);
    assert_eq!(taken.next, Next::Stay);
    assert_eq!(taken.failures, [Failure::NotSaved(Asker::Settings)]);
    assert_eq!(view(&dialog, SOUNDS).position, Some(0));
    let (_, changes) = keep(dialog.ok());
    assert_eq!(changes, []);
}

#[test]
fn a_change_made_after_ok_is_kept_before_the_window_closes() {
    let mut dialog = open();
    dialog.edited(at(SOUNDS), 0);
    let (first, _) = keep(dialog.ok());
    dialog.edited(at(SOUNDS), 1);
    dialog.edited(at(VOLUME), 40);
    let taken = dialog.take(&[answer(first, shown(&[(SOUNDS, OFF)]), &[])]);
    assert_eq!(view(&dialog, SOUNDS).position, Some(1));
    let Next::Post(said) = taken.next else {
        panic!("closed over a change that was not sent: {taken:?}");
    };
    let (second, changes) = keep(Some(Asked::Keep(said)));
    let volume = change(VOLUME, &ConfigValue::Integer(40));
    assert_eq!(changes, [change(SOUNDS, &ON), volume]);
    let good = answer(second, shown(&[]), &[]);
    assert_eq!(dialog.take(&[good]), quiet(Next::Close));
}

#[test]
fn a_change_made_after_apply_waits_for_the_next() {
    let mut dialog = open();
    let (number, _) = keep(dialog.apply());
    dialog.edited(at(VOLUME), 40);
    assert_eq!(dialog.apply(), None);
    let good = answer(number, shown(&[]), &[]);
    assert_eq!(dialog.take(&[good]), quiet(Next::Applied));
    assert_eq!(view(&dialog, VOLUME).position, Some(40));
    assert_eq!(keep(dialog.apply()).1.len(), 1);
}

/// A command changed settings while the dialog is open, and its key was pressed
/// again.
#[test]
fn what_is_shown_leaves_a_waiting_change_and_one_whose_keep_is_out() {
    let mut dialog = open();
    dialog.edited(at(VOLUME), 40);
    let of_command = [
        (VOLUME, ConfigValue::Integer(70)),
        (SOUNDS, OFF),
        (FOLLOWS, ON),
    ];
    let show = || ToDialog::Show {
        page: PageId::general(),
        shown: shown(&of_command),
    };
    assert_eq!(dialog.take(&[show()]), shows(PageId::general()));
    assert_eq!(view(&dialog, VOLUME).position, Some(40));
    assert_eq!(view(&dialog, SOUNDS).position, Some(0));
    let (number, _) = keep(dialog.apply());
    dialog.take(&[show()]);
    assert_eq!(view(&dialog, VOLUME).position, Some(40));
    dialog.take(&[answer(number, shown(&[]), &[]), show()]);
    assert_eq!(
        view(&dialog, VOLUME).position,
        Some(70),
        "the newest that is shown, once its keep is answered"
    );
}

/// wxWidgets closes a combo box as its window goes, and tells of a change
/// (`nvda/source/gui/settingsDialogs.py`, `AutoSettingsMixin.onDiscard`).
#[test]
fn nothing_is_sent_after_cancel() {
    let mut dialog = open();
    dialog.edited(at(SOUNDS), 0);
    assert_eq!(dialog.cancel(), Some(FromDialog::Cancel));
    dialog.edited(at(LEVEL), 4);
    assert_eq!(dialog.ok(), None);
    assert_eq!(dialog.apply(), None);
    assert_eq!(dialog.cancel(), None);
    dialog.open(&pages(&SynthId::new("espeak")), &shown(&[]));
    assert_eq!(view(&dialog, SOUNDS).position, Some(1));
}

/// Escape while a keep is out, then the dialog again: the first window's answer
/// neither closes the second nor ends its keep, and only a failed save is told of.
#[test]
fn the_answer_of_a_closed_window_does_nothing_to_the_next() {
    let mut dialog = open();
    dialog.edited(at(SOUNDS), 0);
    let (old, _) = keep(dialog.ok());
    assert_eq!(dialog.cancel(), Some(FromDialog::Cancel));
    let refusal = Problem::NotAllowed(SettingAt::own(SOUNDS));
    let refused = answer(old, shown(&[]), &[refusal]);
    assert_eq!(dialog.take(&[refused]), quiet(Next::Stay));
    dialog.open(&pages(&SynthId::new("espeak")), &shown(&[]));
    dialog.edited(at(VOLUME), 40);
    let (new, _) = keep(dialog.ok());
    assert!(new > old);
    let late = answer(old, shown(&[]), &[Problem::NotSaved]);
    let taken = dialog.take(&[late]);
    assert_eq!(taken.next, Next::Stay);
    assert_eq!(taken.failures, [Failure::NotSaved(Asker::Closed)]);
    assert_eq!(view(&dialog, VOLUME).position, Some(40));
    let good = answer(new, shown(&[]), &[]);
    assert_eq!(dialog.take(&[good]), quiet(Next::Close));
}

#[test]
fn the_volume_is_unavailable_while_it_follows_the_voice() {
    let mut dialog = open();
    assert!(view(&dialog, VOLUME).available);
    dialog.edited(at(FOLLOWS), 1);
    assert!(!view(&dialog, VOLUME).available);
    dialog.edited(at(FOLLOWS), 0);
    assert!(view(&dialog, VOLUME).available);
}

/// A page of another owner, whose setting has the name of one of Verbatim's.
#[test]
fn another_owners_setting_is_its_own_and_goes_with_its_owner() {
    let setting = SettingAt {
        owner: Owner::Extension(ExtensionId("sample".to_owned())),
        name: SOUNDS.to_owned(),
    };
    let mut all = pages(&SynthId::new("espeak"));
    let mut page = all[0].clone();
    let mut control = page.controls().next().expect("it has one").clone();
    control.setting = setting.clone();
    page.parts = vec![Part::Controls(vec![control])];
    all.push(page);
    let last = ControlAt(all.iter().flat_map(Page::controls).count() - 1);
    let mut with = shown(&[]);
    with.values.push((setting.clone(), OFF));
    let mut dialog = Dialog::new();
    dialog.open(&all, &with);
    assert_eq!(dialog.views()[last.0].position, Some(0));
    assert_eq!(view(&dialog, SOUNDS).position, Some(1));
    dialog.edited(last, 1);
    let (number, changes) = keep(dialog.apply());
    assert_eq!(
        changes,
        [Change {
            setting: setting.clone(),
            value: ON
        }]
    );
    let gone = Problem::NoSuchSetting(setting);
    dialog.take(&[answer(number, shown(&[]), &[gone])]);
    assert!(!dialog.views()[last.0].available);
    assert!(view(&dialog, SOUNDS).available);
}

/// What is asked first.
fn first(asked: Option<Asked>) -> ToAsk {
    match asked {
        Some(Asked::First(first)) => first,
        other => panic!("nothing is asked: {other:?}"),
    }
}

/// The place of each log level in its list, and its value.
const INFO: i32 = 1;
const INPUT_OUTPUT: i32 = 3;
const DEBUG: i32 = 4;

fn level(name: &str) -> ConfigValue {
    ConfigValue::Text(name.to_owned())
}

#[test]
fn a_yes_keeps_the_level_with_the_rest_and_it_is_not_asked_again() {
    let mut dialog = open();
    dialog.edited(at(SOUNDS), 0);
    dialog.edited(at(LEVEL), DEBUG);
    let asked = first(dialog.apply());
    assert_eq!(asked.control, at(LEVEL));
    let (number, changes) = keep(dialog.said(&asked, true));
    let debug = level("debug");
    assert_eq!(changes, [change(SOUNDS, &OFF), change(LEVEL, &debug)]);
    let kept = shown(&[(SOUNDS, OFF), (LEVEL, debug)]);
    let good = answer(number, kept, &[]);
    assert_eq!(dialog.take(&[good]), quiet(Next::Applied));
    assert_eq!(keep(dialog.ok()).1, []);
}

/// NVDA keeps the rest and closes, and leaves the control as it is: the next OK or
/// Apply asks again (`nvda/source/gui/settingsDialogs.py`,
/// `PrivacyAndSecuritySettingsPanel.onSave`).
#[test]
fn a_no_keeps_the_rest_and_the_next_press_asks_again() {
    let mut dialog = open();
    dialog.edited(at(SOUNDS), 0);
    dialog.edited(at(LEVEL), DEBUG);
    let asked = first(dialog.apply());
    let (number, changes) = keep(dialog.said(&asked, false));
    assert_eq!(changes, [change(SOUNDS, &OFF)]);
    let kept = || shown(&[(SOUNDS, OFF)]);
    let good = answer(number, kept(), &[]);
    assert_eq!(dialog.take(&[good]), quiet(Next::Applied));
    assert_eq!(view(&dialog, LEVEL).position, Some(DEBUG));
    let asked = first(dialog.ok());
    let (number, changes) = keep(dialog.said(&asked, false));
    assert_eq!(changes, []);
    let good = answer(number, kept(), &[]);
    assert_eq!(dialog.take(&[good]), quiet(Next::Close));
}

/// A level put back, one less detailed, and one Core has already.
#[test]
fn a_level_put_back_or_no_more_detailed_than_info_is_not_asked_about() {
    let mut dialog = open();
    dialog.edited(at(LEVEL), DEBUG);
    dialog.edited(at(LEVEL), INFO);
    assert_eq!(keep(dialog.ok()).1, [change(LEVEL, &level("info"))]);

    let mut dialog = Dialog::new();
    dialog.open(
        &pages(&SynthId::new("espeak")),
        &shown(&[(LEVEL, level("debug"))]),
    );
    dialog.edited(at(LEVEL), INPUT_OUTPUT);
    let _question = first(dialog.apply());
    dialog.edited(at(LEVEL), DEBUG);
    assert_eq!(keep(dialog.apply()).1, [change(LEVEL, &level("debug"))]);
}

/// A level chosen while the keep of an OK is out is asked about before it is sent,
/// and the OK of an Apply that is out asks no sooner.
#[test]
fn a_level_chosen_while_a_keep_is_out_is_asked_about_once_it_is_answered() {
    let mut dialog = open();
    let (number, _) = keep(dialog.apply());
    dialog.edited(at(LEVEL), DEBUG);
    assert_eq!(dialog.ok(), None);
    let good = answer(number, shown(&[]), &[]);
    assert_eq!(dialog.take(&[good]), quiet(Next::PressOk));
    let asked = first(dialog.ok());
    let (number, changes) = keep(dialog.said(&asked, true));
    assert_eq!(changes, [change(LEVEL, &level("debug"))]);
    let good = answer(number, shown(&[(LEVEL, level("debug"))]), &[]);
    assert_eq!(dialog.take(&[good]), quiet(Next::Close));
}

/// Quitting ends the window under the question.
#[test]
fn what_is_said_once_the_window_has_ended_sends_nothing() {
    let mut dialog = open();
    dialog.edited(at(LEVEL), DEBUG);
    let asked = first(dialog.ok());
    assert_eq!(dialog.cancel(), Some(FromDialog::Cancel));
    assert_eq!(dialog.said(&asked, true), None);
}
