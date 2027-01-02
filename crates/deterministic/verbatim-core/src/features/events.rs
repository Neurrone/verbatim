//! What runs for each kind of event, top to bottom: browse mode's document, the
//! control's behaviours, the default, then the built-in handlers written after it.
//! The extensions' hooks run before each list but the caret's, and are not
//! written in it
//! (ADR 0007, "The rewrite", "How the source is organized"). An entry's place is the
//! only link between entries of different features, and a behaviour's entry,
//! `entry!(B => f)`, runs only on a control with behaviour `B`. An event that comes
//! to be handled begins with its row of `nvda_events!` (`machinery/commands_and_events/event_names.rs`), which
//! names its list here.
//!
//! The probe's entries, last in a list, are compiled only for the crate's
//! tests and the replay.

#[cfg(test)]
use super::probe;
use crate::control_behaviours::iaccessible::sys_tree_view32;
use crate::control_behaviours::uia;
use crate::features::announcement::default;
use crate::features::editable_text::{self, selection};
use crate::features::progress_bar;
use crate::machinery::commands_and_events::event_data::{
    Alert, Caret, DescriptionChange, ElementSelected, Entered, Gained, Hide, NameChange,
    Notification, Selection, SelectionAdd, SelectionRemove, SelectionWithin, Show, StateChange,
    TextChange, ValueChange, WindowOpened,
};
use crate::machinery::commands_and_events::events::{Entry, entry};

/// A focus committed. The acceptance's rules judged it before the commit.
pub const GAIN_FOCUS: &[Entry<Gained>] = &[
    entry!(default::gain_focus),
    #[cfg(any(test, feature = "sim"))]
    entry!(super::probe::gained),
    #[cfg(test)]
    entry!(probe::scripted),
];

/// An ancestor the focus entered.
pub const FOCUS_ENTERED: &[Entry<Entered>] = &[
    entry!(default::focus_entered),
    #[cfg(any(test, feature = "sim"))]
    entry!(super::probe::entered),
    #[cfg(test)]
    entry!(probe::scripted),
];

/// A change of states.
pub const STATE_CHANGE: &[Entry<StateChange>] = &[
    entry!(default::state_change), // NVDAObjects/__init__.py 1341 to 1356
    entry!(TreeViewItem => sys_tree_view32::say_item_count), // after it, sysTreeView32.py 216 to 226
    #[cfg(test)]
    entry!(probe::scripted),
];

/// A change of name.
pub const NAME_CHANGE: &[Entry<NameChange>] = &[
    entry!(default::name_change), // NVDAObjects/__init__.py 1409 to 1413
    #[cfg(test)]
    entry!(probe::scripted),
];

/// A change of value.
pub const VALUE_CHANGE: &[Entry<ValueChange>] = &[
    entry!(EditableText => editable_text::value_change), // UIA/__init__.py 2511 to 2514
    entry!(ProgressBar => progress_bar::value_change),   // behaviors.py 43 to 86
    entry!(default::value_change),                       // NVDAObjects/__init__.py 1403 to 1407
    #[cfg(test)]
    entry!(probe::scripted),
];

/// A change of description.
pub const DESCRIPTION_CHANGE: &[Entry<DescriptionChange>] = &[
    entry!(default::description_change), // NVDAObjects/__init__.py 1415 to 1419
    #[cfg(test)]
    entry!(probe::scripted),
];

/// An alert.
pub const ALERT: &[Entry<Alert>] = &[
    #[cfg(test)]
    entry!(probe::scripted),
];

/// A selection.
pub const SELECTION: &[Entry<Selection>] = &[
    entry!(default::selection), // NVDAObjects/__init__.py 1308 to 1339
    #[cfg(test)]
    entry!(probe::scripted),
];

/// An addition to a selection.
pub const SELECTION_ADD: &[Entry<SelectionAdd>] = &[
    entry!(default::selection_add), // IAccessible/__init__.py 2086
    #[cfg(test)]
    entry!(probe::scripted),
];

/// A removal from a selection.
pub const SELECTION_REMOVE: &[Entry<SelectionRemove>] = &[
    entry!(default::selection_remove), // IAccessible/__init__.py 2089
    #[cfg(test)]
    entry!(probe::scripted),
];

/// A change of the selection within a control.
pub const SELECTION_WITHIN: &[Entry<SelectionWithin>] = &[
    entry!(default::selection_within), // IAccessible/__init__.py 2092
    #[cfg(test)]
    entry!(probe::scripted),
];

/// A control shown.
pub const SHOW: &[Entry<Show>] = &[
    #[cfg(test)]
    entry!(probe::scripted),
];

/// A control hidden.
pub const HIDE: &[Entry<Hide>] = &[
    #[cfg(test)]
    entry!(probe::scripted),
];

/// A caret moved.
pub const CARET: &[Entry<Caret>] = &[
    entry!(SelectionDetected => selection::caret), // NVDAObjects/behaviors.py 346 to 349
    #[cfg(test)]
    entry!(probe::scripted),
];

/// A change of text.
pub const TEXT_CHANGE: &[Entry<TextChange>] = &[
    #[cfg(test)]
    entry!(probe::scripted),
];

/// A UI Automation element selected.
pub const ELEMENT_SELECTED: &[Entry<ElementSelected>] = &[
    #[cfg(test)]
    entry!(probe::scripted),
];

/// A UI Automation window opened.
pub const WINDOW_OPENED: &[Entry<WindowOpened>] = &[
    #[cfg(test)]
    entry!(probe::scripted),
];

/// A UI Automation notification.
pub const NOTIFICATION: &[Entry<Notification>] = &[
    entry!(uia::notification), // UIA/__init__.py 2528 to 2557
    #[cfg(test)]
    entry!(probe::scripted),
];
