//! How each control's behaviours are chosen.

use verbatim_model::objects::MsaaIds;
use verbatim_model::{Role, WindowHandle};
use verbatim_protocol::peer::NodeApi;

use super::{
    BehaviourRule, Behaviours, ClassRead, Composed, Is, Judged, Override, Rules, UiaFacts,
    needs_by, present_by,
};
use crate::features::announcement::{Change, Presented, Rewrite};
use crate::features::{FocusRead, FocusReadFields, Placed};

fn set(behaviours: &[Is]) -> Behaviours {
    behaviours.iter().copied().collect()
}

fn class(role: Role, window_class: &str, text_pattern: Option<bool>) -> ClassRead {
    ClassRead {
        window_class: Some(window_class.to_owned()),
        uia: UiaFacts::new(text_pattern, None, None, None, None),
        ..ClassRead::of_role(NodeApi::Uia, Some(role))
    }
}

/// A control with `role` in a window of class `window_class`, the plain
/// MSAA object at `object` and `child` of it.
fn msaa(role: Role, window_class: &str, object: i32, child: i32) -> ClassRead {
    msaa_of(NodeApi::Msaa, role, window_class, object, child)
}

/// The same, read through `api`.
fn msaa_of(api: NodeApi, role: Role, window_class: &str, object: i32, child: i32) -> ClassRead {
    let ids = MsaaIds {
        window: WindowHandle::of::<7>(),
        object,
        child,
    };
    ClassRead {
        window_class: Some(window_class.to_owned()),
        msaa: Some(ids.event_ids()),
        ..ClassRead::of_role(api, Some(role))
    }
}

fn read(role: Role) -> FocusRead {
    FocusRead::new(FocusReadFields {
        name: Ok(None),
        role: Ok(Some(role)),
        value: Ok(Some("2".to_owned())),
        states: Ok(None),
        description: Ok(None),
        position_in_set: Ok(None),
        set_size: Ok(None),
        is_content: Ok(None),
        system_menu: Ok(None),
        automation_id: Ok(None),
        ia2_attributes: Ok(None),
    })
}

/// NVDA's `findOverlayClasses` (`NVDAObjects/UIA/__init__.py` 1481 to 1491): a
/// control with a text pattern takes the caret keys by its role, or because its
/// text can be selected, and by neither without the pattern.
#[test]
fn text_that_can_be_selected_takes_the_caret_keys_whatever_its_role() {
    let edit = set(&[Is::EditableText, Is::SelectionDetected]);
    let of = |role, pattern, can_be| {
        let class = class(role, "Chrome_RenderWidgetHostHWND", pattern);
        super::of(&class.with_text_selection(can_be), &Rules::NONE)
    };
    assert_eq!(of(Role::StaticText, Some(true), Some(true)), edit);
    assert_eq!(
        of(Role::StaticText, Some(true), Some(false)),
        Behaviours::NONE
    );
    assert_eq!(of(Role::StaticText, Some(true), None), Behaviours::NONE);
    assert_eq!(of(Role::Document, Some(true), None), edit);
    assert_eq!(of(Role::StaticText, Some(false), None), Behaviours::NONE);
}

#[test]
fn each_layers_rule_removes_then_adds_and_the_highest_layer_wins() {
    let built_in = BehaviourRule::new(set(&[Is::EditableText]), set(&[Is::TreeViewItem]));
    let installed = BehaviourRule::new(set(&[Is::TreeViewItem]), set(&[Is::EditableText]));
    let one = [built_in];
    let removes_and_adds = Rules::new(&one, &[]);
    assert_eq!(
        removes_and_adds.apply(set(&[Is::EditableText])),
        set(&[Is::TreeViewItem])
    );
    let two = [built_in, installed];
    let both = Rules::new(&two, &[]);
    assert_eq!(
        both.apply(set(&[Is::EditableText])),
        set(&[Is::EditableText])
    );
    assert_eq!(
        Rules::NONE.apply(set(&[Is::TreeViewItem])),
        set(&[Is::TreeViewItem])
    );
}

#[test]
fn a_base_a_rule_removed_comes_back_with_a_behaviour_that_needs_it() {
    // A table in which a tree view item is a kind of edit field, and
    // that brings a tree view item in turn: the needs are followed
    // until nothing more is added.
    fn needs(is: Is) -> &'static [Is] {
        match is {
            Is::EditableText => &[Is::TreeViewItem],
            Is::TreeViewItem => &[Is::EditableText],
            Is::ListViewItem
            | Is::ProgressBar
            | Is::Desktop
            | Is::Dialog
            | Is::GenericClient
            | Is::ChromiumToggleButton
            | Is::PageObject
            | Is::Region
            | Is::Switch
            | Is::SuggestionItem
            | Is::OwnMenu
            | Is::SelectionDetected => &[],
        }
    }
    let rule = [BehaviourRule::new(
        set(&[Is::TreeViewItem]),
        Behaviours::NONE,
    )];
    let removed = Rules::new(&rule, &[]);
    let left = removed.apply(set(&[Is::EditableText, Is::TreeViewItem]));
    assert_eq!(left, set(&[Is::EditableText]));
    assert_eq!(
        needs_by(left, needs),
        set(&[Is::EditableText, Is::TreeViewItem])
    );
    assert_eq!(needs_by(Behaviours::NONE, needs), Behaviours::NONE);
    assert_eq!(super::needs(set(&Is::ALL)), set(&Is::ALL));
}

#[test]
fn a_composed_control_has_exactly_the_behaviours_chosen() {
    for is in Is::ALL {
        let composed = Composed::new(set(&[is]));
        for other in Is::ALL {
            assert_eq!(composed.has(other), other == is, "{is:?} has {other:?}");
        }
        assert_eq!(composed.behaviours(), set(&[is]));
        assert_eq!(composed.edit().is_some(), is == Is::EditableText);
    }
    assert_eq!(Composed::new(set(&Is::ALL)).behaviours(), set(&Is::ALL));
    assert_eq!(
        Composed::new(Behaviours::NONE).behaviours(),
        Behaviours::NONE
    );
}

#[test]
fn a_text_pattern_with_navigable_text_is_an_edit_field_and_a_win32_tree_views_items_are_its_items()
{
    let chosen = |role, window, pattern| super::choose(&class(role, window, pattern));
    assert_eq!(
        chosen(Role::Document, "RichEditD2DPT", Some(true)),
        set(&[Is::EditableText, Is::SelectionDetected])
    );
    assert_eq!(
        chosen(Role::EditableText, "Edit", Some(true)),
        set(&[Is::EditableText, Is::SelectionDetected])
    );
    // The classes that take the text's own change events.
    for window in ["ConsoleWindowClass", "_WwG"] {
        let kept = chosen(Role::Document, window, Some(true));
        assert_eq!(kept, set(&[Is::EditableText]), "{window}");
    }
    for name in ["TermControl", "WPFTermControl"] {
        let mut terminal = class(Role::Document, "Pane", Some(true));
        terminal.uia.class_name = Some(name.to_owned());
        assert_eq!(super::choose(&terminal), set(&[Is::EditableText]), "{name}");
    }
    assert_eq!(
        chosen(Role::Document, "RichEditD2DPT", Some(false)),
        Behaviours::NONE
    );
    assert_eq!(
        chosen(Role::ListItem, "DirectUIHWND", Some(true)),
        Behaviours::NONE
    );
    assert_eq!(
        chosen(Role::TreeItem, "SysTreeView32", None),
        set(&[Is::TreeViewItem])
    );
    assert_eq!(
        chosen(Role::MenuItem, "SysTreeView32", None),
        set(&[Is::TreeViewItem])
    );
    let windows_forms = "WindowsForms10.SysTreeView32.app.0.1";
    assert_eq!(
        chosen(Role::TreeItem, windows_forms, None),
        set(&[Is::TreeViewItem])
    );
    assert_eq!(chosen(Role::TreeItem, "QWidget", None), Behaviours::NONE);
    assert_eq!(chosen(Role::List, "SysTreeView32", None), Behaviours::NONE);
}

/// NVDA's `Window.findOverlayClasses` (`window/__init__.py` 123 to 151),
/// which MSAA reaches for a window's client object alone
/// (`IAccessible/__init__.py` 761 to 771).
#[test]
fn the_client_object_of_an_edit_or_rich_edit_window_is_an_edit_field() {
    use verbatim_model::objects::objid::CLIENT;
    let edit = set(&[Is::EditableText, Is::SelectionDetected]);
    for window in [
        "Edit",
        "WindowsForms10.EDIT.app.0.34f5582_r6_ad1",
        "TEdit",
        "RICHEDIT",
        "RichEdit20W",
        "WindowsForms10.RichEdit20W.app.0.1",
        "REComboBox20W",
        "RICHEDIT50W",
        "RICHEDIT60W",
    ] {
        let client = msaa(Role::EditableText, window, CLIENT, 0);
        assert_eq!(super::choose(&client), edit, "{window}");
    }
    let forms = "WindowsForms10.EDIT.app.0.34f5582_r6_ad1";
    // The parts of a Windows Forms text box's window that share its
    // class in MSAA: the window's own object, its vertical scroll bar
    // and that bar's line up button.
    let window = msaa(Role::Window, forms, 0, 0);
    let scroll_bar = msaa(Role::ScrollBar, forms, -5, 0);
    let line_up = msaa(Role::Button, forms, -5, 1);
    for part in [window, scroll_bar, line_up] {
        assert_eq!(super::choose(&part), Behaviours::NONE, "{part:?}");
    }
    // A client object's child, a UI Automation element and an object
    // with no address are not the client object.
    let child = msaa(Role::EditableText, "Edit", CLIENT, 1);
    let element = class(Role::EditableText, "Edit", None);
    let unaddressed = ClassRead {
        window_class: Some("Edit".to_owned()),
        ..ClassRead::of_role(NodeApi::Msaa, Some(Role::EditableText))
    };
    for other in [child, element, unaddressed] {
        assert_eq!(super::choose(&other), Behaviours::NONE, "{other:?}");
    }
    // A client object of another class.
    let combo = msaa(Role::EditableText, "ComboBox", CLIENT, 0);
    assert_eq!(super::choose(&combo), Behaviours::NONE);
    // An `IAccessible2` client object takes no class of its window's
    // (765, #3872).
    let ia2 = msaa_of(NodeApi::Ia2, Role::EditableText, "Edit", CLIENT, 0);
    assert_eq!(super::choose(&ia2), Behaviours::NONE);
}

#[test]
fn a_later_override_wins_and_the_node_rules_apply_last() {
    let list: &[(Is, Override)] = &[
        (Is::EditableText, |presented| {
            presented.set_value(Some("first".to_owned()));
        }),
        (Is::TreeViewItem, |presented| {
            presented.set_value(Some("second".to_owned()));
        }),
        (Is::EditableText, |presented| {
            presented.set_value(Some("third".to_owned()));
        }),
    ];
    let read = read(Role::MenuItem);
    let mut presented = Presented::read(&read, &Placed::TOLD);
    present_by(
        &mut presented,
        set(&[Is::EditableText, Is::TreeViewItem]),
        list,
    );
    assert_eq!(presented.value(), Some("third"));
    let mut presented = Presented::read(&read, &Placed::TOLD);
    present_by(&mut presented, set(&[Is::TreeViewItem]), list);
    assert_eq!(presented.value(), Some("second"));
    // The desktop's own override names it; a node rule, applied after
    // it, sets the value.
    let desktop = Judged::chosen(set(&[Is::Desktop]));
    let presented = Presented::of(&read, None, &Placed::TOLD, desktop, &Rules::NONE);
    let name = crate::features::announcement::Name::message(verbatim_model::Message::Desktop);
    assert_eq!(
        (presented.name(), presented.value()),
        (Some(&name), Some("2"))
    );
    let named = Change::To(Some("level 2".to_owned()));
    let rule = Rewrite::new(Change::Keep, named, Change::Keep, Change::Keep);
    let rules = [rule];
    let presented = Presented::of(
        &read,
        None,
        &Placed::TOLD,
        desktop,
        &Rules::new(&[], &rules),
    );
    assert_eq!(presented.name(), Some(&name));
    assert_eq!(presented.value(), Some("level 2"));
    // A control whose behaviours are unread is presented as read.
    let presented = Presented::of(&read, None, &Placed::TOLD, Judged::UNREAD, &Rules::NONE);
    assert_eq!(
        (presented.role(), presented.value()),
        (Some(Role::MenuItem), Some("2"))
    );
}

/// An `IAccessible2` object with `role`, of the ARIA role `aria`, in a
/// window of class `window_class`.
fn page(role: Role, aria: &str, window_class: &str) -> ClassRead {
    ClassRead {
        aria_role: Some(aria.to_owned()),
        ..msaa_of(NodeApi::Ia2, role, window_class, -4, -7)
    }
}

/// A popup menu is Verbatim's own tray menu in its own process alone, and no
/// other control there is one.
#[test]
fn a_popup_menu_is_the_tray_menu_in_the_own_process_alone() {
    let menu = |role| ClassRead::of_role(NodeApi::Msaa, Some(role));
    let own = set(&[Is::OwnMenu]);
    let none = Behaviours::NONE;
    assert_eq!(super::choose(&menu(Role::Menu).in_own_program(true)), own);
    assert_eq!(super::choose(&menu(Role::Menu).in_own_program(false)), none);
    assert_eq!(super::choose(&menu(Role::Menu)), none);
    let item = menu(Role::MenuItem).in_own_program(true);
    assert_eq!(super::choose(&item), none);
}

/// NVDA's `ToggleButton` and `Switch` are chosen in a browser's window
/// alone, and the first only in Chromium's.
#[test]
fn a_pages_toggle_buttons_and_switches_are_told_apart() {
    const CHROME: &str = "Chrome_RenderWidgetHostHWND";
    let chosen = |role, aria, class| super::choose(&page(role, aria, class));
    assert_eq!(
        chosen(Role::ToggleButton, "button", CHROME),
        set(&[Is::PageObject, Is::ChromiumToggleButton])
    );
    assert_eq!(
        chosen(Role::ToggleButton, "switch", CHROME),
        set(&[Is::PageObject, Is::ChromiumToggleButton, Is::Switch])
    );
    assert_eq!(
        chosen(Role::ToggleButton, "switch", "MozillaWindowClass"),
        set(&[Is::PageObject, Is::Switch])
    );
    assert_eq!(
        chosen(Role::Landmark, "region", "MozillaWindowClass"),
        set(&[Is::PageObject, Is::Region])
    );
    for plain in [
        page(Role::ToggleButton, "button", "MozillaWindowClass"),
        page(Role::CheckBox, "checkbox", CHROME),
    ] {
        assert_eq!(super::choose(&plain), set(&[Is::PageObject]), "{plain:?}");
    }
    for none in [
        page(Role::ToggleButton, "switch", "Edit"),
        msaa(Role::ToggleButton, CHROME, -4, -7),
    ] {
        assert_eq!(super::choose(&none), Behaviours::NONE, "{none:?}");
    }
}

/// Chromium's toggle button is no more checkable, and a switch is on or
/// not, neither pressed nor checked.
#[test]
fn a_pages_toggle_buttons_and_switches_have_their_own_states() {
    use verbatim_model::{State, StateSet};
    let shown = |states: &[State], is: &[Is]| {
        let states = states.iter().fold(StateSet::new(), |set, &it| set.with(it));
        let mut presented = crate::features::announcement::Presented::default();
        presented.set_role(Some(Role::ToggleButton));
        presented.set_states(states);
        present_by(&mut presented, set(is), super::PRESENT);
        (
            presented.role(),
            presented.states().iter().collect::<Vec<_>>(),
        )
    };
    let toggle = [State::Pressed, State::Checkable];
    let button = shown(&toggle, &[Is::ChromiumToggleButton]);
    assert_eq!(button, (Some(Role::ToggleButton), vec![State::Pressed]));
    let on = [
        State::Focused,
        State::Checked,
        State::Checkable,
        State::Pressed,
    ];
    let switch = shown(&on, &[Is::ChromiumToggleButton, Is::Switch]);
    assert_eq!(
        switch,
        (Some(Role::Switch), vec![State::Focused, State::On])
    );
    let off = shown(&[State::Checkable], &[Is::Switch]);
    assert_eq!(off, (Some(Role::Switch), vec![]));
}

/// NVDA's `ContentGenericClient` (`NVDAObjects/IAccessible/__init__.py`
/// 760 to 777): a client object whose role is client, as the reader's
/// count says, with no children and no other class.
#[test]
fn a_childless_generic_client_is_one_and_its_role_is_unknown() {
    use verbatim_model::objects::objid::CLIENT;
    let generic = |class: &str, object: i32, children: Option<u32>| ClassRead {
        client_children: children,
        ..msaa(Role::Pane, class, object, 0)
    };
    let frame = generic("wxWindowNR", CLIENT, Some(0));
    assert_eq!(super::choose(&frame), set(&[Is::GenericClient]));
    // With children, with no count read (another role, or an element),
    // or not the client object, it is not one.
    for other in [
        generic("wxWindowNR", CLIENT, Some(2)),
        generic("wxWindowNR", CLIENT, None),
        generic("wxWindowNR", 0, Some(0)),
        ClassRead {
            client_children: Some(0),
            ..msaa_of(NodeApi::Ia2, Role::Pane, "wxWindowNR", CLIENT, 0)
        },
        ClassRead {
            client_children: Some(0),
            ..class(Role::Pane, "wxWindowNR", None)
        },
    ] {
        assert_eq!(super::choose(&other), Behaviours::NONE, "{other:?}");
    }
    // Another class is chosen first: a dialog by its window class, and
    // the edit classes; and a class whose rules NVDA has and Verbatim
    // does not yet is never taken for a generic client.
    let dialog = generic("MsiDialogCloseClass", CLIENT, Some(0));
    assert_eq!(super::choose(&dialog), set(&[Is::Dialog]));
    let edit = generic("Edit", CLIENT, Some(0));
    assert_eq!(
        super::choose(&edit),
        set(&[Is::EditableText, Is::SelectionDetected])
    );
    for claimed in [
        "ConsoleWindowClass",
        "Chrome_RenderWidgetHostHWND",
        "SysLink",
    ] {
        let client = generic(claimed, CLIENT, Some(0));
        assert_eq!(super::choose(&client), Behaviours::NONE, "{claimed}");
    }
    let mut presented = Presented::read(&read(Role::Pane), &Placed::TOLD);
    present_by(&mut presented, set(&[Is::GenericClient]), super::PRESENT);
    assert_eq!(presented.role(), Some(Role::Unknown));
}
