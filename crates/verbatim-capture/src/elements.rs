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
use crate::said::{Said, in_order};
use crate::text::Provider;

/// What a window's element's runtime id begins with.
const WINDOW: i32 = 42;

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
    /// Its runtime id, empty for one with none.
    pub runtime_id: Vec<i32>,
    /// Every property.
    pub props: BTreeMap<String, Property>,
    /// The elements its properties name.
    pub named: Vec<(ElementId, N)>,
    /// Its children in the raw view, when they were asked for.
    pub children: Option<Vec<Found<N>>>,
    /// When the call began.
    pub began: WorldTime,
    /// When it ended.
    pub ended: WorldTime,
}

impl<N> Found<N> {
    /// Whether it has text.
    fn has_text(&self) -> bool {
        let text = self.props.get("IsTextPatternAvailable");
        text.is_some_and(|text| text.plain == Value::Bool(true))
    }
}

/// Why a read has no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The thing is not available, as was answered at this time.
    Gone(WorldTime),
    /// The call succeeded with nothing.
    None,
    /// The call failed, which says nothing of what was asked.
    Failed,
}

/// UI Automation's tree. Each method is one call into an application.
pub trait Tree {
    /// What an element is read by.
    type Node: Clone;
    /// An element's text.
    type Text: Provider<Node = Self::Node>;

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
    /// When there is none to read.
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

    /// The element's text, none when it has none.
    fn text(&mut self, node: &Self::Node) -> Option<Self::Text>;
}

/// The events a round of reads answers.
#[derive(Clone, Debug)]
pub struct Cause<N> {
    /// The elements that raised them, each with when its first one arrived.
    pub senders: BTreeMap<ElementId, (WorldTime, N)>,
    /// When the focus or the foreground first changed among them.
    pub turned: WorldTime,
    /// The foreground window.
    pub front: Option<Hwnd>,
}

/// What a round of reads found.
#[derive(Debug)]
pub struct Read<N> {
    /// The lines for what the world did not say yet.
    pub lines: Vec<Line>,
    /// The focused element and those of the foreground window with text.
    /// NVDA judges a console by its text area as its window comes forward.
    pub texts: Vec<(ElementId, N)>,
}

/// What was written of the elements so far.
#[derive(Debug)]
pub struct Elements {
    root: ElementId,
    /// [`verbatim_world::format::Header::defaults`].
    defaults: BTreeMap<String, Property>,
    /// What the world answers of each element now, `None` for one gone.
    last: Said<ElementId, Option<Element>>,
    focus: Said<(), ElementId>,
    /// The class of each window's element.
    classes: BTreeMap<ElementId, String>,
    /// The window whose handle gave each element.
    windows: BTreeMap<ElementId, Hwnd>,
    /// How many elements with no runtime id raised an event.
    unnamed: usize,
}

impl Elements {
    /// Nothing written yet, with the desktop's element as `root` read it.
    #[must_use]
    pub fn new<N>(root: &Found<N>) -> Self {
        Self {
            root: root.id.clone(),
            defaults: defaults(&root.props),
            last: Said::default(),
            focus: Said::default(),
            classes: BTreeMap::new(),
            windows: BTreeMap::new(),
            unnamed: 0,
        }
    }

    /// Names an event's sender.
    pub fn sender<N>(&mut self, sender: &mut Found<N>) {
        if sender.runtime_id.is_empty() {
            self.unnamed += 1;
        }
        self.name(sender, &format!("unnamed {}", self.unnamed));
    }

    /// Names what a runtime id does not tell apart. One with none is
    /// `otherwise`. An element inside a window that raises events with no id
    /// of its own has the window's, which is the numbers 42 and its handle,
    /// so one of another class than was found by that id first is named by
    /// its class too. One that is closing has none, and is the window's.
    fn name<N>(&mut self, found: &mut Found<N>, otherwise: &str) {
        if found.runtime_id.is_empty() {
            found.id = ElementId(otherwise.to_owned());
        } else if let [WINDOW, _] = found.runtime_id[..]
            && let Some(Property {
                plain: Value::Text(class),
                ..
            }) = found.props.get("ClassName")
            && !class.is_empty()
        {
            let first = self.classes.entry(found.id.clone());
            if first.or_insert_with(|| class.clone()) != class {
                found.id = ElementId(format!("{} {class}", found.id.0));
            }
        }
        for (place, child) in found.children.iter_mut().flatten().enumerate() {
            self.name(child, &format!("{} child {place}", found.id.0));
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
        self.focus.last(&())
    }

    /// Whether the world holds an element at `t`.
    #[must_use]
    pub fn has(&self, id: &ElementId, t: WorldTime) -> bool {
        matches!(self.last.at(id, t), Some(Some(_)))
    }

    /// Reads one element that something other than the tree named, at `t0`,
    /// with its ancestors.
    pub fn add<T: Tree>(&mut self, tree: &mut T, t0: WorldTime, node: &T::Node) -> Vec<Line> {
        let mut round = Round::new(self, tree);
        if let Ok(mut found) = round.tree.read(node, true) {
            round.elements.name(&mut found, "unnamed, embedded");
            round.chain(found, t0);
        }
        round.lines
    }

    /// Reads the element of the window with the keyboard focus, for an event
    /// at `t`. NVDA asks for it by the window that a `WinEvent` names.
    pub fn focused<T: Tree>(&mut self, tree: &mut T, t: WorldTime, hwnd: Hwnd) -> Read<T::Node> {
        let mut round = Round::new(self, tree);
        let mut texts = Vec::new();
        if let Some(found) = round.of_window(hwnd, t) {
            if found.has_text() {
                texts.push((found.id.clone(), found.node.clone()));
            }
            round.chain(found, t);
        }
        Read {
            lines: round.lines,
            texts,
        }
    }

    /// Reads what the policy asks for after `cause`.
    pub fn read<T: Tree>(&mut self, tree: &mut T, cause: &Cause<T::Node>) -> Read<T::Node> {
        let mut round = Round::new(self, tree);
        let times = cause.senders.iter().map(|(id, sender)| (id, sender.0));
        let mut senders = in_order(times.collect());
        let t = cause.turned;
        let later = senders.split_off(senders.partition_point(|sender| sender.0 < t));
        round.senders(cause, senders);
        let mut texts = Vec::new();
        if let Ok(mut focused) = round.tree.focused() {
            round.elements.name(&mut focused, "unnamed, focused");
            let id = focused.id.clone();
            let ended = Some(focused.ended);
            texts.push((id.clone(), focused.node.clone()));
            round.whole(focused, t);
            if round.elements.focus.news((), t, id.clone()) {
                round.lines.push(Line::Focus(Focus { t, ended, id }));
            }
        }
        if let Some(front) = cause.front.and_then(|hwnd| round.of_window(hwnd, t)) {
            let inside = std::iter::once(&front).chain(front.children.iter().flatten());
            for found in inside.filter(|found| found.has_text()) {
                if texts.iter().all(|(id, _)| *id != found.id) {
                    texts.push((found.id.clone(), found.node.clone()));
                }
            }
            round.chain(front, t);
        }
        round.senders(cause, later);
        Read {
            lines: round.lines,
            texts,
        }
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
    /// What was read with its ancestors, and whether with its children.
    read: BTreeMap<ElementId, bool>,
    lines: Vec<Line>,
}

impl<'a, T: Tree> Round<'a, T> {
    fn new(elements: &'a mut Elements, tree: &'a mut T) -> Self {
        Self {
            elements,
            tree,
            read: BTreeMap::new(),
            lines: Vec::new(),
        }
    }

    /// The element of a window, for an event at `t`.
    fn of_window(&mut self, hwnd: Hwnd, t: WorldTime) -> Option<Found<T::Node>> {
        let mut found = self.tree.of_window(hwnd).ok()?;
        let name = format!("unnamed, window {}", hwnd.0);
        self.elements.name(&mut found, &name);
        // A window has one element at a time, so the one it gave before is not it.
        let windows = &mut self.elements.windows;
        let others = windows.extract_if(.., |id, window| *window == hwnd && *id != found.id);
        for (id, _) in others {
            if let Some(Some(last)) = self.elements.last.last(&id) {
                let element = Element {
                    t0: t,
                    began: Some(found.began),
                    t1: found.ended,
                    of: None,
                    ..last.clone()
                };
                let line = Line::Element(Box::new(element.clone()));
                self.elements.last.say(id, t, Some(element));
                self.lines.push(line);
            }
        }
        self.elements.windows.insert(found.id.clone(), hwnd);
        Some(found)
    }

    /// Reads those that raised the events.
    fn senders(&mut self, cause: &Cause<T::Node>, senders: Vec<(WorldTime, &ElementId)>) {
        for (t, id) in senders {
            let node = &cause.senders[id].1;
            match self.tree.read(node, *id != self.elements.root) {
                Ok(mut found) => {
                    self.elements.name(&mut found, &id.0);
                    // As it was named when it arrived.
                    found.id.clone_from(id);
                    self.whole(found, t);
                }
                Err(Failure::Gone(ended)) => self.gone(id, t, ended),
                Err(Failure::None | Failure::Failed) => {}
            }
        }
    }

    /// Writes `found` as [`Round::chain`] does, with what its properties
    /// name.
    fn whole(&mut self, found: Found<T::Node>, t: WorldTime) {
        let named = found.named.clone();
        self.chain(found, t);
        for (id, node) in named {
            if !self.read.contains_key(&id)
                && let Ok(mut found) = self.tree.read(&node, false)
            {
                self.elements.name(&mut found, &id.0);
                self.chain(found, t);
            }
        }
    }

    /// Writes `found` and its ancestors, the first of them with its
    /// children, which are `found`'s siblings, for an event at `t`.
    fn chain(&mut self, mut found: Found<T::Node>, t: WorldTime) {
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
                self.write(found, &Link::None, t);
                return;
            }
            let parent = self.tree.parent(&found.node).map(|mut parent| {
                let otherwise = format!("{} parent", found.id.0);
                self.elements.name(&mut parent, &otherwise);
                self.with_siblings(parent, above == 0)
            });
            let link = match &parent {
                Ok(parent) => Link::Is(parent.id.clone()),
                Err(Failure::Gone(_)) => Link::Gone,
                Err(Failure::None) => Link::None,
                Err(Failure::Failed) => Link::Unrecorded,
            };
            self.read.insert(found.id.clone(), children);
            for child in found.children.iter().flatten() {
                self.read.entry(child.id.clone()).or_insert(false);
            }
            self.write(found, &link, t);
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
        self.again(&parent.id, &parent.node).unwrap_or(parent)
    }

    /// An element read again, with its children.
    fn again(&mut self, id: &ElementId, node: &T::Node) -> Option<Found<T::Node>> {
        let mut again = self.tree.read(node, true).ok()?;
        self.elements.name(&mut again, &id.0);
        Some(again)
    }

    /// Writes `found` and the children read with it.
    fn write(&mut self, found: Found<T::Node>, parent: &Link<ElementId>, t: WorldTime) {
        let children = found.children.as_deref().unwrap_or_default();
        let element = Element {
            t0: t,
            began: Some(found.began),
            t1: found.ended,
            runtime_id: found.runtime_id,
            view: names::views(&found.props),
            patterns: names::patterns(&found.props),
            props: self.elements.written(found.props),
            raw_parent: parent.clone(),
            raw_children: List {
                complete: found.children.is_some(),
                items: children.iter().map(|child| child.id.clone()).collect(),
            },
            of: self.elements.windows.get(&found.id).copied(),
            id: found.id.clone(),
        };
        let last = self.elements.last.last(&element.id);
        let last = last.and_then(Option::as_ref);
        let now = self.elements.last.at(&element.id, t);
        let now = now.and_then(Option::as_ref);
        if now.is_none_or(|last| says_more(&element, last)) {
            // A line answers alone, so one without the children would take
            // the known ones from the world.
            if found.children.is_none()
                && last.is_some_and(|last| last.raw_children.complete)
                && let Some(whole) = self.again(&found.id, &found.node)
            {
                self.write(whole, parent, t);
                return;
            }
            let written = Some(element.clone());
            self.elements.last.say(found.id.clone(), t, written);
            self.lines.push(Line::Element(Box::new(element)));
        }
        let parent = Link::Is(found.id);
        for child in found.children.into_iter().flatten() {
            // The sender among its parent's children, read with its own.
            if self.read.get(&child.id) != Some(&true) {
                self.write(child, &parent, t);
            }
        }
    }

    fn gone(&mut self, id: &ElementId, t: WorldTime, ended: WorldTime) {
        if !matches!(self.elements.last.at(id, t), Some(None)) {
            self.elements.last.say(id.clone(), t, None);
            let (ended, what) = (Some(ended), Subject::Element(id.clone()));
            self.lines.push(Line::Gone(Gone { t, ended, what }));
        }
    }
}

/// Whether a read says what the last one written does not. A line answers
/// alone, so one that only leaves out the parent or the children would take
/// them from the world.
fn says_more(new: &Element, last: &Element) -> bool {
    new.props != last.props
        || new.of != last.of
        || (new.raw_parent != Link::Unrecorded && new.raw_parent != last.raw_parent)
        || (new.raw_children.complete && new.raw_children != last.raw_children)
}

#[cfg(test)]
pub(crate) mod tests;
