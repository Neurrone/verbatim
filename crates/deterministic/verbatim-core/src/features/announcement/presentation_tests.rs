//! NVDA's presentability of an entered ancestor, each rule at its
//! boundary (`NVDAObjects/__init__.py` 909 to 979 and 1164 to 1178).

use verbatim_model::objects::{MsaaIds, objid};
use verbatim_model::property::Plain;
use verbatim_model::{Landmark, Role, State, StateSet, WindowHandle};

use super::{Presentation, Shape, presentable, presentation, whatever_it_says};
use crate::features::announcement::{Name, Presented};

fn of(name: Option<&str>, role: Role) -> Presented {
    Presented {
        name: name.map(|name| Name::read(name.to_owned())),
        role: Some(role),
        ..Presented::default()
    }
}

const CONTENT: Shape = Shape::Element { content: true };

fn msaa(role: Role, object: i32, child: i32, system_menu: bool) -> Shape {
    let at = MsaaIds {
        window: WindowHandle::of::<7>(),
        object,
        child,
    };
    Shape::Object {
        role: Some(role),
        at: Some(at.event_ids()),
        system_menu,
        page: false,
    }
}

/// NVDA's web objects say a landmark by its kind, named or not, and leave a
/// table's row out (`ia2Web.py` 187 to 192).
#[test]
fn a_pages_landmark_is_content_and_its_row_is_not_said() {
    let mut form = of(None, Role::Form);
    form.landmark = Some(Landmark::Form);
    let object = |role| msaa(role, objid::CLIENT, -7, false);
    assert!(presentable(&form, object(Role::Form)));
    let row = of(Some("Anne Smith"), Role::Row);
    assert!(presentable(&row, object(Role::Row)));
    // Reached from its cell, so it has no event ids.
    let page = Shape::Object {
        role: Some(Role::Row),
        at: None,
        system_menu: false,
        page: true,
    };
    assert!(!presentable(&row, page));
}

#[test]
fn an_invisible_ancestor_is_unavailable() {
    let mut group = of(Some("Options"), Role::Group);
    group.states = [State::Invisible].into_iter().collect::<StateSet>();
    assert_eq!(presentation(&group, CONTENT), Presentation::Unavailable);
    assert!(!presentable(&group, CONTENT));
}

#[test]
fn a_pane_is_layout_and_a_named_group_is_content() {
    assert_eq!(
        presentation(&of(Some("p"), Role::Pane), CONTENT),
        Presentation::Layout
    );
    assert!(presentable(&of(Some("Options"), Role::Group), CONTENT));
    assert!(!presentable(&of(None, Role::Group), CONTENT));
    assert!(!presentable(&of(Some("  "), Role::Group), CONTENT));
    let mut described = of(None, Role::Group);
    described.plain = [(Plain::Description, "How it prints".to_owned())].into();
    assert!(presentable(&described, CONTENT));
    // A nameless dialog is still content: only the container roles are not.
    assert!(presentable(&of(None, Role::Dialog), CONTENT));
}

/// The roles of NVDA's two lists, `presentationType`'s layout roles and those
/// that are layout with no name (`NVDAObjects/__init__.py` 931 to 968).
#[test]
fn each_layout_role_is_layout_and_each_container_only_with_no_name() {
    let named = |role| presentation(&of(Some("a"), role), CONTENT);
    let nameless = |role| presentation(&of(None, role), CONTENT);
    for role in [
        Role::TextFrame,
        Role::RootPane,
        Role::LayeredPane,
        Role::ScrollPane,
        Role::SplitPane,
        Role::Section,
        Role::Paragraph,
        Role::Label,
    ] {
        assert_eq!(named(role), Presentation::Layout, "{role:?}");
    }
    for role in [
        Role::Panel,
        Role::OptionPane,
        Role::InternalFrame,
        Role::Form,
        Role::TableBody,
        Role::Region,
    ] {
        assert_eq!(named(role), Presentation::Content, "{role:?}");
        assert_eq!(nameless(role), Presentation::Layout, "{role:?}");
    }
    assert_eq!(nameless(Role::Heading), Presentation::Content);
}

#[test]
fn a_static_text_is_content_only_with_text() {
    assert!(presentable(&of(Some("Label"), Role::StaticText), CONTENT));
    assert!(!presentable(&of(Some(" "), Role::StaticText), CONTENT));
}

#[test]
fn items_progress_bars_and_edits_are_never_presentable() {
    for role in [
        Role::TreeItem,
        Role::ListItem,
        Role::ProgressBar,
        Role::EditableText,
    ] {
        assert!(!presentable(&of(Some("x"), role), CONTENT), "{role:?}");
    }
}

/// UI Automation's override: content only for an element both a control and
/// a content element.
#[test]
fn a_ui_automation_element_not_content_is_layout() {
    let list = of(Some("Items View"), Role::List);
    assert!(presentable(&list, CONTENT));
    assert!(!presentable(&list, Shape::Element { content: false }));
}

/// MSAA's top-level client, with a system menu, is presentable whatever its
/// presentation; without one, or at another place, it is a pane.
#[test]
fn an_msaa_top_level_client_with_a_system_menu_is_presentable() {
    let client = of(Some("Untitled - Notepad"), Role::Pane);
    assert!(presentable(
        &client,
        msaa(Role::Pane, objid::CLIENT, 0, true)
    ));
    assert!(!presentable(
        &client,
        msaa(Role::Pane, objid::CLIENT, 0, false)
    ));
    assert!(!presentable(
        &client,
        msaa(Role::Pane, objid::CLIENT, 3, true)
    ));
    assert!(!presentable(
        &client,
        msaa(Role::Pane, objid::WINDOW, 0, true)
    ));
}

/// An MSAA object of the window role at child 0 is a `GenericWindow` or a
/// `WindowRoot`, never presentable.
#[test]
fn an_msaa_window_object_is_never_presentable() {
    let window = of(Some("Untitled - Notepad"), Role::Window);
    assert!(!presentable(
        &window,
        msaa(Role::Window, objid::WINDOW, 0, true)
    ));
    assert!(presentable(
        &window,
        msaa(Role::Window, objid::WINDOW, 2, true)
    ));
    assert!(presentable(&window, CONTENT));
    // Reached by `accParent`, with no address of its own, as a Windows Forms
    // text box's window is.
    let reached = Shape::Object {
        role: Some(Role::Window),
        at: None,
        system_menu: true,
        page: false,
    };
    assert!(!presentable(&window, reached));
}

/// MSAA's rules go by the role that the application gave: a window object that a rule
/// calls a dialog is not announced, so its text is not read, and a top-level client that
/// one calls a group is, with no name.
#[test]
fn an_msaa_object_is_judged_by_the_role_it_gave() {
    let dialog = of(Some("Options"), Role::Dialog);
    let frame = msaa(Role::Window, objid::WINDOW, 0, true);
    assert!(!presentable(&dialog, frame));
    assert_eq!(whatever_it_says(&dialog, frame), Some(false));
    let client = msaa(Role::Pane, objid::CLIENT, 0, true);
    assert!(presentable(&of(None, Role::Group), client));
}
