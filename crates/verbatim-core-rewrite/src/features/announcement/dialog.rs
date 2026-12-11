//! A dialog's text, NVDA's `Dialog` (`NVDAObjects/behaviors.py` 89 to
//! 194): a dialog with no description of its own is described by the text
//! of its children, gathered by `getDialogText` (93 to 182). The reader
//! walks the dialog's descendants, descending only into NVDA's container
//! roles; Core gathers the text from the answered tree, rule for rule
//! (`docs/design/live-focus.md`, section 13.5).

use std::marker::PhantomData;

use verbatim_model::matcher::Matcher;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, State, StateSet};
use verbatim_protocol::peer::batch::{MAX_DEPTH, MAX_NODES, Subject, View, Walk, Windows};
use verbatim_protocol::peer::step::{Branch, Descendants, NodePlace, Tree};
use verbatim_protocol::peer::{property_set, props};

use crate::machinery::failure::OrEmpty as _;

property_set! {
    /// What the dialog's text reads of each descendant: what
    /// `getDialogText` reads of a child, and its `basicText` (the name, the
    /// value and the description, `NVDAObjects/__init__.py` 1450 to 1458).
    pub struct ChildRead, ChildReadFields {
        name: props::Name,
        role: props::Role,
        value: props::Value,
        states: props::States,
        description: props::Description,
    }
}

/// The roles `getDialogText` descends into (`behaviors.py` 111 to 122) that
/// Verbatim's roles hold.
// TODO(port): NVDA's option pane, panel, paragraph, section and text frame
// roles, once `Role` holds them.
const CONTAINERS: [Role; 5] = [
    Role::PropertyPage,
    Role::Pane,
    Role::Window,
    Role::Group,
    Role::Unknown,
];

/// The walk of `subject`'s descendants its text is gathered from: NVDA's
/// `children` (UI Automation's control view, MSAA's `AccessibleChildren`),
/// descending into a visible, available container alone, as
/// `getDialogText` skips an invisible or unavailable child (106 to 107) and
/// descends only into containers. `include_subject` answers the subject as
/// the tree's first node, for a subject named by its window, whose identity
/// Core checks.
#[must_use]
pub fn walk(subject: Subject, include_subject: bool) -> Descendants<ChildRead> {
    let role = |role: Role| PropertyValue::Role(role);
    let descend = Matcher::All(vec![
        Matcher::IsAnyOf(PropertyId::Role, CONTAINERS.map(role).to_vec()),
        Matcher::Not(Box::new(Matcher::HasState(State::Invisible))),
        Matcher::Not(Box::new(Matcher::HasState(State::Disabled))),
    ]);
    Descendants {
        subject,
        walk: Walk {
            depth: MAX_DEPTH,
            view: View::Control,
            matcher: None,
            prune: None,
            descend: Some(descend),
            include_subject,
            limit: MAX_NODES,
            nodes: MAX_NODES,
            // A child window is read in its own API, as NVDA's children are;
            // Core fills the verdicts as it sends the walk.
            windows: Windows::Cross {
                verdicts: Vec::new(),
            },
        },
        set: PhantomData,
    }
}

/// The text of the dialog whose descendants `tree` holds, the dialog itself
/// its first node when `include_subject`: `getDialogText`, `None` when a
/// nested dialog holds the focus (128 to 129), and empty when nothing gives
/// text.
#[must_use]
pub fn text(tree: &Tree<ChildRead>, include_subject: bool) -> Option<String> {
    let nodes: Vec<Node> = tree.nodes.iter().map(Node::of).collect();
    text_of(&nodes, include_subject)
}

/// The same over `nodes`, in tree order.
fn text_of(nodes: &[Node], include_subject: bool) -> Option<String> {
    let top = if include_subject { Some(0) } else { None };
    let children = children_of(nodes, top);
    gathered(nodes, &children, true)
}

/// The nodes whose parent is at `parent`, in order, each with its place:
/// the walk's starts' children when `parent` is `None`.
fn children_of(nodes: &[Node], parent: Option<usize>) -> Vec<(usize, &Child)> {
    let places = nodes.iter().enumerate();
    let under = places.filter(|(_, node)| node.parent == parent);
    under.map(|(place, node)| (place, &node.child)).collect()
}

/// `getDialogText` over the children at `children`, a focused child ending
/// it with `None` unless `allow_focused`.
fn gathered(nodes: &[Node], children: &[(usize, &Child)], allow_focused: bool) -> Option<String> {
    let mut texts: Vec<String> = Vec::new();
    for (index, &(place, this)) in children.iter().enumerate() {
        // The child `back` places before this one, and the one after.
        let before = |back: usize| {
            let at = index.checked_sub(back)?;
            children.get(at).and_then(|(_, child)| child.role)
        };
        let next = children
            .get(index.saturating_add(1))
            .map(|(_, child)| *child);
        if this.states.contains(State::Invisible) || this.states.contains(State::Disabled) {
            continue;
        }
        if this.role.is_some_and(|role| CONTAINERS.contains(&role)) {
            // A child that is itself a dialog gives no text when one of its
            // descendants has the focus (124 to 126).
            let below = children_of(nodes, Some(place));
            let nested = gathered(nodes, &below, !is_dialog(this.role))?;
            if !nested.is_empty() {
                texts.push(nested);
            }
            continue;
        }
        if !allow_focused && this.states.contains(State::Focused) {
            return None;
        }
        let read_only_line = this.role == Some(Role::EditableText)
            && this.states.contains(State::ReadOnly)
            && !this.states.contains(State::Multiline);
        if !(matches!(this.role, Some(Role::StaticText | Role::Link)) || read_only_line) {
            continue;
        }
        // A text after a grouping is its description (147 to 155).
        if before(1) == Some(Role::Group) {
            continue;
        }
        if before(1) == Some(Role::Graphic) && before(2) == Some(Role::Group) {
            continue;
        }
        // The label of the next object (156 to 171).
        if let Some(name) = this.name.as_deref().filter(|name| !name.is_empty())
            && let Some(next) = next
        {
            let labels = !matches!(
                next.role,
                Some(
                    Role::Graphic
                        | Role::StaticText
                        | Role::Separator
                        | Role::Window
                        | Role::Pane
                        | Role::Button
                )
            );
            if labels && next.name.as_deref() == Some(name) {
                continue;
            }
        }
        // An object whose text is its own basic text, `NVDAObjectTextInfo`,
        // includes its name; an edit field's text is its window's text,
        // which the MSAA edit proxy gives as its value (172 to 181).
        // TODO(port): the text of `makeTextInfo(POSITION_ALL)` for an
        // object with a text pattern or a text model of its own, once the
        // text build reads one here.
        let object_text = this.role != Some(Role::EditableText);
        let mut name_included = object_text || this.role == Some(Role::StaticText);
        let mut text = if object_text {
            this.basic_text()
        } else {
            this.value.clone().unwrap_or_default()
        };
        if text.is_empty() || (is_blank(&text) && !object_text) {
            text = this.basic_text();
            name_included = true;
        }
        if !name_included && let Some(name) = this.name.as_deref().filter(|name| !name.is_empty()) {
            texts.push(name.to_owned());
        }
        if !text.is_empty() {
            texts.push(text);
        }
    }
    // No piece joins to an empty text, as NVDA's `"\n".join(textList)`
    // does (`NVDAObjects/behaviors.py` 187), which says nothing.
    Some(texts.join("\n"))
}

/// Whether a child of `role` is itself a `Dialog`, by the roles the
/// behaviour's choice reads (`features::behaviours`).
const fn is_dialog(role: Option<Role>) -> bool {
    matches!(role, Some(Role::Dialog | Role::Alert | Role::PropertyPage))
}

/// Whether `text` is empty or only white space, Python's `isspace` or empty.
fn is_blank(text: &str) -> bool {
    text.chars().all(char::is_whitespace)
}

/// A node of the answered tree: what was read of it and its parent's place.
#[derive(Debug)]
struct Node {
    child: Child,
    parent: Option<usize>,
}

impl Node {
    fn of(branch: &Branch<ChildRead>) -> Self {
        Self {
            child: Child::of(branch),
            parent: branch.parent.map(NodePlace::get),
        }
    }
}

/// What a child's read gives, a failed read empty, as NVDA's getters empty
/// one.
#[derive(Debug, Default)]
struct Child {
    name: Option<String>,
    role: Option<Role>,
    value: Option<String>,
    states: StateSet,
    description: Option<String>,
}

impl Child {
    fn of(branch: &Branch<ChildRead>) -> Self {
        let read = &branch.node.read;
        Self {
            name: read.name().or_empty().cloned(),
            role: read.role().or_empty().copied(),
            value: read.value().or_empty().cloned(),
            states: read.states().or_empty().copied().unwrap_or_default(),
            description: read.description().or_empty().cloned(),
        }
    }

    /// NVDA's `basicText`: the name, the value and the description that are
    /// not blank, joined by a space.
    fn basic_text(&self) -> String {
        let parts = [&self.name, &self.value, &self.description];
        let parts = parts.into_iter().flatten();
        let texts: Vec<&str> = parts
            .map(String::as_str)
            .filter(|text| !is_blank(text))
            .collect();
        texts.join(" ")
    }
}

#[cfg(test)]
#[path = "dialog_tests.rs"]
mod tests;
