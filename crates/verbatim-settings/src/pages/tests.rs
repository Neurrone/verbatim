use std::collections::BTreeSet;

use super::*;
use crate::dialog::{Change, Problem};
use crate::nvda::SETTINGS;
use crate::{ConfigValue, Settings};

fn controls() -> impl Iterator<Item = Control> {
    let windows = pages().into_iter().chain([select_synthesizer()]);
    windows.flat_map(|page| page.controls)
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
            // Core judges what its own list has (its `tests/switching.rs`).
            Kind::ListOfCore => {}
            Kind::Number { least, most } => {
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
    let mut pages = pages();
    pages.push(select_synthesizer());
    let names: BTreeSet<&str> = pages.iter().map(|page| page.id.name.as_str()).collect();
    assert_eq!(names.len(), pages.len());
    assert!(!names.contains(PageId::settings().name.as_str()));
    for page in &pages {
        for off in page
            .controls
            .iter()
            .filter_map(|one| one.off_while.as_ref())
        {
            let by = page.controls.iter().find(|one| one.setting == *off);
            assert_eq!(by.map(|one| &one.kind), Some(&Kind::Check), "{off:?}");
        }
    }
}
