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

use std::num::NonZeroU32;

use verbatim_model::property::Plain;
use verbatim_model::{Message, Role, State, StateSet};

use super::{Name, Presented, Reason, TextContent, difference};
use crate::machinery::commands_and_events::event_names::ChangedProperty;
use crate::machinery::commands_and_events::speech::Span;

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

impl Presented {
    /// Whether a focus so presented says "selected" unless it is the only item
    /// selected in its container (`speech/speech.py` 805 to 813).
    pub(crate) fn says_selected_unless_alone(&self) -> bool {
        let needed = [State::Selectable, State::Focusable, State::Selected];
        needed.into_iter().all(|state| self.states.contains(state)) && !drops_selected(self.role)
    }
}

/// What an announcement fetched of a control, NVDA's `newPropertyValues`, with the
/// role and the states that the speech judges by whatever was fetched (`_role`,
/// `_states`), which `presented` holds.
#[derive(Debug)]
pub(super) struct Values<'a> {
    presented: &'a Presented,
    /// Those fetched and not left out since, in [`ORDER`].
    parts: Vec<Part>,
    /// The states said: those it has or, for a change, those gained.
    states: StateSet,
    /// For a change, the states lost.
    lost: StateSet,
}

impl<'a> Values<'a> {
    /// What is fetched of `presented` to say it for `reason`, whose text
    /// is or is not read, with the description left out when it is the name, but
    /// for a change (`speech/speech.py` 752 to 757).
    pub(super) fn fetch(presented: &'a Presented, reason: Reason, text: TextContent) -> Self {
        let allowed = |part: &Part| match reason {
            Reason::Change(changed) => *part == Part::of(changed),
            Reason::Focus | Reason::FocusAloneSelected | Reason::FocusEntered | Reason::Query => {
                part.is_allowed(reason, text, presented.role)
            }
        };
        let mut values = Self {
            presented,
            parts: ORDER.iter().copied().filter(allowed).collect(),
            states: presented.states,
            lost: StateSet::new(),
        };
        let description = presented.description().filter(|it| !it.is_empty());
        let named_alike = (values.name().zip(description))
            .is_some_and(|(name, description)| name.is_read(description));
        if named_alike && !matches!(reason, Reason::Change(_)) {
            values.leave_out(Part::Plain(Plain::Description));
        }
        values
    }

    /// What it was fetched of.
    pub(super) const fn presented(&self) -> &'a Presented {
        self.presented
    }

    /// Whether `part` was fetched, and not left out since.
    pub(super) fn has(&self, part: Part) -> bool {
        self.parts.contains(&part)
    }

    /// Leaves `part` out.
    pub(super) fn leave_out(&mut self, part: Part) {
        self.parts.retain(|it| *it != part);
    }

    /// Leaves "selected" out of the states said, not out of those the control has.
    pub(super) const fn leave_out_selected(&mut self) {
        self.states.remove(State::Selected);
    }

    /// Says of the states those gained since they were `was`, and those lost.
    pub(super) fn changed_from(&mut self, was: StateSet) {
        self.states = difference(self.presented.states, was);
        self.lost = difference(was, self.presented.states);
    }

    /// Its name, when that was fetched.
    fn name(&self) -> Option<&'a Name> {
        let name = self.presented.name.as_ref();
        name.filter(|_| self.has(Part::Name))
    }
}

/// Makes [`Part`] and [`ORDER`] of one list: each part with a rule here by its name, and
/// each property said plainly in brackets.
macro_rules! parts {
    ($($($part:ident)? $([$plain:ident])?,)+) => {
        /// What `getPropertiesSpeech` says of a control: a property, or what else has a
        /// place among them.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(super) enum Part {
            $($($part,)?)+
            /// One said unless it is none or empty, of the focus and of each control
            /// entered on the way to it. One that NVDA says only sometimes has a rule
            /// here instead: a placeholder, of an empty field alone (`speech/speech.py`
            /// 834 to 847), an error message, of an invalid entry (730 to 732), or a
            /// cell's headers, as the row or the column changes (2099 to 2124).
            Plain(Plain),
        }

        /// When each is said: the order of `getPropertiesSpeech` (`speech/speech.py`
        /// 2013 to 2223), but that the level of a tree's or a list's item is said first
        /// when it is new (its rule, 2191 to 2204).
        const ORDER: &[Part] = &[
            $($(Part::$part,)? $(Part::Plain(Plain::$plain),)?)+
        ];
    };
}

parts! {
    Name,
    Role,
    Value,
    States,
    [Description],
    KeyboardShortcut,
    Position,
    Level,
}

impl Part {
    /// Whether it is said of a whole object of `role` spoken for `reason`, whose text
    /// is or is not read: NVDA's `_objectSpeech_calculateAllowedProps`. The settings it
    /// reads are at their schema defaults, all true (`config/configSpec.py`).
    // TODO(port): `reportObjectDescriptions`, `reportKeyboardShortcuts` and
    // `reportObjectPositionInformation` (983 to 991) once the settings file's
    // format carries them.
    fn is_allowed(self, reason: Reason, text: TextContent, role: Role) -> bool {
        let entered = reason == Reason::FocusEntered;
        match self {
            Self::Name | Self::Role | Self::States | Self::Plain(_) | Self::Position => true,
            // A control entered never has its text read (`speech/speech.py` 878).
            Self::Value => !entered && text == TextContent::NotRead,
            // #15826: a container's shortcut is kept only for a list.
            Self::KeyboardShortcut => !entered || role == Role::List,
            Self::Level => !entered,
        }
    }

    /// What a change of `changed` says, and nothing else, as NVDA's change handlers
    /// call `speakObjectProperties` with that property alone
    /// (`NVDAObjects/__init__.py` 1341 to 1419).
    const fn of(changed: ChangedProperty) -> Self {
        match changed {
            ChangedProperty::Name => Self::Name,
            ChangedProperty::Value => Self::Value,
            ChangedProperty::States => Self::States,
            ChangedProperty::Description => Self::Plain(Plain::Description),
        }
    }
}

// Each property said plainly has one place.
const _: () = {
    let mut rest = Plain::ALL;
    while let [plain, after @ ..] = rest {
        let mut places = 0;
        let mut order = ORDER;
        while let [part, others @ ..] = order {
            if let Part::Plain(placed) = part
                && placed.property().is(plain.property())
            {
                places += 1;
            }
            order = others;
        }
        assert!(
            places == 1,
            "a property that `said_plainly!` lists has no place in `parts!`, or two"
        );
        rest = after;
    }
};

/// NVDA's `getPropertiesSpeech` over `values`, for `reason`, with the tree
/// level last put first `level_first`: the spans, in the order of
/// [`ORDER`], and the level now put first when one is.
pub(super) fn properties_speech(
    reason: Reason,
    values: &Values<'_>,
    level_first: Option<u32>,
) -> (Vec<Span>, Option<u32>) {
    let presented = values.presented;
    let mut spans = Vec::new();
    let name = values.name().filter(|it| !it.is_empty());
    let role = presented.role;
    let value = presented
        .value
        .clone()
        .filter(|it| values.has(Part::Value) && !it.is_empty() && !silent_value(role));
    let on_focus = reason.is_of_focus();
    let mut first = None;
    for part in &values.parts {
        match part {
            Part::Name => spans.extend(name.map(Name::span)),
            Part::Role => {
                // A landmark has a role text, which is said whatever its role
                // (`speech/speech.py` 2045 to 2056).
                if presented.landmark.is_some()
                    || !on_focus
                    || (name.is_none() && value.is_none())
                    || !silent_on_focus(role)
                {
                    if let Some(landmark) = presented.landmark {
                        spans.push(Span::message(Message::Landmark(landmark)));
                        spans.push(Span::role(Role::Landmark));
                    } else {
                        spans.push(Span::role(role));
                    }
                }
            }
            Part::Value => spans.extend(value.clone().map(Span::value)),
            Part::States => {
                let lost = matches!(reason, Reason::Change(_)).then_some(values.lost);
                let has = presented.states;
                spans.extend(label_states(role, has, reason, values.states, lost));
            }
            Part::Plain(plain) => {
                let value = presented.plain.get(plain).filter(|it| !it.is_empty());
                spans.extend(value.map(|value| Span::plain(*plain, value.clone())));
            }
            Part::KeyboardShortcut => {
                let shortcut = presented.shortcut.as_ref().filter(|it| !it.is_empty());
                spans.extend(shortcut.into_iter().flat_map(|it| shortcut_spans(it)));
            }
            Part::Position => {
                if let Some(Position {
                    index,
                    of: Some(total),
                }) = presented.position
                    && index <= total
                {
                    spans.push(Span::position(index.get(), Some(total.get())));
                }
            }
            Part::Level => {
                if let Some(level) = presented.level {
                    let tree = matches!(role, Role::TreeItem | Role::ListItem);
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
    let label = |state| {
        if positive.contains(state) {
            Some(Span::state(state))
        } else if negative.contains(state) {
            Some(Span::lacks(state))
        } else {
            None
        }
    };
    STATE_ORDER.into_iter().filter_map(label).collect()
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
    // NVDA never says some, and others not yet (`verbatim_model::states!`).
    let mut said: StateSet = positive.iter().filter(|it| it.has_words()).collect();
    if role != Role::Link {
        said.remove(State::Visited);
    }
    // It is editable by its role.
    if role == Role::EditableText {
        said.remove(State::Editable);
    }
    if role == Role::ComboBox {
        said.remove(State::HasPopup);
    }
    // All the rest is said when it is asked for.
    if reason == Reason::Query {
        return said;
    }
    said.remove(State::Defunct);
    said.remove(State::Modal);
    said.remove(State::Offscreen);
    said.remove(State::Invisible);
    said.remove(State::Focused);
    if !matches!(reason, Reason::Change(_)) {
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
    // What cannot take the focus is not edited.
    if !states.contains(State::Focusable) {
        said.remove(State::Editable);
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
    let on_focus = reason.is_of_focus();
    if states.contains(State::Selectable)
        && states.contains(State::Focusable)
        && (on_focus || (matches!(reason, Reason::Change(_)) && focused))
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
        && (!matches!(reason, Reason::Change(_)) || focused)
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

/// Every state in the order of NVDA's `State` (`controlTypes/state.py` 48 to 105), in
/// which its labels are said. One with no place does not compile: the array is then short.
const STATE_ORDER: [State; State::ALL.len()] = [
    State::Disabled,
    State::Focused,
    State::Selected,
    State::Busy,
    State::Pressed,
    State::Checked,
    State::Mixed,
    State::ReadOnly,
    State::Expanded,
    State::Collapsed,
    State::Invisible,
    State::Visited,
    State::Linked,
    State::HasPopup,
    State::Protected,
    State::Required,
    State::Defunct,
    State::InvalidEntry,
    State::Modal,
    State::Autocomplete,
    State::Multiline,
    State::Iconified,
    State::Offscreen,
    State::Selectable,
    State::Focusable,
    State::Editable,
    State::Checkable,
    State::Dragging,
    State::Pinned,
    State::HasComment,
    State::HalfPressed,
    State::On,
    State::MultiSelectable,
];

const _: () = {
    let mut placed = StateSet::new();
    let mut rest = STATE_ORDER.as_slice();
    while let [state, after @ ..] = rest {
        assert!(
            !placed.contains(*state),
            "a state has two places in `STATE_ORDER`"
        );
        placed.insert(*state);
        rest = after;
    }
};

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
