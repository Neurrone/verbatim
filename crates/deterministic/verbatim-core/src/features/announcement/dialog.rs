//! A dialog's text, NVDA's `Dialog` (`NVDAObjects/behaviors.py` 89 to
//! 194): a dialog with no description of its own is described by the text
//! of its children, gathered by `getDialogText` (93 to 182). The reader
//! walks the dialog's descendants, entering only NVDA's container roles;
//! Core judges what of them is text, rule for rule.

use std::marker::PhantomData;

use verbatim_model::{Role, State, StateSet};
use verbatim_protocol::peer::batch::Subject;
use verbatim_protocol::peer::step::{Branch, Found, NodePlace, Subtree};
use verbatim_protocol::peer::walk::{Budget, Depth, DepthAndPause, Pause};
use verbatim_protocol::peer::{Identity, Matcher, NodeApi, NodeRef, NonEmpty, property_set, props};

use super::{Presented, ReadTexts};
use crate::control_behaviours::behaviours::{self, Behaviours, ClassRead, Is};
use crate::machinery::focus::rule_rounds::MadeOf;
use crate::machinery::jobs::failure::OrEmpty as _;

property_set! {
    /// What the walk reads of each descendant: what the walk and its texts are
    /// judged by, then what the rules of extensions tell a control apart by,
    /// asked from the first, since a property added later changes every recorded
    /// request (Claude, 2026-12-25). `IAccessible2`'s attributes are not among
    /// them: they are a call for each control, a tenth of the walk's time. A rule that
    /// names them, or any other fact that is not here, asks for them in a request of the
    /// rules' own, of the controls that it may still be about.
    pub struct ChildRead, ChildReadFields {
        role: props::Role,
        states: props::States,
        automation_id: props::AutomationId,
        class_name: props::ClassName,
        raw_window: props::RawWindow,
        parent_window_class: props::ParentWindowClass,
        top_level_window_class: props::TopLevelWindowClass,
        framework_id: props::FrameworkId,
        provider_description: props::ProviderDescription,
        control_type: props::ControlType,
        native_window: props::NativeWindow,
        text_pattern: props::HasTextPattern,
        value_pattern: props::HasValuePattern,
    }
}

property_set! {
    /// What is read of a text, and of the next sibling it may label.
    pub struct NameRead, NameReadFields { name: props::Name }
}

property_set! {
    /// What NVDA's `basicText` reads beside the name
    /// (`NVDAObjects/__init__.py` 1450 to 1458).
    pub struct BasicRead, BasicReadFields {
        value: props::Value,
        description: props::Description,
    }
}

/// What a descendant is by its behaviours and by the rules of extensions, and what those
/// have asked of it. NVDA makes the same classes of an object however it is reached, so
/// one that Core holds, the focus or an ancestor of it, is what it was made as it was
/// committed, and any other is judged as the walk reads it.
#[derive(Debug)]
pub(crate) struct Judged {
    made: MadeOf,
    name: AskedName,
}

/// Whether a rule has asked a descendant for its name, which is then asked no more.
#[derive(Debug)]
pub(crate) enum AskedName {
    NotAsked,
    Is(Option<String>),
}

impl Judged {
    pub(crate) const fn new(made: MadeOf, name: AskedName) -> Self {
        Self { made, name }
    }
}

/// The roles `getDialogText` descends into (`behaviors.py` 111 to 122).
const CONTAINERS: [Role; 10] = [
    Role::OptionPane,
    Role::PropertyPage,
    Role::Pane,
    Role::Panel,
    Role::Window,
    Role::Group,
    Role::Paragraph,
    Role::Section,
    Role::TextFrame,
    Role::Unknown,
];

/// The walk of `start`'s descendants its text is gathered from: NVDA's
/// `children` (UI Automation's control view, MSAA's `AccessibleChildren`),
/// each child window read in its own API, entering a visible, available
/// container alone, as `getDialogText` skips an invisible or unavailable
/// child (106 to 107) and descends only into containers. It pauses at each
/// focused child of a container that the loop gets to, for Core to judge
/// whether that ends the text ([`Descendants::end_the_text`]); the dialog's
/// own children may be focused. It has no limit of nodes.
#[must_use]
pub fn walk(start: Subject<NodeRef>) -> Subtree<ChildRead> {
    let [first, rest @ ..] = CONTAINERS;
    let container = Matcher::is_any_of::<props::Role>(NonEmpty::of(first, rest));
    let shown = Matcher::all(NonEmpty::of(
        !Matcher::HasState(State::Invisible),
        [!Matcher::HasState(State::Disabled)],
    ));
    let focused = Matcher::all(NonEmpty::of(
        shown.clone(),
        [Matcher::HasState(State::Focused), !container.clone()],
    ));
    Subtree {
        start,
        enter: Some(Matcher::all(NonEmpty::of(shown, [container]))),
        levels: DepthAndPause::pausing(Pause {
            at: focused,
            from_depth: Depth::of::<2>(),
        }),
        budget: Budget::MAX,
        set: PhantomData,
    }
}

/// A dialog's descendants as its walks answer them, part after part, with the node `N`
/// of each.
#[derive(Debug)]
pub struct Descendants<N = NodeRef> {
    /// The dialog's automation id, which its own children's roles turn on.
    dialog: Option<String>,
    nodes: Vec<Child<N>>,
    /// The dialog's own children.
    children: Vec<usize>,
    /// Whether the focus right in a nested dialog ends the whole text.
    ends: bool,
    /// How many of the nodes were looked at for a walk of their own.
    looked_at: usize,
}

/// One walk of a dialog's descendants, and what of them it is of: the places of its nodes
/// count from its own first.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Walk {
    /// The first, through the dialog itself.
    Dialog,
    /// One through a container that the reader did not enter ([`Descendants::unwalked`]).
    Container {
        /// The container's place among the nodes of all of them.
        of: usize,
        /// The place there of this walk's first node.
        first: usize,
    },
}

impl Walk {
    /// The place among all of them of the container that a node of it lies in.
    fn container(self, parent: Option<NodePlace>) -> Option<usize> {
        match (self, parent) {
            (Self::Dialog, parent) => parent.map(NodePlace::get),
            (Self::Container { of, .. }, None) => Some(of),
            (Self::Container { first, .. }, Some(parent)) => first.checked_add(parent.get()),
        }
    }
}

/// One descendant.
#[derive(Debug)]
pub(crate) struct Child<N = NodeRef> {
    /// What the walk read of it.
    read: Facts,
    /// What it is by its behaviours and the rules.
    is: Judged,
    /// The role and the states that these leave it.
    role: Role,
    states: StateSet,
    /// Whether NVDA descends into it.
    descent: Descent,
    node: N,
    /// The container it lies in, `None` in the dialog itself.
    parent: Option<usize>,
    /// The sibling before it.
    before: Option<usize>,
    /// The sibling after it.
    after: Option<usize>,
    children: Vec<usize>,
}

/// Whether NVDA descends into a descendant for its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Descent {
    /// It does not: a hidden one, or one of another role, though the reader may have entered
    /// it by the role it said, as it does a suggestion or a container that a rule calls
    /// something else.
    None,
    /// It does.
    Into,
    /// It does, and the focus right in it ends the whole text: it is a `Dialog` too.
    IntoDialog,
}

impl Descent {
    /// Whether it does.
    const fn enters(self) -> bool {
        match self {
            Self::Into | Self::IntoDialog => true,
            Self::None => false,
        }
    }
}

impl<N> Child<N> {
    pub(crate) const fn node(&self) -> &N {
        &self.node
    }

    /// Its name as a rule has read it, before any changes it.
    pub(crate) const fn asked_name(&self) -> &AskedName {
        &self.is.name
    }

    /// Its name, that read of it being `name`.
    pub(crate) fn name(&self, name: Option<String>) -> Option<String> {
        let presented = self.presented(ReadTexts::of_name(name));
        presented.name()?.text().map(str::to_owned)
    }

    fn presented(&self, texts: ReadTexts) -> Presented {
        let made = &self.is.made;
        made.presents(self.read.role, self.read.states, texts)
    }
}

/// A descendant that gives its text, unless it is the next one's label.
#[derive(Debug)]
pub struct Text<'a, N = NodeRef> {
    child: &'a Child<N>,
    /// The next sibling, when its role is one that a label is said with.
    next: Option<&'a Child<N>>,
}

impl<'a, N> Text<'a, N> {
    /// The descendant.
    pub(crate) const fn child(&self) -> &'a Child<N> {
        self.child
    }

    /// The role that the application gives it.
    pub(crate) const fn read_role(&self) -> Option<Role> {
        self.child.read.role
    }

    /// Whether its element says that it has no text pattern: its text would be
    /// asked for nothing.
    pub(crate) const fn textless(&self) -> bool {
        match self.child.read.of {
            Of::Element { textless } => textless,
            Of::Object { .. } | Of::PageObject | Of::Window => false,
        }
    }

    /// The next sibling, whose label it is when that has its name, `name`,
    /// so that it says nothing itself; `None` when it can be no label (156
    /// to 171).
    pub(crate) fn compared(&self, name: Option<&str>) -> Option<&'a Child<N>> {
        self.next
            .filter(|_| name.is_some_and(|name| !name.is_empty()))
    }

    /// What is said of it, in order: of its name `name`, as [`Child::name`] has it, of the
    /// value and the description read of it, which the rules may change, and of its own
    /// text `own`, if it has one.
    pub(crate) fn said(
        &self,
        name: Option<String>,
        value: Option<String>,
        description: Option<String>,
        own: Option<String>,
    ) -> Vec<String> {
        let presented = self
            .child
            .presented(ReadTexts::but_name(value, description));
        let words = Words {
            name,
            value: presented.value().map(str::to_owned),
            description: presented.description().map(str::to_owned),
            own,
        };
        words.said(self.child.role)
    }
}

impl<N> Descendants<N> {
    /// None yet, of a dialog whose automation id is `dialog`.
    #[must_use]
    pub const fn of(dialog: Option<String>) -> Self {
        Self {
            dialog,
            nodes: Vec::new(),
            children: Vec::new(),
            ends: false,
            looked_at: 0,
        }
    }

    /// The next container that the reader did not enter by what the application said of it,
    /// with its node to walk from, each once: one that only the rules make a container, or
    /// an MSAA object whose role failed. None is farther down than a walk goes, so that a
    /// tree that loops ends, and none is an object that can have no children.
    pub(crate) fn unwalked(&mut self) -> Option<(Walk, &N)> {
        while let Some(child) = self.nodes.get(self.looked_at) {
            let place = self.looked_at;
            self.looked_at = place.saturating_add(1);
            let is_unwalked = child.descent.enters()
                && !is_container(&child.read)
                && !child.read.of.is_childless();
            if is_unwalked && self.levels_above(place) < Depth::MAX.get() {
                let walk = Walk::Container {
                    of: place,
                    first: self.nodes.len(),
                };
                return self.nodes.get(place).map(|child| (walk, &child.node));
            }
        }
        None
    }

    fn levels_above(&self, place: usize) -> usize {
        let above = |place: &usize| self.nodes.get(*place)?.parent;
        std::iter::successors(Some(place), above).count()
    }
}

impl Descendants {
    /// The behaviours of each node of `part`, the next of `walk`, by what it and the
    /// container above it say, before any rule.
    pub(crate) fn chosen(&self, walk: Walk, part: &[Branch<ChildRead>]) -> Vec<Behaviours> {
        let of_each = part.iter().map(|Branch { node, parent }| {
            let id = match walk.container(*parent) {
                None => self.dialog.as_deref(),
                Some(above) => match above.checked_sub(self.nodes.len()) {
                    None => (self.nodes.get(above))
                        .and_then(|above| above.read.automation_id.as_deref()),
                    Some(above) => (part.get(above))
                        .and_then(|above| above.node.read.automation_id().or_empty())
                        .map(String::as_str),
                },
            };
            Facts::of(node).chosen(id)
        });
        of_each.collect()
    }

    /// Takes the next node of `walk`, with what it `is`.
    pub(crate) fn take(&mut self, walk: Walk, branch: Branch<ChildRead>, is: Judged) {
        let Branch { node, parent } = branch;
        self.push(Facts::of(&node), is, walk.container(parent), node.node);
    }
}

/// What the walk's read says of a descendant, a failed read empty, as NVDA's getters
/// empty one.
#[derive(Debug)]
struct Facts {
    /// `None` for one that failed, by which the reader entered nothing.
    role: Option<Role>,
    states: StateSet,
    of: Of,
    /// Its automation id, by which its children may be suggestions.
    automation_id: Option<String>,
}

/// The API that a descendant's node was read through, with what that alone tells of it.
#[derive(Clone, Copy, Debug)]
enum Of {
    /// UI Automation.
    Element {
        /// Whether it says that it has no text pattern.
        textless: bool,
    },
    /// MSAA.
    Object {
        /// Whether its parent answers for it, by a child id other than 0: it has no
        /// children (`IAccessible._get_children`, `NVDAObjects/IAccessible/__init__.py` 1372
        /// to 1374). One that nothing tells from another is taken for a whole object, whose
        /// walk then finds nothing.
        simple_child: bool,
    },
    /// `IAccessible2`, which only a whole object has.
    PageObject,
    /// A plain window.
    Window,
}

impl Of {
    const fn api(self) -> NodeApi {
        match self {
            Self::Element { .. } => NodeApi::Uia,
            Self::Object { .. } => NodeApi::Msaa,
            Self::PageObject => NodeApi::Ia2,
            Self::Window => NodeApi::Window,
        }
    }

    /// Whether it is known to have no children, so that nothing is asked for them.
    const fn is_childless(self) -> bool {
        match self {
            Self::Object { simple_child } => simple_child,
            Self::Element { .. } | Self::PageObject | Self::Window => false,
        }
    }
}

impl Facts {
    fn of(node: &Found<ChildRead>) -> Self {
        let read = &node.read;
        Self {
            role: read.role().or_empty().copied(),
            states: read.states().or_empty().copied().unwrap_or_default(),
            of: match NodeApi::of_held(&node.node) {
                NodeApi::Uia => Of::Element {
                    textless: read.text_pattern().or_empty() == Some(&false),
                },
                NodeApi::Msaa => Of::Object {
                    simple_child: (node.identity.as_ref()).is_some_and(Identity::is_simple_child),
                },
                NodeApi::Ia2 => Of::PageObject,
                NodeApi::Window => Of::Window,
            },
            automation_id: read.automation_id().or_empty().cloned(),
        }
    }

    /// Its behaviours by its role and the automation id of the control above it, as a
    /// suggestion is a list item ([`Is::SuggestionItem`]), whose text NVDA so leaves out,
    /// and does not descend for. One that is a `Dialog` by its window's class matters only
    /// with the focus in it, and is then an ancestor of the focus, which Core holds.
    fn chosen(&self, parent: Option<&str>) -> Behaviours {
        behaviours::of(&ClassRead::of_role(self.of.api(), self.role).under(parent))
    }

    /// Whether `role`, as it is presented, only stands for a type that NVDA does not read
    /// as unknown: it makes no object of a UI Automation element whose type fails
    /// (`NVDAObjects/UIA/__init__.py` 1222), so nothing in one is text.
    fn is_untyped(&self, role: Role) -> bool {
        self.role.is_none()
            && role == Role::Unknown
            && match self.of {
                Of::Element { .. } | Of::Window => true,
                Of::Object { .. } | Of::PageObject => false,
            }
    }
}

/// Whether the reader enters one that reads as `read` ([`walk`]).
fn is_container(read: &Facts) -> bool {
    read.role.is_some_and(|role| descends(role, read.states))
}

/// Whether `getDialogText` descends into a child of `role` with `states`.
fn descends(role: Role, states: StateSet) -> bool {
    is_shown(states) && CONTAINERS.contains(&role)
}

impl<N> Descendants<N> {
    fn push(&mut self, read: Facts, is: Judged, parent: Option<usize>, node: N) {
        let place = self.nodes.len();
        let above = parent.and_then(|parent| self.nodes.get(parent));
        let above = above.map(|above| above.descent);
        let presented = is
            .made
            .presents(read.role, read.states, ReadTexts::default());
        let (role, states) = (presented.role(), presented.states());
        let is_reached = above.is_none_or(Descent::enters);
        let enters = descends(role, states) && !read.is_untyped(role);
        let descent = if !(is_reached && enters) {
            Descent::None
        } else if is.made.behaviours().has(Is::Dialog) {
            Descent::IntoDialog
        } else {
            Descent::Into
        };
        // The focus in a container that is itself a `Dialog`, as a property page is, ends
        // the whole text, so that the page is not read twice (124 to 129).
        self.ends |= above == Some(Descent::IntoDialog)
            && is_shown(states)
            && !descent.enters()
            && states.contains(State::Focused);
        let siblings = match parent {
            Some(parent) => (self.nodes.get_mut(parent)).map(|above| &mut above.children),
            None => Some(&mut self.children),
        };
        let before = siblings.and_then(|siblings| {
            let before = siblings.last().copied();
            siblings.push(place);
            before
        });
        if let Some(before) = before.and_then(|before| self.nodes.get_mut(before)) {
            before.after = Some(place);
        }
        self.nodes.push(Child {
            read,
            is,
            role,
            states,
            descent,
            node,
            parent,
            before,
            after: None,
            children: Vec::new(),
        });
    }

    /// Whether the focus ends the whole text with none: in a container that is itself a
    /// `Dialog`.
    #[must_use]
    pub const fn end_the_text(&self) -> bool {
        self.ends
    }

    /// The descendants that give text, in the order it is said, by every
    /// rule but the names'.
    #[must_use]
    pub fn texts(&self) -> Vec<Text<'_, N>> {
        let mut texts = Vec::new();
        let mut left: Vec<usize> = self.children.iter().rev().copied().collect();
        while let Some(child) = left.pop().and_then(|place| self.nodes.get(place)) {
            if child.descent.enters() {
                left.extend(child.children.iter().rev());
            }
            texts.extend(self.text(child));
        }
        texts
    }

    fn text<'a>(&'a self, child: &'a Child<N>) -> Option<Text<'a, N>> {
        if !gives_text(child.role, child.states) {
            return None;
        }
        let before = |child: &Child<N>| self.nodes.get(child.before?);
        // A text after a grouping is its description (147 to 155).
        let one = before(child);
        let two = one.filter(|one| one.role == Role::Graphic);
        let grouping = two.map_or(one, before);
        if grouping.is_some_and(|grouping| grouping.role == Role::Group) {
            return None;
        }
        let after = child.after.and_then(|after| self.nodes.get(after));
        let next = after.filter(|after| {
            !matches!(
                after.role,
                Role::Graphic
                    | Role::StaticText
                    | Role::Separator
                    | Role::Window
                    | Role::Pane
                    | Role::Button
            )
        });
        Some(Text { child, next })
    }
}

/// Whether a child with `states` is neither invisible nor unavailable (106 to 107).
fn is_shown(states: StateSet) -> bool {
    !states.contains(State::Invisible) && !states.contains(State::Disabled)
}

/// Whether `getDialogText` takes text from a child of `role` with `states`:
/// a visible, available static text, label or link, or read-only single-line
/// edit field (106 to 107 and 130 to 146).
fn gives_text(role: Role, states: StateSet) -> bool {
    let has = |state| states.contains(state);
    let is_text = matches!(role, Role::StaticText | Role::Label | Role::Link)
        || (role == Role::EditableText && has(State::ReadOnly) && !has(State::Multiline));
    is_shown(states) && is_text
}

/// What a text is said by.
#[derive(Debug, Default)]
struct Words {
    /// Its name.
    name: Option<String>,
    /// Its value.
    value: Option<String>,
    /// Its description.
    description: Option<String>,
    /// All of its text, when it has a text of its own, as an object whose
    /// `TextInfo` is not `NVDAObjectTextInfo` has.
    own: Option<String>,
}

impl Words {
    /// What is said of a text of `role`, in order (172 to 187): its own
    /// text, after its name when the name is not in it, as in a static
    /// text's or a label's it is; and its basic text when it has none, or a blank one.
    fn said(self, role: Role) -> Vec<String> {
        let basic = self.basic();
        let Self { name, own, .. } = self;
        let mut said = match own.filter(|own| !is_blank(own)) {
            Some(own) if matches!(role, Role::StaticText | Role::Label) => vec![own],
            Some(own) => vec![name.unwrap_or_default(), own],
            None => vec![basic],
        };
        said.retain(|said| !said.is_empty());
        said
    }

    /// NVDA's `basicText`: the name, the value and the description that are
    /// not blank, joined by a space.
    fn basic(&self) -> String {
        let parts = [&self.name, &self.value, &self.description];
        let parts = parts.into_iter().flatten().map(String::as_str);
        let parts: Vec<&str> = parts.filter(|text| !is_blank(text)).collect();
        parts.join(" ")
    }
}

/// Whether `text` is empty or only white space, Python's `isspace` or empty.
fn is_blank(text: &str) -> bool {
    text.chars().all(char::is_whitespace)
}

#[cfg(test)]
#[path = "dialog_tests.rs"]
mod tests;
