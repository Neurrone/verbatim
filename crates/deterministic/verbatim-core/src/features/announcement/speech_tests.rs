//! NVDA's object speech rules, each at its boundary, from
//! `speech/speech.py` and `controlTypes/processAndLabelStates.py`.

use verbatim_model::property::Plain;
use verbatim_model::{Landmark, Message, Role, State, StateSet};

use super::{Position, Values, label_states, negative_states, properties_speech, shortcut_spans};
use crate::features::announcement::{Presented, Reason, Said, TextContent};
use crate::machinery::speech::Span;

fn set(states: &[State]) -> StateSet {
    states.iter().copied().collect()
}

fn named(name: &str, role: Role, states: &[State]) -> Presented {
    Presented {
        name: Some(crate::features::announcement::Name::read(name.to_owned())),
        role: Some(role),
        states: set(states),
        ..Presented::default()
    }
}

/// What a whole object says for `reason`, with nothing cached and no level
/// put first.
fn says(presented: &Presented, reason: Reason) -> Vec<Span> {
    let values = Values::fetch(presented, reason, TextContent::NotRead, Said::Object);
    properties_speech(reason, &values, None).0
}

#[test]
fn a_button_says_its_name_then_its_role_without_focusable_or_focused() {
    let cancel = named("Cancel", Role::Button, &[State::Focusable, State::Focused]);
    let said = [Span::label("Cancel"), Span::role(Role::Button)];
    assert_eq!(says(&cancel, Reason::Focus), said);
}

/// A landmark says its kind before the word (`_get_roleText`,
/// `NVDAObjects/__init__.py` 503 to 511), whatever its role.
#[test]
fn a_landmark_says_its_kind() {
    let main = Presented {
        role: Some(Role::Section),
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
/// and no value its role is said. A frame, a root pane and a check menu item
/// are silent so too, and a radio menu item is not.
#[test]
fn a_silent_role_is_said_on_focus_only_with_no_name_or_value() {
    let item = named("alpha", Role::ListItem, &[]);
    assert_eq!(says(&item, Reason::Focus), [Span::label("alpha")]);
    let nameless = Presented {
        role: Some(Role::ListItem),
        ..Presented::default()
    };
    assert_eq!(says(&nameless, Reason::Focus), [Span::role(Role::ListItem)]);
    let says_role = |role| says(&named("alpha", role, &[State::Checked]), Reason::Focus);
    for role in [Role::Frame, Role::RootPane, Role::CheckMenuItem] {
        assert!(!says_role(role).contains(&Span::role(role)), "{role:?}");
    }
    let radio = says_role(Role::RadioMenuItem);
    assert!(radio.contains(&Span::role(Role::RadioMenuItem)));
}

/// A text the application gave empty says what a missing one does, whole or
/// as a change: nothing, and a list item with neither a name nor a value
/// says its role.
#[test]
fn an_empty_text_says_what_a_missing_one_does() {
    use crate::features::announcement::Name;
    for role in [Role::ListItem, Role::Button, Role::List, Role::StaticText] {
        let missing = Presented {
            role: Some(role),
            ..Presented::default()
        };
        let empty = Presented {
            name: Some(Name::read(String::new())),
            value: Some(String::new()),
            plain: [(Plain::Description, String::new())].into(),
            shortcut: Some(String::new()),
            ..missing.clone()
        };
        for reason in [Reason::Focus, Reason::FocusEntered, Reason::Change] {
            assert_eq!(says(&empty, reason), says(&missing, reason), "{role:?}");
        }
    }
}

/// The states read before the features that say them are not said, whole or as
/// a change gaining them: more than one selectable item, a comment and being
/// dragged.
#[test]
fn a_state_read_ahead_of_its_feature_is_not_said() {
    let ahead = [State::MultiSelectable, State::HasComment, State::Dragging];
    for role in [
        Role::List,
        Role::ListItem,
        Role::EditableText,
        Role::Document,
    ] {
        for reason in [Reason::Focus, Reason::FocusEntered, Reason::Change] {
            let with = says(&named("a", role, &ahead), reason);
            assert_eq!(with, says(&named("a", role, &[]), reason), "{role:?}");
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
    let values = Values::fetch(&item, Reason::Focus, TextContent::NotRead, Said::Object);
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
    let focus = Reason::Focus;
    // A selectable list item drops "selected" on a focus, and an unselected
    // one says "not selected".
    let item = set(&[State::Selectable, State::Focusable, State::Selected]);
    assert_eq!(
        label_states(Role::ListItem, item, focus, item, None),
        [] as [crate::machinery::speech::Span; 0]
    );
    let unselected = set(&[State::Selectable, State::Focusable]);
    let said = label_states(Role::ListItem, unselected, focus, unselected, None);
    assert_eq!(said, [Span::lacks(State::Selected)]);
    // A check box or check menu item says "not checked", and not with a
    // half-checked state.
    for role in [Role::CheckBox, Role::CheckMenuItem] {
        let said = label_states(role, StateSet::new(), focus, StateSet::new(), None);
        assert_eq!(said, [Span::lacks(State::Checked)], "{role:?}");
    }
    let mixed = set(&[State::Mixed]);
    assert_eq!(
        label_states(Role::CheckBox, mixed, focus, mixed, None),
        [Span::state(State::Mixed)]
    );
    // A combo box's popup, read-only off an edit, a link's visit elsewhere.
    let combo = set(&[State::HasPopup, State::ReadOnly, State::Visited]);
    assert_eq!(
        label_states(Role::ComboBox, combo, focus, combo, None),
        [] as [crate::machinery::speech::Span; 0]
    );
    let field = set(&[State::ReadOnly]);
    assert_eq!(
        label_states(Role::EditableText, field, focus, field, None),
        [Span::state(State::ReadOnly)]
    );
    // A menu item with a submenu says neither expanded nor collapsed.
    let menu = set(&[State::HasPopup, State::Collapsed]);
    assert_eq!(
        label_states(Role::MenuItem, menu, focus, menu, None),
        [Span::state(State::HasPopup)]
    );
    // A toggle button not pressed says so.
    let said = label_states(
        Role::ToggleButton,
        StateSet::new(),
        focus,
        StateSet::new(),
        None,
    );
    assert_eq!(said, [Span::lacks(State::Pressed)]);
    // A toggle button half pressed says that, and not "not pressed"
    // (`controlTypes/processAndLabelStates.py` 147).
    let half = set(&[State::HalfPressed]);
    let said = label_states(Role::ToggleButton, half, focus, half, None);
    assert_eq!(said, [Span::state(State::HalfPressed)]);
    // A switch says whether it is on, and never "not pressed" (149).
    let on = set(&[State::On]);
    let said = label_states(Role::Switch, on, focus, on, None);
    assert_eq!(said, [Span::state(State::On)]);
    let off = StateSet::new();
    let said = label_states(Role::Switch, off, focus, off, None);
    assert_eq!(said, [Span::lacks(State::On)]);
    let said = label_states(Role::Switch, off, Reason::Change, off, Some(on));
    assert_eq!(said, [Span::lacks(State::On)]);
    // "Editable" is said of what can take the focus and is no edit field (31,
    // 32, 92 and 93), and the other states `IAccessible2` adds of anything.
    let editable = set(&[State::Editable, State::Focusable]);
    let said = |role, states| label_states(role, states, focus, states, None);
    assert_eq!(
        said(Role::Document, editable),
        [Span::state(State::Editable)]
    );
    assert_eq!(said(Role::EditableText, editable), []);
    assert_eq!(said(Role::Section, set(&[State::Editable])), []);
    let others = set(&[State::Pinned, State::Iconified, State::Autocomplete]);
    assert_eq!(
        said(Role::Tab, others),
        [
            Span::state(State::Autocomplete),
            Span::state(State::Iconified),
            Span::state(State::Pinned)
        ]
    );
    // Linked is said only for a change.
    let linked = set(&[State::Linked]);
    assert_eq!(
        label_states(Role::Button, linked, focus, linked, None),
        [] as [crate::machinery::speech::Span; 0]
    );
    let said = label_states(
        Role::Button,
        linked,
        Reason::Change,
        linked,
        Some(StateSet::new()),
    );
    assert_eq!(said, [Span::state(State::Linked)]);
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
            || negative_states(role, focused, Reason::Change, lost).contains(state)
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
    let said = label_states(
        Role::CheckBox,
        now,
        Reason::Change,
        StateSet::new(),
        Some(lost),
    );
    assert_eq!(said, [Span::lacks(State::Checked)]);
    // Not focused: nothing.
    let said = label_states(
        Role::CheckBox,
        StateSet::new(),
        Reason::Change,
        StateSet::new(),
        Some(lost),
    );
    assert_eq!(said, [] as [crate::machinery::speech::Span; 0]);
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
        let said = label_states(role, focused, Reason::Change, StateSet::new(), lost);
        assert_eq!(said, [Span::lacks(whole)], "{role:?}");
        let gained = set(&[whole]);
        let now = set(&[State::Focused, State::Focusable, whole]);
        let said = label_states(role, now, Reason::Change, gained, lost);
        assert_eq!(said, [Span::state(whole)], "{role:?}");
    }
}

/// Labels are sorted by NVDA's order of states, not Verbatim's.
#[test]
fn the_states_are_said_in_nvdas_order() {
    let states = set(&[
        State::Expanded,
        State::Disabled,
        State::Busy,
        State::Required,
    ]);
    let said = label_states(Role::TreeItem, states, Reason::Focus, states, None);
    let order = [
        State::Disabled,
        State::Busy,
        State::Expanded,
        State::Required,
    ];
    assert_eq!(said, order.map(Span::state));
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
