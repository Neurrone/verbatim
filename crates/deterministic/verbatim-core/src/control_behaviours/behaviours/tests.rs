//! How each control's behaviours are chosen.

use verbatim_model::objects::MsaaIds;
use verbatim_model::property::{Attribute, Attributes};
use verbatim_model::{Role, WindowHandle};
use verbatim_protocol::peer::NodeApi;
use verbatim_rule_types::{Behaviour, Change};

use super::{
    Behaviours, ClassRead, Composed, Is, Judged, Override, Through, UiaFacts, needs_by, present_by,
};
use crate::features::announcement::Presented;
use crate::features::{FocusRead, FocusReadFields, Placed};
use crate::machinery::settings_apps_and_rules::rules::Generation;

fn set(behaviours: &[Is]) -> Behaviours {
    behaviours.iter().copied().collect()
}

fn class(role: Role, window_class: &str, text_pattern: Option<bool>) -> ClassRead {
    let facts = UiaFacts {
        text_pattern,
        ..UiaFacts::NONE
    };
    ClassRead::of_element(Some(role), Some(Generation::unruled(window_class)), facts)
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
    let mut read = ClassRead::of_role(api, Some(role));
    read.facts.window_class = Some(Generation::unruled(window_class));
    read.msaa = Some(ids.event_ids());
    read
}

fn read(role: Role) -> FocusRead {
    FocusRead::new(FocusReadFields {
        role: Ok(Some(role)),
        value: Ok(Some("2".to_owned())),
        ..FocusReadFields::unread()
    })
}

/// NVDA's `findOverlayClasses` (`NVDAObjects/UIA/__init__.py` 1481 to 1491): a
/// control with a text pattern takes the caret keys by its role, or because its
/// text can be selected, and by neither without the pattern.
#[test]
fn text_that_can_be_selected_takes_the_caret_keys_whatever_its_role() {
    let edit = set(&[Is::EditableText, Is::SelectionDetected]);
    let of = |role, pattern, can_be| {
        let mut class = class(role, "Chrome_RenderWidgetHostHWND", pattern);
        class.facts = class.facts.with_text_selection(can_be);
        super::of(&class)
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
fn a_behaviour_brings_all_that_it_needs() {
    // A table in which each of three brings the next, and the last the first: the
    // needs are followed until nothing more is added.
    fn needs(is: Is) -> &'static [Is] {
        match is {
            Is::EditableText => &[Is::TreeViewItem],
            Is::TreeViewItem => &[Is::Dialog],
            Is::Dialog => &[Is::EditableText],
            _ => &[],
        }
    }
    assert_eq!(
        needs_by(set(&[Is::EditableText]), needs),
        set(&[Is::EditableText, Is::TreeViewItem, Is::Dialog])
    );
    assert_eq!(needs_by(Behaviours::NONE, needs), Behaviours::NONE);
    assert_eq!(super::needs(set(&Is::ALL)), set(&Is::ALL));
}

/// Of one behaviour the last rule has its way, and the kinds of editable text are one
/// to them.
#[test]
fn the_rules_change_what_was_chosen_in_their_order() {
    use Behaviour::{Dialog, EditableText, EditableTextWithoutSelectionEvents as Without};
    use Change::{Add, Remove};
    let edit = [Is::EditableText, Is::SelectionDetected];
    let other = [Is::EditableText];
    for (chosen, changes, has) in [
        (&[Is::Dialog][..], &[][..], &[Is::Dialog][..]),
        (&[], &[(EditableText, Add)], &edit),
        (&edit, &[(Without, Add)], &other),
        (&other, &[(EditableText, Add)], &edit),
        (&edit, &[(EditableText, Remove)], &[]),
        (&other, &[(EditableText, Remove)], &[]),
        (&edit, &[(Without, Remove)], &[]),
        (&[Is::UnportedText], &[(EditableText, Add)], &edit),
        (&[Is::UnportedText], &[(Without, Remove)], &[]),
        (
            &[Is::UnportedText],
            &[(Dialog, Remove)],
            &[Is::UnportedText],
        ),
        (&[], &[(Dialog, Add), (Dialog, Remove)], &[]),
        (
            &[Is::Dialog],
            &[(Dialog, Remove), (Dialog, Add)],
            &[Is::Dialog],
        ),
        (&edit, &[(Dialog, Remove)], &edit),
        (&[Is::GenericClient], &[(Dialog, Add)], &[Is::Dialog]),
        (
            &[Is::GenericClient],
            &[(Dialog, Remove)],
            &[Is::GenericClient],
        ),
    ] {
        let changes = changes.iter().map(|(word, change)| {
            let named = Is::named(*word).expect("one that Core has");
            (named.is(), *change)
        });
        let changes: Vec<_> = changes.collect();
        let changed = super::changed(set(chosen), changes.iter().copied());
        assert_eq!(changed, set(has), "{chosen:?} {changes:?}");
    }
}

#[test]
fn a_composed_control_has_exactly_the_behaviours_chosen() {
    for is in Is::ALL {
        let composed = Composed::new(set(&[is]));
        for other in Is::ALL {
            let is_base = (is, other) == (Is::SelectionDetected, Is::EditableText);
            let has = other == is || is_base;
            assert_eq!(composed.has(other), has, "{is:?} has {other:?}");
        }
        assert_eq!(composed.behaviours(), set(&[is]));
        let is_edit = matches!(is, Is::EditableText | Is::SelectionDetected);
        assert_eq!(composed.edit().is_some(), is_edit);
    }
    assert_eq!(Composed::new(set(&Is::ALL)).behaviours(), set(&Is::ALL));
    assert_eq!(
        Composed::new(Behaviours::NONE).behaviours(),
        Behaviours::NONE
    );
}

/// A control is of one kind of text: the last chosen, but that an edit field that tells
/// its selection stays one. A generic client is nothing else. Two kinds saved together, or
/// a generic client with another, are refused.
#[test]
fn a_control_is_of_one_kind_of_text_and_a_generic_client_nothing_else() {
    use Is::{Dialog, EditableText, GenericClient, SelectionDetected, UnportedText};
    for (chosen, has) in [
        ([GenericClient, Dialog], &[Dialog][..]),
        ([UnportedText, GenericClient], &[UnportedText]),
        ([EditableText, UnportedText], &[UnportedText]),
        ([UnportedText, EditableText], &[EditableText]),
        (
            [SelectionDetected, EditableText],
            &[EditableText, SelectionDetected],
        ),
    ] {
        let set = set(&chosen);
        assert_eq!(set.iter().collect::<Vec<_>>(), has, "{chosen:?}");
        assert_eq!(Behaviours::try_from(u64::from(set)), Ok(set), "{chosen:?}");
    }
    let bits = |of: &[Is]| of.iter().fold(0, |bits, is| bits | is.bit());
    for refused in [
        &[EditableText, UnportedText][..],
        &[SelectionDetected],
        &[GenericClient, Dialog],
    ] {
        assert!(Behaviours::try_from(bits(refused)).is_err(), "{refused:?}");
    }
    assert!(Behaviours::try_from(1 << 63).is_err());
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
        let facts = UiaFacts {
            text_pattern: Some(true),
            class_name: Ok(Some(name.to_owned())),
            ..UiaFacts::NONE
        };
        let pane = Some(Generation::unruled("Pane"));
        let terminal = ClassRead::of_element(Some(Role::Document), pane, facts);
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
        "RichEdit",
        "RichEdit20",
        "REComboBox20W",
        "RICHEDIT50W",
    ] {
        let client = msaa(Role::EditableText, window, CLIENT, 0);
        assert_eq!(super::choose(&client), edit, "{window}");
    }
    let forms = "Edit";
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
        msaa: None,
        ..msaa(Role::EditableText, "Edit", CLIENT, 0)
    };
    // An object that is not is a text still, which is no edit field here yet.
    let text = set(&[Is::UnportedText]);
    for (other, has) in [
        (child, text),
        (element, Behaviours::NONE),
        (unaddressed, text),
    ] {
        assert_eq!(super::choose(&other), has, "{other:?}");
    }
    // A client object of another class.
    let combo = msaa(Role::EditableText, "ComboBox", CLIENT, 0);
    assert_eq!(super::choose(&combo), text);
    // An `IAccessible2` client object takes no class of its window's
    // (765, #3872).
    let ia2 = msaa_of(NodeApi::Ia2, Role::EditableText, "Edit", CLIENT, 0);
    assert_eq!(super::choose(&ia2), text);
}

#[test]
fn a_later_override_wins_and_the_desktops_names_it() {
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
    // The desktop's own override names it, and its value stays as it was read.
    let desktop = Judged::chosen(set(&[Is::Desktop]));
    let presented = Presented::told(&read, desktop);
    let name = crate::features::announcement::Name::message(verbatim_model::Message::Desktop);
    assert_eq!(
        (presented.name(), presented.value()),
        (Some(&name), Some("2"))
    );
    // A control whose behaviours are unread is presented as read.
    let presented = Presented::told(&read, Judged::UNREAD);
    assert_eq!(
        (presented.role(), presented.value()),
        (Some(Role::MenuItem), Some("2"))
    );
}

/// An `IAccessible2` object with `role`, whose page gives it the ARIA roles `aria`, in a
/// window of class `window_class`.
fn page(role: Role, aria: &str, window_class: &str) -> ClassRead {
    let object = msaa_of(NodeApi::Ia2, role, window_class, -4, -7);
    let roles = ("xml-roles".to_owned(), Attribute::Text(aria.to_owned()));
    let read = FocusRead::new(FocusReadFields {
        role: Ok(Some(role)),
        ia2_attributes: Ok(Some(Attributes([roles].into()))),
        ..FocusReadFields::unread()
    });
    ClassRead {
        msaa: object.msaa,
        ..ClassRead::of_control(&object.facts, &read, None)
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

/// NVDA's `Region` and `Switch` are chosen by their ARIA role, the first that the page
/// gives, in a browser's window alone.
#[test]
fn a_pages_regions_and_switches_are_chosen_by_their_aria_role() {
    const CHROME: &str = "Chrome_RenderWidgetHostHWND";
    let chosen = |role, aria, class| super::choose(&page(role, aria, class));
    for class in [CHROME, "MozillaWindowClass"] {
        assert_eq!(
            chosen(Role::ToggleButton, "switch", class),
            set(&[Is::PageObject, Is::Switch]),
            "{class}"
        );
    }
    assert_eq!(
        chosen(Role::Landmark, "region group", "MozillaWindowClass"),
        set(&[Is::PageObject, Is::Region])
    );
    for plain in [
        page(Role::ToggleButton, "button", "MozillaWindowClass"),
        page(Role::CheckBox, "checkbox switch", CHROME),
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

/// Only a region with a name is one (`ia2Web.py` 280, 281 and 493).
#[test]
fn a_pages_region_is_one_only_with_a_name() {
    let role_of = |name: Option<&str>| {
        let read = FocusRead::new(FocusReadFields {
            role: Ok(Some(Role::Landmark)),
            name: Ok(name.map(str::to_owned)),
            ..FocusReadFields::unread()
        });
        let mut presented = Presented::read(&read, &Placed::TOLD);
        present_by(&mut presented, set(&[Is::Region]), super::PRESENT);
        presented.role()
    };
    assert_eq!(role_of(Some("News")), Some(Role::Region));
    assert_eq!(role_of(None), Some(Role::Landmark));
}

/// A switch is on or not, neither pressed nor checked.
#[test]
fn a_pages_switch_has_its_own_states() {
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
    let on = [
        State::Focused,
        State::Checked,
        State::Checkable,
        State::Pressed,
    ];
    let switch = shown(&on, &[Is::Switch]);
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
    let generic = |class: &str, object: i32, client_children: Option<u32>| {
        let mut read = msaa(Role::Pane, class, object, 0);
        read.facts.through = Through::Msaa { client_children };
        read
    };
    let frame = generic("wxWindowNR", CLIENT, Some(0));
    assert_eq!(super::choose(&frame), set(&[Is::GenericClient]));
    // With children, with no count read (another role, or an element),
    // or not the client object, it is not one.
    for other in [
        generic("wxWindowNR", CLIENT, Some(2)),
        generic("wxWindowNR", CLIENT, None),
        generic("wxWindowNR", 0, Some(0)),
        msaa_of(NodeApi::Ia2, Role::Pane, "wxWindowNR", CLIENT, 0),
        class(Role::Pane, "wxWindowNR", None),
    ] {
        assert_eq!(super::choose(&other), Behaviours::NONE, "{other:?}");
    }
    // The edit classes are chosen first; and a class whose rules NVDA has
    // and Verbatim does not yet is never taken for a generic client.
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
