//! NVDA's object speech rules, each at its boundary, from
//! `speech/speech.py` and `controlTypes/processAndLabelStates.py`.

use verbatim_model::property::Plain;
use verbatim_model::{Landmark, Message, Role, State, StateSet};

use super::{Position, Values, label_states, negative_states, properties_speech, shortcut_spans};
use crate::features::announcement::{Presented, Reason, TextContent};
use crate::machinery::commands_and_events::event_names::ChangedProperty;
use crate::machinery::commands_and_events::speech::Span;

/// The reason of a change of states.
const CHANGE: Reason = Reason::Change(ChangedProperty::States);

fn set(states: &[State]) -> StateSet {
    states.iter().copied().collect()
}

fn named(name: &str, role: Role, states: &[State]) -> Presented {
    Presented {
        name: Some(crate::features::announcement::Name::read(name.to_owned())),
        role,
        states: set(states),
        ..Presented::default()
    }
}

/// What a whole object says for `reason`, with nothing cached and no level
/// put first.
fn says(presented: &Presented, reason: Reason) -> Vec<Span> {
    let values = Values::fetch(presented, reason, TextContent::NotRead);
    properties_speech(reason, &values, None).0
}

/// The states said, in order, of a control of `role` with `states` as it gets the focus.
fn states_said(role: Role, states: &[State]) -> Vec<Span> {
    let states = set(states);
    label_states(role, states, Reason::Focus, states, None)
}

#[test]
fn a_button_says_its_name_then_its_role_without_focusable_or_focused() {
    let cancel = named("Cancel", Role::Button, &[State::Focusable, State::Focused]);
    let said = [Span::label("Cancel"), Span::role(Role::Button)];
    assert_eq!(says(&cancel, Reason::Focus), said);
}

/// A control asked about says what it is whatever its role, and each state that a focus
/// leaves out (`processAndLabelStates.py` 24 to 60), but what anyone can tell: that it can
/// have the focus or be selected. "Not selected" is a focus's alone (118 to 136).
#[test]
fn a_control_asked_about_says_its_role_and_all_its_states() {
    use State::{
        Collapsed, Defunct, Editable, Focusable, Focused, HasPopup, Invisible, Linked, Modal,
        Offscreen, ReadOnly, Selectable, Selected,
    };
    let is = [Selectable, Focusable];
    let said = |role, states: &[State]| -> Vec<Span> {
        let states = set(states).iter().chain(is).collect::<Vec<_>>();
        says(&named("alpha", role, &states), Reason::Query)
    };
    for (role, states) in [
        (Role::ListItem, &[][..]),
        (Role::ListItem, &[Focused, Selected, Invisible, Linked]),
        (
            Role::Dialog,
            &[Focused, ReadOnly, Defunct, Modal, Offscreen],
        ),
        (Role::MenuItem, &[Collapsed, HasPopup]),
        (Role::Pane, &[Editable]),
    ] {
        let states_said = states.iter().map(|state| Span::state(*state));
        let whole: Vec<Span> = [Span::label("alpha"), Span::role(role)]
            .into_iter()
            .chain(states_said)
            .collect();
        assert_eq!(said(role, states), whole, "{role:?}");
    }
    let edit = [Span::label("alpha"), Span::role(Role::EditableText)];
    assert_eq!(said(Role::EditableText, &[Editable]), edit);
    let unchecked = [
        Span::label("alpha"),
        Span::role(Role::CheckBox),
        Span::lacks(State::Checked),
    ];
    assert_eq!(said(Role::CheckBox, &[]), unchecked);
    // Nor is what cannot take the focus left unsaid to be editable.
    let text = says(&named("alpha", Role::Pane, &[Editable]), Reason::Query);
    assert_eq!(text.last(), Some(&Span::state(Editable)));
}

/// What only one who asks is told, a focus is not.
#[test]
fn a_focus_says_no_modal_or_defunct() {
    let states = [State::Modal, State::Defunct];
    assert_eq!(states_said(Role::Dialog, &states), []);
}

/// A landmark says its kind before the word (`_get_roleText`,
/// `NVDAObjects/__init__.py` 503 to 511), whatever its role.
#[test]
fn a_landmark_says_its_kind() {
    let main = Presented {
        role: Role::Section,
        landmark: Some(Landmark::Main),
        ..Presented::default()
    };
    for reason in [Reason::Focus, Reason::FocusEntered] {
        let said = [
            Span::message(Message::Landmark(Landmark::Main)),
            Span::role(Role::Landmark),
        ];
        assert_eq!(says(&main, reason), said);
    }
}

/// A landmark with a name is said too where its role is silent or could not be read: a role
/// text is never silent (`speech/speech.py` 2045 to 2056), and a control entered is said as
/// the focus is (892 to 894).
#[test]
fn a_named_landmark_says_its_kind_whatever_its_role() {
    for role in [Role::ListItem, Role::Unknown] {
        let navigation = Presented {
            landmark: Some(Landmark::Navigation),
            ..named("Site", role, &[])
        };
        for reason in [Reason::Focus, Reason::FocusEntered] {
            let said = [
                Span::label("Site"),
                Span::message(Message::Landmark(Landmark::Navigation)),
                Span::role(Role::Landmark),
            ];
            assert_eq!(says(&navigation, reason), said, "{role:?} {reason:?}");
        }
    }
}

/// A read-only text says so after its role: its own Value pattern's answer or
/// its document's is one state (`_getReadOnlyState`,
/// `NVDAObjects/UIA/__init__.py` 2105 to 2119), which NVDA drops for every role
/// but an edit field and a check box
/// (`controlTypes/processAndLabelStates.py` 84), a document among them.
#[test]
fn a_read_only_edit_field_says_read_only_and_a_document_does_not() {
    let says = |role| says(&named("Log", role, &[State::ReadOnly]), Reason::Focus);
    assert_eq!(
        says(Role::EditableText),
        [
            Span::label("Log"),
            Span::role(Role::EditableText),
            Span::state(State::ReadOnly)
        ]
    );
    assert_eq!(
        says(Role::Document),
        [Span::label("Log"), Span::role(Role::Document)]
    );
}

/// `silentRolesOnFocus`: a list item with a name says no role; with no name
/// and no value its role is said.
#[test]
fn a_silent_role_is_said_on_focus_only_with_no_name_or_value() {
    let item = named("alpha", Role::ListItem, &[]);
    assert_eq!(says(&item, Reason::Focus), [Span::label("alpha")]);
    let nameless = Presented {
        role: Role::ListItem,
        ..Presented::default()
    };
    assert_eq!(says(&nameless, Reason::Focus), [Span::role(Role::ListItem)]);
}

/// A text the application gave empty says what a missing one does, whole or
/// as a change: nothing, and a list item with neither a name nor a value
/// says its role.
#[test]
fn an_empty_text_says_what_a_missing_one_does() {
    use crate::features::announcement::Name;
    for role in [Role::ListItem, Role::Button, Role::List, Role::StaticText] {
        let missing = Presented {
            role,
            ..Presented::default()
        };
        let empty = Presented {
            name: Some(Name::read(String::new())),
            value: Some(String::new()),
            plain: [(Plain::Description, String::new())].into(),
            shortcut: Some(String::new()),
            ..missing.clone()
        };
        let changes = [
            ChangedProperty::Name,
            ChangedProperty::Value,
            ChangedProperty::Description,
        ];
        let whole = [Reason::Focus, Reason::FocusEntered];
        for reason in whole.into_iter().chain(changes.map(Reason::Change)) {
            assert_eq!(says(&empty, reason), says(&missing, reason), "{role:?}");
        }
    }
}

/// `silentValuesForRoles`: the value of a check box or a busy indicator is not
/// said; a combo box's is.
#[test]
fn a_silent_values_role_says_no_value() {
    let mut check = named("Wrap", Role::CheckBox, &[State::Checked]);
    check.value = Some("on".to_owned());
    let said = [
        Span::label("Wrap"),
        Span::role(Role::CheckBox),
        Span::state(State::Checked),
    ];
    assert_eq!(says(&check, Reason::Focus), said);
    let mut busy = named("Loading", Role::BusyIndicator, &[]);
    busy.value = Some("on".to_owned());
    let said = [Span::label("Loading"), Span::role(Role::BusyIndicator)];
    assert_eq!(says(&busy, Reason::Focus), said);
    let mut combo = named("Font", Role::ComboBox, &[]);
    combo.value = Some("Arial".to_owned());
    let said = [
        Span::label("Font"),
        Span::role(Role::ComboBox),
        Span::value("Arial"),
    ];
    assert_eq!(says(&combo, Reason::Focus), said);
}

/// The order: name, role, value, states, description, shortcut, position.
#[test]
fn the_properties_are_said_in_nvdas_order() {
    let mut item = named("Open", Role::Button, &[State::Disabled]);
    item.value = Some("v".to_owned());
    item.plain = [(Plain::Description, "Opens it".to_owned())].into();
    item.shortcut = Some("Alt+O".to_owned());
    item.position = Position::of(Some(2), Some(5));
    let said = [
        Span::label("Open"),
        Span::role(Role::Button),
        Span::value("v"),
        Span::state(State::Disabled),
        Span::plain(Plain::Description, "Opens it"),
        Span::shortcut("Alt+"),
        Span::shortcut_key('O'),
        Span::position(2, Some(5)),
    ];
    assert_eq!(says(&item, Reason::Focus), said);
}

/// "N of M" only when `0 < index <= total` (`speech/speech.py` 2183 to
/// 2192).
#[test]
fn a_position_is_said_only_within_its_set() {
    let mut item = named("a", Role::ListItem, &[]);
    item.position = Position::of(Some(3), Some(3));
    assert_eq!(
        says(&item, Reason::Focus).last(),
        Some(&Span::position(3, Some(3)))
    );
    item.position = Position::of(Some(4), Some(3));
    assert_eq!(says(&item, Reason::Focus), [Span::label("a")]);
    item.position = Position::of(Some(1), None);
    assert_eq!(says(&item, Reason::Focus), [Span::label("a")]);
    assert_eq!(Position::of(Some(0), Some(3)), None);
}

/// A tree item's level is put first once, then appended while it stays.
#[test]
fn a_tree_items_level_is_put_first_only_when_it_changes() {
    let mut item = named("leaf", Role::TreeItem, &[]);
    item.level = Some(2);
    let values = Values::fetch(&item, Reason::Focus, TextContent::NotRead);
    let (said, first) = properties_speech(Reason::Focus, &values, None);
    assert_eq!(said, [Span::level(2), Span::label("leaf")]);
    assert_eq!(first, Some(2));
    let (said, first) = properties_speech(Reason::Focus, &values, Some(2));
    assert_eq!(said, [Span::label("leaf"), Span::level(2)]);
    assert_eq!(first, None);
}

/// `FOCUSENTERED` leaves out the value, the shortcut but for a list, and the
/// level (`speech/speech.py` 969 to 975).
#[test]
fn focus_entered_leaves_out_the_value_the_shortcut_and_the_level() {
    let mut group = named("Options", Role::Group, &[]);
    group.value = Some("v".to_owned());
    group.shortcut = Some("Alt+P".to_owned());
    group.level = Some(1);
    let said = [Span::label("Options"), Span::role(Role::Group)];
    assert_eq!(says(&group, Reason::FocusEntered), said);
    let mut list = named("Items", Role::List, &[]);
    list.shortcut = Some("Alt+I".to_owned());
    let said = [
        Span::label("Items"),
        Span::role(Role::List),
        Span::shortcut("Alt+"),
        Span::shortcut_key('I'),
    ];
    assert_eq!(says(&list, Reason::FocusEntered), said);
}

/// Each state rule Verbatim's states can hold.
#[test]
fn the_state_rules_drop_and_negate_as_nvda() {
    use State::{Editable, Focusable, HasPopup, ReadOnly, Selectable};
    let said = states_said;
    // A selectable list item drops "selected" on a focus, and an unselected
    // one says "not selected".
    let selected = [Selectable, Focusable, State::Selected];
    assert_eq!(said(Role::ListItem, &selected), []);
    assert_eq!(
        said(Role::ListItem, &[Selectable, Focusable]),
        [Span::lacks(State::Selected)]
    );
    // A check box or check menu item says "not checked", and not with a
    // half-checked state.
    for role in [Role::CheckBox, Role::CheckMenuItem] {
        assert_eq!(said(role, &[]), [Span::lacks(State::Checked)], "{role:?}");
    }
    assert_eq!(
        said(Role::CheckBox, &[State::Mixed]),
        [Span::state(State::Mixed)]
    );
    // A combo box's popup, read-only off an edit, a link's visit elsewhere.
    let combo = [HasPopup, ReadOnly, State::Visited];
    assert_eq!(said(Role::ComboBox, &combo), []);
    assert_eq!(
        said(Role::EditableText, &[ReadOnly]),
        [Span::state(ReadOnly)]
    );
    // A menu item with a submenu says neither expanded nor collapsed.
    assert_eq!(
        said(Role::MenuItem, &[HasPopup, State::Collapsed]),
        [Span::state(HasPopup)]
    );
    // A toggle button not pressed says so.
    assert_eq!(said(Role::ToggleButton, &[]), [Span::lacks(State::Pressed)]);
    // A toggle button half pressed says that, and not "not pressed"
    // (`controlTypes/processAndLabelStates.py` 147).
    assert_eq!(
        said(Role::ToggleButton, &[State::HalfPressed]),
        [Span::state(State::HalfPressed)]
    );
    // A switch says whether it is on, and never "not pressed" (149).
    assert_eq!(said(Role::Switch, &[State::On]), [Span::state(State::On)]);
    assert_eq!(said(Role::Switch, &[]), [Span::lacks(State::On)]);
    let (on, off) = (set(&[State::On]), StateSet::new());
    let turned_off = label_states(Role::Switch, off, CHANGE, off, Some(on));
    assert_eq!(turned_off, [Span::lacks(State::On)]);
    // "Editable" is said of what can take the focus and is no edit field (31,
    // 32, 92 and 93), and the other states `IAccessible2` adds of anything.
    let editable = [Editable, Focusable];
    assert_eq!(said(Role::Document, &editable), [Span::state(Editable)]);
    assert_eq!(said(Role::EditableText, &editable), []);
    assert_eq!(said(Role::Section, &[Editable]), []);
    let others = [State::Pinned, State::Iconified, State::Autocomplete];
    assert_eq!(
        said(Role::Tab, &others),
        [
            Span::state(State::Autocomplete),
            Span::state(State::Iconified),
            Span::state(State::Pinned)
        ]
    );
    // Linked is said only for a change.
    assert_eq!(said(Role::Button, &[State::Linked]), []);
    let linked = set(&[State::Linked]);
    let before = Some(StateSet::new());
    let gained = label_states(Role::Button, linked, CHANGE, linked, before);
    assert_eq!(gained, [Span::state(State::Linked)]);
}

/// The states whose absence a rule says, of a control that takes the focus or of a
/// focused one that loses the state, are those with words for it, so that no such
/// words are left with no rule. NVDA says some absences at a change alone
/// (`controlTypes/processAndLabelStates.py` 151 to 153). Each state is lost by
/// itself, since a half state lost says the whole one's absence with no rule of the
/// whole one's own. The states that a new rule asks of its control join `controls`.
#[test]
fn each_state_with_words_for_its_absence_has_a_rule_that_says_them() {
    let controls = [set(&[]), set(&[State::Selectable, State::Focusable])];
    let is_said = |state, role, states: StateSet| {
        let mut focused = states;
        focused.insert(State::Focused);
        let lost = Some(set(&[state]));
        negative_states(role, states, Reason::Focus, None).contains(state)
            || negative_states(role, focused, CHANGE, lost).contains(state)
    };
    for state in State::ALL {
        let said = Role::ALL
            .into_iter()
            .any(|role| controls.iter().any(|states| is_said(state, role, *states)));
        assert_eq!(said, state.absence_has_words(), "{state:?}");
    }
}

/// A change says the states gained and, of those lost, only the negatives a
/// focused control's role says.
#[test]
fn a_change_says_the_states_gained_and_the_negatives_lost() {
    let now = set(&[State::Focused, State::Focusable]);
    let lost = set(&[State::Checked]);
    let said = label_states(Role::CheckBox, now, CHANGE, StateSet::new(), Some(lost));
    assert_eq!(said, [Span::lacks(State::Checked)]);
    // Not focused: nothing.
    let said = label_states(
        Role::CheckBox,
        StateSet::new(),
        CHANGE,
        StateSet::new(),
        Some(lost),
    );
    assert_eq!(
        said,
        [] as [crate::machinery::commands_and_events::speech::Span; 0]
    );
}

/// A half state lost says the whole one's negative, unless the whole one was
/// gained (`controlTypes/processAndLabelStates.py` 159 to 162).
#[test]
fn a_half_state_lost_says_not_pressed_or_not_checked() {
    let focused = set(&[State::Focused, State::Focusable]);
    for (role, half, whole) in [
        (Role::ToggleButton, State::HalfPressed, State::Pressed),
        (Role::CheckBox, State::Mixed, State::Checked),
    ] {
        let lost = Some(set(&[half]));
        let said = label_states(role, focused, CHANGE, StateSet::new(), lost);
        assert_eq!(said, [Span::lacks(whole)], "{role:?}");
        let gained = set(&[whole]);
        let now = set(&[State::Focused, State::Focusable, whole]);
        let said = label_states(role, now, CHANGE, gained, lost);
        assert_eq!(said, [Span::state(whole)], "{role:?}");
    }
}

/// Labels are sorted by NVDA's order of states, not Verbatim's.
#[test]
fn the_states_are_said_in_nvdas_order() {
    let states = [
        State::Expanded,
        State::Disabled,
        State::Busy,
        State::Required,
    ];
    let order = [
        State::Disabled,
        State::Busy,
        State::Expanded,
        State::Required,
    ];
    assert_eq!(states_said(Role::TreeItem, &states), order.map(Span::state));
}

/// NVDA's spelling of a shortcut (`speech/shortcutKeys.py` 25 to 151): a
/// key of one character said as that character, a longer key as text, the
/// separators kept as text beside their keys; a ribbon's sequence split by
/// ", " and spaces; two shortcuts split by two spaces.
#[test]
fn a_shortcut_is_said_key_by_key_as_nvda_spells_it() {
    let text = Span::shortcut;
    let key = Span::shortcut_key;
    assert_eq!(shortcut_spans("Alt+n"), [text("Alt+"), key('n')]);
    assert_eq!(
        shortcut_spans("Control+Shift+F1"),
        [text("Control+Shift+F1")]
    );
    assert_eq!(shortcut_spans("NVDA + R"), [text("NVDA + "), key('R')]);
    assert_eq!(shortcut_spans("Ctrl++"), [text("Ctrl+"), key('+')]);
    assert_eq!(shortcut_spans("F"), [key('F')]);
    assert_eq!(shortcut_spans("Home"), [text("Home")]);
    assert_eq!(
        shortcut_spans("Alt, F, L, Y 1"),
        [
            text("Alt, "),
            key('F'),
            text(", "),
            key('L'),
            text(", "),
            key('Y'),
            text(" "),
            key('1'),
        ]
    );
    assert_eq!(
        shortcut_spans("Alt+n  Control+O"),
        [text("Alt+"), key('n'), text("  Control+"), key('O')]
    );
}
