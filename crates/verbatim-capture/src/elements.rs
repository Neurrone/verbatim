//! What is read of UI Automation's tree at each event: the snapshot policy.
//!
//! Each sender with its children, its raw-view ancestors to the first one
//! read and the nearest one's children, which are its siblings; the focused
//! element and the elements of the foreground and the focused windows the
//! same way, only when the focus or the foreground moved; a dialog's
//! children in the focus's chain, as NVDA's dialog text walks them; and
//! what the sender's and the focus's relations name. Every one with the
//! properties read ([`names::READ`] and [`names::RELATIONS`]), but an element
//! read only in a children list, which is read without
//! [`names::NOT_OF_SIBLINGS`], written as its line's `unread`, which the
//! world answers from the element's read that ended before.

use std::collections::{BTreeMap, BTreeSet};

use verbatim_world::format::{
    Element, ElementId, Focus, Gone, Hwnd, Line, Link, List, Property, Subject, Value, WorldTime,
};

use crate::names;
use crate::said::Said;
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
    /// Whether a property read as this.
    fn says(&self, name: &str, value: &Value) -> bool {
        let read = self.props.get(name);
        read.is_some_and(|read| read.plain == *value)
    }

    /// Whether it has text.
    fn has_text(&self) -> bool {
        self.says("IsTextPatternAvailable", &Value::Bool(true))
    }

    /// Whether it is a dialog, by UI Automation's own property, which NVDA
    /// gives a dialog's text by (`NVDAObjects/UIA/__init__.py` 1407 to 1417).
    fn is_dialog(&self) -> bool {
        self.says("IsDialog", &Value::Bool(true))
    }

    /// What NVDA's dialog text does with it as a dialog's child
    /// (`NVDAObjects/behaviors.py` 93 to 177), by the role its control type
    /// gives (`UIAControlTypesToNVDARoles`).
    fn dialog_part(&self) -> Part {
        /// A custom control, a group, a window and a pane, which are NVDA's
        /// unknown, grouping, window and pane.
        const DESCENDED: [i32; 4] = [50025, 50026, 50032, 50033];
        /// A text and a hyperlink: NVDA's static text and link.
        const READ: [i32; 2] = [50020, 50005];
        const EDIT: i32 = 50004;
        let Some(Property {
            plain: Value::I4(control_type),
            ..
        }) = self.props.get("ControlType")
        else {
            return Part::Other;
        };
        let read_only = self.says("ValueIsReadOnly", &Value::Bool(true));
        if DESCENDED.contains(control_type) {
            Part::Descended
        } else if (READ.contains(control_type) || (*control_type == EDIT && read_only))
            && self.has_text()
        {
            Part::Read
        } else {
            Part::Other
        }
    }
}

/// What NVDA's dialog text does with a dialog's child.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// It walks its children.
    Descended,
    /// It reads its whole text.
    Read,
    /// It passes it by.
    Other,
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

    /// The element again, with every property read, and with its children
    /// for `children`, read as [`Tree::children`] reads them: two calls.
    ///
    /// # Errors
    ///
    /// When there is no answer.
    fn read(&mut self, node: &Self::Node, children: bool) -> Result<Found<Self::Node>, Failure>;

    /// The element's children in the raw view, each with every property
    /// read but [`names::NOT_OF_SIBLINGS`], none when they cannot be had.
    /// One call.
    fn children(&mut self, node: &Self::Node) -> Option<Vec<Found<Self::Node>>>;

    /// The element's parent in the raw view.
    ///
    /// # Errors
    ///
    /// When there is none to read.
    fn parent(&mut self, node: &Self::Node) -> Result<Found<Self::Node>, Failure>;

    /// The focused element, with its children, as [`Tree::read`] reads them.
    ///
    /// # Errors
    ///
    /// When there is no answer.
    fn focused(&mut self) -> Result<Found<Self::Node>, Failure>;

    /// The element of a window, without its children.
    ///
    /// # Errors
    ///
    /// When there is no answer.
    fn of_window(&mut self, hwnd: Hwnd) -> Result<Found<Self::Node>, Failure>;

    /// The element's text, none when it has none.
    fn text(&mut self, node: &Self::Node) -> Option<Self::Text>;

    /// Asks for the events of `focus` and its ancestors, and no longer of
    /// the focus before, as NVDA does when an element gains the focus.
    ///
    /// # Errors
    ///
    /// When they cannot be asked for, though the element is there.
    fn follow(&mut self, focus: &Self::Node) -> Result<(), String>;
}

/// The events a round of reads answers.
#[derive(Clone, Debug)]
pub struct Cause<N> {
    /// The elements that raised them, each with when its first one arrived.
    /// A round named by window events alone, or a world's first round,
    /// has none.
    pub senders: BTreeMap<ElementId, (WorldTime, N)>,
    /// When the focus or the foreground first changed among them, if one
    /// did, which alone has them read.
    pub turned: Option<WorldTime>,
    /// The foreground window.
    pub front: Option<Hwnd>,
}

impl<N> Cause<N> {
    /// When the first of the senders' events arrived, none when no element
    /// raised one.
    #[must_use]
    pub fn first(&self) -> Option<WorldTime> {
        self.senders.values().map(|(t, _)| *t).min()
    }

    /// When the round's own reads are dated from: the turn, or the first
    /// sender's arrival if nothing turned, none when neither is there.
    #[must_use]
    pub fn at(&self) -> Option<WorldTime> {
        self.turned.or_else(|| self.first())
    }
}

/// What a round of reads found.
#[derive(Debug)]
pub struct Read<N> {
    /// The lines for what the world did not say yet.
    pub lines: Vec<Line>,
    /// The texts read with them: the focused element's, the foreground
    /// window's own, and those NVDA's dialog text reads.
    pub texts: Vec<(ElementId, N)>,
    /// What could not be done.
    pub faults: Vec<String>,
}

/// What tells an element from another that has its runtime id, and that a
/// live one seldom changes. File Explorer's items of one name in two folders
/// differ only in the last.
const TELLING: [&str; 5] = [
    "Name",
    "AutomationId",
    "ClassName",
    "ControlType",
    "SelectionItemSelectionContainer",
];

/// The element that a runtime id names now.
struct Holder<N> {
    /// Its name in the world.
    id: ElementId,
    node: N,
    /// Its [`TELLING`] properties.
    telling: [Option<Value>; TELLING.len()],
    /// How many elements have had the runtime id.
    count: usize,
}

/// What was written of the elements so far.
pub struct Elements<N> {
    root: ElementId,
    /// [`verbatim_world::format::Header::defaults`].
    defaults: BTreeMap<String, Property>,
    /// What the world answers of each element now, `None` for one gone.
    last: Said<ElementId, Option<Element>>,
    focus: Said<(), ElementId>,
    /// By the name that a runtime id gives.
    holders: BTreeMap<ElementId, Holder<N>>,
    /// The lines not handed on yet.
    lines: Vec<Line>,
    /// The class of each window's element.
    classes: BTreeMap<ElementId, String>,
    /// The window whose handle gave each element.
    windows: BTreeMap<ElementId, Hwnd>,
    /// How many elements with no runtime id raised an event.
    unnamed: usize,
}

impl<N: Clone> Elements<N> {
    /// Nothing written yet, with the desktop's element as `root` read it.
    #[must_use]
    pub fn new(root: &Found<N>) -> Self {
        Self {
            root: root.id.clone(),
            defaults: defaults(&root.props),
            last: Said::default(),
            focus: Said::default(),
            holders: BTreeMap::new(),
            lines: Vec::new(),
            classes: BTreeMap::new(),
            windows: BTreeMap::new(),
            unnamed: 0,
        }
    }

    /// Names the sender of an event at `t`. One that may be `read` is read
    /// again to tell it from an element that went whose runtime id it took;
    /// otherwise, while a key is held, it is named by its runtime id with no
    /// call.
    pub fn sender<T: Tree<Node = N>>(
        &mut self,
        tree: &mut T,
        t: WorldTime,
        sender: &mut Found<N>,
        read: bool,
    ) {
        if sender.runtime_id.is_empty() {
            self.unnamed = self.unnamed.saturating_add(1);
        }
        let otherwise = format!("unnamed {}", self.unnamed);
        self.named(tree, t, sender, &otherwise, read);
    }

    /// Names what a runtime id does not tell apart. One with none is
    /// `otherwise`. An element inside a window that raises events with no id
    /// of its own has the window's, which is the numbers 42 and its handle,
    /// so one of another class than was found by that id first is named by
    /// its class too. One that is closing has none, and is the window's.
    fn name<T: Tree<Node = N>>(
        &mut self,
        tree: &mut T,
        t: WorldTime,
        found: &mut Found<N>,
        otherwise: &str,
    ) {
        self.named(tree, t, found, otherwise, true);
    }

    /// [`Elements::name`], telling an element that took a runtime id from
    /// the one that had it by a read of that one only when it may `check`.
    fn named<T: Tree<Node = N>>(
        &mut self,
        tree: &mut T,
        t: WorldTime,
        found: &mut Found<N>,
        otherwise: &str,
        check: bool,
    ) {
        if found.runtime_id.is_empty() {
            found.id = ElementId(otherwise.to_owned());
        } else if let [WINDOW, _] = found.runtime_id[..] {
            if let Some(Property {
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
        } else if check {
            self.hold(tree, t, found);
        } else if let Some(holder) = self.holders.get(&found.id) {
            found.id.clone_from(&holder.id);
        }
        for (place, child) in found.children.iter_mut().flatten().enumerate() {
            let otherwise = format!("{} child {place}", found.id.0);
            self.named(tree, t, child, &otherwise, check);
        }
        let held = |id: &mut ElementId| {
            if let Some(holder) = self.holders.get(id) {
                id.clone_from(&holder.id);
            }
        };
        found.named.iter_mut().for_each(|(id, _)| held(id));
        for property in found.props.values_mut() {
            for value in [&mut property.plain, &mut property.ex] {
                match value {
                    Value::Element(id) => held(id),
                    Value::Elements(ids) => ids.iter_mut().for_each(held),
                    Value::Empty
                    | Value::Bool(_)
                    | Value::I4(_)
                    | Value::R8(_)
                    | Value::Text(_)
                    | Value::I4s(_)
                    | Value::R8s(_)
                    | Value::NotSupported
                    | Value::Mixed
                    | Value::Failed(_)
                    | Value::Other(_) => {}
                }
            }
        }
    }

    /// Names `found` apart from an element that went and whose runtime id it
    /// took, as File Explorer's items do when it goes back to a folder
    /// (`books/dev/src/reference/uia-bugs.md`). One call into the
    /// application where it looks like another element.
    fn hold<T: Tree<Node = N>>(&mut self, tree: &mut T, t: WorldTime, found: &mut Found<N>) {
        let telling = TELLING.map(|name| {
            let value = found.props.get(name).map(|property| &property.plain);
            value.cloned()
        });
        // One that is closing answers nothing.
        let closing = telling
            .iter()
            .any(|value| matches!(value, Some(Value::Failed(_))));
        let holder = self.holders.entry(found.id.clone());
        let holder = holder.or_insert_with(|| Holder {
            id: found.id.clone(),
            node: found.node.clone(),
            telling: telling.clone(),
            count: 1,
        });
        // An event's sender comes with fewer properties than a read finds,
        // so only those both have are compared.
        let both = holder.telling.iter().zip(&telling);
        let changed = both
            .filter_map(|(had, has)| had.as_ref().zip(has.as_ref()))
            .any(|(had, has)| had != has);
        for (had, has) in holder.telling.iter_mut().zip(telling) {
            if has.is_some() {
                *had = has;
            }
        }
        if !closing
            && changed
            && let Err(Failure::Gone(ended)) = tree.read(&holder.node, false)
        {
            let id = holder.id.clone();
            holder.count = holder.count.saturating_add(1);
            holder.id = ElementId(format!("{} {}", found.id.0, holder.count));
            holder.node = found.node.clone();
            found.id.clone_from(&holder.id);
            self.gone(&id, t, ended);
            return;
        }
        found.id.clone_from(&holder.id);
    }

    fn gone(&mut self, id: &ElementId, t: WorldTime, ended: WorldTime) {
        if !matches!(self.last.at(id, t), Some(None)) {
            self.last.say(id.clone(), t, None);
            let (ended, what) = (Some(ended), Subject::Element(id.clone()));
            self.lines.push(Line::Gone(Gone { t, ended, what }));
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

    /// The world's name of the element that a runtime id, written as its
    /// numbers with dots between them, names now.
    #[must_use]
    pub fn holder(&self, id: ElementId) -> ElementId {
        self.holders.get(&id).map_or(id, |holder| holder.id.clone())
    }

    /// Whether the world holds an element at `t`.
    #[must_use]
    pub fn has(&self, id: &ElementId, t: WorldTime) -> bool {
        matches!(self.last.at(id, t), Some(Some(_)))
    }

    /// Reads one element that something other than the tree named, at `t0`,
    /// with its ancestors.
    pub fn add<T: Tree<Node = N>>(
        &mut self,
        tree: &mut T,
        t0: WorldTime,
        node: &T::Node,
    ) -> Vec<Line> {
        let mut round = Round::new(self, tree);
        if let Ok(mut found) = round.tree.read(node, true) {
            round.name(t0, &mut found, "unnamed, embedded");
            round.chain(found, t0);
        }
        std::mem::take(&mut self.lines)
    }

    /// Reads the element of the window with the keyboard focus, for an event
    /// at `t`. NVDA asks for it by the window that a `WinEvent` names.
    pub fn focused<T: Tree<Node = N>>(
        &mut self,
        tree: &mut T,
        t: WorldTime,
        hwnd: Hwnd,
    ) -> Read<T::Node> {
        let mut round = Round::new(self, tree);
        let mut texts = Vec::new();
        if let Some(found) = round.of_window(hwnd, t) {
            if found.has_text() {
                texts.push((found.id.clone(), found.node.clone()));
            }
            round.chain(found, t);
        }
        Read {
            lines: std::mem::take(&mut self.lines),
            texts,
            faults: Vec::new(),
        }
    }

    /// Reads what the policy asks for after `cause`.
    pub fn read<T: Tree<Node = N>>(
        &mut self,
        tree: &mut T,
        cause: &Cause<T::Node>,
    ) -> Read<T::Node> {
        let mut round = Round::new(self, tree);
        let senders = cause.senders.iter();
        let mut senders: Vec<_> = senders.map(|(id, (t, node))| (*t, id, node)).collect();
        senders.sort_by(|one, other| (one.0, one.1).cmp(&(other.0, other.1)));
        let before = |sender: &(WorldTime, _, _)| cause.at().is_some_and(|t| sender.0 < t);
        let later = senders.split_off(senders.partition_point(before));
        round.senders(senders);
        let mut texts = Vec::new();
        let mut faults = Vec::new();
        // The focus and the foreground are read only when one of them moved.
        let focused = cause.turned.map(|t| (t, round.tree.focused()));
        if let Some((t, Ok(mut focused))) = focused {
            round.name(t, &mut focused, "unnamed, focused");
            let id = focused.id.clone();
            let ended = Some(focused.ended);
            let node = focused.node.clone();
            texts.push((id.clone(), node.clone()));
            round.whole(focused, t);
            if round.elements.focus.news((), t, id.clone()) {
                round.elements.lines.push(Line::Focus(Focus {
                    t,
                    ended,
                    id: id.clone(),
                }));
                faults.extend(round.tree.follow(&node).err());
            }
            round.dialogs(&id, t, &mut texts);
        }
        if let Some((t, hwnd)) = cause.turned.zip(cause.front)
            && let Some(front) = round.of_window(hwnd, t)
        {
            if front.has_text() && texts.iter().all(|(id, _)| *id != front.id) {
                texts.push((front.id.clone(), front.node.clone()));
            }
            round.chain(front, t);
        }
        round.senders(later);
        Read {
            lines: std::mem::take(&mut self.lines),
            texts,
            faults,
        }
    }

    /// The focus's chain as written, the focus first: each element's raw
    /// parent as its last line says.
    fn ancestry(&self, focus: &ElementId) -> Vec<ElementId> {
        let mut chain = vec![focus.clone()];
        while chain.len() < DEEPEST
            && let Some(last) = chain.last()
            && let Some(Some(element)) = self.last.last(last)
            && let Link::Is(parent) = &element.raw_parent
            && !chain.contains(parent)
        {
            chain.push(parent.clone());
        }
        chain
    }
}

/// A world's defaults, from the desktop's element: what its unsupported
/// properties and patterns are, among those an event's sender comes with.
/// A default of another property would answer what was never read of a
/// sender.
fn defaults(root: &BTreeMap<String, Property>) -> BTreeMap<String, Property> {
    let unsupported = |(name, property): &(&String, &Property)| {
        // A window is found by its element's, which is always written.
        names::EVENT_CACHE.contains(&name.as_str())
            && *name != "NativeWindowHandle"
            // One a child's read leaves out answers from the line before,
            // never from the header.
            && !names::NOT_OF_SIBLINGS.contains(&name.as_str())
            && (property.ex == Value::NotSupported
                || (name.ends_with("Available") && property.ex == Value::Bool(false)))
    };
    let defaults = root.iter().filter(unsupported);
    let defaults = defaults.map(|(name, property)| (name.clone(), property.clone()));
    defaults.collect()
}

/// One event's reads.
struct Round<'a, T: Tree> {
    elements: &'a mut Elements<T::Node>,
    tree: &'a mut T,
    /// What was read with its ancestors, and whether with its children.
    read: BTreeMap<ElementId, bool>,
    /// What was read that is a dialog, by its own `IsDialog`.
    dialogs: BTreeMap<ElementId, T::Node>,
}

impl<'a, T: Tree> Round<'a, T> {
    fn new(elements: &'a mut Elements<T::Node>, tree: &'a mut T) -> Self {
        Self {
            elements,
            tree,
            read: BTreeMap::new(),
            dialogs: BTreeMap::new(),
        }
    }

    /// Reads the children of each dialog in the focus's chain, as NVDA's
    /// dialog text walks them (`NVDAObjects/behaviors.py` 93 to 194): into
    /// each that it descends into, and with the text of each whose whole text
    /// it reads, which goes into `texts`.
    fn dialogs(&mut self, focus: &ElementId, t: WorldTime, texts: &mut Vec<(ElementId, T::Node)>) {
        let chain = self.elements.ancestry(focus);
        let mut waiting: Vec<_> = chain
            .iter()
            .filter_map(|id| Some((id.clone(), self.dialogs.get(id)?.clone())))
            .collect();
        let mut walked = BTreeSet::new();
        while let Some((id, node)) = waiting.pop() {
            if !walked.insert(id.clone()) {
                continue;
            }
            let Ok(mut found) = self.tree.read(&node, true) else {
                continue;
            };
            self.name(t, &mut found, &id.0);
            found.id = id;
            for child in found.children.iter().flatten() {
                match child.dialog_part() {
                    Part::Descended => waiting.push((child.id.clone(), child.node.clone())),
                    Part::Read => {
                        if texts.iter().all(|(id, _)| *id != child.id) {
                            texts.push((child.id.clone(), child.node.clone()));
                        }
                    }
                    Part::Other => {}
                }
            }
            let parent = self.elements.last.last(&found.id);
            let parent = parent
                .and_then(Option::as_ref)
                .map(|last| last.raw_parent.clone());
            self.read.insert(found.id.clone(), true);
            self.write(found, &parent.unwrap_or(Link::Unrecorded), t);
        }
    }

    /// Names what a read for an event at `t` found.
    fn name(&mut self, t: WorldTime, found: &mut Found<T::Node>, otherwise: &str) {
        self.elements.name(self.tree, t, found, otherwise);
    }

    /// The element of a window, for an event at `t`.
    fn of_window(&mut self, hwnd: Hwnd, t: WorldTime) -> Option<Found<T::Node>> {
        let mut found = self.tree.of_window(hwnd).ok()?;
        let name = format!("unnamed, window {}", hwnd.0);
        self.name(t, &mut found, &name);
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
                self.elements.lines.push(line);
            }
        }
        self.elements.windows.insert(found.id.clone(), hwnd);
        Some(found)
    }

    /// Reads those that raised the events.
    fn senders(&mut self, senders: Vec<(WorldTime, &ElementId, &T::Node)>) {
        for (t, id, node) in senders {
            match self.tree.read(node, *id != self.elements.root) {
                Ok(mut found) => {
                    self.name(t, &mut found, &id.0);
                    // As it was named when it arrived.
                    found.id.clone_from(id);
                    self.whole(found, t);
                }
                Err(Failure::Gone(ended)) => self.elements.gone(id, t, ended),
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
                self.name(t, &mut found, &id.0);
                self.chain(found, t);
            }
        }
    }

    /// Writes `found` and its ancestors, the first of them with its
    /// children, which are `found`'s siblings, for an event at `t`.
    fn chain(&mut self, mut found: Found<T::Node>, t: WorldTime) {
        for above in 0..DEEPEST {
            if found.is_dialog() {
                self.dialogs.insert(found.id.clone(), found.node.clone());
            }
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
                self.name(t, &mut parent, &otherwise);
                self.with_siblings(parent, above == 0, t)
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
    fn with_siblings(
        &mut self,
        parent: Found<T::Node>,
        nearest: bool,
        t: WorldTime,
    ) -> Found<T::Node> {
        let had = self.read.get(&parent.id) == Some(&true);
        if !nearest || had || parent.id == self.elements.root {
            return parent;
        }
        self.with_children(parent, t)
    }

    /// `found`, which was just read whole, with its children.
    fn with_children(&mut self, mut found: Found<T::Node>, t: WorldTime) -> Found<T::Node> {
        found.children = self.tree.children(&found.node);
        for (place, child) in found.children.iter_mut().flatten().enumerate() {
            let otherwise = format!("{} child {place}", found.id.0);
            self.elements.name(self.tree, t, child, &otherwise);
        }
        found
    }

    /// Writes `found` and the children read with it.
    fn write(&mut self, found: Found<T::Node>, parent: &Link<ElementId>, t: WorldTime) {
        let children = found.children.as_deref().unwrap_or_default();
        // Every property the read asked for, before the header's defaults
        // are taken out.
        let asked: Vec<String> = found.props.keys().cloned().collect();
        let element = Element {
            t0: t,
            began: Some(found.began),
            t1: found.ended,
            runtime_id: found.runtime_id,
            view: names::views(&found.props),
            patterns: names::patterns(&found.props),
            props: self.elements.written(found.props),
            unread: names::NOT_OF_SIBLINGS
                .iter()
                .filter(|name| !asked.iter().any(|one| one == *name))
                .map(|name| (*name).to_owned())
                .collect(),
            raw_parent: parent.clone(),
            raw_children: List {
                complete: found.children.is_some(),
                items: children.iter().map(|child| child.id.clone()).collect(),
            },
            of: self.elements.windows.get(&found.id).copied(),
            id: found.id.clone(),
        };
        // A line answers alone, but for the properties its read did not ask
        // for, which the world takes from the read that ended before it, so one read
        // without its children leaves them unrecorded from then on: they are
        // read again only where the policy reads children, never because an
        // earlier read had them (Claude, 2026-12-07).
        let last = self
            .elements
            .last
            .at(&element.id, t)
            .and_then(Option::as_ref);
        if last.is_none_or(|last| says_more(&element, last, &asked)) {
            let written = Some(element.clone());
            self.elements.last.say(found.id.clone(), t, written);
            self.elements.lines.push(Line::Element(Box::new(element)));
        }
        let parent = Link::Is(found.id);
        for child in found.children.into_iter().flatten() {
            // The sender among its parent's children, read with its own.
            if self.read.get(&child.id) != Some(&true) {
                self.write(child, &parent, t);
            }
        }
    }
}

/// Whether a read that `asked` for these properties says what the last one
/// written does not. One that only leaves out the parent or the children
/// would take them from the world; a property it did not ask for it says
/// nothing of, and the world answers it from the read before.
fn says_more(new: &Element, last: &Element, asked: &[String]) -> bool {
    asked
        .iter()
        .any(|name| new.props.get(name) != last.props.get(name))
        || new.of != last.of
        || (new.raw_parent != Link::Unrecorded && new.raw_parent != last.raw_parent)
        || (new.raw_children.complete && new.raw_children != last.raw_children)
}

#[cfg(test)]
pub(crate) mod tests;
