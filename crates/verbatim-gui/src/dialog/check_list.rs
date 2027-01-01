//! The lists of check boxes among a window's controls. Each check box is a control
//! with a setting of its own; what the list adds is that they go to Core together,
//! which judges them by one rule.

use std::ops::Range;

use verbatim_settings::dialog::{Problem, Words};
use verbatim_settings::pages::{Page, Part};

use super::{Failure, Said, Waiting, Window};

/// One list.
#[derive(Debug)]
pub(super) struct Together {
    /// The places of its check boxes among the window's controls.
    places: Range<usize>,
    /// What the user is told where Core does not allow what is checked: its rule.
    rule: Words,
    /// The title of its page.
    page: Words,
    /// Its label.
    label: Words,
}

/// The lists of `pages`, whose controls are the window's in their order.
pub(super) fn of(pages: &[Page]) -> Vec<Together> {
    let mut lists = Vec::new();
    let mut place = 0_usize;
    for page in pages {
        for part in &page.parts {
            let first = place;
            place = place.saturating_add(part.controls().len());
            match part {
                Part::CheckList(list) => lists.push(Together {
                    places: first..place,
                    rule: list.rule.clone(),
                    page: page.title.clone(),
                    label: list.label.clone(),
                }),
                Part::Controls(_) | Part::Group { .. } | Part::OfSynthesizer => {}
            }
        }
    }
    lists
}

impl Window {
    /// The control at `place` was changed: where it is of a list, every other of that
    /// waits to be sent too, as it is shown.
    pub(super) fn wait_together(&mut self, place: usize) {
        let mut lists = self.lists.iter();
        let list = lists.find(|list| list.places.contains(&place));
        let checks = list.and_then(|list| self.controls.get_mut(list.places.clone()));
        for held in checks.into_iter().flatten() {
            if let Some(value) = held.value().cloned() {
                held.change = Some(Waiting::Edited(value, Said::Nothing));
            }
        }
    }

    /// What to tell the user where `problem` is that Core does not allow what is
    /// checked in a list. A check box alone can have either value, so a refusal of one
    /// is of the list.
    pub(super) fn rule_broken(&self, problem: &Problem) -> Option<Failure> {
        let Problem::NotAllowed(setting) = problem else {
            return None;
        };
        let mut lists = self.lists.iter();
        let list = lists.find(|list| {
            let checks = self.controls.get(list.places.clone());
            let mut checks = checks.into_iter().flatten();
            checks.any(|held| held.control.setting == *setting)
        })?;
        Some(Failure::AgainstRule {
            rule: list.rule.clone(),
            page: list.page.clone(),
            list: list.label.clone(),
        })
    }
}
