//! The roles and states of a rule file: the model's, and those the design
//! lists that the model does not have yet.
//!
//! A name moves out of the lists here when the model gains it: the tests
//! fail until it does. Then its rules match without a change to them.

use std::fmt::Debug;

use verbatim_model::{Role, State};

use crate::names::Vocabulary;

/// A role or state as a rule names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ModelName<T> {
    /// One the model has.
    Model(T),
    /// One it does not have yet, which no control has.
    Planned(PlannedName),
}

/// The role a rule names.
pub type RoleName = ModelName<Role>;

/// The state a rule names.
pub type StateName = ModelName<State>;

/// A name the model does not have yet, always one of the lists here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PlannedName(&'static str);

impl PlannedName {
    /// The name in a rule file.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

/// A list of the model's: the roles or the states.
pub trait OfModel: Copy + Debug + PartialEq {
    /// The names the design adds to it, with spaces between them.
    const PLANNED: &'static str;
    /// The one of this name.
    fn of_name(name: &str) -> Option<Self>;
    /// Its name.
    fn its_name(self) -> String;
    /// Every one the model has.
    fn all() -> Vec<Self>;
}

impl OfModel for Role {
    // "Roles the skeleton adds" in the design.
    const PLANNED: &'static str = "\
        heading paragraph block-quote section article region landmark figure caption \
        footnote endnote note comment suggestion definition marked-content \
        inserted-content deleted-content page footer form frame internal-frame \
        text-frame embedded-object icon desktop-icon image-map canvas shape \
        chart-element video audio switch label box panel filler line ruler viewport \
        layered-pane root-pane scroll-pane split-pane glass-pane option-pane \
        desktop-pane directory-pane input-window edit-bar rich-edit password-edit \
        date-editor check-menu-item radio-menu-item tear-off-menu color-chooser \
        file-chooser font-chooser table-body table-footer redundant-object";

    fn of_name(name: &str) -> Option<Self> {
        Self::named(name)
    }

    fn its_name(self) -> String {
        self.name()
    }

    fn all() -> Vec<Self> {
        Self::ALL.into_iter().collect()
    }
}

impl OfModel for State {
    // "States the skeleton adds" in the design.
    const PLANNED: &'static str = "\
        editable modal autocomplete clickable on multi-selectable indeterminate \
        draggable dragging drop-target sorted sorted-ascending sorted-descending \
        has-long-description has-details has-formula has-comment has-note obscured \
        cropped overflowing unlocked pinned iconified defunct internal-link \
        has-popup-dialog has-popup-grid has-popup-list has-popup-tree";

    fn of_name(name: &str) -> Option<Self> {
        Self::named(name)
    }

    fn its_name(self) -> String {
        self.name()
    }

    fn all() -> Vec<Self> {
        Self::ALL.into_iter().collect()
    }
}

impl<T: OfModel> ModelName<T> {
    /// Its name in a rule file.
    #[must_use]
    pub fn name(self) -> String {
        match self {
            Self::Model(one) => one.its_name(),
            Self::Planned(name) => name.as_str().to_owned(),
        }
    }
}

impl<T: OfModel> Vocabulary for ModelName<T> {
    fn named(name: &str) -> Option<Self> {
        let mut planned = T::PLANNED.split_whitespace();
        T::of_name(name).map(Self::Model).or_else(|| {
            let planned = planned.find(|each| *each == name);
            planned.map(|name| Self::Planned(PlannedName(name)))
        })
    }

    fn names() -> Vec<String> {
        let model = T::all().into_iter().map(T::its_name);
        model
            .chain(T::PLANNED.split_whitespace().map(str::to_owned))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names in backticks on the design's line that starts so.
    fn listed(start: &str) -> Vec<String> {
        let design = include_str!("../../../docs/design/extension-rules.md");
        let line = design
            .lines()
            .find(|line| line.starts_with(start))
            .unwrap_or_else(|| panic!("the design has no line starting {start}"));
        let names = line.split('`').skip(1).step_by(2);
        names.map(str::to_owned).collect()
    }

    fn sorted(names: impl IntoIterator<Item = String>) -> Vec<String> {
        let mut names: Vec<String> = names.into_iter().collect();
        names.sort();
        names
    }

    #[test]
    fn a_planned_name_is_dropped_once_the_model_has_it() {
        fn check<T: OfModel>() {
            for name in T::PLANNED.split_whitespace() {
                assert_eq!(T::of_name(name), None, "remove `{name}` from its list");
            }
        }
        check::<Role>();
        check::<State>();
    }

    #[test]
    fn the_names_are_the_designs() {
        let roles = [
            listed("- *Roles that exist:*"),
            listed("- *Roles the skeleton adds,*"),
        ];
        assert_eq!(sorted(RoleName::names()), sorted(roles.concat()));
        let states = [
            listed("- *States:*"),
            listed("- *States the skeleton adds:*"),
        ];
        assert_eq!(sorted(StateName::names()), sorted(states.concat()));
    }
}
