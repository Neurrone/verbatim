//! NVDA's presentability of an entered ancestor, each rule at its
//! boundary (`NVDAObjects/__init__.py` 909 to 979 and 1164 to 1178).

use verbatim_model::objects::{MsaaIds, objid};
use verbatim_model::property::Plain;
use verbatim_model::{Landmark, Role, State, StateSet, WindowHandle};

use super::{ObjectKind, Presentation, Shape, presentable, presentation, whatever_it_says};
use crate::features::announcement::{Name, Presented};

fn of(name: Option<&str>, role: Role) -> Presented {
    Presented {
        name: name.map(|name| Name::read(name.to_owned())),
        role,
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
        kind: ObjectKind::Other,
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
        kind: ObjectKind::OfPage,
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

#[test]
fn a_static_text_is_content_only_with_text() {
    assert!(presentable(&of(Some("Label"), Role::StaticText), CONTENT));
    let mut text = of(Some(" "), Role::StaticText);
    assert!(!presentable(&text, CONTENT));
    // `basicText` has the value and the description too (1450 to 1463).
    text.value = Some("31 characters".to_owned());
    assert!(presentable(&text, CONTENT));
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
        kind: ObjectKind::Other,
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

/// What MSAA's classes say in place of the steps above (`NVDAObjects/IAccessible/
/// __init__.py`): a window's own object is there for its system menu alone, whatever its
/// name or a rule's role for it (2315 to 2323), a title bar for layout, seen or not (2778
/// to 2781), and a generic client for its content (2288 to 2290).
#[test]
fn a_window_a_title_bar_and_a_generic_client_are_what_their_class_says() {
    let hidden = |mut it: Presented| {
        it.states = [State::Invisible].into_iter().collect::<StateSet>();
        it
    };
    let named = |role| of(Some("Advanced settings:"), role);
    let window = |system_menu| msaa(Role::Window, objid::WINDOW, 0, system_menu);
    let bar = msaa(Role::TitleBar, objid::TITLEBAR, 0, true);
    let client = Shape::Object {
        role: Some(Role::Pane),
        at: None,
        system_menu: false,
        kind: ObjectKind::GenericClient,
    };
    let inside = msaa(Role::Window, objid::CLIENT, 0, false);
    for (presented, shape, is) in [
        (named(Role::Window), window(false), Presentation::Layout),
        (of(None, Role::Window), window(true), Presentation::Content),
        (named(Role::Dialog), window(false), Presentation::Layout),
        (
            hidden(named(Role::Window)),
            window(true),
            Presentation::Unavailable,
        ),
        // `GenericWindow`, which only its name makes content (752 to 754).
        (named(Role::Window), inside, Presentation::Content),
        (of(None, Role::Window), inside, Presentation::Layout),
        (hidden(named(Role::TitleBar)), bar, Presentation::Layout),
        (of(None, Role::Unknown), client, Presentation::Content),
    ] {
        assert_eq!(
            presentation(&presented, shape),
            is,
            "{presented:?} {shape:?}"
        );
    }
}
