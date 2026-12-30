//! A dialog's text, NVDA's `Dialog` (`NVDAObjects/behaviors.py` 89 to
//! 194): a dialog with no description of its own is described by the text
//! of its children, gathered by `getDialogText` (93 to 182). The reader
//! walks the dialog's descendants, entering only NVDA's container roles;
//! Core judges what of them is text, rule for rule.

use std::marker::PhantomData;

use verbatim_model::{Role, State, StateSet};
use verbatim_protocol::peer::batch::Subject;
use verbatim_protocol::peer::step::{Branch, NodePlace, Subtree};
use verbatim_protocol::peer::walk::{Budget, Depth, DepthAndPause, Pause};
use verbatim_protocol::peer::{Matcher, NodeApi, NodeRef, NonEmpty, property_set, props};

use crate::machinery::failure::OrEmpty as _;
use crate::objects::behaviours::{self, Behaviours, ClassRead, Is};
use crate::objects::uia;

property_set! {
    /// What the walk reads of each descendant: what the walk and its texts are
    /// judged by, then what the rules of extensions tell a control apart by,
    /// asked from the first, since a property added later changes every recorded
    /// request (Claude, 2026-12-25). `IAccessible2`'s attributes are not among
    /// them: they are a call for each control, a tenth of the walk's time. Two
    /// rules read them there, `web-block-quote` and `chromium-figure`, which can
    /// ask them later, of sections and groups alone, in a request of their own.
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

/// What Core holds of the focus or an ancestor of it, by which it is judged in the text of a
/// dialog around it in place of what the walk read of it. NVDA makes the same classes
/// of an object however it is reached; no rule of an extension is judged of what a walk
/// reads.
// TODO(port): the rules of extensions judged of every control that the walk reads, by the
// facts it asks for ([`ChildRead`]). Until then one that Core does not hold gives
// its text, or is gone into, by the role that the application said, whatever a rule calls it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ruled {
    /// Its role, as it is said.
    role: Role,
    /// Whether its behaviours make it a `Dialog`.
    is_dialog: bool,
}

impl Ruled {
    /// One said with `role`, whose behaviours these are; `None` where its role was not
    /// read as it was committed and no rule gave it one, so that the walk's own read of it,
    /// which is newer, counts. A dialog by its window's class, or by a rule that asks for no
    /// role, is then not known for one.
    #[must_use]
    pub fn of(role: Option<Role>, behaviours: Behaviours) -> Option<Self> {
        role.map(|role| Self {
            role,
            is_dialog: behaviours.has(Is::Dialog),
        })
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

/// A dialog's descendants as its walk answers them, part after part, with
/// the node `N` of each that may be read again.
#[derive(Debug)]
pub struct Descendants<N = NodeRef> {
    /// The dialog's automation id, which its own children's roles turn on.
    dialog: Option<String>,
    nodes: Vec<Child<N>>,
    /// The last of the dialog's own children.
    last: Option<usize>,
}

/// One descendant.
#[derive(Debug)]
struct Child<N> {
    /// Its role, by the behaviours its own and its parent's facts choose.
    role: Option<Role>,
    /// Its automation id, by which its children may be suggestions.
    automation_id: Option<String>,
    /// Its class name, by which its value may be left out.
    class_name: Option<String>,
    /// Whether NVDA descends into it.
    descent: Descent,
    /// The API its node was read through.
    api: NodeApi,
    states: StateSet,
    /// Whether it says that it has no text pattern.
    textless: bool,
    /// Its node, kept for a text and a text's next sibling alone.
    node: Option<N>,
    /// The container it lies in, `None` in the dialog itself.
    parent: Option<usize>,
    /// The sibling before it.
    before: Option<usize>,
    /// The sibling after it.
    after: Option<usize>,
    /// The last of its children.
    last: Option<usize>,
}

/// Whether NVDA descends into a descendant for its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Descent {
    /// It does not: one of another role, though the reader may have entered it by the role
    /// it said, as it does a suggestion or a container that a rule calls something else.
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

/// A descendant that gives its text, unless it is the next one's label.
#[derive(Debug)]
pub struct Text<'a, N = NodeRef> {
    /// It.
    node: &'a N,
    /// Its role.
    role: Option<Role>,
    /// The API it was read through.
    api: NodeApi,
    /// Its class name.
    class_name: Option<&'a str>,
    /// Whether it says that it has no text pattern.
    textless: bool,
    /// The next sibling, when its role is one that a label is said with.
    next: Option<&'a N>,
}

impl<'a, N> Text<'a, N> {
    /// The descendant.
    #[must_use]
    pub const fn node(&self) -> &'a N {
        self.node
    }

    /// Its role.
    #[must_use]
    pub const fn role(&self) -> Option<Role> {
        self.role
    }

    /// Whether its element says that it has no text pattern: its text would be
    /// asked for nothing.
    #[must_use]
    pub const fn textless(&self) -> bool {
        self.textless
    }

    /// Its value, of `read` ([`uia::value_of`]).
    ///
    /// # Errors
    ///
    /// The failure `read` is, for a text whose value is not left out.
    pub fn value<E>(&self, read: Result<Option<String>, E>) -> Result<Option<String>, E> {
        uia::value_of(self.api, self.class_name, read)
    }

    /// The next sibling, whose label it is when that has its name, `name`,
    /// so that it says nothing itself; `None` when it can be no label (156
    /// to 171).
    #[must_use]
    pub fn compared(&self, name: Option<&str>) -> Option<&'a N> {
        self.next
            .filter(|_| name.is_some_and(|name| !name.is_empty()))
    }
}

impl<N> Descendants<N> {
    /// None yet, of a dialog whose automation id is `dialog`.
    #[must_use]
    pub const fn of(dialog: Option<String>) -> Self {
        Self {
            dialog,
            nodes: Vec::new(),
            last: None,
        }
    }
}

impl Descendants {
    /// Takes the walk's next node, a failed read empty, as NVDA's getters
    /// empty one, with what it is by its rules where Core holds it.
    pub fn take(&mut self, branch: Branch<ChildRead>, ruled: Option<Ruled>) {
        let Branch { node, parent } = branch;
        let facts = Facts {
            role: node.read.role().or_empty().copied(),
            states: node.read.states().or_empty().copied().unwrap_or_default(),
            api: NodeApi::of_held(&node.node),
            automation_id: node.read.automation_id().or_empty().cloned(),
            class_name: node.read.class_name().or_empty().cloned(),
            textless: node.read.text_pattern().or_empty() == Some(&false),
            ruled,
        };
        self.push(facts, parent.map(NodePlace::get), node.node);
    }
}

/// What the walk's read says of a descendant itself, and Core of one it holds.
struct Facts {
    role: Option<Role>,
    states: StateSet,
    api: NodeApi,
    automation_id: Option<String>,
    class_name: Option<String>,
    textless: bool,
    ruled: Option<Ruled>,
}

impl<N> Descendants<N> {
    fn push(&mut self, facts: Facts, parent: Option<usize>, node: N) {
        let Facts {
            role,
            states,
            api,
            automation_id,
            class_name,
            textless,
            ruled,
        } = facts;
        let place = self.nodes.len();
        let above = parent.and_then(|parent| self.nodes.get(parent));
        let up = above.map_or(&self.dialog, |up| &up.automation_id);
        let role = match ruled {
            Some(ruled) => Some(ruled.role),
            None => role_under(role, api, up.as_deref()),
        };
        let reached = above.is_none_or(|above| above.descent.enters());
        let is_container = role.is_some_and(|role| CONTAINERS.contains(&role));
        let descent = if !(reached && is_container) {
            Descent::None
        } else if ruled.map_or_else(|| is_dialog(role, api), |ruled| ruled.is_dialog) {
            Descent::IntoDialog
        } else {
            Descent::Into
        };
        let last = match parent {
            Some(parent) => self.nodes.get_mut(parent).map(|under| &mut under.last),
            None => Some(&mut self.last),
        };
        let before = last.and_then(|last| last.replace(place));
        let beside = before.and_then(|before| self.nodes.get_mut(before));
        let after_text = beside.is_some_and(|beside| {
            beside.after = Some(place);
            reached && gives_text(beside.role, beside.states)
        });
        let node = (after_text || (reached && gives_text(role, states))).then_some(node);
        self.nodes.push(Child {
            role,
            automation_id,
            class_name,
            descent,
            api,
            states,
            textless,
            node,
            parent,
            before,
            after: None,
            last: None,
        });
    }

    /// Whether the last node taken, a focused one the walk paused at, ends
    /// the whole text with none: it does in a container that is itself a
    /// `Dialog`, as a property page is, so that the page is not read twice
    /// when the focus is in it (124 to 129).
    #[must_use]
    pub fn end_the_text(&self) -> bool {
        let last = self.nodes.last();
        let container = last.and_then(|last| self.nodes.get(last.parent?));
        container.is_some_and(|container| container.descent == Descent::IntoDialog)
    }

    /// The descendants that give text, in the order it is said, by every
    /// rule but the names'.
    #[must_use]
    pub fn texts(&self) -> Vec<Text<'_, N>> {
        let nodes = self.nodes.iter();
        nodes.filter_map(|child| self.text(child)).collect()
    }

    fn text<'a>(&'a self, child: &'a Child<N>) -> Option<Text<'a, N>> {
        let above = child.parent.and_then(|parent| self.nodes.get(parent));
        if !gives_text(child.role, child.states)
            || above.is_some_and(|above| !above.descent.enters())
        {
            return None;
        }
        let before = |child: &Child<N>| self.nodes.get(child.before?);
        // A text after a grouping is its description (147 to 155).
        let one = before(child);
        let two = one.filter(|one| one.role == Some(Role::Graphic));
        let grouping = two.map_or(one, before);
        if grouping.is_some_and(|grouping| grouping.role == Some(Role::Group)) {
            return None;
        }
        let after = child.after.and_then(|after| self.nodes.get(after));
        let next = after.filter(|after| {
            !matches!(
                after.role,
                Some(
                    Role::Graphic
                        | Role::StaticText
                        | Role::Separator
                        | Role::Window
                        | Role::Pane
                        | Role::Button
                )
            )
        });
        Some(Text {
            node: child.node.as_ref()?,
            role: child.role,
            api: child.api,
            class_name: child.class_name.as_deref(),
            textless: child.textless,
            next: next.and_then(|next| next.node.as_ref()),
        })
    }
}

/// The role of a descendant whose own is `role`, read through `api`, under a
/// parent with the automation id `parent`: a list item's for a suggestion
/// ([`Is::SuggestionItem`]), whose text NVDA so leaves out, and does not
/// descend for.
fn role_under(role: Option<Role>, api: NodeApi, parent: Option<&str>) -> Option<Role> {
    let below = parent.filter(|parent| !parent.is_empty());
    let suggestion = below.is_some_and(|parent| {
        let read = ClassRead::of_role(api, role).under(Some(parent));
        behaviours::of(&read).has(Is::SuggestionItem)
    });
    if suggestion {
        Some(Role::ListItem)
    } else {
        role
    }
}

/// Whether `getDialogText` takes text from a child of `role` with `states`:
/// a visible, available static text, label or link, or read-only single-line
/// edit field (106 to 107 and 130 to 146).
fn gives_text(role: Option<Role>, states: StateSet) -> bool {
    let has = |state| states.contains(state);
    if has(State::Invisible) || has(State::Disabled) {
        return false;
    }
    match role {
        Some(Role::StaticText | Role::Label | Role::Link) => true,
        Some(Role::EditableText) => has(State::ReadOnly) && !has(State::Multiline),
        Some(_) | None => false,
    }
}

/// Whether NVDA makes a container of `role`, read through `api`, a
/// `Dialog`, by the behaviours its role chooses. One that is a `Dialog` by its window's
/// class matters only with the focus in it, and is then an ancestor of the focus, which Core
/// judges by what it holds of it ([`Ruled::of`]).
fn is_dialog(role: Option<Role>, api: NodeApi) -> bool {
    let read = ClassRead::of_role(api, role);
    behaviours::of(&read).has(Is::Dialog)
}

/// What is read of a text.
#[derive(Debug, Default)]
pub struct Words {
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
    /// An object's name, value and description, and its own text, if it has
    /// one.
    #[must_use]
    pub const fn new(
        name: Option<String>,
        value: Option<String>,
        description: Option<String>,
        own: Option<String>,
    ) -> Self {
        Self {
            name,
            value,
            description,
            own,
        }
    }

    /// What is said of a text of `role`, in order (172 to 187): its own
    /// text, after its name when the name is not in it, as in a static
    /// text's or a label's it is; and its basic text when it has none, or a blank one.
    #[must_use]
    pub fn said(self, role: Option<Role>) -> Vec<String> {
        let basic = self.basic();
        let Self { name, own, .. } = self;
        let mut said = match own.filter(|own| !is_blank(own)) {
            Some(own) if matches!(role, Some(Role::StaticText | Role::Label)) => vec![own],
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
