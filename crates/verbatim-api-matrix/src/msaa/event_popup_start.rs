//! `event PopupStart`: `EVENT_SYSTEM_MENUPOPUPSTART`, a popup menu shown, heard
//! by the listener's hooks, as Windows raises it.

use verbatim_model::Role;
use verbatim_model::property::PropertyId;
use verbatim_protocol::peer::EventKind::{MenuStart, MsaaFocus, PopupStart};

use crate::common::menu::{close, heard, kinds, menu_window, next_item, open};
use crate::common::{Listener, MockApp, msaa_child, property_after, role, text};

/// The event names the menu's own window, whose object is then read as a
/// menu, and its child of the first item's id as that item.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let mut app = MockApp::start_controls();
    let listener = Listener::hooks();
    open(&mut app);
    let menu = menu_window(&heard(&listener, &app, &[PopupStart], 1)[0]);
    let read = |child, id| property_after(Vec::new(), msaa_child(menu, child), id);
    assert_eq!(read(0, PropertyId::Role), role(Role::Menu));
    assert_eq!(read(1, PropertyId::Name), text("Open"));
    close(&app);
}

/// The popup menu is shown after its menu starts, and before the focus moves
/// to its items, which is told by the item's child id in the menu's window.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let mut app = MockApp::start_controls();
    let listener = Listener::hooks();
    open(&mut app);
    next_item(&app);
    next_item(&app);
    let four = heard(&listener, &app, &[MenuStart, PopupStart, MsaaFocus], 4);
    assert_eq!(kinds(&four), [MenuStart, PopupStart, MsaaFocus, MsaaFocus]);
    let menu = menu_window(&four[1]);
    let items = [2, 3].map(|event: usize| (four[event].ids.window, four[event].ids.child));
    assert_eq!(items, [(menu, 1), (menu, 2)]);
    close(&app);
}
