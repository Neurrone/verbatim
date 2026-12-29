//! What an object's announcement says: NVDA's `getObjectPropertiesSpeech`
//! (`speech/speech.py` 693 to 841), `_objectSpeech_calculateAllowedProps`
//! (937 to 1022), `getPropertiesSpeech` (2013 to 2223) and
//! `processAndLabelStates` (`controlTypes/processAndLabelStates.py`), in
//! their order and names. Only the properties Verbatim reads are spoken.
// TODO(port): `roleText`, `errorMessage`, `current`, `hasDetails`,
// `detailsRoles`, `descriptionFrom`, the placeholder, the cell's coordinates
// and headers, and the row and column counts, once a read carries them.
// TODO(port): needs a design for the selection container's count: the
// "only one item selected" rule (`speech/speech.py` 797 to 816).

use std::collections::BTreeMap;
use std::num::NonZeroU32;

use verbatim_model::property::Plain;
use verbatim_model::{Message, Role, State, StateSet};

use super::{Allowed, Fetched, Name, PlainAllowed, Presented, Reason, TextContent, Values};
use crate::machinery::named::ChangedProperty;
use crate::machinery::speech::Span;

impl Allowed {
    /// Only the one property a change says, as NVDA's change handlers call
    /// `speakObjectProperties` with that property alone
    /// (`NVDAObjects/__init__.py` 1341 to 1419).
    pub(super) fn only(changed: ChangedProperty) -> Self {
        let mut only = Self::default();
        match changed {
            ChangedProperty::States => only.states = true,
            ChangedProperty::Name => only.name = true,
            ChangedProperty::Value => only.value = true,
            ChangedProperty::Description => {
                only.plain = PlainAllowed::Only(Plain::Description);
            }
        }
        only
    }
}

/// NVDA's `_objectSpeech_calculateAllowedProps` for an object of `role`
/// spoken for `reason`, whose text is or is not read. The settings it reads
/// are at their schema defaults, all true (`config/configSpec.py`).
// TODO(port): `reportObjectDescriptions`, `reportKeyboardShortcuts` and
// `reportObjectPositionInformation` (983 to 991) once the settings file's
// format carries them.
pub(super) fn allowed(reason: Reason, text: TextContent, role: Option<Role>) -> Allowed {
    let mut allowed = Allowed {
        name: true,
        role: true,
        value: true,
        states: true,
        plain: PlainAllowed::All,
        shortcut: true,
        position: true,
        level: true,
    };
    if reason == Reason::FocusEntered {
        allowed.value = false;
        // #15826: a container's shortcut is kept only for a list.
        if role != Some(Role::List) {
            allowed.shortcut = false;
        }
        allowed.level = false;
    }
    // Focus entered never reads text content (`speech/speech.py` 878).
    if text == TextContent::Read && reason != Reason::FocusEntered {
        allowed.value = false;
    }
    allowed
}

/// An object's place in its set, as NVDA's `positionInfo` holds it
/// (`NVDAObjects/UIA/__init__.py` 2417 to 2438): an index above 0, with
/// the set's size when one above 0 is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    index: NonZeroU32,
    of: Option<NonZeroU32>,
}

impl Position {
    /// The position read as `index` in a set of `size`, `None` for an index
    /// that is absent or 0, as NVDA keeps no index then.
    #[must_use]
    pub fn of(index: Option<u32>, size: Option<u32>) -> Option<Self> {
        let index = NonZeroU32::new(index?)?;
        let of = size.and_then(NonZeroU32::new);
        Some(Self { index, of })
    }
}

impl PlainAllowed {
    /// What it fetches of the values `presented`.
    fn of(self, presented: &BTreeMap<Plain, String>) -> BTreeMap<Plain, Option<String>> {
        let fetched = match self {
            Self::None => &[],
            Self::Only(changed) => &[changed][..],
            Self::All => Plain::ALL,
        };
        let value = |plain: &Plain| (*plain, presented.get(plain).cloned());
        fetched.iter().map(value).collect()
    }
}

impl<T> Fetched<T> {
    fn when(allowed: bool, value: impl FnOnce() -> T) -> Self {
        if allowed {
            Self::Got(value())
        } else {
            Self::Not
        }
    }

    pub(super) const fn got(&self) -> Option<&T> {
        match self {
            Self::Got(value) => Some(value),
            Self::Not => None,
        }
    }
}

impl Presented {
    /// Whether a focus so presented says "selected" unless it is the only item
    /// selected in its container (`speech/speech.py` 805 to 813).
    pub(crate) fn says_selected_unless_alone(&self) -> bool {
        let needed = [State::Selectable, State::Focusable, State::Selected];
        needed.into_iter().all(|state| self.states.contains(state))
            && !drops_selected(self.role.unwrap_or(Role::Unknown))
    }
}

impl Values {
    /// Leaves "selected" out of the states said, not out of those the control has.
    pub(super) fn leave_out_selected(&mut self) {
        if let Fetched::Got(states) = &mut self.states {
            states.remove(State::Selected);
        }
    }

    /// The values `allowed` fetches of `presented`, with the description
    /// left out when it is the name, but for a change
    /// (`speech/speech.py` 752 to 757).
    pub(super) fn fetch(presented: &Presented, allowed: Allowed, reason: Reason) -> Self {
        let mut values = Self {
            name: Fetched::when(allowed.name, || presented.name.clone()),
            role: Fetched::when(allowed.role, || presented.role),
            value: Fetched::when(allowed.value, || presented.value.clone()),
            states: Fetched::when(allowed.states, || presented.states),
            lost: StateSet::new(),
            plain: allowed.plain.of(&presented.plain),
            shortcut: Fetched::when(allowed.shortcut, || presented.shortcut.clone()),
            position: Fetched::when(allowed.position, || presented.position),
            level: Fetched::when(allowed.level, || presented.level),
            real_role: presented.role,
            landmark: presented.landmark,
            real_states: presented.states,
        };
        let description = presented.description().filter(|it| !it.is_empty());
        let name = values.name.got().and_then(Option::as_ref);
        let named_alike =
            (name.zip(description)).is_some_and(|(name, description)| name.is_read(description));
        if named_alike && reason != Reason::Change {
            values.plain.remove(&Plain::Description);
        }
        values
    }
}

/// What `getPropertiesSpeech` says of a control: a property, or what else has a place
/// among them.
#[derive(Clone, Copy)]
enum Said {
    Name,
    Role,
    Value,
    States,
    /// One said unless it is none or empty, of the focus and of each control entered
    /// on the way to it. One that NVDA says only sometimes has a rule here instead: a
    /// placeholder, of an empty field alone (`speech/speech.py` 834 to 847), an error
    /// message, of an invalid entry (730 to 732), or a cell's headers, as the row or
    /// the column changes (2099 to 2124).
    Plain(Plain),
    KeyboardShortcut,
    Position,
    Level,
}

/// When each is said: the order of `getPropertiesSpeech` (`speech/speech.py` 2013 to
/// 2223), but that the level of a tree's or a list's item is said first when it is new
/// (its rule, 2191 to 2204).
const ORDER: &[Said] = &[
    Said::Name,
    Said::Role,
    Said::Value,
    Said::States,
    Said::Plain(Plain::Description),
    Said::KeyboardShortcut,
    Said::Position,
    Said::Level,
];

// Each property said plainly has one place.
const _: () = {
    let mut rest = Plain::ALL;
    while let [plain, after @ ..] = rest {
        let mut places = 0;
        let mut order = ORDER;
        while let [said, others @ ..] = order {
            if let Said::Plain(placed) = said
                && placed.property().is(plain.property())
            {
                places += 1;
            }
            order = others;
        }
        assert!(
            places == 1,
            "a property that `said_plainly!` lists has no place in `ORDER`, or two"
        );
        rest = after;
    }
};

/// NVDA's `getPropertiesSpeech` over `values`, for `reason`, with the tree
/// level last put first `level_first`: the spans, in the order of
/// [`ORDER`], and the level now put first when one is.
pub(super) fn properties_speech(
    reason: Reason,
    values: &Values,
    level_first: Option<u32>,
) -> (Vec<Span>, Option<u32>) {
    let mut spans = Vec::new();
    let name = values
        .name
        .got()
        .cloned()
        .flatten()
        .filter(|it| !it.is_empty());
    // The role spoken, and the one judged: `_role`, or the unknown role.
    let (spoken, role) = match values.role.got() {
        Some(role) => (true, *role),
        None => (false, values.real_role),
    };
    let judged = role.unwrap_or(Role::Unknown);
    let value = values.value.got().cloned().flatten();
    let value = value.filter(|it| !it.is_empty() && !silent_value(judged));
    let on_focus = matches!(reason, Reason::Focus | Reason::FocusEntered);
    let mut first = None;
    for said in ORDER {
        match said {
            Said::Name => spans.extend(name.as_ref().map(Name::span)),
            Said::Role => {
                if spoken
                    && let Some(role) = role
                    && (!on_focus || (name.is_none() && value.is_none()) || !silent_on_focus(role))
                {
                    if let Some(landmark) = values.landmark {
                        spans.push(Span::message(Message::Landmark(landmark)));
                        spans.push(Span::role(Role::Landmark));
                    } else {
                        spans.push(Span::role(role));
                    }
                }
            }
            Said::Value => spans.extend(value.clone().map(Span::value)),
            Said::States => {
                if let Some(states) = values.states.got() {
                    let lost = (reason == Reason::Change).then_some(values.lost);
                    spans.extend(label_states(
                        judged,
                        values.real_states,
                        reason,
                        *states,
                        lost,
                    ));
                } else if !values.lost.is_empty() {
                    let lost = Some(values.lost);
                    spans.extend(label_states(
                        judged,
                        values.real_states,
                        reason,
                        StateSet::new(),
                        lost,
                    ));
                }
            }
            Said::Plain(plain) => {
                let value = values.plain.get(plain).cloned().flatten();
                let value = value.filter(|it| !it.is_empty());
                spans.extend(value.map(|value| Span::plain(*plain, value)));
            }
            Said::KeyboardShortcut => {
                let shortcut = values.shortcut.got().cloned().flatten();
                if let Some(shortcut) = shortcut.filter(|it| !it.is_empty()) {
                    spans.extend(shortcut_spans(&shortcut));
                }
            }
            Said::Position => {
                if let Some(Some(Position {
                    index,
                    of: Some(total),
                })) = values.position.got()
                    && index <= total
                {
                    spans.push(Span::position(index.get(), Some(total.get())));
                }
            }
            Said::Level => {
                if let Some(Some(level)) = values.level.got() {
                    let level = *level;
                    let tree = matches!(
                        values.role.got(),
                        Some(Some(Role::TreeItem | Role::ListItem))
                    );
                    if tree && Some(level) != level_first {
                        spans.insert(0, Span::level(level));
                        first = Some(level);
                    } else {
                        spans.push(Span::level(level));
                    }
                }
            }
        }
    }
    (spans, first)
}

/// NVDA's `silentRolesOnFocus` (`controlTypes/role.py` 538 to 551).
const fn silent_on_focus(role: Role) -> bool {
    matches!(
        role,
        Role::Pane
            | Role::RootPane
            | Role::Frame
            | Role::Unknown
            | Role::Application
            | Role::Cell
            | Role::ListItem
            | Role::MenuItem
            | Role::CheckMenuItem
            | Role::TreeItem
            | Role::StaticText
            | Role::Border
    )
}

/// NVDA's `silentValuesForRoles` (`controlTypes/role.py` 554 to 561), of
/// the roles Verbatim reads.
const fn silent_value(role: Role) -> bool {
    matches!(
        role,
        Role::CheckBox
            | Role::RadioButton
            | Role::Link
            | Role::MenuItem
            | Role::Application
            | Role::BusyIndicator
    )
}

/// NVDA's `processAndLabelStates`: the states said of an object of `role`
/// with the states `states`, for `reason`: those gained, `positive`, for a
/// change or all for any other, and for a change those `lost`; each label
/// in NVDA's order of states.
// TODO(port): NVDA's states Verbatim's `State` lacks have no rule here:
// `INDETERMINATE`, `DRAGGABLE`, `CLICKABLE`, `SORTED`, `DROPTARGET` and
// `INTERNAL_LINK`, until the state set grows.
pub(super) fn label_states(
    role: Role,
    states: StateSet,
    reason: Reason,
    positive: StateSet,
    lost: Option<StateSet>,
) -> Vec<Span> {
    let positive = positive_states(role, states, reason, positive);
    let negative = negative_states(role, states, reason, lost);
    let mut labelled: Vec<(u8, Span)> = Vec::new();
    for state in State::ALL {
        if positive.contains(state) {
            labelled.push((nvda_order(state), Span::state(state)));
        } else if negative.contains(state) {
            labelled.push((nvda_order(state), Span::lacks(state)));
        }
    }
    labelled.sort_by_key(|(order, _)| *order);
    labelled.into_iter().map(|(_, span)| span).collect()
}

/// Whether a selectable control of `role` says "selected" at a change alone
/// ([`positive_states`]).
const fn drops_selected(role: Role) -> bool {
    matches!(
        role,
        Role::ListItem | Role::TreeItem | Role::MenuItem | Role::Row | Role::CheckBox
    )
}

/// `_processPositiveStates` (`controlTypes/processAndLabelStates.py` 14 to
/// 88).
fn positive_states(role: Role, states: StateSet, reason: Reason, positive: StateSet) -> StateSet {
    let mut said = positive;
    if role != Role::Link {
        said.remove(State::Visited);
    }
    said.remove(State::Selectable);
    said.remove(State::Focusable);
    said.remove(State::Checkable);
    // NVDA says it only with `reportMultiSelect`, which is off by default
    // (39 to 47).
    // TODO(port): that setting.
    said.remove(State::MultiSelectable);
    // TODO(port): NVDA says "has comment" and "dragging". Read already, so
    // that recordings hold them, and said with the features that need them.
    said.remove(State::HasComment);
    said.remove(State::Dragging);
    // NVDA says neither (64 and 65).
    said.remove(State::Defunct);
    said.remove(State::Modal);
    // An edit field is editable by its role, and what cannot take the focus is
    // not edited (31, 32, 92 and 93).
    if role == Role::EditableText || !states.contains(State::Focusable) {
        said.remove(State::Editable);
    }
    if role == Role::ComboBox {
        said.remove(State::HasPopup);
    }
    said.remove(State::Offscreen);
    said.remove(State::Invisible);
    said.remove(State::Focused);
    if reason != Reason::Change {
        said.remove(State::Linked);
        if drops_selected(role) && states.contains(State::Selectable) {
            said.remove(State::Selected);
        }
    }
    if !matches!(role, Role::EditableText | Role::CheckBox) {
        said.remove(State::ReadOnly);
    }
    if role == Role::CheckBox {
        said.remove(State::Pressed);
    }
    if role == Role::MenuItem && said.contains(State::HasPopup) {
        said.remove(State::Collapsed);
        said.remove(State::Expanded);
    }
    said
}

/// `_processNegativeStates` (91 to 158): for a change, of those `lost`.
fn negative_states(
    role: Role,
    states: StateSet,
    reason: Reason,
    lost: Option<StateSet>,
) -> StateSet {
    let mut said = StateSet::new();
    let focused = states.contains(State::Focused);
    let on_focus = matches!(reason, Reason::Focus | Reason::FocusEntered);
    if states.contains(State::Selectable)
        && states.contains(State::Focusable)
        && (on_focus || (reason == Reason::Change && focused))
        && matches!(
            role,
            Role::ListItem
                | Role::TreeItem
                | Role::Row
                | Role::Cell
                | Role::ColumnHeader
                | Role::RowHeader
                | Role::CheckBox
        )
    {
        said.insert(State::Selected);
    }
    if (matches!(
        role,
        Role::CheckBox | Role::RadioButton | Role::CheckMenuItem
    ) || states.contains(State::Checkable))
        && !states.contains(State::Mixed)
        && (reason != Reason::Change || focused)
    {
        said.insert(State::Checked);
    }
    if role == Role::ToggleButton && !states.contains(State::HalfPressed) {
        said.insert(State::Pressed);
    }
    if role == Role::Switch {
        said.insert(State::On);
    }
    if let Some(lost) = lost {
        let mut kept = StateSet::new();
        for state in said.iter() {
            if lost.contains(state) {
                kept.insert(state);
            }
        }
        if lost.contains(State::Mixed) && !states.contains(State::Checked) {
            kept.insert(State::Checked);
        }
        if lost.contains(State::HalfPressed) && !states.contains(State::Pressed) {
            kept.insert(State::Pressed);
        }
        kept
    } else {
        for state in states.iter() {
            said.remove(state);
        }
        said
    }
}

/// The place of `state` in NVDA's `State` (`controlTypes/state.py` 48 to
/// 105), by which its labels are sorted.
const fn nvda_order(state: State) -> u8 {
    match state {
        State::Disabled => 0,
        State::Focused => 1,
        State::Selected => 2,
        State::Busy => 3,
        State::Pressed => 4,
        State::Checked => 5,
        State::Mixed => 6,
        State::ReadOnly => 7,
        State::Expanded => 8,
        State::Collapsed => 9,
        State::Invisible => 10,
        State::Visited => 11,
        State::Linked => 12,
        State::HasPopup => 13,
        State::Protected => 14,
        State::Required => 15,
        State::InvalidEntry => 17,
        State::Multiline => 20,
        State::Offscreen => 22,
        State::Selectable => 23,
        State::Focusable => 24,
        State::Checkable => 27,
        State::Dragging => 29,
        State::Defunct => 16,
        State::Modal => 18,
        State::Autocomplete => 19,
        State::Iconified => 21,
        State::Editable => 26,
        State::Pinned => 35,
        State::HasComment => 37,
        State::HalfPressed => 45,
        State::On => 46,
        State::MultiSelectable => 52,
    }
}

/// A piece of a shortcut's speech: text, or one key said as a character.
#[derive(Debug, PartialEq, Eq)]
enum Piece {
    Text(String),
    Key(char),
}

/// NVDA's `getKeyboardShortcutsSpeech` (`speech/shortcutKeys.py` 25 to
/// 54): each of the shortcuts, separated by two spaces, split into its
/// keys, a key of one character said as that character and a longer one
/// as text, and the text pieces beside each other joined.
fn shortcut_spans(shortcuts: &str) -> Vec<Span> {
    const LIST_SEPARATOR: &str = "  ";
    let mut pieces: Vec<Piece> = Vec::new();
    let mut push = |piece: Piece| match (pieces.last_mut(), piece) {
        (Some(Piece::Text(last)), Piece::Text(text)) => last.push_str(&text),
        (_, piece) => pieces.push(piece),
    };
    for (at, shortcut) in shortcuts.split(LIST_SEPARATOR).enumerate() {
        if at > 0 {
            push(Piece::Text(LIST_SEPARATOR.to_owned()));
        }
        for piece in shortcut_pieces(shortcut) {
            push(piece);
        }
    }
    pieces
        .into_iter()
        .map(|piece| match piece {
            Piece::Text(text) => Span::shortcut(text),
            Piece::Key(key) => Span::shortcut_key(key),
        })
        .collect()
}

/// `_getKeyboardShortcutSpeech` (`speech/shortcutKeys.py` 57 to 75): one
/// shortcut's keys with their separators.
fn shortcut_pieces(shortcut: &str) -> Vec<Piece> {
    let (keys, separators) = if shortcut.contains(", ") {
        split_sequential(shortcut)
    } else if shortcut.contains('+') && shortcut.chars().count() > 1 {
        let (keys, separator) = split_combination(shortcut);
        let separators = vec![separator; keys.len().saturating_sub(1)];
        (keys, separators)
    } else {
        return vec![key_piece(shortcut)];
    };
    let mut pieces = Vec::new();
    let mut separators = separators.into_iter();
    for (at, key) in keys.iter().enumerate() {
        if at > 0
            && let Some(separator) = separators.next()
        {
            pieces.push(Piece::Text(separator.to_owned()));
        }
        pieces.push(key_piece(key));
    }
    pieces
}

/// `_getKeySpeech` (`speech/shortcutKeys.py` 86 to 105): a key of one
/// character is said as that character, by its symbol's name where it has
/// one, and a longer key as text.
fn key_piece(key: &str) -> Piece {
    let mut characters = key.chars();
    match (characters.next(), characters.next()) {
        (Some(key), None) => Piece::Key(key),
        _ => Piece::Text(key.to_owned()),
    }
}

/// `_splitShortcut` (`speech/shortcutKeys.py` 108 to 128): the keys of a
/// combination such as "Control+Shift+F1" or "NVDA + R", and the separator
/// between them; a last key of "+" keeps its plus. Called only for a
/// shortcut holding a plus.
fn split_combination(shortcut: &str) -> (Vec<String>, &'static str) {
    let separator = if shortcut.contains(" + ") { " + " } else { "+" };
    let keys = match shortcut.strip_suffix('+') {
        Some(head) => {
            let mut keys: Vec<String> = head.split(separator).map(str::to_owned).collect();
            if let Some(last) = keys.last_mut() {
                last.push('+');
            }
            keys
        }
        None => shortcut.split(separator).map(str::to_owned).collect(),
    };
    (keys, separator)
}

/// `_splitSequentialShortcut` (`speech/shortcutKeys.py` 131 to 151): the
/// keys of a ribbon's sequence such as "Alt, F, L, Y 1", each followed by
/// ", " or a space, by its pattern `^(?P<key>[^, ]+)(?P<sep> |, )(?P<tail>.+)`.
fn split_sequential(shortcut: &str) -> (Vec<String>, Vec<&'static str>) {
    let mut keys = Vec::new();
    let mut separators = Vec::new();
    let mut tail = shortcut;
    loop {
        let end = tail.find([',', ' ']).unwrap_or(tail.len());
        let (key, rest) = tail.split_at(end);
        let split = [" ", ", "]
            .into_iter()
            .find_map(|separator| Some((separator, rest.strip_prefix(separator)?)));
        match split {
            Some((separator, after)) if !key.is_empty() && !after.is_empty() => {
                keys.push(key.to_owned());
                separators.push(separator);
                tail = after;
            }
            Some(_) | None => {
                keys.push(tail.to_owned());
                return (keys, separators);
            }
        }
    }
}

#[cfg(test)]
#[path = "speech_tests.rs"]
mod tests;
