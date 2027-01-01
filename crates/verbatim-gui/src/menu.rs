//! Verbatim's menu: one table, a row for each item in the order they are shown, and
//! all that an item is but the words of its label (`verbatim.ftl`). The C++ layer
//! builds what it is given and returns the place of the row that was chosen.

use verbatim_log::{self as log, Category};

use crate::bridge::ffi;
use crate::gui_core::{GuiCore, exit_chosen};
use crate::of_core::Acting;

/// A row's label, with its mnemonic, in the user's language.
type Label = fn() -> String;

/// A row of the menu.
#[derive(Clone, Copy)]
enum Row {
    /// An item, and what choosing it does.
    Item(Label, fn(&GuiCore)),
    /// A line between the rows before it and those after.
    Separator,
    /// A menu of its own, with its rows.
    Submenu(Label, &'static [Self]),
}

/// The menu: NVDA's (`gui/__init__.py` 645 to 674, 743 to 752, 800 to 838), less the
/// items and submenus of what Verbatim does not have.
const MENU: &[Row] = &[
    Row::Submenu(
        || verbatim_i18n::t!("menu-preferences"),
        &[Row::Item(|| verbatim_i18n::t!("menu-settings"), settings)],
    ),
    Row::Separator,
    Row::Item(
        || verbatim_i18n::t!("menu-save-configuration"),
        save_configuration,
    ),
    Row::Separator,
    Row::Item(|| verbatim_i18n::t!("menu-exit"), exit),
];

/// Settings: the settings dialog is asked for.
pub(crate) fn settings(gui: &GuiCore) {
    gui.lifecycle.borrow_mut().settings_asked();
    gui.of_core.ask_for_settings();
}

/// Save configuration: Core saves the settings, as its command does. A message box that
/// is up does not refuse it, as none refuses NVDA's (`gui/__init__.py` 237 to 241).
fn save_configuration(gui: &GuiCore) {
    gui.of_core.ask_to_save();
}

/// Exit: Core is asked to shut down, or the user told why it cannot be.
pub(crate) fn exit(gui: &GuiCore) {
    let exit = gui.lifecycle.borrow().request_exit();
    exit_chosen(exit, &Acting(gui));
}

/// A place in the list the C++ layer is given.
#[derive(Clone, Copy)]
enum Place {
    /// A row's.
    Row(Row),
    /// Where the rows of the submenu last begun end.
    SubmenuEnds,
}

/// `rows` one after another, those of a submenu between it and its end.
fn places(rows: &[Row]) -> Vec<Place> {
    let mut all = Vec::new();
    for row in rows {
        all.push(Place::Row(*row));
        if let Row::Submenu(_, own) = row {
            all.extend(places(own));
            all.push(Place::SubmenuEnds);
        }
    }
    all
}

/// The menu as the C++ layer builds it.
pub(crate) fn shown() -> Vec<ffi::MenuRow> {
    let shown = |place| {
        let (kind, label) = match place {
            Place::Row(Row::Item(label, _)) => (ffi::MenuRowKind::Item, label()),
            Place::Row(Row::Separator) => (ffi::MenuRowKind::Separator, String::new()),
            Place::Row(Row::Submenu(label, _)) => (ffi::MenuRowKind::Submenu, label()),
            Place::SubmenuEnds => (ffi::MenuRowKind::SubmenuEnds, String::new()),
        };
        ffi::MenuRow { kind, label }
    };
    places(MENU).into_iter().map(shown).collect()
}

/// Does what the item at `place` of those [`shown`] does.
pub(crate) fn chosen(gui: &GuiCore, place: usize) {
    if let Some(Place::Row(Row::Item(_, does))) = places(MENU).get(place) {
        does(gui);
    } else {
        // Only an item can be chosen, and the C++ layer gives each its place.
        log::defect!(Category::Gui, place, "a choice the menu does not hold");
    }
}
