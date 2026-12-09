//! Objects: finding the one a step names, its nearest window, and the steps
//! around it.

use verbatim_model::request::ProviderAnswer;

use std::collections::BTreeMap;
use verbatim_model::peer::batch::{Known, Redirect, Relation, Verdict, WalkEnd, WindowOf};

use verbatim_model::peer::{NodeWindow, Program, ProgramOf, ServedBy};
use verbatim_model::property::RuntimeId;
use verbatim_model::request::{HeldIds, MsaaIds, Probe};
use verbatim_model::{Backend, Pid, WindowHandle};

use crate::arena::{Arena, Held, Names, Node, Still, WindowNode};
use crate::platform::{Ancestor, Call, CallError, Condition, Field, Platform, Value, Walk};
use crate::values::{Object, own_window, uia};

/// `OBJID_CLIENT`.
const CLIENT: i32 = -4;

/// The ids of `window`'s client object, which a window subject read
/// through MSAA names.
pub(crate) const fn client_ids(window: WindowHandle) -> MsaaIds {
    MsaaIds {
        window,
        object: CLIENT,
        child: 0,
    }
}

/// `OBJID_WINDOW`.
const WINDOW: i32 = 0;

/// `ROLE_SYSTEM_WINDOW`.
const ROLE_WINDOW: i32 = 9;

/// `ROLE_SYSTEM_LIST`.
const ROLE_LIST: i32 = 33;

/// What a walk up the tree is lent beside its stops: Core's standing
/// verdicts, whether it is the listener's, and the probes it makes.
#[derive(Debug)]
pub(crate) struct Crossing<'a> {
    /// Core's standing verdicts, on every window probed in the last half
    /// second.
    pub(crate) verdicts: &'a [Verdict],
    /// Whether it stops at a window read through MSAA, as the listener's
    /// walk does (ADR 0003, "A UI Automation focus read").
    pub(crate) stops_at_msaa: bool,
    /// The probes it made of windows neither class nor verdict decided.
    pub(crate) probes: Vec<Probe>,
}

/// What a subject names: a node, or a window's own MSAA object not yet
/// fetched, which a step that needs the object fetches
/// ([`Finder::client`]).
#[derive(Debug)]
pub(crate) enum Reached<P: Platform> {
    Node(Node<P>),
    Window(WindowNode),
}

/// One of a walk's `until`, resolved for the walk.
enum Until<'k, P: Platform> {
    Runtime(&'k RuntimeId),
    Window(WindowHandle),
    Node(Node<P>),
    /// A kept window's own object, fetched at its first comparison.
    Kept(WindowNode),
    /// A kept node released, or a window's object gone: met by nothing.
    Nothing,
}

/// The object one step above another, by the API of its window.
#[derive(Debug)]
pub(crate) enum Parent<P: Platform> {
    /// It.
    Node(Node<P>),
    /// None: the top.
    Top,
    /// The client object of this window, read through MSAA, which the
    /// listener's walk does not read.
    Msaa(WindowHandle),
    /// This window, whose application is hung: only plain calls read it.
    Plain(WindowHandle),
}

/// The API a window's objects are read through: NVDA's
/// `getPossibleAPIClasses` (`NVDAObjects/window/__init__.py` 84 to 121).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Api {
    /// Plain calls to Windows alone.
    Plain,
    /// One of the two.
    Of(Backend),
}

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

/// The programs one answer has read, by process id, so that it reads each
/// process at most once however many of its windows it places
/// (`docs/design/protocol.md`, change 19, "Read once, by the reader that
/// names it"). It is the answer's own scratch, made with the answer and
/// dropped with it, never a record of a program: no later answer meets it,
/// so a process id used again is read afresh. A read that found the process
/// ended is kept as `None` for the rest of the answer.
// TODO(port): when change 2's `Assign` lands, an outpost's starts with its
// assigned run, so that its own process is never read.
#[derive(Debug, Default)]
pub struct AnswerPrograms(BTreeMap<Pid, Option<Program>>);

impl AnswerPrograms {
    /// One that holds `program`, already read, as process `process`.
    #[must_use]
    pub fn seeded(process: Pid, program: Option<Program>) -> Self {
        Self(BTreeMap::from([(process, program)]))
    }

    /// Process `process`'s program, read from `platform` unless this answer
    /// has read it.
    fn program<P: Platform>(&mut self, platform: &mut P, process: Pid) -> Option<Program> {
        let read = self.0.entry(process);
        read.or_insert_with(|| platform.program(process)).clone()
    }
}

/// A window's place among others, and its class, with the process that
/// serves it and its program each read as a message names it, each process
/// once in the answer `reads` holds.
///
/// # Errors
///
/// [`CallError::Gone`] when it does not exist.
pub fn place<P: Platform>(
    platform: &mut P,
    reads: &mut AnswerPrograms,
    handle: WindowHandle,
) -> Call<(NodeWindow, String)> {
    let facts = platform.window(handle).ok_or(CallError::Gone)?;
    let mut above = |which| top(platform, handle, which).ok_or(CallError::Gone);
    let top_level = above(Ancestor::Root)?;
    let root_owner = above(Ancestor::RootOwner)?;
    let program = facts.program.and_then(|pid| reads.program(platform, pid));
    let process = served(platform, reads, facts.process);
    let window = NodeWindow {
        handle,
        top_level,
        root_owner,
        desktop: platform.desktop() == Some(handle),
        process,
        program: program.map_or(ProgramOf::Unreadable, ProgramOf::Owner),
        thread: facts.thread,
    };
    Ok((window, facts.class))
}

/// The process `process` names as a message names it: unreadable when
/// Windows named none or it had ended.
pub(crate) fn served<P: Platform>(
    platform: &mut P,
    reads: &mut AnswerPrograms,
    process: Option<Pid>,
) -> ServedBy {
    let program = process.and_then(|pid| reads.program(platform, pid));
    program.map_or(ServedBy::Unreadable, |program| {
        ServedBy::Process(program.key)
    })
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
fn usable<P: Platform>(platform: &mut P, window: WindowHandle) -> bool {
    platform.window(window).is_some_and(|facts| {
        let class = facts.class.as_str();
        verbatim_model::class::normalize(class) != "SysListView32"
            || class.starts_with("WindowsForms10.")
    })
}

/// A provider probe of `window`, timed from its start: one call into its
/// application, which a busy one does not answer in time. A provider NVDA
/// does not use is none.
///
/// # Errors
///
/// When the window has gone, or the call is refused.
pub fn probe<P: Platform>(platform: &mut P, window: WindowHandle) -> Call<Probe> {
    let began_us = platform.now().0;
    let answer = match platform.provider(window)? {
        ProviderAnswer::Provider if !usable(platform, window) => ProviderAnswer::NoProvider,
        answer @ (ProviderAnswer::Provider
        | ProviderAnswer::NoProvider
        | ProviderAnswer::TimedOut
        | ProviderAnswer::Failed) => answer,
    };
    Ok(Probe {
        window,
        thread: platform.window(window).ok_or(CallError::Gone)?.thread.get(),
        answer,
        began_us,
    })
}

/// Finds the objects steps name.
pub(crate) struct Finder<'a, P: Platform> {
    pub(crate) platform: &'a mut P,
    /// The programs its answer has read.
    pub(crate) reads: &'a mut AnswerPrograms,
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
        let (window, class) = place(self.platform, self.reads, window)?;
        Ok(Node::read(object, window, class))
    }

    /// Checks that a kept MSAA object's window is the one it was read in:
    /// Windows gives a destroyed window's handle to a new one.
    pub(crate) fn still(&mut self, node: &Node<P>) -> Call<()> {
        match node.still() {
            Still::Class(class) => self.still_at(&node.window, class),
            Still::Element => Ok(()),
        }
    }

    /// Checks that a window read through MSAA is the one at its handle now.
    pub(crate) fn still_at(&mut self, was: &NodeWindow, class: &str) -> Call<()> {
        let (window, now) = place(self.platform, self.reads, was.handle)?;
        let same = window.process == was.process && window.thread == was.thread && now == class;
        if same { Ok(()) } else { Err(CallError::Gone) }
    }

    /// The window's own MSAA object, fetched: its client object, as a
    /// window subject read through MSAA names it. A window no longer the one
    /// named is [`CallError::Gone`], as Windows gives a destroyed window's
    /// handle to a new one.
    pub(crate) fn client(&mut self, window: &WindowNode) -> Call<Node<P>> {
        self.still_at(&window.window, &window.class)?;
        let ids = client_ids(window.window.handle);
        let object = Object::Msaa(self.platform.object(ids)?);
        Ok(Node::read(
            object,
            window.window.clone(),
            window.class.clone(),
        ))
    }

    /// The MSAA object `ids` names, redirected as `redirect` says.
    pub(crate) fn msaa(&mut self, ids: MsaaIds, redirect: Redirect) -> Call<Node<P>> {
        let mut object = self.platform.object(ids)?;
        match redirect {
            Redirect::No => {}
            // The list's own object as that child, with no call, as NVDA
            // makes its `realObj` (`IAccessibleHandler/__init__.py` 749 to
            // 757), so nothing here fails the read.
            Redirect::ListChild => {
                if let Some(child) = self.list_child(ids, &object) {
                    object = self.platform.object_child(&object, child);
                }
            }
        }
        self.node(Object::Msaa(object))
    }

    /// The focused child a focus event on a list is taken to be about: one
    /// at child 0 whose role is a list, or a client of a window whose class
    /// contains `SysListView32`, redirected to an integer child above 0
    /// other than the event's (`IAccessibleHandler/__init__.py` 740 to
    /// 758). A failed call redirects nothing, as NVDA's bare `except` takes
    /// it.
    fn list_child(&mut self, ids: MsaaIds, object: &P::Object) -> Option<i32> {
        let list = ids.child == 0
            && self.platform.field(object, Field::Role).ok() == Some(Value::I4(ROLE_LIST));
        let list_view = ids.object == CLIENT
            && self
                .platform
                .window(ids.window)
                .is_some_and(|facts| facts.class.contains("SysListView32"));
        if !(list || list_view) {
            return None;
        }
        let focus = self.platform.object_focus(object).ok()??;
        // A child by its id is held by the list's own object; an object of
        // its own is held at child 0.
        let child = self.platform.object_ids(&focus).held_child;
        let same = self.platform.object_window(&focus).ok() == Some(ids.window);
        (same && child > 0 && child != ids.child).then_some(child)
    }

    /// The program's focused element, by UI Automation. Only a UI
    /// Automation focus job asks for it, once Core has judged the focus's
    /// window by its own verdict, so no API is chosen here: NVDA's focus
    /// object is the element its focus event built, after the native test
    /// (`UIAHandler/__init__.py` 887 and 931).
    pub(crate) fn focus(&mut self) -> Call<Node<P>> {
        let element = self.platform.focused(&[uia::NATIVE_WINDOW])?;
        self.node(Object::Uia(element))
    }

    /// A window's own object. One read through MSAA is not fetched until a
    /// step needs it.
    pub(crate) fn window(
        &mut self,
        which: WindowOf,
        backend: Backend,
        visible: bool,
    ) -> Call<Reached<P>> {
        let window = match which {
            WindowOf::Handle(window) => Some(window),
            WindowOf::TopLevelOf(window) => self.platform.ancestor(window, Ancestor::Root),
            WindowOf::Focused => self.platform.foreground_thread().and_then(|all| all.focus),
            WindowOf::Foreground => self.platform.foreground(),
        };
        window.ok_or(CallError::Gone).and_then(|window| {
            let facts = self.platform.window(window).ok_or(CallError::Gone)?;
            if visible && !facts.visible {
                return Err(CallError::Gone);
            }
            Ok(match backend {
                Backend::Uia => {
                    let element = self
                        .platform
                        .window_element(window, &[uia::NATIVE_WINDOW])?;
                    Reached::Node(self.node_in(Object::Uia(element), window)?)
                }
                Backend::Msaa => {
                    let (window, class) = place(self.platform, self.reads, window)?;
                    Reached::Window(WindowNode { window, class })
                }
            })
        })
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

    /// The objects one step away, none at an edge. A parent is taken as
    /// [`Self::parent`] takes it, with no verdict and no probe kept; one the
    /// walk could not read in its own API is none.
    pub(crate) fn related(
        &mut self,
        node: &Node<P>,
        relation: Relation,
        crossing: &mut Crossing<'_>,
        cache: &[i32],
    ) -> Call<Vec<Node<P>>> {
        if relation == Relation::Parent {
            return Ok(match self.parent(node, crossing, cache)? {
                Parent::Node(parent) => vec![parent],
                Parent::Top | Parent::Msaa(_) | Parent::Plain(_) => Vec::new(),
            });
        }
        let found = match node.object() {
            Object::Uia(element) => {
                let walk = match relation {
                    Relation::FirstChild => Walk::FirstChild,
                    Relation::LastChild => Walk::LastChild,
                    Relation::NextSibling => Walk::Next,
                    Relation::PreviousSibling => Walk::Previous,
                    Relation::ControllerFor | Relation::FirstSelectedItem => {
                        let (property, most) = match relation {
                            Relation::ControllerFor => (uia::CONTROLLER_FOR, usize::MAX),
                            Relation::Parent
                            | Relation::FirstChild
                            | Relation::LastChild
                            | Relation::NextSibling
                            | Relation::PreviousSibling
                            | Relation::FirstSelectedItem => (uia::SELECTED_ITEMS, 1),
                        };
                        let named = self.platform.elements(element, property)?;
                        let mut nodes = Vec::new();
                        for element in named.into_iter().take(most) {
                            let element = self.platform.refresh(&element, cache)?;
                            nodes.push(self.node(Object::Uia(element))?);
                        }
                        return Ok(nodes);
                    }
                    Relation::Parent => return Ok(Vec::new()),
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
                    Relation::Parent
                    | Relation::FirstChild
                    | Relation::LastChild
                    | Relation::PreviousSibling
                    | Relation::ControllerFor
                    | Relation::FirstSelectedItem => at.checked_sub(1),
                };
                to.and_then(|to| all.into_iter().nth(to))
            }
            Relation::Parent | Relation::ControllerFor | Relation::FirstSelectedItem => None,
        })
    }

    /// The object above `node`, in the API of its window: NVDA's `parent`
    /// with `correctAPIForRelation`. From an element, the API changes only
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
    pub(crate) fn parent(
        &mut self,
        node: &Node<P>,
        crossing: &mut Crossing<'_>,
        cache: &[i32],
    ) -> Call<Parent<P>> {
        match node.object() {
            Object::Uia(element) => {
                let above = self
                    .platform
                    .walk(element, Walk::Parent, &Condition::Raw, cache)?;
                let Some(above) = above else {
                    return Ok(Parent::Top);
                };
                match own_window(self.platform, &above) {
                    Some(window) if window != node.window.handle => {
                        self.in_window(window, Some(Object::Uia(above)), crossing, cache)
                    }
                    _ => Ok(Parent::Node(self.node(Object::Uia(above))?)),
                }
            }
            Object::Msaa(object) => {
                if self.is_window_object(object) {
                    let parent = self.platform.ancestor(node.window.handle, Ancestor::Parent);
                    let Some(parent) = parent else {
                        return Ok(Parent::Top);
                    };
                    return self.in_window(parent, None, crossing, cache);
                }
                let Some(above) = self.platform.object_parent(object)? else {
                    return Ok(Parent::Top);
                };
                let window = self.platform.object_window(&above)?;
                if window == node.window.handle {
                    return Ok(Parent::Node(self.node_in(Object::Msaa(above), window)?));
                }
                self.in_window(window, Some(Object::Msaa(above)), crossing, cache)
            }
        }
    }

    /// Whether an MSAA object is a window's own object, NVDA's `WindowRoot`:
    /// the window role at the window's object id and child 0
    /// (`NVDAObjects/IAccessible/__init__.py` 752 to 754).
    fn is_window_object(&mut self, object: &P::Object) -> bool {
        let at_window = self
            .platform
            .object_address(object)
            .is_some_and(|ids| ids.object == WINDOW && ids.child == 0);
        at_window && self.platform.field(object, Field::Role).ok() == Some(Value::I4(ROLE_WINDOW))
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
        cache: &[i32],
    ) -> Call<Parent<P>> {
        // The desktop stays a plain window, and ends a walk.
        if self.platform.desktop() == Some(window) {
            return Ok(Parent::Top);
        }
        let object = match (self.api(window, crossing), reached) {
            (Api::Plain, _) => return Ok(Parent::Plain(window)),
            (Api::Of(Backend::Uia), Some(Object::Uia(element))) => Object::Uia(element),
            (Api::Of(Backend::Msaa), Some(Object::Msaa(object))) => Object::Msaa(object),
            (Api::Of(Backend::Uia), _) => Object::Uia(self.platform.window_element(window, cache)?),
            (Api::Of(Backend::Msaa), _) if crossing.stops_at_msaa => {
                return Ok(Parent::Msaa(window));
            }
            (Api::Of(Backend::Msaa), _) => {
                let ids = MsaaIds {
                    window,
                    object: CLIENT,
                    child: 0,
                };
                Object::Msaa(self.platform.object(ids)?)
            }
        };
        Ok(Parent::Node(self.node_in(object, window)?))
    }

    /// The API of `window`, in NVDA's order: a hung window's is plain; then
    /// its class decides, then Core's standing verdict, then a probe, which
    /// the walk keeps for Core to write.
    fn api(&mut self, window: WindowHandle, crossing: &mut Crossing<'_>) -> Api {
        if self.platform.hung(window) {
            return Api::Plain;
        }
        if let Some(backend) = backend_by_class(self.platform, window) {
            return Api::Of(backend);
        }
        let verdicts = crossing.verdicts.iter();
        if let Some(verdict) = verdicts.into_iter().find(|it| it.window == window) {
            return Api::Of(verdict.backend);
        }
        // A probe that told nothing reads the window through MSAA, as one
        // that found no provider.
        let probe = probe(self.platform, window).ok();
        let backend = probe.map_or(Backend::Msaa, |probe| probe.answer.backend());
        crossing.probes.extend(probe);
        Api::Of(backend)
    }

    /// A node's ancestors, nearest first, and where the walk ended: the
    /// node itself first when `include_subject` says so. A walk up ends at a
    /// known one, the desktop, the edge of the node's process, a hung window,
    /// or for the listener's, a window read through MSAA.
    pub(crate) fn ancestors(
        &mut self,
        from: &Node<P>,
        (until, depth, include_subject): (&[Known], u32, bool),
        crossing: &mut Crossing<'_>,
        cache: &[i32],
    ) -> Call<(Vec<Node<P>>, WalkEnd)> {
        let mut until = self.until(until);
        let mut above: Vec<Node<P>> = Vec::new();
        if include_subject {
            if let Some(met) = self.met(from, &mut until)? {
                return Ok((above, WalkEnd::Met(met)));
            }
            above.push(from.clone());
        }
        loop {
            let last = above.last().unwrap_or(from);
            let (window, top) = (last.window.handle, last.window.top_level);
            // A depth past what a list can hold is never reached.
            if above.len() >= usize::try_from(depth).unwrap_or(usize::MAX) {
                return Ok((above, WalkEnd::PlainFrom(window)));
            }
            let last = last.clone();
            let next = match self.parent(&last, crossing, cache) {
                Ok(next) => next,
                // The chain goes on from the window above, as NVDA's does
                // when its parent read fails.
                Err(_) if !above.is_empty() || window != top => {
                    let parent = self.platform.ancestor(window, Ancestor::Parent);
                    let end = parent.map_or(WalkEnd::DepthLimit, WalkEnd::ContinueFrom);
                    return Ok((above, end));
                }
                Err(error) => return Err(error),
            };
            let (process, desktop) = match &next {
                Parent::Node(next) => (next.window.process, next.window.desktop),
                Parent::Top => return Ok((above, WalkEnd::Top)),
                Parent::Msaa(at) | Parent::Plain(at) => {
                    let facts = self.platform.window(*at);
                    let process = facts.and_then(|facts| facts.process);
                    (served(self.platform, self.reads, process), false)
                }
            };
            if desktop {
                return Ok((above, WalkEnd::Top));
            }
            if process != from.window.process {
                let end = if window == top {
                    WalkEnd::Top
                } else {
                    WalkEnd::ProcessBoundary
                };
                return Ok((above, end));
            }
            let next = match next {
                Parent::Node(next) => next,
                Parent::Msaa(at) => return Ok((above, WalkEnd::Msaa(at))),
                Parent::Plain(at) => return Ok((above, WalkEnd::PlainFrom(at))),
                Parent::Top => return Ok((above, WalkEnd::Top)),
            };
            if let Some(met) = self.met(&next, &mut until)? {
                return Ok((above, WalkEnd::Met(met)));
            }
            above.push(next);
        }
    }

    /// A walk's `until`, each kept node taken from the arena once before
    /// the walk. A kept window's object is fetched only when a comparison
    /// first needs it ([`Self::met`]), so a walk that ends earlier fetches
    /// none.
    fn until<'k>(&mut self, until: &'k [Known]) -> Vec<Until<'k, P>> {
        until
            .iter()
            .map(|known| match known {
                Known::Runtime(id) => Until::Runtime(id),
                Known::Window(window) => Until::Window(*window),
                Known::Node(known) => match self.arena.get(known.id(), self.names) {
                    Some(Held::Node(known)) => Until::Node(known),
                    Some(Held::Window(known)) => Until::Kept(known),
                    _ => Until::Nothing,
                },
            })
            .collect()
    }

    /// Which of `until` `node` meets, fetching a kept window's object at
    /// its first comparison and keeping what the fetch found for the rest
    /// of the walk. A window's object that has gone is met by nothing, as a
    /// node released is not; a fetch that fails otherwise fails the walk,
    /// whatever it compared before.
    fn met(&mut self, node: &Node<P>, until: &mut [Until<'_, P>]) -> Call<Option<u32>> {
        let runtime_id = self.runtime_id(node.object());
        let own = match node.object() {
            Object::Uia(element) => own_window(self.platform, element),
            Object::Msaa(_) => None,
        };
        for (place, known) in (0..).zip(until.iter_mut()) {
            let met = match known {
                Until::Runtime(id) => runtime_id.as_ref() == Some(*id),
                Until::Window(window) => own == Some(*window),
                Until::Node(known) => self.same(node, known)?,
                Until::Kept(window) => match self.client(window) {
                    Ok(fetched) => {
                        let met = self.same(node, &fetched)?;
                        *known = Until::Node(fetched);
                        met
                    }
                    Err(CallError::Gone) => {
                        *known = Until::Nothing;
                        false
                    }
                    Err(error) => return Err(error),
                },
                Until::Nothing => false,
            };
            if met {
                return Ok(Some(place));
            }
        }
        Ok(None)
    }

    /// Whether two nodes are the same object, by NVDA's equality.
    pub(crate) fn same(&mut self, one: &Node<P>, other: &Node<P>) -> Call<bool> {
        match (one.object(), other.object()) {
            (Object::Uia(one), Object::Uia(other)) => self.platform.same(one, other),
            (Object::Msaa(one), Object::Msaa(other)) => Ok(self.equal(one, other)),
            _ => Ok(false),
        }
    }

    /// Whether two nodes are at one address: a runtime id, or an event's ids.
    pub(crate) fn at_address(&mut self, one: &Node<P>, other: &Node<P>) -> Call<bool> {
        match (one.object(), other.object()) {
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

/// The API of a window crossed, in NVDA's order, over a world written
/// here.
#[cfg(test)]
#[cfg(feature = "world")]
mod api_tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use verbatim_model::peer::batch::Verdict;
    use verbatim_model::{Backend, WindowHandle};
    use verbatim_world::{Server, World};

    use super::{Api, Crossing, Finder};
    use crate::arena::{Arena, Names};
    use crate::crew::WorkerId;
    use crate::world::{WorldMayBlock, WorldPlatform};

    /// A File Explorer window under the desktop, holding a bridge window,
    /// whose class says UI Automation, and two windows whose class decides
    /// nothing: a text box with no provider, and a hung window with one.
    const WORLD: &str = r##"{"header":{"format":4,"windows_build":26100,"display_version":"24H2","revision":1,"uia_core":"10.0.26100.1","recorder":"by hand","clock_frequency":10000000,"dpi":96,"monitors":[[0,0,1920,1080]],"keyboard_layout":"00000809","sticky_keys":false,"locale":"en-GB","time_format":"HH:mm","date_format":"dd/MM/yyyy","custom_properties":{},"custom_annotations":{}}}
{"process":{"t":0,"pid":7000,"created":1,"image":"explorer.exe","identity":"explorer","event":"start","helper":"absent","product":null,"version":null,"architecture":"x64"}}
{"desktop":{"t":0,"input_desktop":"Default","locked":false}}
{"window":{"t":0,"hwnd":10,"class":"#32769","text":"","style":2516582400,"exstyle":0,"control_id":0,"parent":null,"owner":null,"pid":600,"tid":604,"visible":true,"enabled":true,"rect":[0,0,800,600],"hung":false,"uia_server_side":false,"ghost":null}}
{"window":{"t":0,"hwnd":20,"class":"CabinetWClass","text":"","style":349110272,"exstyle":0,"control_id":0,"parent":10,"owner":null,"pid":7000,"tid":7004,"visible":true,"enabled":true,"rect":[0,0,800,600],"hung":false,"uia_server_side":false,"ghost":null}}
{"window":{"t":0,"hwnd":21,"class":"Microsoft.UI.Content.DesktopChildSiteBridge","text":"","style":1442840576,"exstyle":0,"control_id":0,"parent":20,"owner":null,"pid":7000,"tid":7004,"visible":true,"enabled":true,"rect":[0,0,800,600],"hung":false,"uia_server_side":false,"ghost":null}}
{"window":{"t":0,"hwnd":22,"class":"TextBox","text":"","style":1442840576,"exstyle":0,"control_id":0,"parent":20,"owner":null,"pid":7000,"tid":7004,"visible":true,"enabled":true,"rect":[0,0,800,600],"hung":false,"uia_server_side":false,"ghost":null}}
{"window":{"t":0,"hwnd":23,"class":"TextBox","text":"","style":1442840576,"exstyle":0,"control_id":0,"parent":20,"owner":null,"pid":7000,"tid":7004,"visible":true,"enabled":true,"rect":[0,0,800,600],"hung":true,"uia_server_side":true,"ghost":null}}
"##;

    /// The bridge window, whose class says UI Automation and which has no
    /// provider.
    const BRIDGE: WindowHandle = WindowHandle(21);

    /// The text box window, whose class decides nothing and which has no
    /// provider.
    const TEXT_BOX: WindowHandle = WindowHandle(22);

    /// The hung window, whose class decides nothing and which has a
    /// provider.
    const HUNG: WindowHandle = WindowHandle(23);

    /// The API `window` is read through, with `verdicts` sent, and the
    /// windows probed.
    fn api(window: WindowHandle, verdicts: &[Verdict]) -> (Api, Vec<WindowHandle>) {
        let world = World::load(WORLD).expect("the world loads");
        let mut platform = WorldPlatform::new(Rc::new(RefCell::new(Server::new(world))));
        let (arena, names) = (Arena::new(WorkerId::mint(1), WorldMayBlock), Names::new());
        let mut finder = Finder {
            platform: &mut platform,
            reads: &mut super::AnswerPrograms::default(),
            arena: &arena,
            names: &names,
        };
        let mut crossing = Crossing {
            verdicts,
            stops_at_msaa: false,
            probes: Vec::new(),
        };
        let api = finder.api(window, &mut crossing);
        let probed = crossing.probes.iter().map(|probe| probe.window);
        (api, probed.collect())
    }

    const fn verdict(window: WindowHandle, backend: Backend) -> Verdict {
        Verdict { window, backend }
    }

    /// A window's class decides before Core's verdict on it, and with no
    /// probe (`NVDAObjects/window/__init__.py` 84 to 121).
    #[test]
    fn a_windows_class_decides_before_a_verdict() {
        let sent = [verdict(BRIDGE, Backend::Msaa)];
        assert_eq!(api(BRIDGE, &sent), (Api::Of(Backend::Uia), Vec::new()));
    }

    /// Core's verdict on a window its class decides nothing for decides
    /// with no probe; with none sent, the window is probed, and one with no
    /// provider is read through MSAA (`NVDAObjects/window/__init__.py` 84
    /// to 121).
    #[test]
    fn a_verdict_decides_before_a_probe_and_with_none_the_window_is_probed() {
        let sent = [verdict(TEXT_BOX, Backend::Uia)];
        assert_eq!(api(TEXT_BOX, &sent), (Api::Of(Backend::Uia), Vec::new()));
        assert_eq!(api(TEXT_BOX, &[]), (Api::Of(Backend::Msaa), vec![TEXT_BOX]));
    }

    /// A hung window is read only by plain calls, whatever is sent, and is
    /// not probed (`NVDAObjects/window/__init__.py` 84 to 121).
    #[test]
    fn a_hung_window_is_read_plain_and_never_probed() {
        let sent = [verdict(HUNG, Backend::Uia)];
        assert_eq!(api(HUNG, &sent), (Api::Plain, Vec::new()));
        assert_eq!(api(HUNG, &[]), (Api::Plain, Vec::new()));
    }
}
