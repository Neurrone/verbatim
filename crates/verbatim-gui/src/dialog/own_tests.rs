//! The running synthesizer's own settings in the dialog, and what becomes of them
//! and of the others when another synthesizer runs.

use verbatim_config::Settings;
use verbatim_config::pages::pages;
use verbatim_model::synth::{RunningSynth, SettingDescriptor, SettingId, SettingValue, SynthId};
use verbatim_test_log::logged;

use super::*;

const DELAYED: &str = "reader.delayed_character_descriptions";
const ON: ConfigValue = ConfigValue::Flag(true);

/// The synthesizer `id` with its rate at `rate`, and eSpeak NG's inflection.
fn running(id: &str, rate: i32) -> RunningSynth {
    let mut settings = vec![SettingDescriptor::standard_numeric("rate", "setting-rate")];
    let mut values = vec![(SettingId::new("rate"), SettingValue::Number(rate))];
    if id == ids::ESPEAK {
        settings.push(SettingDescriptor::standard_numeric(
            "inflection",
            "setting-inflection",
        ));
        values.push((SettingId::new("inflection"), SettingValue::Number(80)));
    }
    RunningSynth {
        synthesizer: SynthId::new(id),
        settings,
        values,
    }
}

/// What Core shows of the defaults while `id` runs at `rate`, or is on its way
/// where there is no rate.
fn shown(id: &str, rate: Option<i32>) -> Shown {
    let list = ids::ALL.map(|id| Choice {
        value: id.to_owned(),
        label: Words::Text(id.to_owned()),
    });
    Shown {
        values: Settings::default().shown(id),
        choices: vec![(SettingAt::synthesizer(), list.into())],
        synthesizer: rate.map(|rate| running(id, rate)),
    }
}

/// The dialog, open while eSpeak NG runs at 50.
fn open() -> Dialog {
    let mut dialog = Dialog::new();
    let pages = pages(&SynthId::new(ids::ESPEAK));
    dialog.open(&pages, &shown(ids::ESPEAK, Some(50)));
    dialog
}

fn number(said: Option<FromDialog>) -> ChangeNumber {
    match said {
        Some(FromDialog::Change { number, .. }) => number,
        other => panic!("not a change: {other:?}"),
    }
}

/// The number of the keep that OK or Apply came to, and how many changes it names.
fn kept(asked: Option<Asked>) -> (ChangeNumber, usize) {
    match asked {
        Some(Asked::Keep(FromDialog::Change {
            number,
            changes,
            how: How::Keep,
        })) => (number, changes.len()),
        other => panic!("not a keep: {other:?}"),
    }
}

const fn answer(number: ChangeNumber, shown: Shown) -> ToDialog {
    ToDialog::Answer {
        number,
        shown,
        problems: Vec::new(),
    }
}

/// Where the rate's slider is.
fn rate(dialog: &Dialog) -> Option<i32> {
    dialog.own_views()[0].position
}

/// The place of the control of `setting` among the pages'.
fn at(dialog: &Dialog, setting: &str) -> ControlAt {
    let window = dialog.window.as_ref().expect("it is open");
    let mut controls = window.controls.iter();
    let place = controls.position(|held| held.control.setting == SettingAt::own(setting));
    ControlAt(place.expect("a page has it"))
}

/// An arrow held on a slider: each step is one try, and at the slider's end, which
/// tells of a move each time the key repeats, none is sent. The control does not go
/// back to a value that an earlier answer shows.
#[test]
fn an_arrow_held_on_a_slider_sends_each_value_once() {
    let mut dialog = open();
    let told: Vec<_> = [98, 99, 100, 100, 100]
        .into_iter()
        .filter_map(|position| dialog.tried(0, position))
        .collect();
    let named = |value: i64| Change {
        setting: SettingAt::own("speech.synth_settings.espeak.rate"),
        value: ConfigValue::Integer(value),
    };
    let expected = [98, 99, 100].into_iter().zip(1..).map(|(value, number)| {
        let number = ChangeNumber(NonZeroU64::new(number).expect("counted from 1"));
        FromDialog::Change {
            number,
            changes: vec![named(value)],
            how: How::Try,
        }
    });
    assert_eq!(told, expected.collect::<Vec<_>>());
    let first = number(told.into_iter().next());
    let _ = dialog.take(&[answer(first, shown(ids::ESPEAK, Some(98)))]);
    assert_eq!(rate(&dialog), Some(100));
}

/// The ring lowers a rate the slider still shows at its end, of which the dialog is
/// not told: a key there has the end tried again, as NVDA's slider sets it at each.
#[test]
fn a_value_that_was_answered_is_tried_again() {
    let mut dialog = open();
    let first = number(dialog.tried(0, 100));
    let _ = dialog.take(&[answer(first, shown(ids::ESPEAK, Some(100)))]);
    let again = number(dialog.tried(0, 100));
    assert!(again > first);
    assert_eq!(dialog.tried(0, 100), None, "that one is waited for");
}

/// Sequence 3: speech runs 72 for a try of 75. The keep's answer, which comes first,
/// leaves the control at 75, and the try's puts it at 72; taken together, in either
/// order of what they say, the newest shown is what the control has.
#[test]
fn a_try_that_speech_changes_shows_what_runs() {
    for together in [false, true] {
        let mut dialog = open();
        let tried = number(dialog.tried(0, 75));
        let (keep, changes) = kept(dialog.apply());
        assert_eq!(changes, 0, "a try is Core's to keep");
        let answers = [
            answer(keep, shown(ids::ESPEAK, Some(75))),
            answer(tried, shown(ids::ESPEAK, Some(72))),
        ];
        if together {
            let _ = dialog.take(&answers);
        } else {
            let [first, second] = answers;
            let _ = dialog.take(&[first]);
            assert_eq!(rate(&dialog), Some(75));
            let _ = dialog.take(&[second]);
        }
        assert_eq!(rate(&dialog), Some(72), "together: {together}");
    }
}

/// Sequence 6: another synthesizer runs. Its own settings take the place of the
/// old one's, and so do its spelling settings, whose unsent edit goes; the edit of
/// any other control stays, and OK sends it.
#[test]
fn an_unsent_edit_of_another_control_stays_through_a_switch() {
    let mut dialog = open();
    let delayed = at(&dialog, DELAYED);
    let cap = at(&dialog, "speech.spelling.espeak.say_cap_for_capitals");
    dialog.edited(delayed, 1);
    dialog.edited(cap, 1);
    let switched = ToDialog::Show {
        page: PageId::settings(),
        shown: shown(ids::ONECORE, Some(30)),
    };
    let taken = dialog.take(std::slice::from_ref(&switched));
    assert!(taken.own_anew);
    assert_eq!(rate(&dialog), Some(30));
    assert_eq!(dialog.own_views().len(), 1, "it has no inflection");
    let ControlAt(cap) = cap;
    assert_eq!(dialog.views()[cap].position, Some(0));
    let Some(Asked::Keep(FromDialog::Change { changes, .. })) = dialog.ok() else {
        panic!("OK keeps");
    };
    let edit = Change {
        setting: SettingAt::own(DELAYED),
        value: ON,
    };
    assert_eq!(changes, [edit]);
    assert!(!dialog.take(&[switched]).own_anew, "it runs already");
}

/// While a synthesizer is on its way, the controls stay the old one's, and what is
/// kept of its spelling meanwhile is shown.
#[test]
fn in_a_switch_the_controls_stay_as_they_are() {
    let mut dialog = open();
    let cap = at(&dialog, "speech.spelling.espeak.say_cap_for_capitals");
    dialog.edited(cap, 1);
    let (keep, _) = kept(dialog.apply());
    let answers = [answer(keep, shown(ids::ONECORE, None))];
    let (taken, lines) = logged(|| dialog.take(&answers));
    assert_eq!(lines.len(), 0, "{lines:?}");
    assert!(!taken.own_anew);
    assert_eq!(rate(&dialog), Some(50));
    let ControlAt(cap) = cap;
    assert_eq!(dialog.views()[cap].position, Some(1));
}

/// A try that a switch began before speech had answered has no answer of its own:
/// the switch's settles it, whose number is greater, though the same synthesizer
/// runs again.
#[test]
fn the_answer_of_a_switch_settles_a_try_that_was_owed_one() {
    let mut dialog = open();
    let _ = dialog.tried(0, 60);
    let shows = shown(ids::ESPEAK, Some(60));
    dialog.open_select(&verbatim_config::pages::select_synthesizer(), &shows);
    dialog.select_edited(1);
    let switch = number(dialog.select_ok());
    let taken = dialog.take(&[ToDialog::Answer {
        number: switch,
        shown: shown(ids::ESPEAK, Some(50)),
        problems: vec![Problem::CouldNotUse(Change {
            setting: SettingAt::synthesizer(),
            value: ConfigValue::Text(ids::ONECORE.to_owned()),
        })],
    }]);
    assert!(!taken.own_anew, "nothing is built again");
    assert_eq!(rate(&dialog), Some(50));
}

/// What is tried after OK, before Core has answered, is kept too: OK sends one more
/// keep, and closes the window by that.
#[test]
fn a_try_after_ok_is_kept_by_one_more_keep() {
    let mut dialog = open();
    let (keep, _) = kept(dialog.ok());
    let tried = number(dialog.tried(0, 60));
    let shows = || shown(ids::ESPEAK, Some(60));
    // The try is answered first, so nothing of the control waits.
    let _ = dialog.take(&[answer(tried, shows())]);
    let Next::Post(more) = dialog.take(&[answer(keep, shows())]).next else {
        panic!("one more keep is sent");
    };
    let last = number(Some(more));
    assert_eq!(dialog.take(&[answer(last, shows())]).next, Next::Close);
}

/// A control that is being destroyed tells of a change, of which nothing is sent
/// after Cancel.
#[test]
fn nothing_is_tried_after_cancel() {
    let mut dialog = open();
    assert_eq!(dialog.cancel(), Some(FromDialog::Cancel));
    assert_eq!(dialog.tried(0, 60), None);
}

/// Enter on the synthesizer's name opens Select Synthesizer, and no other control
/// opens anything.
#[test]
fn the_synthesizers_name_opens_select_synthesizer() {
    let dialog = open();
    let page = PageId::synthesizer();
    let name = at(&dialog, "speech.synthesizer");
    assert_eq!(dialog.enters(name), Some(FromDialog::Open { page }));
    assert_eq!(dialog.enters(at(&dialog, DELAYED)), None);
    let ControlAt(name) = name;
    assert_eq!(dialog.views()[name].position, Some(0));
}

/// A setting whose label key names no message is shown by its id, which is logged
/// once and not with each answer.
#[test]
fn a_setting_with_no_label_is_called_by_its_id() {
    let mut shows = shown(ids::ESPEAK, Some(50));
    let synthesizer = shows.synthesizer.as_mut().expect("one runs");
    synthesizer.settings[0] = SettingDescriptor::standard_numeric("rate", "no-such-message");
    let mut dialog = Dialog::new();
    let pages = pages(&SynthId::new(ids::ESPEAK));
    let (_, lines) = logged(|| {
        dialog.open(&pages, &shows);
        let page = PageId::settings();
        dialog.take(&[ToDialog::Show { page, shown: shows }])
    });
    let warned = [verbatim_log::LineKind::Warning];
    assert_eq!(verbatim_test_log::kinds(&lines), warned);
    let labels: Vec<_> = dialog.own_controls().map(|one| one.label.clone()).collect();
    assert_eq!(
        labels,
        ["rate:", "&Inflection:"].map(|label| Words::Text(label.to_owned()))
    );
}

/// Each kind of setting has NVDA's control of it, with its ends and steps, and is
/// tried by the value the control has: a voice by its id. A voice that is not among
/// those there are leaves the control unavailable.
#[test]
fn each_kind_of_setting_has_its_control() {
    let voice = |id: &str| SettingValue::Choice(id.to_owned());
    let mut shows = shown(ids::ONECORE, Some(50));
    let synthesizer = shows.synthesizer.as_mut().expect("one runs");
    synthesizer.settings.extend([
        SettingDescriptor::Toggle {
            id: SettingId::new("rate-boost"),
            label_key: "setting-rate-boost".to_owned(),
        },
        SettingDescriptor::Choice {
            id: SettingId::new("voice"),
            label_key: "setting-voice".to_owned(),
            options: ["hazel", "david"]
                .map(|id| (id.to_owned(), format!("Microsoft {id}")))
                .into(),
        },
    ]);
    synthesizer.values.extend([
        (SettingId::new("rate-boost"), SettingValue::Toggle(false)),
        (SettingId::new("voice"), voice("david")),
    ]);
    let mut gone = shows.clone();
    let mut dialog = Dialog::new();
    dialog.open(&pages(&SynthId::new(ids::ONECORE)), &shows);
    let made: Vec<_> = dialog
        .own_controls()
        .map(|one| window::control(one, &[]))
        .collect();
    let [rate, boost, voices] = &made[..] else {
        panic!("three controls");
    };
    assert_eq!((rate.least, rate.most), (0, 100));
    assert_eq!((rate.step, rate.large_step), (1, 10));
    let names = [rate, boost, voices].map(|control| control.name.as_str());
    assert_eq!(
        names,
        ["Rate:", "Rate boost", "Voice:"],
        "the colons are NVDA's"
    );
    assert_eq!(voices.options, ["Microsoft hazel", "Microsoft david"]);
    let positions = |dialog: &Dialog| -> Vec<_> {
        let views = dialog.own_views().into_iter();
        views.map(|view| (view.position, view.available)).collect()
    };
    let at = |position| (Some(position), true);
    assert_eq!(positions(&dialog), [at(50), at(0), at(1)]);
    let mut tries = |place, position| match dialog.tried(place, position) {
        Some(FromDialog::Change { changes, .. }) => changes[0].value.clone(),
        other => panic!("not a change: {other:?}"),
    };
    assert_eq!(tries(1, 1), ON);
    assert_eq!(tries(2, 0), ConfigValue::Text("hazel".to_owned()));
    let values = &mut gone.synthesizer.as_mut().expect("one runs").values;
    values[2].1 = voice("removed");
    let page = PageId::settings();
    let mut dialog = Dialog::new();
    dialog.open(&pages(&SynthId::new(ids::ONECORE)), &shows);
    let (_, lines) = logged(|| dialog.take(&[ToDialog::Show { page, shown: gone }]));
    assert_eq!(positions(&dialog)[2], (None, false));
    let warned = [verbatim_log::LineKind::Warning];
    assert_eq!(verbatim_test_log::kinds(&lines), warned);
}
