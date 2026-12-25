//! The relations from an object to those around it, as NVDA's `NVDAObject`
//! classes define them, each object in its window's API.

use verbatim_log::{self as log, Category};
use verbatim_model::objects::objid;
use verbatim_model::{Backend, WindowHandle};
use verbatim_protocol::peer::ServedBy;
use verbatim_protocol::peer::walk::{NamedChild, StepMove, UpBy};
use verbatim_windows_calls::api::msaa::NavDir;
use verbatim_windows_calls::api::uia::{TreeStep, UiaPropertyId};

use super::choice::{
    Above, Api, ApiChoice, Into, WalkStep, after_failed_parent, api_of, into_window, probed,
    walk_step,
};
use super::{Crossing, Finder, Parent, ROLE_WINDOW, backend_by_class, client_ids, probe};
use crate::arena::Node;
use crate::platform::{
    Ancestor, Apis, Call, CallError, CallErrorExt as _, Condition, Field, MsaaObject, Read, Step,
    Stepped, Value, Windows as _, or_none,
};
use crate::values::{Object, own_window, uia};

impl<P: Apis> Finder<'_, P> {
    /// The object one step along one of NVDA's relations from `node`, `None`
    /// at an edge. A parent is taken as [`Self::above`] takes it; one the
    /// step could not read in its own API is none.
    pub(crate) fn moved(
        &mut self,
        node: &Node<P>,
        step: StepMove,
        crossing: &mut Crossing<'_>,
        cache: &[UiaPropertyId],
    ) -> Call<Option<Node<P>>> {
        let (walk, navigate) = match step {
            StepMove::Parent => {
                return Ok(match self.above(node, UpBy::Parent, crossing, cache)? {
                    Parent::Node(parent) => Some(parent),
                    Parent::Top | Parent::Msaa(_) | Parent::Plain(_) => None,
                });
            }
            StepMove::Next => (TreeStep::Next, NavDir::Next),
            StepMove::Previous => (TreeStep::Previous, NavDir::Previous),
            StepMove::FirstChild => (TreeStep::FirstChild, NavDir::FirstChild),
            StepMove::LastChild => (TreeStep::LastChild, NavDir::LastChild),
        };
        let element = match node.object() {
            Object::Uia(element) => element,
            Object::Msaa(object) => {
                return self.msaa_moved(node, object, navigate, crossing, cache);
            }
        };
        let to = self.platform.walk(element, walk, &Condition::Raw, cache)?;
        let Some(to) = to else {
            return Ok(None);
        };
        // A sibling or child that is its own window's root changes API as
        // the parent does: NVDA's `correctAPIForRelation`
        // (`NVDAObjects/UIA/__init__.py` 2130 to 2134, on 2156 to 2233).
        match own_window(self.platform.api(), &to)? {
            Some(window) if window != node.window.handle => {
                let reached = Some(Object::Uia(to));
                Ok(match self.in_window(window, reached, crossing, cache)? {
                    Parent::Node(node) => Some(node),
                    // TODO(port): a plain or MSAA window reached by a
                    // relation (NVDA's `Window` or `IAccessible` of it),
                    // once a relation answers one; none is read here.
                    Parent::Top | Parent::Msaa(_) | Parent::Plain(_) => None,
                })
            }
            Some(_) | None => self.node(Object::Uia(to)).map(Some),
        }
    }

    /// The elements `element`'s controller-for relation names, each read
    /// with `cache`.
    pub(crate) fn controller_for(
        &mut self,
        element: &P::Element,
        cache: &[UiaPropertyId],
    ) -> Call<Vec<Node<P>>> {
        let named = self.platform.elements(element, uia::CONTROLLER_FOR)?;
        let mut nodes = Vec::new();
        for element in named {
            let element = self.platform.refresh(&element, cache)?;
            nodes.push(self.node(Object::Uia(element))?);
        }
        Ok(nodes)
    }

    /// The MSAA object one step from `object`, `node`'s: NVDA's
    /// `IAccessible` `next`, `previous`, `firstChild` and `lastChild`
    /// (`NVDAObjects/IAccessible/__init__.py` 1263 to 1369), one
    /// `accNavigate` from its child id, then for a child at child 0 alone
    /// `AccessibleChildren`'s first or last, each child id checked as
    /// NVDA's, a number for the sibling of an object at child 0 taken as a
    /// child of its parent
    /// (`IAccessibleHandler/__init__.py` 500 to 506), and an object of
    /// another window in that window's API, as
    /// `correctAPIForRelation` gives it (`NVDAObjects/window/__init__.py`
    /// 319 to 330).
    // TODO(port): a window's own object steps by NVDA's usable windows
    // (`NVDAObjects/IAccessible/__init__.py` 2330 to 2335,
    // `NVDAObjects/window/__init__.py` 255 to 285), and its children by
    // `_get_children`'s window rule (1394 to 1419).
    fn msaa_moved(
        &mut self,
        node: &Node<P>,
        object: &MsaaObject<P>,
        direction: NavDir,
        crossing: &mut Crossing<'_>,
        cache: &[UiaPropertyId],
    ) -> Call<Option<Node<P>>> {
        let child = self.platform.object_ids(object)?.held_child;
        let sibling = matches!(direction, NavDir::Next | NavDir::Previous);
        let mut stepped = self
            .platform
            .object_step(object, Step::Navigate(direction))?;
        if matches!(stepped, Stepped::Nothing) && child == 0 {
            stepped = match direction {
                NavDir::FirstChild => self.platform.object_step(object, Step::FirstOfChildren)?,
                NavDir::LastChild => self.platform.object_step(object, Step::LastOfChildren)?,
                NavDir::Next | NavDir::Previous => Stepped::Nothing,
            };
        }
        let reached = match stepped {
            Stepped::Nothing => return Ok(None),
            Stepped::Child(to) if child == 0 && sibling => {
                let Some(parent) = self.platform.object_parent(object)? else {
                    return Ok(None);
                };
                self.platform.object_child(&parent, to)?
            }
            Stepped::Child(to) => {
                // NVDA's sanity check of the child id (1273 to 1283, 1295
                // to 1305, 1320 to 1328, 1348 to 1356).
                let kept = match direction {
                    NavDir::Next => child > 0 && to > child,
                    NavDir::Previous => child > 1 && to < child,
                    NavDir::FirstChild | NavDir::LastChild => child == 0 && to > 0,
                };
                if !kept {
                    return Ok(None);
                }
                let to = self.platform.object_child(object, to)?;
                let to = self.node_in(Object::Msaa(to), node.window.handle)?;
                return Ok(Some(to));
            }
            Stepped::Object(reached) => reached,
        };
        let window = self.platform.object_window(&reached)?;
        // A child is kept only in a window at or below the object's, or
        // when the object is the desktop window's (1329 to 1333).
        if matches!(direction, NavDir::FirstChild | NavDir::LastChild)
            && self.platform.desktop()? != Some(node.window.handle)
            && !self.descends(window, node.window.handle)?
        {
            return Ok(None);
        }
        self.crossed(node, (reached, window), crossing, cache)
    }

    /// The child `node`'s object names as `which`, in the API of its window:
    /// `None` when it names none or itself, for a simple child, which has none,
    /// and for an element, which is not asked.
    pub(crate) fn named(
        &mut self,
        node: &Node<P>,
        which: NamedChild,
        crossing: &mut Crossing<'_>,
        cache: &[UiaPropertyId],
    ) -> Call<Option<Node<P>>> {
        let object = match node.object() {
            Object::Uia(_) => return Ok(None),
            Object::Msaa(object) => object,
        };
        if self.platform.object_ids(object)?.held_child != 0 {
            return Ok(None);
        }
        let Some(child) = self.platform.object_named_child(object, which)? else {
            return Ok(None);
        };
        let window = self.platform.object_window(&child)?;
        self.crossed(node, (child, window), crossing, cache)
    }

    /// `reached`, an object in `window` that a relation of `node`'s object
    /// gave, in the API of that window (`NVDAObjects/window/__init__.py` 319
    /// to 330).
    fn crossed(
        &mut self,
        node: &Node<P>,
        (reached, window): (MsaaObject<P>, WindowHandle),
        crossing: &mut Crossing<'_>,
        cache: &[UiaPropertyId],
    ) -> Call<Option<Node<P>>> {
        if window == node.window.handle {
            return self.node_in(Object::Msaa(reached), window).map(Some);
        }
        Ok(
            match self.in_window(window, Some(Object::Msaa(reached)), crossing, cache)? {
                Parent::Node(node) => Some(node),
                // TODO(port): a plain or MSAA window reached by a relation,
                // as the element's arm notes; none is read here.
                Parent::Top | Parent::Msaa(_) | Parent::Plain(_) => None,
            },
        )
    }

    /// Whether `window` is `above` or a window below it: NVDA's
    /// `isDescendantWindow`, by `GA_PARENT` up from `window`.
    pub(crate) fn descends(&mut self, window: WindowHandle, above: WindowHandle) -> Read<bool> {
        let mut at = Some(window);
        while let Some(current) = at {
            if current == above {
                return Ok(true);
            }
            at = self.platform.ancestor(current, Ancestor::Parent)?;
        }
        Ok(false)
    }

    /// The object above `node` by `up`, in the API of its window: NVDA's
    /// `parent` with `correctAPIForRelation`, or its `container`, which is the
    /// parent (`NVDAObjects/__init__.py` 684 to 692) but for a window's own
    /// MSAA object inside a group box
    /// (`NVDAObjects/IAccessible/__init__.py` 2336 to 2341,
    /// [`Self::group_box`]). From an element, the API changes only
    /// when the parent is its own window's root and that window is not the
    /// element's (`NVDAObjects/UIA/__init__.py` 2136 to 2154). From an MSAA
    /// object, a window's own object goes up by window
    /// (`NVDAObjects/IAccessible/__init__.py` 2325 to 2328,
    /// `NVDAObjects/window/__init__.py` 287 to 293), and any other by
    /// `accParent`, its API changed when its window differs
    /// (`NVDAObjects/IAccessible/__init__.py` 1229 to 1257,
    /// `NVDAObjects/window/__init__.py` 319 to 330).
    // TODO(port): the parent of an object whose `accParent` skips its own
    // window's object (`NVDAObjects/IAccessible/__init__.py` 1245 to 1255).
    pub(crate) fn above(
        &mut self,
        node: &Node<P>,
        up: UpBy,
        crossing: &mut Crossing<'_>,
        cache: &[UiaPropertyId],
    ) -> Call<Parent<P>> {
        match node.object() {
            Object::Uia(element) => {
                let above =
                    self.platform
                        .walk(element, TreeStep::Parent, &Condition::Raw, cache)?;
                let Some(above) = above else {
                    return Ok(Parent::Top);
                };
                match own_window(self.platform.api(), &above)? {
                    Some(window) if window != node.window.handle => {
                        self.in_window(window, Some(Object::Uia(above)), crossing, cache)
                    }
                    // Neither is a window, so both are in the same one, which
                    // the application is not asked for again (2146 to 2153).
                    None if own_window(self.platform.api(), element)?.is_none() => {
                        let window = node.window.handle;
                        Ok(Parent::Node(self.node_in(Object::Uia(above), window)?))
                    }
                    Some(_) | None => Ok(Parent::Node(self.node(Object::Uia(above))?)),
                }
            }
            Object::Msaa(object) => {
                // A simple child's parent is its object at child 0, made
                // with no call (`NVDAObjects/IAccessible/__init__.py` 1230
                // to 1240).
                if self.platform.object_ids(object)?.held_child > 0 {
                    let whole = self.platform.object_child(object, 0)?;
                    return Ok(Parent::Node(
                        self.node_in(Object::Msaa(whole), node.window.handle)?,
                    ));
                }
                // A window's object, and an object whose `accParent` gives
                // none, go up by window: NVDA's `super().parent` (1260 and
                // 1261, `NVDAObjects/window/__init__.py` 287 to 293).
                let above = if self.is_window_object(object)? {
                    let group = match up {
                        UpBy::Parent => None,
                        UpBy::Container => self.group_box(object, node.window.handle)?,
                    };
                    if let Some(group) = group {
                        return Ok(Parent::Node(group));
                    }
                    None
                } else {
                    self.platform.object_parent(object)?
                };
                let Some(above) = above else {
                    let parent = self
                        .platform
                        .ancestor(node.window.handle, Ancestor::Parent)?;
                    let Some(parent) = parent else {
                        return Ok(Parent::Top);
                    };
                    return self.in_window(parent, None, crossing, cache);
                };
                let window = self.platform.object_window(&above)?;
                if window == node.window.handle {
                    return Ok(Parent::Node(self.node_in(Object::Msaa(above), window)?));
                }
                self.in_window(window, Some(Object::Msaa(above)), crossing, cache)
            }
        }
    }

    /// A walk down's child `object` of a node in window `subject`, read in
    /// its own window's API as NVDA's children are: an MSAA child that is
    /// another window's own object, by its address alone
    /// (`NVDAObjects/IAccessible/__init__.py` 1398 to 1414), becomes what a
    /// step into that window reaches, its client object or its element; and
    /// an element that is another window's root is read in that window's API
    /// (`NVDAObjects/UIA/__init__.py` 2130 to 2134, on 2222 to 2231). `None`
    /// for a window the step reaches no object of, a hung or plain one, as
    /// NVDA's `Window` of it has no children and gives no text; logged.
    ///
    /// # Errors
    ///
    /// The step's, [`CallError::Gone`] among them for a window gone as it
    /// is crossed, which the walk leaves out as NVDA's descendant filter
    /// leaves out its `Window` (1415 to 1417).
    pub(crate) fn in_its_window(
        &mut self,
        object: Object<P>,
        subject: WindowHandle,
        crossing: &mut Crossing<'_>,
        cache: &[UiaPropertyId],
    ) -> Call<Option<Node<P>>> {
        let into = match &object {
            // One that names window 0 stays the child it is (1407).
            Object::Msaa(child) => self
                .platform
                .object_address(child)?
                .filter(|ids| ids.object == objid::WINDOW && ids.child == 0)
                .and_then(|ids| ids.window)
                .filter(|window| *window != subject)
                .map(|window| (window, None)),
            Object::Uia(element) => match own_window(self.platform.api(), element)? {
                Some(window) if window != subject => Some((window, Some(object.clone()))),
                Some(_) | None => None,
            },
        };
        let Some((window, reached)) = into else {
            return self.node(object).map(Some);
        };
        Ok(match self.in_window(window, reached, crossing, cache)? {
            Parent::Node(node) => Some(node),
            Parent::Plain(window) | Parent::Msaa(window) => {
                log::handled!(
                    Category::Uia,
                    ?window,
                    "a walk down's child window reads no object: left out"
                );
                None
            }
            // No child is the desktop; were one, it would end the walk there.
            Parent::Top => {
                log::debug!(
                    Category::Uia,
                    ?window,
                    "a walk down's child is the desktop: left out"
                );
                None
            }
        })
    }

    /// Whether an MSAA object is a window's own object, NVDA's `WindowRoot`:
    /// the window role at the window's object id and child 0
    /// (`NVDAObjects/IAccessible/__init__.py` 752 to 754).
    fn is_window_object(&mut self, object: &MsaaObject<P>) -> Read<bool> {
        let at_window = self
            .platform
            .object_address(object)?
            .is_some_and(|ids| ids.object == objid::WINDOW && ids.child == 0);
        Ok(at_window
            && or_none(
                self.platform.field(object, Field::Role),
                "a window object's role read",
            ) == Some(Value::I4(ROLE_WINDOW)))
    }

    /// The object of `window` that a step into it reaches, `reached` when
    /// that is already in the window's API: else the window's own element,
    /// or its client object (`NVDAObjects/IAccessible/__init__.py` 564 to
    /// 578, which gives it the event ids it was made by).
    fn in_window(
        &mut self,
        window: WindowHandle,
        reached: Option<Object<P>>,
        crossing: &mut Crossing<'_>,
        cache: &[UiaPropertyId],
    ) -> Call<Parent<P>> {
        // The desktop stays a plain window, and ends a walk.
        if self.platform.desktop()? == Some(window) {
            return Ok(Parent::Top);
        }
        let api = self.api(window, crossing)?;
        let reached = reached.map(|object| match &object {
            Object::Uia(_) => (Backend::Uia, object),
            Object::Msaa(_) => (Backend::Msaa, object),
        });
        let object = match into_window(api, reached, crossing.stops_at_msaa) {
            Into::Plain => return Ok(Parent::Plain(window)),
            Into::Stop => return Ok(Parent::Msaa(window)),
            Into::Reached(reached) => reached,
            Into::Element => Object::Uia(self.platform.window_element(window, cache)?),
            Into::Client => Object::Msaa(self.platform.object(client_ids(window))?),
        };
        Ok(Parent::Node(self.node_in(object, window)?))
    }

    /// The API of `window` ([`api_of`]), from its hung state and class,
    /// read by local calls, and Core's verdicts; a probe it makes is kept
    /// for Core to write.
    ///
    /// # Errors
    ///
    /// A probe's refusal or defect, and [`CallError::Gone`] for a window
    /// gone as it was probed.
    fn api(&mut self, window: WindowHandle, crossing: &mut Crossing<'_>) -> Call<Api> {
        let hung = self.platform.hung(window)?;
        // A hung window's API is plain whatever its class, so its class is
        // not read.
        let by_class = if hung {
            None
        } else {
            backend_by_class(self.platform, window)?
        };
        Ok(match api_of(window, hung, by_class, crossing.verdicts) {
            ApiChoice::Plain => Api::Plain,
            ApiChoice::Of(backend) => Api::Of(backend),
            ApiChoice::Probe => {
                let probe = probe(self.platform, window)?;
                crossing.probes.push(probe);
                Api::Of(probed(probe.answer))
            }
        })
    }

    /// The node one step up by `up` from `last`, the last node of a walk that has
    /// taken `taken` from a start served by `from`, or where the walk ends:
    /// at the desktop, the edge of the start's process, a hung window, or for
    /// the listener's, a window read through MSAA.
    ///
    /// # Errors
    ///
    /// A refused read, and any other parent read's when the walk has nothing
    /// to go on from ([`after_failed_parent`]).
    pub(crate) fn step_up(
        &mut self,
        (from, up): (ServedBy, UpBy),
        (last, taken): (&Node<P>, usize),
        crossing: &mut Crossing<'_>,
        cache: &[UiaPropertyId],
    ) -> Call<WalkStep<Node<P>>> {
        let place = (last.window.handle, last.window.top_level);
        let next = match self.above(last, up, crossing, cache) {
            Ok(next) => next,
            Err(error) => {
                // A refused read stops the run. Any other ends the walk,
                // which then takes it, so logs it; with nothing walked and no
                // window above, the walk fails with it, and its step's
                // outcome logs it.
                // A replay's miss is passed on, never taken as a walk's end.
                if let CallError::Missed(_) = error {
                    return Err(error);
                }
                let Ok(why) = error.sendable() else {
                    return Err(error);
                };
                let parent = || self.platform.ancestor(last.window.handle, Ancestor::Parent);
                let Some(end) = after_failed_parent(taken, place, why, parent)? else {
                    return Err(error);
                };
                error.log_taken("a walk's parent read ends the walk");
                return Ok(WalkStep::End(end));
            }
        };
        let next = match next {
            Parent::Node(node) => Above::Node {
                process: node.window.process,
                node,
            },
            Parent::Top => Above::Top,
            Parent::Msaa(at) => Above::Msaa {
                at,
                process: self.served_at(at)?,
            },
            Parent::Plain(at) => Above::Plain {
                at,
                process: self.served_at(at)?,
            },
        };
        Ok(walk_step(from, place, next))
    }
}
