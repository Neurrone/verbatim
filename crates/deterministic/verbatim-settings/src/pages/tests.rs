use std::collections::BTreeSet;

use super::*;
use crate::dialog::{Change, Problem};
use crate::nvda::{MANY, settings};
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

/// Each key of the settings file has a control, a reason for none or the mark of one
/// that nothing reads, and never two of them, so that a new setting is not forgotten.
#[test]
fn each_setting_is_on_one_page_or_has_a_reason_for_none() {
    let mut placed: Vec<String> = controls().map(|control| control.setting.name).collect();
    placed.extend(NO_CONTROL.iter().map(|&(key, _)| key.to_owned()));
    placed.extend(unread().into_iter().map(|(key, _)| key));
    placed.sort();
    let mut keys: Vec<String> = settings().into_iter().map(|(key, _)| key).collect();
    keys.sort_unstable();
    assert_eq!(placed, keys);
}

/// Each setting's key is named, as code, on the page of the file's format, under the
/// heading of its own section.
#[test]
fn each_setting_is_named_on_the_page_of_the_files_format() {
    const PAGE: &str = "books/dev/src/reference/settings-format.md";
    let text = include_str!("../../../../../books/dev/src/reference/settings-format.md");
    for (key, _) in settings() {
        let (heading, name) = match key.rsplit_once('.') {
            Some((section, name)) => {
                let section = section.replace(crate::nvda::MANY, "<synthesizer>");
                (format!("`[{section}]`"), name)
            }
            None => ("Outside any section".to_owned(), key.as_str()),
        };
        let (_, after) = text
            .split_once(&format!("\n### {heading}\n"))
            .unwrap_or_else(|| panic!("{PAGE} lacks the section of {key}, {heading}"));
        let section = after.split("\n#").next().unwrap();
        assert!(
            section.contains(&format!("`{name}`")),
            "{PAGE} lacks {key} under {heading}"
        );
    }
}

/// The settings take every value a control gives, and refuse one past an end of a
/// number, so that a control neither fails on OK nor leaves out a value.
#[test]
fn the_settings_take_every_value_of_a_control_and_none_beyond() {
    for control in controls() {
        let taken = |value| assert!(given(&control, value).is_ok(), "{control:?}");
        match &control.kind {
            Kind::Check | Kind::SkipEffects => [true, false]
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

/// The levels that write more than info are asked about, and no other level is.
#[test]
fn only_a_log_level_more_detailed_than_info_is_asked_about() {
    let asked = controls()
        .find(|control| control.setting.name == "log_level")
        .and_then(|control| control.asks);
    let levels = ["debug_warning", "input_output", "debug"];
    let levels = levels.map(|level| ConfigValue::Text(level.to_owned()));
    assert_eq!(asked.expect("it asks").before, levels);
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
