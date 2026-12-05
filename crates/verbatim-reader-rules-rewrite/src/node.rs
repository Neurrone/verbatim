//! Objects: finding the one a step names, its nearest window, and the steps
//! around it.

use verbatim_model::peer::batch::{Known, Relation, Route, WalkEnd, WindowOf};
use verbatim_model::property::RuntimeId;
use verbatim_model::request::{HeldIds, MsaaIds, NodeWindow, ProgramOf, RouteStep};
use verbatim_model::{Backend, WindowHandle};

use crate::arena::{Arena, Held, Names, Node};
use crate::platform::{Ancestor, Call, CallError, Condition, Field, Platform, Value, Walk};
use crate::values::{Object, own_window, uia};

/// `OBJID_CLIENT`.
const CLIENT: i32 = -4;

/// The view of the elements that are windows (NVDA's `windowTreeWalker`).
fn windows() -> Condition {
    let none = Condition::Property(uia::NATIVE_WINDOW, Value::I4(0));
    Condition::Not(Box::new(none))
}

/// The window at the top above another. The desktop has none above it, and is
/// its own top.
pub(crate) fn top<P: Platform>(
    platform: &mut P,
    window: WindowHandle,
    which: Ancestor,
) -> Option<WindowHandle> {
    let above = platform.ancestor(window, which);
    above.or_else(|| platform.desktop().filter(|desktop| *desktop == window))
}

/// A window's place among others, and its class.
///
/// # Errors
///
/// [`CallError::Gone`] when it does not exist.
pub fn place<P: Platform>(platform: &mut P, handle: WindowHandle) -> Call<(NodeWindow, String)> {
    let facts = platform.window(handle).ok_or(CallError::Gone)?;
    let mut above = |which| top(platform, handle, which).ok_or(CallError::Gone);
    let window = NodeWindow {
        handle,
        top_level: above(Ancestor::Root)?,
        root_owner: above(Ancestor::RootOwner)?,
        desktop: platform.desktop() == Some(handle),
        process: facts.process,
        program: facts
            .program
            .map_or(ProgramOf::Unreadable, ProgramOf::Owner),
        thread: facts.thread,
    };
    Ok((window, facts.class))
}

/// An element's nearest window, `None` when it is in none
/// (`UIAHandler/__init__.py` `getNearestWindowHandle`).
///
/// # Errors
///
/// When a call fails.
pub fn nearest_window<P: Platform>(
    platform: &mut P,
    element: &P::Element,
) -> Call<Option<WindowHandle>> {
    if let Some(own) = own_window(platform, element) {
        return Ok(Some(own));
    }
    let cache = [uia::NATIVE_WINDOW];
    let above = platform.walk(element, Walk::Normalize, &windows(), &cache)?;
    Ok(above.and_then(|above| own_window(platform, &above)))
}

/// Which interface a window is read through, `None` when its class does not
/// say and its provider must be asked for.
pub fn backend_by_class<P: Platform>(platform: &mut P, window: WindowHandle) -> Option<Backend> {
    let class = platform.window(window)?.class;
    let root = platform.ancestor(window, Ancestor::Root)?;
    let root = platform.window(root)?.class;
    verbatim_model::class::by_class(&class, &root)
}

/// Whether a window's provider is one NVDA uses, asked of the window
/// (`UIAHandler/__init__.py` 1344 to 1361): a list view's only from Windows
/// Forms.
pub fn has_usable_provider<P: Platform>(platform: &mut P, window: WindowHandle) -> bool {
    platform.has_provider(window)
        && platform.window(window).is_some_and(|facts| {
            let class = facts.class.as_str();
            verbatim_model::class::normalize(class) != "SysListView32"
                || class.starts_with("WindowsForms10.")
        })
}

/// Finds the objects steps name.
pub(crate) struct Finder<'a, P: Platform> {
    pub(crate) platform: &'a mut P,
    pub(crate) arena: &'a Arena<P>,
    pub(crate) names: &'a Names<P::Element>,
}

impl<P: Platform> Finder<'_, P> {
    /// An object in its nearest window.
    pub(crate) fn node(&mut self, object: Object<P>) -> Call<Node<P>> {
        let window = match &object {
            Object::Uia(element) => nearest_window(self.platform, element)?,
            Object::Msaa(object) => Some(self.platform.object_window(object)?),
        };
        self.node_in(object, window.ok_or(CallError::Failed)?)
    }

    fn node_in(&mut self, object: Object<P>, window: WindowHandle) -> Call<Node<P>> {
        let (window, class) = place(self.platform, window)?;
        Ok(Node {
            object,
            window,
            class,
        })
    }

    /// Checks that a kept MSAA object's window is the one it was read in:
    /// Windows gives a destroyed window's handle to a new one.
    pub(crate) fn still(&mut self, node: &Node<P>) -> Call<()> {
        if let Object::Msaa(_) = node.object {
            let (window, class) = place(self.platform, node.window.handle)?;
            let same = window.process == node.window.process
                && window.thread == node.window.thread
                && class == node.class;
            if !same {
                return Err(CallError::Gone);
            }
        }
        Ok(())
    }

    /// An event's MSAA object; with `redirect`, the one the focus is in, as
    /// NVDA's focus redirect takes it.
    pub(crate) fn msaa(&mut self, ids: MsaaIds, redirect: bool) -> Call<Node<P>> {
        let mut object = self.platform.object(ids)?;
        if redirect && let Some(focus) = self.platform.object_focus(&object)? {
            object = focus;
        }
        self.node(Object::Msaa(object))
    }

    pub(crate) fn focus(&mut self) -> Call<Node<P>> {
        let thread = self.platform.foreground_thread().ok_or(CallError::Gone)?;
        let window = thread.focus.or(thread.active).ok_or(CallError::Gone)?;
        let uia = match backend_by_class(self.platform, window) {
            Some(backend) => backend == Backend::Uia,
            None => has_usable_provider(self.platform, window),
        };
        if uia {
            let element = self.platform.focused(&[uia::NATIVE_WINDOW])?;
            return self.node(Object::Uia(element));
        }
        self.msaa(
            MsaaIds {
                window,
                object: CLIENT,
                child: 0,
            },
            true,
        )
    }

    /// A window's own object; `None` for a kind of name not served.
    pub(crate) fn window(
        &mut self,
        which: &WindowOf,
        backend: Backend,
        visible: bool,
    ) -> Option<Call<Node<P>>> {
        let window = match which {
            WindowOf::Handle(window) => Some(*window),
            WindowOf::TopLevelOf(window) => self.platform.ancestor(*window, Ancestor::Root),
            WindowOf::Focused => self.platform.foreground_thread().and_then(|all| all.focus),
            WindowOf::Foreground => self.platform.foreground(),
            // TODO(port): windows found by their classes (the shell phase).
            WindowOf::ClassPath(_) => return None,
        };
        Some(window.ok_or(CallError::Gone).and_then(|window| {
            let facts = self.platform.window(window).ok_or(CallError::Gone)?;
            if visible && !facts.visible {
                return Err(CallError::Gone);
            }
            let object = match backend {
                Backend::Uia => Object::Uia(
                    self.platform
                        .window_element(window, &[uia::NATIVE_WINDOW])?,
                ),
                Backend::Msaa => {
                    let ids = MsaaIds {
                        window,
                        object: CLIENT,
                        child: 0,
                    };
                    Object::Msaa(self.platform.object(ids)?)
                }
            };
            self.node_in(object, window)
        }))
    }

    /// This process's own copy of an element the listener reached: from the
    /// nearest window at or above it, down by runtime ids.
    pub(crate) fn route(&mut self, route: &Route) -> Call<Node<P>> {
        let cache = [uia::NATIVE_WINDOW];
        let steps = &route.steps;
        let (above, window) = steps
            .iter()
            .enumerate()
            .find_map(|(place, step)| Some((place, step.window?)))
            .unwrap_or((steps.len(), route.window));
        let mut at = self.platform.window_element(window, &cache)?;
        for step in steps.iter().take(above).rev() {
            at = self.child(&at, step)?;
        }
        self.node_in(Object::Uia(at), route.window)
    }

    fn child(&mut self, parent: &P::Element, step: &RouteStep) -> Call<P::Element> {
        let cache = [uia::NATIVE_WINDOW];
        let raw = &Condition::Raw;
        let mut next = self.platform.walk(parent, Walk::FirstChild, raw, &cache)?;
        while let Some(child) = next {
            if self.platform.runtime_id(&child)? == step.runtime_id {
                return Ok(child);
            }
            next = self.platform.walk(&child, Walk::Next, raw, &cache)?;
        }
        Err(CallError::Gone)
    }

    /// An element's runtime id, `None` for one with none.
    pub(crate) fn runtime_id(&mut self, object: &Object<P>) -> Option<RuntimeId> {
        match object {
            Object::Uia(element) => {
                let id = self.platform.runtime_id(element).ok()?;
                (!id.0.is_empty()).then_some(id)
            }
            Object::Msaa(_) => None,
        }
    }

    /// The objects one step away, none at an edge.
    pub(crate) fn related(
        &mut self,
        node: &Node<P>,
        relation: Relation,
        cache: &[i32],
    ) -> Call<Vec<Node<P>>> {
        let found = match &node.object {
            Object::Uia(element) => {
                let walk = match relation {
                    Relation::Parent => Walk::Parent,
                    Relation::FirstChild => Walk::FirstChild,
                    Relation::LastChild => Walk::LastChild,
                    Relation::NextSibling => Walk::Next,
                    Relation::PreviousSibling => Walk::Previous,
                    Relation::ControllerFor | Relation::FirstSelectedItem => {
                        let (property, most) = match relation {
                            Relation::ControllerFor => (uia::CONTROLLER_FOR, usize::MAX),
                            _ => (uia::SELECTED_ITEMS, 1),
                        };
                        let named = self.platform.elements(element, property)?;
                        let mut nodes = Vec::new();
                        for element in named.into_iter().take(most) {
                            let element = self.platform.refresh(&element, cache)?;
                            nodes.push(self.node(Object::Uia(element))?);
                        }
                        return Ok(nodes);
                    }
                };
                let to = self.platform.walk(element, walk, &Condition::Raw, cache)?;
                to.map(Object::Uia)
            }
            Object::Msaa(object) => self.msaa_related(object, relation)?.map(Object::Msaa),
        };
        found
            .map(|object| self.node(object))
            .transpose()
            .map(|node| node.into_iter().collect())
    }

    fn msaa_related(&mut self, object: &P::Object, relation: Relation) -> Call<Option<P::Object>> {
        Ok(match relation {
            Relation::Parent => self.platform.object_parent(object)?,
            Relation::FirstChild => self.platform.object_children(object)?.into_iter().next(),
            Relation::LastChild => self.platform.object_children(object)?.pop(),
            Relation::NextSibling | Relation::PreviousSibling => {
                let Some(parent) = self.platform.object_parent(object)? else {
                    return Ok(None);
                };
                let all = self.platform.object_children(&parent)?;
                let mut at = None;
                for (place, child) in all.iter().enumerate() {
                    if self.equal(object, child) {
                        at = Some(place);
                    }
                }
                let at = at.ok_or(CallError::Failed)?;
                let to = match relation {
                    Relation::NextSibling => at.checked_add(1),
                    _ => at.checked_sub(1),
                };
                to.and_then(|to| all.into_iter().nth(to))
            }
            Relation::ControllerFor | Relation::FirstSelectedItem => None,
        })
    }

    /// A node's ancestors, nearest first, and where the walk ended. A walk
    /// up ends at a known one, the desktop or the edge of the node's
    /// process.
    pub(crate) fn ancestors(
        &mut self,
        from: &Node<P>,
        (until, depth): (&[Known], u32),
        cache: &[i32],
    ) -> Call<(Vec<Node<P>>, WalkEnd)> {
        let mut above: Vec<Node<P>> = Vec::new();
        loop {
            let last = above.last().unwrap_or(from);
            let (window, top) = (last.window.handle, last.window.top_level);
            if above.len() >= depth as usize {
                return Ok((above, WalkEnd::PlainFrom(window)));
            }
            let last = last.clone();
            let next = match self.related(&last, Relation::Parent, cache) {
                Ok(next) => next.into_iter().next(),
                // The chain goes on from the window above, as NVDA's does
                // when its parent read fails.
                Err(_) if !above.is_empty() || window != top => {
                    let parent = self.platform.ancestor(window, Ancestor::Parent);
                    let end = parent.map_or(WalkEnd::DepthLimit, WalkEnd::ContinueFrom);
                    return Ok((above, end));
                }
                Err(error) => return Err(error),
            };
            let Some(next) = next.filter(|next| !next.window.desktop) else {
                return Ok((above, WalkEnd::Top));
            };
            if next.window.process != from.window.process {
                let end = if window == top {
                    WalkEnd::Top
                } else {
                    WalkEnd::ProcessBoundary
                };
                return Ok((above, end));
            }
            if let Some(met) = self.met(&next, until)? {
                return Ok((above, WalkEnd::Met(met)));
            }
            above.push(next);
        }
    }

    fn met(&mut self, node: &Node<P>, until: &[Known]) -> Call<Option<u32>> {
        let runtime_id = self.runtime_id(&node.object);
        let own = match &node.object {
            Object::Uia(element) => own_window(self.platform, element),
            Object::Msaa(_) => None,
        };
        for (place, known) in (0..).zip(until) {
            let met = match known {
                Known::Runtime(id) => runtime_id.as_ref() == Some(id),
                Known::Window(window) => own == Some(*window),
                Known::Node(known) => match self.arena.get(known.id(), self.names) {
                    Some(Held::Node(known)) => self.same(node, &known)?,
                    _ => false,
                },
            };
            if met {
                return Ok(Some(place));
            }
        }
        Ok(None)
    }

    /// Whether two nodes are the same object, by NVDA's equality.
    pub(crate) fn same(&mut self, one: &Node<P>, other: &Node<P>) -> Call<bool> {
        match (&one.object, &other.object) {
            (Object::Uia(one), Object::Uia(other)) => self.platform.same(one, other),
            (Object::Msaa(one), Object::Msaa(other)) => Ok(self.equal(one, other)),
            _ => Ok(false),
        }
    }

    /// Whether two nodes are at one address: a runtime id, or an event's ids.
    pub(crate) fn at_address(&mut self, one: &Node<P>, other: &Node<P>) -> Call<bool> {
        match (&one.object, &other.object) {
            (Object::Msaa(one), Object::Msaa(other)) => {
                let event = self.platform.object_ids(one).event;
                Ok(event.is_some() && event == self.platform.object_ids(other).event)
            }
            _ => self.same(one, other),
        }
    }

    /// NVDA's equality of two MSAA objects (`IAccessible._isEqual`).
    // TODO(port): `IAccessible2`'s unique id, its second step (the product
    // phase).
    fn equal(&mut self, one: &P::Object, other: &P::Object) -> bool {
        let (ids, others) = (
            self.platform.object_ids(one),
            self.platform.object_ids(other),
        );
        if ids.held_child != others.held_child {
            return false;
        }
        if self.platform.same_object(one, other) {
            return true;
        }
        events_agree(ids, others)
            && self.platform.object_window(one) == self.platform.object_window(other)
            && self.platform.object_identity(one) == self.platform.object_identity(other)
            // A field that cannot be read is one NVDA's object lacks.
            && [Field::Location, Field::Role, Field::Name]
                .into_iter()
                .all(|field| {
                    self.platform.field(one, field).ok() == self.platform.field(other, field).ok()
                })
    }
}

/// Whether two MSAA objects' event ids allow them to be one: each of the
/// window, object and child ids is compared only when both objects came
/// with an event (`NVDAObjects/IAccessible/__init__.py` 929 to 946), as an
/// object reached by a walk has none.
fn events_agree(ids: HeldIds, others: HeldIds) -> bool {
    ids.event.zip(others.event).is_none_or(|(one, other)| {
        (one.window, one.object, one.child) == (other.window, other.object, other.child)
    })
}

#[cfg(test)]
mod tests {
    use verbatim_model::WindowHandle;
    use verbatim_model::request::{HeldIds, MsaaIds};

    use super::events_agree;

    /// An event's child id is not compared with an object that came with no
    /// event, whose own child id it may differ from once normalised.
    #[test]
    fn event_ids_are_compared_only_when_both_objects_have_them() {
        let event = |child| MsaaIds {
            window: WindowHandle(5),
            object: -4,
            child,
        };
        let held = |event| HeldIds {
            event,
            held_child: 0,
        };
        assert!(events_agree(held(Some(event(3))), held(None)));
        assert!(events_agree(held(None), held(Some(event(3)))));
        assert!(events_agree(held(Some(event(3))), held(Some(event(3)))));
        assert!(!events_agree(held(Some(event(3))), held(Some(event(4)))));
    }
}
