use std::collections::BTreeSet;

use super::*;
use crate::dialog::{Change, Problem};
use crate::nvda::{MANY, SETTINGS};
use crate::{ConfigValue, Settings};

/// Every window, with the settings of each synthesizer by their keys.
fn every_window() -> Vec<Page> {
    windows(&SynthId::new(MANY))
}

/// Every control that changes its setting.
fn controls() -> impl Iterator<Item = Control> {
    let windows = every_window();
    let controls = windows.iter().flat_map(Page::controls).cloned();
    let changing = controls.filter(|control| !matches!(control.kind, Kind::Named { .. }));
    changing.collect::<Vec<_>>().into_iter()
}

/// What the settings make of `control` at `value`.
fn given(control: &Control, value: ConfigValue) -> Result<Settings, Vec<Problem>> {
    let setting = control.setting.clone();
    Settings::default().with(&[Change { setting, value }])
}

/// Each key of the settings file has a control or a reason for none, and never
/// both, so that a new setting is not forgotten.
#[test]
fn each_setting_is_on_one_page_or_has_a_reason_for_none() {
    let mut placed: Vec<String> = controls().map(|control| control.setting.name).collect();
    placed.extend(NO_CONTROL.iter().map(|&(key, _)| key.to_owned()));
    placed.sort();
    let mut keys: Vec<&str> = SETTINGS.iter().map(|&(key, _)| key).collect();
    keys.sort_unstable();
    assert_eq!(placed, keys);
}

/// The settings take every value a control gives, and refuse one past an end of a
/// number, so that a control neither fails on OK nor leaves out a value.
#[test]
fn the_settings_take_every_value_of_a_control_and_none_beyond() {
    for control in controls() {
        let taken = |value| assert!(given(&control, value).is_ok(), "{control:?}");
        match &control.kind {
            Kind::Check => [true, false]
                .map(ConfigValue::Flag)
                .into_iter()
                .for_each(taken),
            Kind::Choice(all) => {
                assert!(!all.is_empty(), "{control:?}");
                let values = all.iter().map(|one| one.value.clone());
                values.map(ConfigValue::Text).for_each(taken);
            }
            Kind::AudioDevices { .. } => {
                let ids = ["default", "{0.0.0.00000000}.{2f3b1c8e}"];
                let values = ids.map(|id| ConfigValue::Text(id.to_owned()));
                values.into_iter().for_each(taken);
            }
            // Core judges what its own list has (its `tests/switching.rs`).
            Kind::ListOfCore | Kind::Named { .. } => {}
            Kind::Number { least, most, .. } | Kind::Typed { least, most } => {
                [*least, *most]
                    .map(|end| ConfigValue::Integer(end.into()))
                    .into_iter()
                    .for_each(taken);
                for beyond in [i64::from(*least) - 1, i64::from(*most) + 1] {
                    let refused = given(&control, ConfigValue::Integer(beyond));
                    let why = vec![Problem::NotAllowed(control.setting.clone())];
                    assert_eq!(refused, Err(why), "{beyond}");
                }
            }
        }
    }
}

/// Of the check boxes of a list the settings take every choice given together, but
/// none checked, which is what its rule is about.
#[test]
fn a_list_of_check_boxes_takes_every_choice_but_none_checked() {
    let windows = every_window();
    let parts = windows.iter().flat_map(|page| &page.parts);
    let lists: Vec<&CheckList> = parts
        .filter_map(|part| match part {
            Part::CheckList(list) => Some(list),
            Part::Controls(_) | Part::Group { .. } | Part::OfSynthesizer => None,
        })
        .collect();
    assert_eq!(lists.len(), 1);
    for list in lists {
        for choice in 0..1_u32 << list.checks.len() {
            let given = list.checks.iter().enumerate().map(|(place, check)| Change {
                setting: check.setting.clone(),
                value: ConfigValue::Flag(choice >> place & 1 == 1),
            });
            let judged = Settings::default().with(&given.collect::<Vec<_>>());
            let settings = list.checks.iter().map(|check| check.setting.clone());
            let refused: Vec<_> = settings.map(Problem::NotAllowed).collect();
            assert_eq!(judged.err(), (choice == 0).then_some(refused), "{choice:b}");
        }
    }
}

/// The levels that write more than info are asked about, and no other value of any
/// control is.
#[test]
fn only_a_log_level_more_detailed_than_info_is_asked_about() {
    let asked: Vec<_> = controls()
        .filter_map(|control| Some((control.setting.name, control.asks?.before)))
        .collect();
    let levels = ["debug_warning", "input_output", "debug"];
    let levels = levels.map(|level| ConfigValue::Text(level.to_owned()));
    assert_eq!(asked, [("log_level".to_owned(), levels.to_vec())]);
}

/// Each page has its own name, which is not the one that asks for no page, and a
/// control goes off only by a check box of its own page.
#[test]
fn a_page_is_found_by_its_name_and_holds_what_its_controls_need() {
    let pages = every_window();
    let names: BTreeSet<&str> = pages.iter().map(|page| page.id.name.as_str()).collect();
    assert_eq!(names.len(), pages.len());
    assert!(!names.contains(PageId::settings().name.as_str()));
    for page in &pages {
        for off in page.controls().filter_map(|one| one.off_while.as_ref()) {
            let by = page.controls().find(|one| one.setting == *off);
            assert_eq!(by.map(|one| &one.kind), Some(&Kind::Check), "{off:?}");
        }
    }
}

/// A page that is entered from another is a window's, and the setting it is entered
/// for is one that window changes.
#[test]
fn what_a_named_control_opens_can_change_it() {
    let windows = every_window();
    for control in windows.iter().flat_map(Page::controls) {
        let Kind::Named { enter, .. } = &control.kind else {
            continue;
        };
        let opened = windows.iter().find(|page| page.id == *enter);
        let mut controls = opened.expect("it is a window's").controls();
        let changes = controls.any(|one| one.setting == control.setting);
        assert!(changes, "{control:?}");
    }
}
