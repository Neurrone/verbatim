//! What is read of UI Automation's tree at each event: the snapshot policy.
//!
//! The sender, the focused element and the elements of the windows named,
//! each with its raw-view ancestors to the root, its children and its
//! siblings; and what the sender's and the focus's properties name. Every
//! one with every property.

use std::collections::BTreeMap;

use verbatim_world::format::{
    Element, ElementId, Focus, Gone, Hwnd, Line, Link, List, Property, Subject, Value, WorldTime,
};

use crate::names;

/// The most ancestors read of an element, so that a provider that never ends
/// its chain does not hold the capture.
const DEEPEST: usize = 200;

/// An element as one call read it.
#[derive(Clone, Debug)]
pub struct Found<N> {
    /// What the tree reads it by.
    pub node: N,
    /// Its name in the world.
    pub id: ElementId,
    /// Its runtime id.
    pub runtime_id: Vec<i32>,
    /// Every property.
    pub props: BTreeMap<String, Property>,
    /// The elements its properties name.
    pub named: Vec<(ElementId, N)>,
    /// Its children in the raw view, when they were asked for.
    pub children: Option<Vec<Found<N>>>,
    /// When the call ended.
    pub ended: WorldTime,
}

/// Why a read has no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The thing is not available, as was answered at this time.
    Gone(WorldTime),
    /// The call failed, which says nothing of what was asked.
    Failed,
}

/// UI Automation's tree. Each method is one call into an application.
pub trait Tree {
    /// What an element is read by.
    type Node: Clone;

    /// The element again, with its children for `children`.
    ///
    /// # Errors
    ///
    /// When there is no answer.
    fn read(&mut self, node: &Self::Node, children: bool) -> Result<Found<Self::Node>, Failure>;

    /// The element's parent in the raw view.
    ///
    /// # Errors
    ///
    /// When there is none to read: UI Automation does not tell a failure
    /// from there being none.
    fn parent(&mut self, node: &Self::Node) -> Result<Found<Self::Node>, Failure>;

    /// The focused element, with its children.
    ///
    /// # Errors
    ///
    /// When there is no answer.
    fn focused(&mut self) -> Result<Found<Self::Node>, Failure>;

    /// The element of a window, with its children.
    ///
    /// # Errors
    ///
    /// When there is no answer.
    fn of_window(&mut self, hwnd: Hwnd) -> Result<Found<Self::Node>, Failure>;
}

/// The events a round of reads answers.
#[derive(Clone, Debug)]
pub struct Cause<N> {
    /// When the first of them arrived, which is when the reads of what it
    /// named begin, as a reader that reacts to it begins its own.
    pub first: WorldTime,
    /// When the last of them arrived.
    pub last: WorldTime,
    /// The elements that raised them.
    pub senders: Vec<(ElementId, N)>,
    /// The windows to read the elements of.
    pub windows: Vec<Hwnd>,
}

/// What was written of the elements so far.
#[derive(Debug)]
pub struct Elements {
    root: ElementId,
    /// [`verbatim_world::format::Header::defaults`].
    defaults: BTreeMap<String, Property>,
    /// What the world answers of each element now, `None` for one gone.
    last: BTreeMap<ElementId, Option<Element>>,
    focus: Option<ElementId>,
}

impl Elements {
    /// Nothing written yet, with the desktop's element as `root` read it.
    #[must_use]
    pub fn new<N>(root: &Found<N>) -> Self {
        Self {
            root: root.id.clone(),
            defaults: defaults(&root.props),
            last: BTreeMap::new(),
            focus: None,
        }
    }

    /// The defaults a world's header gives.
    #[must_use]
    pub fn defaults(&self) -> &BTreeMap<String, Property> {
        &self.defaults
    }

    /// The properties that a line writes, its header giving the rest.
    #[must_use]
    pub fn written(&self, mut props: BTreeMap<String, Property>) -> BTreeMap<String, Property> {
        props.retain(|name, value| self.defaults.get(name) != Some(value));
        props
    }

    /// The focused element, as it was last read.
    #[must_use]
    pub fn focus(&self) -> Option<&ElementId> {
        self.focus.as_ref()
    }

    /// Whether the world holds an element now.
    #[must_use]
    pub fn has(&self, id: &ElementId) -> bool {
        matches!(self.last.get(id), Some(Some(_)))
    }

    /// Reads one element that something other than the tree named, at `t0`,
    /// with its ancestors.
    pub fn add<T: Tree>(&mut self, tree: &mut T, t0: WorldTime, node: &T::Node) -> Vec<Line> {
        let mut round = Round::new(self, tree, t0);
        if let Ok(found) = round.tree.read(node, true) {
            round.chain(found);
        }
        round.lines
    }

    /// Reads what the policy asks for after `cause`. Answers the lines for
    /// what the world does not say yet, with the focused element.
    pub fn read<T: Tree>(
        &mut self,
        tree: &mut T,
        cause: &Cause<T::Node>,
    ) -> (Vec<Line>, Option<T::Node>) {
        let mut round = Round::new(self, tree, cause.first);
        let mut named = Vec::new();
        for (id, node) in &cause.senders {
            match round.tree.read(node, *id != round.elements.root) {
                Ok(found) => {
                    named.extend(found.named.iter().cloned());
                    round.chain(found);
                }
                Err(Failure::Gone(t)) => round.gone(id, t),
                Err(Failure::Failed) => {}
            }
        }
        let focused = round.tree.focused().ok();
        let focus = focused.as_ref().map(|focused| focused.node.clone());
        if let Some(focused) = focused {
            let id = focused.id.clone();
            named.extend(focused.named.iter().cloned());
            round.chain(focused);
            if round.elements.focus.as_ref() != Some(&id) {
                round.elements.focus = Some(id.clone());
                round.lines.push(Line::Focus(Focus { t: cause.last, id }));
            }
        }
        for hwnd in &cause.windows {
            if let Ok(found) = round.tree.of_window(*hwnd) {
                round.chain(found);
            }
        }
        for (id, node) in named {
            if !round.read.contains_key(&id)
                && let Ok(found) = round.tree.read(&node, false)
            {
                round.chain(found);
            }
        }
        (round.lines, focus)
    }
}

/// A world's defaults, from the desktop's element: what its unsupported
/// properties and patterns are.
fn defaults(root: &BTreeMap<String, Property>) -> BTreeMap<String, Property> {
    let unsupported = |(name, property): &(&String, &Property)| {
        // A window is found by its element's, which is always written.
        *name != "NativeWindowHandle"
            && (property.ex == Value::NotSupported
                || (name.ends_with("Available") && property.ex == Value::Bool(false)))
    };
    let defaults = root.iter().filter(unsupported);
    let defaults = defaults.map(|(name, property)| (name.clone(), property.clone()));
    defaults.collect()
}

/// One event's reads.
struct Round<'a, T: Tree> {
    elements: &'a mut Elements,
    tree: &'a mut T,
    t0: WorldTime,
    /// What was read with its ancestors, and whether with its children.
    read: BTreeMap<ElementId, bool>,
    lines: Vec<Line>,
}

impl<'a, T: Tree> Round<'a, T> {
    fn new(elements: &'a mut Elements, tree: &'a mut T, t0: WorldTime) -> Self {
        Self {
            elements,
            tree,
            t0,
            read: BTreeMap::new(),
            lines: Vec::new(),
        }
    }

    /// Writes `found` and its ancestors, the first of them with its
    /// children, which are `found`'s siblings.
    fn chain(&mut self, mut found: Found<T::Node>) {
        for above in 0..DEEPEST {
            let children = found.children.is_some();
            if self
                .read
                .get(&found.id)
                .is_some_and(|had| *had || !children)
            {
                return;
            }
            if found.id == self.elements.root {
                self.write(found, &Link::None);
                return;
            }
            let parent = self.tree.parent(&found.node);
            let parent = parent.map(|parent| self.with_siblings(parent, above == 0));
            let link = match &parent {
                Ok(parent) => Link::Is(parent.id.clone()),
                Err(_) => Link::Unrecorded,
            };
            self.read.insert(found.id.clone(), children);
            for child in found.children.iter().flatten() {
                self.read.entry(child.id.clone()).or_insert(false);
            }
            self.write(found, &link);
            let Ok(parent) = parent else { return };
            found = parent;
        }
    }

    /// `parent` with its children, for the nearest one. The desktop's are
    /// every application's windows, so those are not read.
    fn with_siblings(&mut self, parent: Found<T::Node>, nearest: bool) -> Found<T::Node> {
        let had = self.read.get(&parent.id) == Some(&true);
        if !nearest || had || parent.id == self.elements.root {
            return parent;
        }
        self.tree.read(&parent.node, true).unwrap_or(parent)
    }

    /// Writes `found` and the children read with it.
    fn write(&mut self, found: Found<T::Node>, parent: &Link<ElementId>) {
        let children = found.children.as_deref().unwrap_or_default();
        let element = Element {
            t0: self.t0,
            t1: found.ended.max(self.t0),
            runtime_id: found.runtime_id,
            view: names::views(&found.props),
            patterns: names::patterns(&found.props),
            props: self.elements.written(found.props),
            raw_parent: parent.clone(),
            raw_children: List {
                complete: found.children.is_some(),
                items: children.iter().map(|child| child.id.clone()).collect(),
            },
            id: found.id.clone(),
        };
        let last = self.elements.last.get(&element.id).and_then(Option::as_ref);
        if last.is_none_or(|last| says_more(&element, last)) {
            // A line answers alone, so one without the children would take
            // the known ones from the world.
            if found.children.is_none()
                && last.is_some_and(|last| last.raw_children.complete)
                && let Ok(whole) = self.tree.read(&found.node, true)
            {
                self.write(whole, parent);
                return;
            }
            let written = Some(element.clone());
            self.elements.last.insert(found.id.clone(), written);
            self.lines.push(Line::Element(Box::new(element)));
        }
        let parent = Link::Is(found.id);
        for child in found.children.into_iter().flatten() {
            // The sender among its parent's children, read with its own.
            if self.read.get(&child.id) != Some(&true) {
                self.write(child, &parent);
            }
        }
    }

    fn gone(&mut self, id: &ElementId, t: WorldTime) {
        if !matches!(self.elements.last.get(id), Some(None)) {
            self.elements.last.insert(id.clone(), None);
            let what = Subject::Element(id.clone());
            self.lines.push(Line::Gone(Gone { t, what }));
        }
    }
}

/// Whether a read says what the last one written does not. A line answers
/// alone, so one that only leaves out the parent or the children would take
/// them from the world.
fn says_more(new: &Element, last: &Element) -> bool {
    new.props != last.props
        || (new.raw_parent != Link::Unrecorded && new.raw_parent != last.raw_parent)
        || (new.raw_children.complete && new.raw_children != last.raw_children)
}

#[cfg(test)]
mod tests;
