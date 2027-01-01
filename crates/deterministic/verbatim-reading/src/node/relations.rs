//! The relations from an object to those around it, as NVDA's `NVDAObject`
//! classes define them, each object in its window's API.

use verbatim_log::{self as log, Category};
use verbatim_model::objects::{CHILDID_SELF, objid};
use verbatim_model::{Backend, WindowHandle};
use verbatim_protocol::peer::ServedBy;
use verbatim_protocol::peer::walk::{NamedChild, StepMove, UpBy};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_windows_calls::api::msaa::NavDir;
use verbatim_windows_calls::api::uia::{TreeStep, UiaPropertyId};

use super::choice::{
    Above, Api, ApiChoice, Into, WalkStep, after_failed_parent, api_of, crosses, into_window,
    walk_step,
};
use super::windows::{Own, given, navigation};
use super::{
    Asks, Crossing, Finder, Inside, Parent, Relative, Taken, WayUp, judged, placed, probe,
};
use crate::arena::Node;
use crate::platform::{
    Ancestor, Apis, Call, CallError, CallErrorExt as _, Condition, Field, GoneBy, MsaaObject, Step,
    Stepped, Value, or_none,
};
use crate::values::{Object, SaysFocus, own_window, uia};
use verbatim_window_facts::{Read, WindowNow, Windows as _};
use verbatim_windows_calls::api::msaa::numbers::role;

impl<P: Apis> Finder<'_, P> {
    /// The object one step along one of NVDA's relations from `node`, `None`
    /// at an edge. A parent is taken as [`Self::above`] takes it.
    pub(crate) fn moved(
        &mut self,
        node: &Node<P>,
        step: StepMove,
        crossing: &mut Crossing<'_, P>,
        cache: &[UiaPropertyId],
    ) -> Call<Option<Relative<P>>> {
        let Some(navigate) = navigation(step) else {
            let above = self.above(node, Asks::Every, crossing, cache)?;
            return Ok(above.relative());
        };
        let element = match node.object() {
            Object::Uia(element) => element,
            Object::Msaa(object) => {
                return self.msaa_moved(node, object, navigate, crossing, cache);
            }
        };
        let walk = match navigate {
            NavDir::Next => TreeStep::Next,
            NavDir::Previous => TreeStep::Previous,
            NavDir::FirstChild => TreeStep::FirstChild,
            NavDir::LastChild => TreeStep::LastChild,
        };
        let to = self.platform.walk(element, walk, &Condition::Raw, cache)?;
        let Some(to) = to else {
            return Ok(None);
        };
        self.element_crossed(node, to, crossing, cache)
    }

    /// `to`, an element a relation of `node` gave, in the API of its window: a
    /// sibling or child that is its own window's root changes API as the parent
    /// does, NVDA's `correctAPIForRelation` (`NVDAObjects/UIA/__init__.py` 2130 to
    /// 2134, on 2156 to 2233).
    fn element_crossed(
        &mut self,
        node: &Node<P>,
        to: P::Element,
        crossing: &mut Crossing<'_, P>,
        cache: &[UiaPropertyId],
    ) -> Call<Option<Relative<P>>> {
        match own_window(self.platform.api(), &to)? {
            Some(window) if window != node.window.handle => {
                let reached = Some(Object::Uia(to));
                let to =
                    self.in_window((window, Own::Root), reached, Asks::Every, crossing, cache)?;
                Ok(to.relative())
            }
            Some(_) | None => Ok(Some(Relative::Node(self.node(Object::Uia(to))?))),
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
    /// 319 to 330). The siblings of a window's own object are the usable
    /// windows beside it ([`Self::usable_window`]), as `WindowRoot`'s are
    /// (`NVDAObjects/IAccessible/__init__.py` 2330 to 2334).
    fn msaa_moved(
        &mut self,
        node: &Node<P>,
        object: &MsaaObject<P>,
        direction: NavDir,
        crossing: &mut Crossing<'_, P>,
        cache: &[UiaPropertyId],
    ) -> Call<Option<Relative<P>>> {
        let child = self.platform.object_ids(object)?.held_child;
        let sibling = matches!(direction, NavDir::Next | NavDir::Previous);
        if sibling && child == CHILDID_SELF && self.is_window_object(object)? {
            return self.window_beside(node.window.handle, direction, crossing, cache);
        }
        let mut stepped = self
            .platform
            .object_step(object, Step::Navigate(direction))?;
        if matches!(stepped, Stepped::Nothing) && child == CHILDID_SELF {
            stepped = match direction {
                NavDir::FirstChild => self.platform.object_step(object, Step::FirstOfChildren)?,
                NavDir::LastChild => self.platform.object_step(object, Step::LastOfChildren)?,
                NavDir::Next | NavDir::Previous => Stepped::Nothing,
            };
        }
        let reached = match stepped {
            Stepped::Nothing => return Ok(None),
            Stepped::Child(to) if child == CHILDID_SELF && sibling => {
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
                    NavDir::FirstChild | NavDir::LastChild => child == CHILDID_SELF && to > 0,
                };
                if !kept {
                    return Ok(None);
                }
                let to = self.platform.object_child(object, to)?;
                let to = self.node_in(Object::Msaa(to), node.window.handle)?;
                return Ok(Some(Relative::Node(to)));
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
    /// `None` when it names none, for an MSAA object that names itself, for a
    /// simple child, which has none, and for the focused one of an element, which
    /// has no property that names it.
    pub(crate) fn named(
        &mut self,
        node: &Node<P>,
        which: NamedChild,
        crossing: &mut Crossing<'_, P>,
        cache: &[UiaPropertyId],
    ) -> Call<Option<Relative<P>>> {
        let object = match node.object() {
            Object::Uia(element) => {
                return match which {
                    NamedChild::Focused => Ok(None),
                    NamedChild::Selected => self.first_selected(node, element, crossing, cache),
                };
            }
            Object::Msaa(object) => object,
        };
        if self.platform.object_ids(object)?.held_child != CHILDID_SELF {
            return Ok(None);
        }
        let Some(child) = self.platform.object_named_child(object, which)? else {
            return Ok(None);
        };
        let window = self.platform.object_window(&child)?;
        self.crossed(node, (child, window), crossing, cache)
    }

    /// The first element `node`'s names as selected in it, by UI Automation's
    /// selection pattern, as NVDA takes a combo box's value from the first of
    /// `GetCurrentSelection` (`NVDAObjects/UIA/__init__.py` 2762 to 2766). One call
    /// gives them all, and only the first is fetched.
    fn first_selected(
        &mut self,
        node: &Node<P>,
        element: &P::Element,
        crossing: &mut Crossing<'_, P>,
        cache: &[UiaPropertyId],
    ) -> Call<Option<Relative<P>>> {
        let selected = self.platform.elements(element, uia::SELECTED_ITEMS)?;
        let Some(first) = selected.into_iter().next() else {
            return Ok(None);
        };
        let first = self.platform.refresh(&first, cache)?;
        self.element_crossed(node, first, crossing, cache)
    }

    /// `reached`, an object in `window` that a relation of `node`'s object
    /// gave, in the API of that window (`NVDAObjects/window/__init__.py` 319
    /// to 330).
    fn crossed(
        &mut self,
        node: &Node<P>,
        (reached, window): (MsaaObject<P>, WindowHandle),
        crossing: &mut Crossing<'_, P>,
        cache: &[UiaPropertyId],
    ) -> Call<Option<Relative<P>>> {
        let reached = Object::Msaa(reached);
        if window == node.window.handle {
            return Ok(Some(Relative::Node(self.node_in(reached, window)?)));
        }
        let to = self.in_window(
            (window, Own::Root),
            Some(reached),
            Asks::Every,
            crossing,
            cache,
        )?;
        Ok(to.relative())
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

    /// The object above `node`, for a step that asks `asks`, in the API of its
    /// window: NVDA's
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
    /// `NVDAObjects/window/__init__.py` 319 to 330), or its own window's
    /// object where `accParent` skips it ([`Self::skipped`]).
    ///
    /// Where the application gives no parent, or fails to, the walk goes on by
    /// window, as NVDA's does (`NVDAObjects/UIA/__init__.py` 2136 to 2145,
    /// `NVDAObjects/IAccessible/__init__.py` 1242 to 1261): to the window
    /// above the node's own, so that no window is entered twice. The root
    /// element is the desktop window's, which has none above it.
    ///
    /// # Errors
    ///
    /// A parent the application did not answer in time, where NVDA goes on by
    /// window too, and those [`given`] passes on.
    pub(crate) fn above(
        &mut self,
        node: &Node<P>,
        asks: Asks,
        crossing: &mut Crossing<'_, P>,
        cache: &[UiaPropertyId],
    ) -> Call<Parent<P>> {
        match node.object() {
            Object::Uia(element) => {
                if let Asks::Up(Inside {
                    from,
                    by: UpBy::ParentPastEdge,
                }) = asks
                    && own_window(self.platform.api(), element)? == Some(node.window.handle)
                    && let Some(window) = self.window_past(from, node.window.handle)?
                {
                    return Ok(Parent::Plain(window));
                }
                let above = self
                    .platform
                    .walk(element, TreeStep::Parent, &Condition::Raw, cache);
                let Some(above) = given(above, "an element's parent goes on by window")?.flatten()
                else {
                    return self.window_above(node.window.handle, asks, crossing, cache);
                };
                match own_window(self.platform.api(), &above)? {
                    Some(window) if window != node.window.handle => {
                        let above = Some(Object::Uia(above));
                        self.in_window((window, Own::Client), above, asks, crossing, cache)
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
                // A window's object goes up by window: NVDA's
                // `super().parent` (`NVDAObjects/window/__init__.py` 287 to
                // 293).
                let above = if self.is_window_object(object)? {
                    let group = match asks {
                        Asks::Up(Inside {
                            by: UpBy::Container,
                            ..
                        }) => self.group_box(object, node.window.handle)?,
                        Asks::Every
                        | Asks::Up(Inside {
                            by: UpBy::Parent | UpBy::ParentPastEdge,
                            ..
                        }) => None,
                    };
                    if let Some(group) = group {
                        return Ok(Parent::Node(group));
                    }
                    None
                } else {
                    let above = self.platform.object_parent(object);
                    given(above, "an MSAA object's parent goes on by window")?.flatten()
                };
                let Some(above) = above else {
                    return self.window_above(node.window.handle, asks, crossing, cache);
                };
                // One that names no window makes no object in NVDA, which goes
                // on by window (`correctAPIForRelation(...) or super().parent`,
                // 1257).
                // NVDA first tries the window at its place on the screen (813 to 819), left
                // out (`docs/parity/backends.md`, "A parent that cannot be read").
                let window = self.platform.object_window(&above);
                let Some(window) = given(window, "a parent in no window goes on by window")? else {
                    return self.window_above(node.window.handle, asks, crossing, cache);
                };
                if window == node.window.handle {
                    return Ok(Parent::Node(self.node_in(Object::Msaa(above), window)?));
                }
                if let Some(skipped) =
                    self.skipped((node, object), (&above, window), asks, crossing)?
                {
                    return Ok(Parent::Node(skipped));
                }
                let above = Some(Object::Msaa(above));
                self.in_window((window, Own::Client), above, asks, crossing, cache)
            }
        }
    }

    /// A walk down's child `object` of a node in window `subject`, read in
    /// its own window's API as NVDA's children are: an MSAA child that is
    /// another window's own object, by its address alone
    /// (`NVDAObjects/IAccessible/__init__.py` 1398 to 1414), becomes that
    /// window's client object or its element; and an element that is another
    /// window's root is read in that window's API
    /// (`NVDAObjects/UIA/__init__.py` 2130 to 2134, on 2222 to 2231), through
    /// MSAA as its client object too, where NVDA gives its window object
    /// (`docs/parity/focus-announcement.md`, "Dialog text"). `None`
    /// for a window the step reaches no object of, a hung or unread one, as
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
        crossing: &mut Crossing<'_, P>,
        cache: &[UiaPropertyId],
    ) -> Call<Option<Node<P>>> {
        let own = |window| (window, Own::Client);
        let into = match &object {
            // One that names window 0 stays the child it is (1407).
            Object::Msaa(child) => self
                .platform
                .object_address(child)?
                .filter(|ids| ids.object == objid::WINDOW && ids.child == CHILDID_SELF)
                .and_then(|ids| ids.window)
                .filter(|window| *window != subject)
                .map(|window| (own(window), None)),
            Object::Uia(element) => match own_window(self.platform.api(), element)? {
                Some(window) if window != subject => Some((own(window), Some(object.clone()))),
                Some(_) | None => None,
            },
        };
        let Some((into, reached)) = into else {
            return self.node(object).map(Some);
        };
        Ok(
            match self.in_window(into, reached, Asks::Every, crossing, cache)? {
                Parent::Node(node) => Some(node),
                Parent::Plain(window)
                | Parent::Unread(window)
                | Parent::Msaa(window, _)
                | Parent::Unheld(window) => {
                    log::handled!(
                        Category::Uia,
                        ?window,
                        "a walk down's child window reads no object: left out"
                    );
                    None
                }
                // No child is the desktop; were one, it would end the walk there.
                Parent::Top | Parent::Desktop(_) => {
                    log::debug!(
                        Category::Uia,
                        "a walk down's child is the desktop: left out"
                    );
                    None
                }
            },
        )
    }

    /// Whether an MSAA object is a window's own object, NVDA's `WindowRoot`:
    /// the window role at the window's object id and child 0
    /// (`NVDAObjects/IAccessible/__init__.py` 752 to 754).
    pub(super) fn is_window_object(&mut self, object: &MsaaObject<P>) -> Read<bool> {
        let at_window = self
            .platform
            .object_address(object)?
            .is_some_and(|ids| ids.object == objid::WINDOW && ids.child == CHILDID_SELF);
        Ok(at_window
            && or_none(
                self.platform.field(object, Field::Role),
                "a window object's role read",
            ) == Some(Value::I4(role::WINDOW)))
    }

    /// The object of `window` that a step into it reaches, `reached` when
    /// that is already in the window's API: else the window's own element,
    /// or `own`, its own MSAA object of the step's relation, and
    /// [`Parent::Unread`] where that cannot be fetched, [`Parent::Unheld`] where the
    /// listener would connect for the element. It is plain where the step,
    /// which asks `asks`, does not ask it.
    pub(super) fn in_window(
        &mut self,
        (window, own): (WindowHandle, Own),
        reached: Option<Object<P>>,
        asks: Asks,
        crossing: &mut Crossing<'_, P>,
        cache: &[UiaPropertyId],
    ) -> Call<Parent<P>> {
        if self.platform.desktop()? == Some(window) {
            return Ok(Parent::Desktop(window));
        }
        let (api, read) = self.api(window, asks, crossing)?;
        let reached = reached.map(|object| match &object {
            Object::Uia(_) => (Backend::Uia, object),
            Object::Msaa(_) => (Backend::Msaa, object),
        });
        // What `api` read of the window places the object, unless the application is
        // asked for it first, which lets the window go.
        let (object, read) = match into_window(api, reached, crossing.stops_at_msaa) {
            Into::Plain => return Ok(Parent::Plain(window)),
            Into::Stop => {
                let served = match read {
                    Some(now) => self.server(&now)?,
                    None => self.served_at(window)?,
                };
                return Ok(Parent::Msaa(window, served));
            }
            Into::Reached(reached) => (reached, read),
            Into::Element => match self.platform.connecting() {
                Some(mut to) => (Object::Uia(to.window_element(window, cache)?), None),
                None => return Ok(Parent::Unheld(window)),
            },
            Into::Object => {
                let (object, read) = match crossing.client.take() {
                    Some((of, client)) if of == window && own == Own::Client => {
                        (Some(client), read)
                    }
                    Some(_) | None => {
                        let object = given(
                            self.platform.object(own.ids(window)),
                            "a window's object not fetched: the window is plain",
                        )?;
                        (object, None)
                    }
                };
                let Some(object) = object else {
                    return Ok(Parent::Unread(window));
                };
                (Object::Msaa(object), read)
            }
        };
        let Some(now) = read else {
            return Ok(Parent::Node(self.node_in(object, window)?));
        };
        let (window, class) = placed(self.platform, window, now)?;
        Ok(Parent::Node(Node::read(object, window, class)))
    }

    /// The API of `window` ([`api_of`]) for a step that asks `asks`, from its hung state and class,
    /// read by local calls, Core's verdicts and the probes made already; a
    /// probe it makes is kept for Core to write. With it comes the window as it was last
    /// read for it, `None` where it was not.
    ///
    /// # Errors
    ///
    /// A probe's refusal or defect, and [`CallError::Gone`] for a window
    /// gone as it was probed.
    pub(super) fn api(
        &mut self,
        window: WindowHandle,
        asks: Asks,
        crossing: &mut Crossing<'_, P>,
    ) -> Call<(Api, Option<WindowNow>)> {
        let unasked = match asks {
            Asks::Up(Inside {
                from,
                by: UpBy::ParentPastEdge,
            }) => self.outside(from, window)?,
            Asks::Every
            | Asks::Up(Inside {
                by: UpBy::Parent | UpBy::Container,
                ..
            }) => false,
        };
        let plain = unasked || self.platform.hung(window)?;
        // Its API is then plain whatever its class, so its class is not read.
        let judged = if plain {
            None
        } else {
            judged(self.platform, window)?
        };
        let (seen, by_rules) = judged.unzip();
        let by_rules = by_rules.flatten();
        let api = match api_of(window, plain, by_rules, crossing.verdicts) {
            ApiChoice::Plain => Api::Plain,
            ApiChoice::Of(backend) => Api::Of(backend),
            ApiChoice::Probe => {
                let made = crossing.probes.iter().find(|made| made.window == window);
                if let Some(made) = made {
                    Api::Of(made.answer.backend())
                } else {
                    let seen = seen.ok_or(CallError::Gone(GoneBy::Check))?;
                    let (probe, now) = probe(self.platform, &seen)?;
                    crossing.probes.push(probe);
                    return Ok((Api::Of(probe.answer.backend()), Some(now)));
                }
            }
        };
        Ok((api, seen.map(|seen| seen.now)))
    }

    /// What is one step up from `last`, the last a walk took, which has taken
    /// `taken` and is at `way`, or where the walk ends:
    /// at the desktop, the edge of the start's process, past which a walk by
    /// [`UpBy::ParentPastEdge`] goes on, a hung window, or for the listener's, a
    /// window read through MSAA. A plain window goes up by
    /// window (`NVDAObjects/window/__init__.py` 287 to 293).
    ///
    /// # Errors
    ///
    /// A refused read, and any other the walk cannot go on by window after,
    /// such as a time-out, when it has nothing to go on from
    /// ([`after_failed_parent`]).
    pub(crate) fn step_up(
        &mut self,
        (last, taken): (&Taken<P>, usize),
        way: &mut WayUp,
        crossing: &mut Crossing<'_, P>,
        cache: &[UiaPropertyId],
    ) -> Call<WalkStep<Taken<P>>> {
        let at = last.window();
        let place = (at.handle, at.top_level);
        let step = match *way {
            WayUp::Past => self.above_past_edge(at.handle),
            WayUp::Inside(inside) => {
                self.above_inside(last, inside, crossing, cache)
                    .and_then(|above| match past_edge(inside, &above) {
                        None => Ok(walk_step(inside.from, place, above)),
                        Some(window) => {
                            *way = WayUp::Past;
                            self.take_past_edge(window)
                        }
                    })
            }
        };
        match step {
            Ok(step) => Ok(step),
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
                let parent = || self.platform.ancestor(at.handle, Ancestor::Parent);
                let Some(end) = after_failed_parent(taken, place, why, parent)? else {
                    return Err(error);
                };
                error.log_taken("a walk's parent read ends the walk");
                Ok(WalkStep::End(end))
            }
        }
    }

    /// What the walk up `inside` finds above `last`.
    ///
    /// # Errors
    ///
    /// Those of [`Self::above`], and [`CallError::Gone`] for a window gone as it was
    /// read plain.
    fn above_inside(
        &mut self,
        last: &Taken<P>,
        inside: Inside,
        crossing: &mut Crossing<'_, P>,
        cache: &[UiaPropertyId],
    ) -> Call<Above<Taken<P>>> {
        let asks = Asks::Up(inside);
        let above = match last {
            Taken::Node(node) => self.above(node, asks, crossing, cache)?,
            Taken::Plain(window, ..) => self.window_above(window.handle, asks, crossing, cache)?,
        };
        Ok(match above {
            Parent::Node(node) => Above::Node {
                process: node.window.process,
                node: Taken::Node(node),
            },
            Parent::Unread(at) => Above::Node {
                process: self.served_at(at)?,
                node: inside.plain(self.plain(at)?),
            },
            Parent::Top | Parent::Desktop(_) => Above::Top,
            Parent::Msaa(at, process) => Above::Msaa { at, process },
            Parent::Unheld(at) => Above::Unheld {
                at,
                process: self.served_at(at)?,
            },
            Parent::Plain(at) => Above::Plain {
                at,
                process: self.served_at(at)?,
            },
        })
    }

    /// Whether `window` is not known to be of the program `from` names.
    fn outside(&mut self, from: ServedBy, window: WindowHandle) -> Read<bool> {
        Ok(crosses(from, self.served_at(window)?))
    }

    /// The window above `window` when it is past the edge of the program `from`
    /// names, so that a step up from a window's own element, whose parent is that
    /// window's, asks no other program for it. Its caller takes an element that
    /// gives its node's window as its own to be that window's element: of two that
    /// give one window, one under the other, the upper is not walked. A host that
    /// hangs is not asked either.
    fn window_past(&mut self, from: ServedBy, window: WindowHandle) -> Read<Option<WindowHandle>> {
        let Some(parent) = self.platform.ancestor(window, Ancestor::Parent)? else {
            return Ok(None);
        };
        let desktop = self.platform.desktop()? == Some(parent);
        Ok((!desktop && self.outside(from, parent)?).then_some(parent))
    }

    /// The step of a walk past the edge to the window above `window`, from what
    /// Windows holds of it.
    ///
    /// # Errors
    ///
    /// [`CallError::Gone`] for a window gone as it was read.
    fn above_past_edge(&mut self, window: WindowHandle) -> Call<WalkStep<Taken<P>>> {
        let parent = self.platform.ancestor(window, Ancestor::Parent)?;
        match parent {
            Some(parent) if self.platform.desktop()? != Some(parent) => self.take_past_edge(parent),
            Some(_) | None => Ok(WalkStep::End(ReaderCrossingWalkEnd::Exhausted)),
        }
    }

    /// The step that takes `window`, past the edge, from what Windows holds of it.
    ///
    /// # Errors
    ///
    /// [`CallError::Gone`] for a window gone as it was read.
    fn take_past_edge(&mut self, window: WindowHandle) -> Call<WalkStep<Taken<P>>> {
        let (window, facts) = self.plain(window)?;
        Ok(WalkStep::Take(Taken::Plain(window, facts, SaysFocus::Yes)))
    }
}

/// The window of `above` where that is past the edge of the program that the walk
/// `inside` asks and goes on past, which then asks none. It is the window found that the
/// walk goes on from, not Windows' parent of the last: a Start menu result's web view is
/// a window of its own to Windows, with no parent or owner, and UI Automation alone
/// places it in the menu, as NVDA finds it.
fn past_edge<P: Apis>(inside: Inside, above: &Above<Taken<P>>) -> Option<WindowHandle> {
    match inside.by {
        UpBy::Parent | UpBy::Container => return None,
        UpBy::ParentPastEdge => {}
    }
    let (window, process) = match above {
        // The desktop's own, the top.
        Above::Node {
            process: ServedBy::Plain,
            ..
        }
        | Above::Top => return None,
        Above::Node { node, process } => (node.window().handle, *process),
        Above::Msaa { at, process }
        | Above::Unheld { at, process }
        | Above::Plain { at, process } => (*at, *process),
    };
    crosses(inside.from, process).then_some(window)
}
