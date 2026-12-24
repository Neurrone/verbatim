//! The roles and states of a rule file: the model's, and those the design
//! lists that the model does not have yet.
//!
//! A name moves out of the tables here when the model gains it: the tests
//! fail until it does. Then its rules match without a change to them.

use verbatim_model::{Role, State};

use crate::names::Vocabulary;

/// The role a rule names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RoleName {
    /// One the model has.
    Model(Role),
    /// One it does not have yet, which no control has.
    Planned(PlannedRole),
}

/// The state a rule names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum StateName {
    /// One the model has.
    Model(State),
    /// One it does not have yet, which no control has.
    Planned(PlannedState),
}

/// The name of a role the model does not have yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PlannedRole(&'static str);

/// The name of a state the model does not have yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PlannedState(&'static str);

impl PlannedRole {
    /// Every one: "Roles the skeleton adds" in the design.
    pub const ALL: &[Self] = &[
        Self("heading"),
        Self("paragraph"),
        Self("block-quote"),
        Self("section"),
        Self("article"),
        Self("region"),
        Self("landmark"),
        Self("figure"),
        Self("caption"),
        Self("footnote"),
        Self("endnote"),
        Self("note"),
        Self("comment"),
        Self("suggestion"),
        Self("definition"),
        Self("marked-content"),
        Self("inserted-content"),
        Self("deleted-content"),
        Self("page"),
        Self("footer"),
        Self("form"),
        Self("frame"),
        Self("internal-frame"),
        Self("text-frame"),
        Self("embedded-object"),
        Self("icon"),
        Self("desktop-icon"),
        Self("image-map"),
        Self("canvas"),
        Self("shape"),
        Self("chart-element"),
        Self("video"),
        Self("audio"),
        Self("switch"),
        Self("label"),
        Self("box"),
        Self("panel"),
        Self("filler"),
        Self("line"),
        Self("ruler"),
        Self("viewport"),
        Self("layered-pane"),
        Self("root-pane"),
        Self("scroll-pane"),
        Self("split-pane"),
        Self("glass-pane"),
        Self("option-pane"),
        Self("desktop-pane"),
        Self("directory-pane"),
        Self("input-window"),
        Self("edit-bar"),
        Self("rich-edit"),
        Self("password-edit"),
        Self("date-editor"),
        Self("check-menu-item"),
        Self("radio-menu-item"),
        Self("tear-off-menu"),
        Self("color-chooser"),
        Self("file-chooser"),
        Self("font-chooser"),
        Self("table-body"),
        Self("table-footer"),
        Self("redundant-object"),
    ];

    /// Its name in a rule file.
    #[must_use]
    pub const fn name(self) -> &'static str {
        self.0
    }
}

impl PlannedState {
    /// Every one: "States the skeleton adds" in the design.
    pub const ALL: &[Self] = &[
        Self("editable"),
        Self("modal"),
        Self("autocomplete"),
        Self("clickable"),
        Self("on"),
        Self("multi-selectable"),
        Self("indeterminate"),
        Self("draggable"),
        Self("dragging"),
        Self("drop-target"),
        Self("sorted"),
        Self("sorted-ascending"),
        Self("sorted-descending"),
        Self("has-long-description"),
        Self("has-details"),
        Self("has-formula"),
        Self("has-comment"),
        Self("has-note"),
        Self("obscured"),
        Self("cropped"),
        Self("overflowing"),
        Self("unlocked"),
        Self("pinned"),
        Self("iconified"),
        Self("defunct"),
        Self("internal-link"),
        Self("has-popup-dialog"),
        Self("has-popup-grid"),
        Self("has-popup-list"),
        Self("has-popup-tree"),
    ];

    /// Its name in a rule file.
    #[must_use]
    pub const fn name(self) -> &'static str {
        self.0
    }
}

impl RoleName {
    /// Its name in a rule file.
    #[must_use]
    pub fn name(self) -> String {
        match self {
            Self::Model(role) => role.name(),
            Self::Planned(role) => role.name().to_owned(),
        }
    }
}

impl StateName {
    /// Its name in a rule file.
    #[must_use]
    pub fn name(self) -> String {
        match self {
            Self::Model(state) => state.name(),
            Self::Planned(state) => state.name().to_owned(),
        }
    }
}

impl Vocabulary for RoleName {
    fn named(name: &str) -> Option<Self> {
        let planned = || PlannedRole::ALL.iter().find(|each| each.0 == name);
        Role::named(name)
            .map(Self::Model)
            .or_else(|| planned().copied().map(Self::Planned))
    }

    fn names() -> Vec<String> {
        let model = Role::ALL.into_iter().map(Role::name);
        model
            .chain(PlannedRole::ALL.iter().map(|each| each.0.to_owned()))
            .collect()
    }
}

impl Vocabulary for StateName {
    fn named(name: &str) -> Option<Self> {
        let planned = || PlannedState::ALL.iter().find(|each| each.0 == name);
        State::named(name)
            .map(Self::Model)
            .or_else(|| planned().copied().map(Self::Planned))
    }

    fn names() -> Vec<String> {
        let model = State::ALL.into_iter().map(State::name);
        model
            .chain(PlannedState::ALL.iter().map(|each| each.0.to_owned()))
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
        for role in PlannedRole::ALL {
            assert_eq!(Role::named(role.0), None, "remove it from PlannedRole::ALL");
        }
        for state in PlannedState::ALL {
            assert_eq!(
                State::named(state.0),
                None,
                "remove it from PlannedState::ALL"
            );
        }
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
