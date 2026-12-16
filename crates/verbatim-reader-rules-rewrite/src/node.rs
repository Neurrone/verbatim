//! Objects: finding the one a step names, its nearest window, and the steps
//! around it.

use verbatim_model::objects::ProviderAnswer;
use verbatim_windows_calls::api::msaa::NavDir;
use verbatim_windows_calls::api::uia::TreeStep;
use verbatim_windows_calls::api::uia::{ConditionValue, UiaAttributeId, UiaPropertyId};
use verbatim_windows_calls::utf16::Utf16;

use std::collections::BTreeMap;
use verbatim_protocol::peer::batch::{Known, Redirect, Relation, Verdict, WalkEnd};

use verbatim_model::objects::ElementKey;
use verbatim_model::objects::RuntimeId;
use verbatim_model::objects::{HeldIds, MsaaIds, Probe, objid};
use verbatim_model::window::Same;
use verbatim_model::window::ServingProcess;
use verbatim_model::{Backend, Pid, WindowHandle};
use verbatim_protocol::peer::{AppFailure, NoAnswer, NodeWindow, Program, ProgramOf, ServedBy};
use verbatim_window_classes::UiaLists;

use crate::answers::windows::CONSOLE_WINDOW_CLASS;
use crate::arena::{Arena, HeldObject, Names, Node, NotHeld, Still, WindowNode};
use crate::platform::{
    Ancestor, Call, CallError, CallErrorExt as _, Condition, Field, GoneBy, PlainRead, Platform,
    Runs, Step, Stepped, Value, Windows, or_none,
};
use crate::platform::{Apis, MsaaObject};
use crate::values::{Object, own_window, uia};

/// The ids of `window`'s client object, which a window subject read
/// through MSAA names.
pub(crate) const fn client_ids(window: WindowHandle) -> MsaaIds {
    MsaaIds {
        window,
        object: objid::CLIENT,
        child: 0,
    }
}

/// `ROLE_SYSTEM_WINDOW`.
pub(crate) const ROLE_WINDOW: i32 = 9;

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
pub(crate) enum Reached<P: Apis> {
    Node(Node<P>),
    Window(WindowNode),
    /// A window as NVDA's plain `Window`, kept with no check that it still
    /// stands, as NVDA reads a dead handle as a live one.
    Plain(NodeWindow, PlainNow),
}

/// What a plain window's reach read of it.
#[derive(Debug)]
pub(crate) enum PlainNow {
    /// Its facts, read by the reach that found it, which a read in the same
    /// step takes rather than reading them again.
    Read(crate::platform::PlainFacts),
    /// Nothing: it was held, and a read reads it.
    Held,
}

/// One of a walk's `until`, resolved for the walk.
enum Until<'k, P: Apis> {
    Runtime(&'k RuntimeId),
    Node(Node<P>),
    /// A kept window's own object, fetched at its first comparison.
    Kept(WindowNode),
    /// A kept node released, or a window's object gone: met by nothing.
    Nothing,
}

/// The object one step above another, by the API of its window.
#[derive(Debug)]
pub(crate) enum Parent<P: Apis> {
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
pub(crate) enum Api {
    /// Plain calls to Windows alone.
    Plain,
    /// One of the two.
    Of(Backend),
}

/// The decision of a window's API before any call into its application
/// ([`api_of`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ApiChoice {
    /// Plain calls to Windows alone.
    Plain,
    /// One of the two.
    Of(Backend),
    /// Neither its class nor Core's verdict decides: a probe of its
    /// provider does ([`probed`]).
    Probe,
}

/// The API of `window`, in NVDA's order (`NVDAObjects/window/__init__.py`
/// 84 to 121): a hung window's is plain; then its class decides,
/// `by_class`; then Core's standing verdict on it among `verdicts`; and with
/// neither, a probe of it.
pub(crate) fn api_of(
    window: WindowHandle,
    hung: bool,
    by_class: Option<Backend>,
    verdicts: &[Verdict],
) -> ApiChoice {
    if hung {
        return ApiChoice::Plain;
    }
    if let Some(backend) = by_class {
        return ApiChoice::Of(backend);
    }
    let verdict = verdicts.iter().find(|verdict| verdict.window == window);
    verdict.map_or(ApiChoice::Probe, |verdict| ApiChoice::Of(verdict.backend))
}

/// The API a probe decides.
pub(crate) fn probed(answer: ProviderAnswer) -> Backend {
    answer.backend()
}

/// Whether NVDA uses the provider of a window of `class`
/// (`UIAHandler/__init__.py` 1344 to 1361): a list view's only from Windows
/// Forms, whose list views have no MSAA implementation.
pub(crate) fn provider_used(class: &str) -> bool {
    verbatim_window_classes::normalize(class) != "SysListView32"
        || class.starts_with("WindowsForms10.")
}

/// What a step into another window reaches ([`into_window`]), from an
/// object `O`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Into<O> {
    /// The window, read by plain calls.
    Plain,
    /// The object the step reached, in the window's API already.
    Reached(O),
    /// The window's own element.
    Element,
    /// Nothing: the listener's walk stops at a window read through MSAA.
    Stop,
    /// The window's client object, by the window's event ids.
    Client,
}

/// What a step into a window of API `api` reaches, from `reached`, the
/// object the step reached with the API it was read through, `None` for a
/// step by window: that object when it is in the window's API already, else
/// the window's own element, or its client object
/// (`NVDAObjects/IAccessible/__init__.py` 564 to 578, which gives it the
/// event ids it was made by). The listener's walk stops at a window read
/// through MSAA (ADR 0003, "A UI Automation focus read").
pub(crate) fn into_window<O>(
    api: Api,
    reached: Option<(Backend, O)>,
    stops_at_msaa: bool,
) -> Into<O> {
    match (api, reached) {
        (Api::Plain, _) => Into::Plain,
        (Api::Of(Backend::Uia), Some((Backend::Uia, object)))
        | (Api::Of(Backend::Msaa), Some((Backend::Msaa, object))) => Into::Reached(object),
        (Api::Of(Backend::Uia), _) => Into::Element,
        (Api::Of(Backend::Msaa), _) if stops_at_msaa => Into::Stop,
        (Api::Of(Backend::Msaa), _) => Into::Client,
    }
}

/// Whether a focus event's object's role is read for the list redirect:
/// only a child 0's decides it ([`names_a_list`]).
pub(crate) const fn list_role_read(ids: MsaaIds) -> bool {
    ids.child == 0
}

/// Whether a focus event on `ids` may be about a list's focused child
/// (`IAccessibleHandler/__init__.py` 740 to 742): one at child 0 whose role
/// is a list, or a client object of a window whose class contains
/// `SysListView32`. `role` is the object's, read when [`list_role_read`]
/// says; `class` its window's, `None` for a window gone.
pub(crate) fn names_a_list(ids: MsaaIds, role: Option<&Value>, class: Option<&str>) -> bool {
    let list = list_role_read(ids) && role == Some(&Value::I4(ROLE_LIST));
    let list_view =
        ids.object == objid::CLIENT && class.is_some_and(|class| class.contains("SysListView32"));
    list || list_view
}

/// A list's focused object, as its `accFocus` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Focused {
    /// The child id it is held at: an object of its own is held at child 0.
    pub(crate) child: i32,
    /// Its window, `None` when that read failed.
    pub(crate) window: Option<WindowHandle>,
}

/// The child a focus event on a list is redirected to: the one the list's
/// `accFocus` names, an integer child above 0 other than the event's, in the
/// event's window (`IAccessibleHandler/__init__.py` 744 to 757). A focus
/// that could not be read redirects nothing, as NVDA's bare `except` takes
/// it.
pub(crate) fn redirected(ids: MsaaIds, focused: Option<Focused>) -> Option<i32> {
    let focused = focused?;
    let here = focused.window == Some(ids.window);
    (here && focused.child > 0 && focused.child != ids.child).then_some(focused.child)
}

/// What a walk up found one step above its last node, `N`: the facts
/// [`walk_step`] decides by.
#[derive(Clone, Debug)]
pub(crate) enum Above<N> {
    /// A node, in a window served by `process`, which is plain for the
    /// desktop's.
    Node { node: N, process: ServedBy },
    /// Nothing: the top.
    Top,
    /// A window read through MSAA, at which the listener's walk stops,
    /// served by `process`.
    Msaa { at: WindowHandle, process: ServedBy },
    /// A hung window, read by plain calls, served by `process`.
    Plain { at: WindowHandle, process: ServedBy },
}

/// Whether a walk up takes the node above, or where it ends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum WalkStep<N> {
    /// It takes this node, and goes on from it.
    Take(N),
    /// It ends here.
    End(WalkEnd),
}

/// A walk up's next step, from a subject served by `from`, whose last node
/// taken (the subject, before any) is in `window`, of top-level window
/// `top`. NVDA's walk goes up every container to the top
/// (`nvda/source/api.py` 109 to 147); the rewrite's ends at the desktop, at
/// the edge of the subject's process, past which the window is the top or
/// the chain goes on by plain windows, at a hung window, and for the
/// listener's walk at a window read through MSAA, which the outpost goes on
/// from (ADR 0003, "A UI Automation focus read").
pub(crate) fn walk_step<N>(
    from: ServedBy,
    (window, top): (WindowHandle, WindowHandle),
    above: Above<N>,
) -> WalkStep<N> {
    let process = match &above {
        // The top, or the desktop's own node, whose window no program
        // serves.
        Above::Node {
            process: ServedBy::Plain,
            ..
        }
        | Above::Top => return WalkStep::End(WalkEnd::Top),
        Above::Node { process, .. }
        | Above::Msaa { process, .. }
        | Above::Plain { process, .. } => *process,
    };
    // A process that cannot be read is no known edge's: the walk ends there.
    let crossed = match from.same_process(process) {
        Same::Yes => false,
        Same::No | Same::Unknown => true,
    };
    if crossed {
        let end = if window == top {
            WalkEnd::Top
        } else {
            WalkEnd::ProcessBoundary
        };
        return WalkStep::End(end);
    }
    match above {
        Above::Node { node, .. } => WalkStep::Take(node),
        Above::Msaa { at, .. } => WalkStep::End(WalkEnd::Msaa(at)),
        Above::Plain { at, .. } => WalkStep::End(WalkEnd::PlainFrom(at)),
        Above::Top => WalkStep::End(WalkEnd::Top),
    }
}

/// Whether a walk that has taken `taken` nodes is at its `depth`. A depth
/// past what a list can hold is never reached.
pub(crate) fn depth_reached(taken: usize, depth: u32) -> bool {
    taken >= usize::try_from(depth).unwrap_or(usize::MAX)
}

/// Where a walk ends whose read of the parent of its last node failed, `None`
/// when it fails with the read: one that has taken a node, or whose last
/// node is below its top-level window, goes on from `parent`, the parent
/// window of the last node's window, as NVDA's chain goes on from the window
/// when an object's parent cannot be read; with no parent window, it has
/// none to go on from. Either end carries `why` the read had no answer.
/// `parent` is read only for a walk that goes on.
pub(crate) fn after_failed_parent(
    taken: usize,
    (window, top): (WindowHandle, WindowHandle),
    why: NoAnswer,
    parent: impl FnOnce() -> Option<WindowHandle>,
) -> Option<WalkEnd> {
    (taken > 0 || window != top).then(|| WalkEnd::ParentFailed {
        why,
        from: parent(),
    })
}

/// The view of the elements that are windows (NVDA's `windowTreeWalker`).
fn windows() -> Condition {
    let none = Condition::Property(uia::NATIVE_WINDOW, ConditionValue::I4(0));
    Condition::Not(Box::new(none))
}

/// The window at the top above another. The desktop has none above it, and is
/// its own top.
pub(crate) fn top<P: Windows>(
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
#[derive(serde::Serialize, Debug, Default)]
pub struct AnswerPrograms(BTreeMap<Pid, Option<Program>>);

impl AnswerPrograms {
    /// One that holds `program`, already read, as process `process`.
    #[must_use]
    pub fn seeded(process: Pid, program: Option<Program>) -> Self {
        Self(BTreeMap::from([(process, program)]))
    }

    /// Process `process`'s program, read from `platform` unless this answer
    /// has read it.
    fn program<P: Apis>(&mut self, platform: &mut Platform<P>, process: Pid) -> Option<Program> {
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
pub fn place<P: Apis>(
    platform: &mut Platform<P>,
    reads: &mut AnswerPrograms,
    handle: WindowHandle,
) -> Call<(NodeWindow, String)> {
    let facts = platform
        .window(handle)
        .ok_or(CallError::Gone(GoneBy::Check))?;
    let mut above = |which| top(platform, handle, which).ok_or(CallError::Gone(GoneBy::Check));
    let top_level = above(Ancestor::Root)?;
    let root_owner = above(Ancestor::RootOwner)?;
    let program = reads.program(platform, facts.program);
    // The desktop window is always NVDA's plain `Window`
    // (`NVDAObjects/window/__init__.py` 409 to 413).
    let process = served(platform, reads, facts.process);
    let process = if platform.desktop() == Some(handle) {
        ServedBy::Plain
    } else {
        process
    };
    let window = NodeWindow {
        handle,
        top_level,
        root_owner,
        process,
        program: program.map_or(ProgramOf::Unreadable, ProgramOf::Owner),
        thread: facts.thread,
    };
    Ok((window, facts.class))
}

/// The process `process` names as a message names it: unreadable when
/// Windows named none or it had ended.
pub(crate) fn served<P: Apis>(
    platform: &mut Platform<P>,
    reads: &mut AnswerPrograms,
    process: ServingProcess,
) -> ServedBy {
    let program = match process {
        ServingProcess::Process(pid) => reads.program(platform, pid),
        ServingProcess::UnreadConsole => None,
    };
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
pub fn nearest_window<P: Apis>(
    platform: &mut Platform<P>,
    element: &P::Element,
) -> Call<Option<WindowHandle>> {
    if let Some(own) = own_window(platform.api(), element) {
        return Ok(Some(own));
    }
    let cache = [uia::NATIVE_WINDOW];
    let above = platform.walk(element, TreeStep::Normalize, &windows(), &cache)?;
    Ok(above.and_then(|above| own_window(platform.api(), &above)))
}

/// Which interface a window is read through, `None` when its class does not
/// say and its provider must be asked for.
pub fn backend_by_class<P: Apis>(
    platform: &mut Platform<P>,
    window: WindowHandle,
) -> Option<Backend> {
    let class = platform.window(window)?.class;
    let root = platform.ancestor(window, Ancestor::Root)?;
    let root = platform.window(root)?.class;
    verbatim_window_classes::by_class(&class, &root, &UiaLists::DEFAULT)
}

/// Whether a window's provider is one NVDA uses: by the window's class
/// ([`provider_used`]), and for a console by its provider's text
/// ([`console_formatted`]).
fn usable<P: Apis>(platform: &mut Platform<P>, window: WindowHandle) -> bool {
    let Some(facts) = platform.window(window) else {
        return false;
    };
    if verbatim_window_classes::normalize(&facts.class) != CONSOLE_WINDOW_CLASS {
        return provider_used(&facts.class);
    }
    match platform.runs() {
        Runs::Outpost(_) => console_formatted(platform, window),
        // The listener makes no connection to an application
        // (`books/dev/src/explanation/design/focus.md`), which the check
        // needs, so it counts a console's provider unchecked: every console
        // of Windows 11 reports its formatting, so the two agree there.
        Runs::Listener => true,
    }
}

/// The automation id of a console's text area.
const AUTOMATION_ID_TEXT_AREA: &str = "Text Area";

/// `UIA_FontNameAttributeId`.
const FONT_NAME: UiaAttributeId = UiaAttributeId(40005);

/// Whether a console's UI Automation provider is complete enough to read it
/// by, NVDA's default `winConsoleImplementation` (`UIAHandler/utils.py`
/// 337 to 396): its text area shows one visible range, whose font name is a
/// string, a console that reports its formatting. Any miss is an older
/// console, read through MSAA, as NVDA's exception handler answers.
fn console_formatted<P: Apis>(platform: &mut Platform<P>, window: WindowHandle) -> bool {
    let formatted = |platform: &mut Platform<P>| -> Call<bool> {
        let console = platform.window_element(window, &[])?;
        let text_area = Condition::Property(
            uia::AUTOMATION_ID,
            ConditionValue::Text(Utf16::from(AUTOMATION_ID_TEXT_AREA)),
        );
        let Some(area) = platform.walk(&console, TreeStep::FirstChild, &text_area, &[])? else {
            return Ok(false);
        };
        // A text area with no text pattern is no formatted console.
        let Some(ranges) = platform.visible(&area)? else {
            return Ok(false);
        };
        let [range] = ranges.as_slice() else {
            return Ok(false);
        };
        Ok(matches!(
            platform.attribute(range, FONT_NAME)?,
            Value::Text(_)
        ))
    };
    match formatted(platform) {
        Ok(formatted) => formatted,
        Err(error) => {
            tracing::debug!(
                window = window.get(),
                ?error,
                "a console's text could not be read, so it is read through MSAA, as NVDA does"
            );
            false
        }
    }
}

/// A provider probe of `window`, timed from its start: one call into its
/// application, which a busy one does not answer in time. A provider NVDA
/// does not use is none.
///
/// # Errors
///
/// When the window has gone, or the call is refused.
pub fn probe<P: Apis>(platform: &mut Platform<P>, window: WindowHandle) -> Call<Probe> {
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
        thread: platform
            .window(window)
            .ok_or(CallError::Gone(GoneBy::Check))?
            .thread,
        answer,
        began_us,
    })
}

/// Finds the objects steps name.
pub(crate) struct Finder<'a, P: Apis> {
    pub(crate) platform: &'a mut Platform<P>,
    /// The programs its answer has read.
    pub(crate) reads: &'a mut AnswerPrograms,
    pub(crate) arena: &'a Arena<P>,
    pub(crate) names: &'a Names<P::Element>,
}

impl<P: Apis> Finder<'_, P> {
    /// An object in its nearest window.
    pub(crate) fn node(&mut self, object: Object<P>) -> Call<Node<P>> {
        let window = match &object {
            Object::Uia(element) => nearest_window(self.platform, element)?,
            Object::Msaa(object) => Some(self.platform.object_window(object)?),
        };
        // An object with no window is one the application cannot place.
        self.node_in(
            object,
            window.ok_or(CallError::Failed(AppFailure::Unreadable))?,
        )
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
        // A process that cannot be read now or then is not known the same.
        let same = match window.process.same_process(was.process) {
            Same::Yes => window.thread == was.thread && now == class,
            Same::No | Same::Unknown => false,
        };
        if same {
            Ok(())
        } else {
            Err(CallError::Gone(GoneBy::Check))
        }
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
            Redirect::FocusChain => object = self.focus_chain(object),
        }
        self.node(Object::Msaa(object))
    }

    /// NVDA's `accFocus` loop of `objectWithFocus`
    /// (`NVDAObjects/IAccessible/__init__.py` 549 to 557): each object's
    /// focused object is taken until one names nothing or itself, compared
    /// as NVDA compares its `(IAccessible, childID)` pairs: the same COM
    /// object with the same child id. One already taken earlier also ends
    /// it, where NVDA's loop, comparing only with the last, would not end.
    /// A failed read ends the chain, as NVDA's `accFocus` answers nothing.
    fn focus_chain(&mut self, mut object: MsaaObject<P>) -> MsaaObject<P> {
        let mut taken = vec![object.clone()];
        loop {
            let focus = or_none(self.platform.object_focus(&object), "an accFocus read").flatten();
            let Some(focus) = focus else {
                return object;
            };
            if taken.iter().any(|was| self.is_pair(was, &focus)) {
                return object;
            }
            taken.push(focus.clone());
            object = focus;
        }
    }

    /// Whether two objects are one `(IAccessible, childID)` pair, as
    /// comtypes compares NVDA's: one COM object, held by one child id.
    fn is_pair(&mut self, one: &MsaaObject<P>, other: &MsaaObject<P>) -> bool {
        self.platform.same_object(one, other)
            && self.platform.object_ids(one).held_child
                == self.platform.object_ids(other).held_child
    }

    /// The focused child a focus event on a list is taken to be about
    /// ([`names_a_list`], [`redirected`]). A failed read is no role, and a
    /// failed focus read redirects nothing.
    fn list_child(&mut self, ids: MsaaIds, object: &MsaaObject<P>) -> Option<i32> {
        let role = list_role_read(ids)
            .then(|| {
                or_none(
                    self.platform.field(object, Field::Role),
                    "a list's role read",
                )
            })
            .flatten();
        let class = self.platform.window(ids.window).map(|facts| facts.class);
        if !names_a_list(ids, role.as_ref(), class.as_deref()) {
            return None;
        }
        let focus = or_none(self.platform.object_focus(object), "a list's focus read").flatten();
        let focused = focus.map(|focus| Focused {
            // A child by its id is held by the list's own object; an
            // object of its own is held at child 0.
            child: self.platform.object_ids(&focus).held_child,
            window: or_none(
                self.platform.object_window(&focus),
                "a list child's window read",
            ),
        });
        redirected(ids, focused)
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

    /// A window's own element; not there when no window has its handle.
    pub(crate) fn uia_window(&mut self, window: WindowHandle) -> Call<Node<P>> {
        self.platform
            .window(window)
            .ok_or(CallError::Gone(GoneBy::Check))?;
        let element = self
            .platform
            .window_element(window, &[uia::NATIVE_WINDOW])?;
        self.node_in(Object::Uia(element), window)
    }

    /// A window's own MSAA object, not fetched until a step needs it; not
    /// there when no window has its handle.
    pub(crate) fn msaa_window(&mut self, window: WindowHandle) -> Call<WindowNode> {
        self.platform
            .window(window)
            .ok_or(CallError::Gone(GoneBy::Check))?;
        let (window, class) = place(self.platform, self.reads, window)?;
        Ok(WindowNode { window, class })
    }

    /// `window` as NVDA's plain `Window`: its place, served by no program;
    /// not there when no window has its handle.
    pub(crate) fn plain(&mut self, window: WindowHandle) -> Call<(NodeWindow, PlainNow)> {
        match self.platform.plain(window) {
            PlainRead::Gone => Err(CallError::Gone(GoneBy::Check)),
            PlainRead::Found(facts) => {
                let (window, _class) = place(self.platform, self.reads, window)?;
                let window = NodeWindow {
                    process: ServedBy::Plain,
                    ..window
                };
                Ok((window, PlainNow::Read(facts)))
            }
        }
    }

    /// A plain window's ancestors: by `GetAncestor(GA_PARENT)` alone, as
    /// `Window._get_parent` (`NVDAObjects/window/__init__.py` 287 to 293),
    /// with no probe. None or the desktop above ends the walk at the top;
    /// any other window goes on from it by plain windows.
    pub(crate) fn plain_end(&mut self, window: WindowHandle) -> WalkEnd {
        match self.platform.ancestor(window, Ancestor::Parent) {
            None => WalkEnd::Top,
            Some(parent) if self.platform.desktop() == Some(parent) => WalkEnd::Top,
            Some(parent) => WalkEnd::PlainFrom(parent),
        }
    }

    /// An element's runtime id, `None` for one with none.
    pub(crate) fn runtime_id(&mut self, object: &Object<P>) -> Option<ElementKey> {
        match object {
            Object::Uia(element) => or_none(self.platform.runtime_id(element), "a runtime id read"),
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
        cache: &[UiaPropertyId],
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
                    Relation::FirstChild => TreeStep::FirstChild,
                    Relation::LastChild => TreeStep::LastChild,
                    Relation::NextSibling => TreeStep::Next,
                    Relation::PreviousSibling => TreeStep::Previous,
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
                // A sibling or child that is its own window's root changes
                // API as the parent does: NVDA's `correctAPIForRelation`
                // (`NVDAObjects/UIA/__init__.py` 2130 to 2134, on 2156 to
                // 2233).
                if let Some(to) = &to
                    && let Some(window) = own_window(self.platform.api(), to)
                    && window != node.window.handle
                {
                    let reached = Some(Object::Uia(to.clone()));
                    return Ok(match self.in_window(window, reached, crossing, cache)? {
                        Parent::Node(node) => vec![node],
                        // TODO(port): a plain or MSAA window reached by a
                        // relation (NVDA's `Window` or `IAccessible` of it),
                        // once a relation answers one; none is read here.
                        Parent::Top | Parent::Msaa(_) | Parent::Plain(_) => Vec::new(),
                    });
                }
                to.map(Object::Uia)
            }
            Object::Msaa(object) => {
                return self.msaa_related(node, object, relation, crossing, cache);
            }
        };
        found
            .map(|object| self.node(object))
            .transpose()
            .map(|node| node.into_iter().collect())
    }

    /// The MSAA object one step from `object`, `node`'s: NVDA's
    /// `IAccessible` `next`, `previous`, `firstChild` and `lastChild`
    /// (`NVDAObjects/IAccessible/__init__.py` 1263 to 1369), one
    /// `accNavigate` from its child id, then for a child at child 0 alone
    /// `AccessibleChildren`'s first or last, each child id checked as
    /// NVDA's, and an object of another window in that window's API, as
    /// `correctAPIForRelation` gives it (`NVDAObjects/window/__init__.py`
    /// 319 to 330).
    // TODO(port): a window's own object steps by NVDA's usable windows
    // (`NVDAObjects/IAccessible/__init__.py` 2330 to 2335,
    // `NVDAObjects/window/__init__.py` 255 to 285), and its children by
    // `_get_children`'s window rule (1394 to 1419).
    fn msaa_related(
        &mut self,
        node: &Node<P>,
        object: &MsaaObject<P>,
        relation: Relation,
        crossing: &mut Crossing<'_>,
        cache: &[UiaPropertyId],
    ) -> Call<Vec<Node<P>>> {
        let direction = match relation {
            Relation::NextSibling => NavDir::Next,
            Relation::PreviousSibling => NavDir::Previous,
            Relation::FirstChild => NavDir::FirstChild,
            Relation::LastChild => NavDir::LastChild,
            Relation::Parent | Relation::ControllerFor | Relation::FirstSelectedItem => {
                return Ok(Vec::new());
            }
        };
        let child = self.platform.object_ids(object).held_child;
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
            Stepped::Nothing => return Ok(Vec::new()),
            Stepped::Child(to) => {
                // NVDA's sanity check of the child id (1273 to 1283, 1295
                // to 1305, 1320 to 1328, 1348 to 1356).
                let kept = match direction {
                    NavDir::Next => child > 0 && to > child,
                    NavDir::Previous => child > 1 && to < child,
                    NavDir::FirstChild | NavDir::LastChild => child == 0 && to > 0,
                };
                if !kept {
                    return Ok(Vec::new());
                }
                let to = self.platform.object_child(object, to);
                return Ok(vec![self.node_in(Object::Msaa(to), node.window.handle)?]);
            }
            Stepped::Object(reached) => reached,
        };
        let window = self.platform.object_window(&reached)?;
        // A child is kept only in a window at or below the object's, or
        // when the object is the desktop window's (1329 to 1333).
        if matches!(direction, NavDir::FirstChild | NavDir::LastChild)
            && self.platform.desktop() != Some(node.window.handle)
            && !self.descends(window, node.window.handle)
        {
            return Ok(Vec::new());
        }
        if window == node.window.handle {
            return Ok(vec![self.node_in(Object::Msaa(reached), window)?]);
        }
        Ok(
            match self.in_window(window, Some(Object::Msaa(reached)), crossing, cache)? {
                Parent::Node(node) => vec![node],
                // TODO(port): a plain or MSAA window reached by a relation,
                // as the element's arm notes; none is read here.
                Parent::Top | Parent::Msaa(_) | Parent::Plain(_) => Vec::new(),
            },
        )
    }

    /// Whether `window` is `above` or a window below it: NVDA's
    /// `isDescendantWindow`, by `GA_PARENT` up from `window`.
    pub(crate) fn descends(&mut self, window: WindowHandle, above: WindowHandle) -> bool {
        let mut at = Some(window);
        while let Some(current) = at {
            if current == above {
                return true;
            }
            at = self.platform.ancestor(current, Ancestor::Parent);
        }
        false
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
                match own_window(self.platform.api(), &above) {
                    Some(window) if window != node.window.handle => {
                        self.in_window(window, Some(Object::Uia(above)), crossing, cache)
                    }
                    _ => Ok(Parent::Node(self.node(Object::Uia(above))?)),
                }
            }
            Object::Msaa(object) => {
                // A simple child's parent is its object at child 0, made
                // with no call (`NVDAObjects/IAccessible/__init__.py` 1230
                // to 1240).
                if self.platform.object_ids(object).held_child > 0 {
                    let whole = self.platform.object_child(object, 0);
                    return Ok(Parent::Node(
                        self.node_in(Object::Msaa(whole), node.window.handle)?,
                    ));
                }
                // A window's object, and an object whose `accParent` gives
                // none, go up by window: NVDA's `super().parent` (1260 and
                // 1261, `NVDAObjects/window/__init__.py` 287 to 293).
                let above = if self.is_window_object(object) {
                    None
                } else {
                    self.platform.object_parent(object)?
                };
                let Some(above) = above else {
                    let parent = self.platform.ancestor(node.window.handle, Ancestor::Parent);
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
                .object_address(child)
                .filter(|ids| ids.object == objid::WINDOW && ids.child == 0)
                .and_then(|ids| ids.window)
                .filter(|window| *window != subject)
                .map(|window| (window, None)),
            Object::Uia(element) => match own_window(self.platform.api(), element) {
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
                tracing::debug!(
                    ?window,
                    "a walk down's child window reads no object: left out"
                );
                None
            }
            // No child is the desktop; were one, it would end the walk there.
            Parent::Top => {
                tracing::debug!(?window, "a walk down's child is the desktop: left out");
                None
            }
        })
    }

    /// Whether an MSAA object is a window's own object, NVDA's `WindowRoot`:
    /// the window role at the window's object id and child 0
    /// (`NVDAObjects/IAccessible/__init__.py` 752 to 754).
    fn is_window_object(&mut self, object: &MsaaObject<P>) -> bool {
        let at_window = self
            .platform
            .object_address(object)
            .is_some_and(|ids| ids.object == objid::WINDOW && ids.child == 0);
        at_window
            && or_none(
                self.platform.field(object, Field::Role),
                "a window object's role read",
            ) == Some(Value::I4(ROLE_WINDOW))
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
        if self.platform.desktop() == Some(window) {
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
        let hung = self.platform.hung(window);
        // A hung window's API is plain whatever its class, so its class is
        // not read.
        let by_class = if hung {
            None
        } else {
            backend_by_class(self.platform, window)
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

    /// A node's ancestors, nearest first, and where the walk ended: the
    /// node itself first when `include_subject` says so. A walk up ends at a
    /// known one, the desktop, the edge of the node's process, a hung window,
    /// or for the listener's, a window read through MSAA.
    pub(crate) fn ancestors(
        &mut self,
        from: &Node<P>,
        (until, depth, include_subject): (&[Known], u32, bool),
        crossing: &mut Crossing<'_>,
        cache: &[UiaPropertyId],
    ) -> Call<(Vec<Node<P>>, WalkEnd)> {
        let mut until = self.until(until)?;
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
            if depth_reached(above.len(), depth) {
                return Ok((above, WalkEnd::PlainFrom(window)));
            }
            let last = last.clone();
            let next = match self.parent(&last, crossing, cache) {
                Ok(next) => next,
                Err(error) => {
                    // A refused read stops the run. Any other ends the walk,
                    // which then takes it, so logs it; with nothing walked
                    // and no window above, the walk fails with it, and its
                    // step's outcome logs it.
                    let Ok(why) = error.sendable() else {
                        return Err(error);
                    };
                    let parent = || self.platform.ancestor(window, Ancestor::Parent);
                    let Some(end) = after_failed_parent(above.len(), (window, top), why, parent)
                    else {
                        return Err(error);
                    };
                    error.log_taken("a walk's parent read ends the walk");
                    return Ok((above, end));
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
                    process: self.served_at(at),
                },
                Parent::Plain(at) => Above::Plain {
                    at,
                    process: self.served_at(at),
                },
            };
            let next = match walk_step(from.window.process, (window, top), next) {
                WalkStep::Take(next) => next,
                WalkStep::End(end) => return Ok((above, end)),
            };
            if let Some(met) = self.met(&next, &mut until)? {
                return Ok((above, WalkEnd::Met(met)));
            }
            above.push(next);
        }
    }

    /// The process that serves a window, as a message names it.
    fn served_at(&mut self, window: WindowHandle) -> ServedBy {
        match self.platform.window(window) {
            Some(facts) => served(self.platform, self.reads, facts.process),
            // A window gone names no process.
            None => ServedBy::Unreadable,
        }
    }

    /// A walk's `until`, each kept node taken from the arena once before
    /// the walk. A kept window's object is fetched only when a comparison
    /// first needs it ([`Self::met`]), so a walk that ends earlier fetches
    /// none.
    ///
    /// # Errors
    ///
    /// [`CallError::Defect`] for a node Core names that the worker holds as
    /// another kind.
    fn until<'k>(&mut self, until: &'k [Known]) -> Call<Vec<Until<'k, P>>> {
        until
            .iter()
            .map(|known| match known {
                Known::Runtime(id) => Ok(Until::Runtime(id)),
                Known::Node(known) => match self.arena.node(known, self.names) {
                    Ok(HeldObject::Node(known)) => Ok(Until::Node(known)),
                    Ok(HeldObject::Window(known)) => Ok(Until::Kept(known)),
                    // A plain node is the end of a walk's chain by windows,
                    // which no node of an application meets.
                    Ok(HeldObject::Plain(_)) | Err(NotHeld::Released) => Ok(Until::Nothing),
                    Err(NotHeld::WrongKind) => Err(CallError::Defect),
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
        for (place, known) in (0..).zip(until.iter_mut()) {
            let met = match known {
                Until::Runtime(id) => runtime_id.as_ref().map(ElementKey::runtime_id) == Some(*id),
                Until::Node(known) => self.same(node, known)?,
                Until::Kept(window) => match self.client(window) {
                    Ok(fetched) => {
                        let met = self.same(node, &fetched)?;
                        *known = Until::Node(fetched);
                        met
                    }
                    Err(CallError::Gone(_)) => {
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
            (Object::Msaa(one), Object::Msaa(other)) => self.equal(one, other),
            (Object::Uia(_), Object::Msaa(_)) | (Object::Msaa(_), Object::Uia(_)) => Ok(false),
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
    ///
    /// # Errors
    ///
    /// A window read's: NVDA's window handle is fixed as its object is made
    /// and never fails, so two failed reads are never one window.
    fn equal(&mut self, one: &MsaaObject<P>, other: &MsaaObject<P>) -> Call<bool> {
        let (ids, others) = (
            self.platform.object_ids(one),
            self.platform.object_ids(other),
        );
        if ids.held_child != others.held_child {
            return Ok(false);
        }
        if self.platform.same_object(one, other) {
            return Ok(true);
        }
        if !events_agree(ids, others) {
            return Ok(false);
        }
        let window = self.platform.object_window(one)?;
        Ok(window == self.platform.object_window(other)?
            && self.platform.object_identity(one) == self.platform.object_identity(other)
            // A field that cannot be read is one NVDA's object lacks.
            && [Field::Location, Field::Role, Field::Name]
                .into_iter()
                .all(|field| {
                    let taken = "an MSAA field compared for sameness";
                    or_none(self.platform.field(one, field), taken)
                        == or_none(self.platform.field(other, field), taken)
                }))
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
    use verbatim_model::objects::{EventIds, HeldIds};

    use super::events_agree;

    /// An event's child id is not compared with an object that came with no
    /// event, whose own child id it may differ from once normalised.
    #[test]
    fn event_ids_are_compared_only_when_both_objects_have_them() {
        let event = |child| EventIds {
            window: Some(WindowHandle::of::<5>()),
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
        // NVDA compares a window of 0 as any other, 0 with 0.
        let at_window_0 = |child| EventIds {
            window: None,
            ..event(child)
        };
        let windowless = held(Some(at_window_0(3)));
        assert!(events_agree(windowless, windowless));
        assert!(!events_agree(windowless, held(Some(at_window_0(4)))));
        assert!(!events_agree(windowless, held(Some(event(3)))));
    }
}

/// The decisions a walk and a focus event's read make, fed their facts.
#[cfg(test)]
mod decision_tests {
    use verbatim_model::objects::{MsaaIds, ProviderAnswer};
    use verbatim_model::{Backend, Pid, WindowHandle};
    use verbatim_protocol::peer::batch::{Verdict, WalkEnd};
    use verbatim_protocol::peer::{AppFailure, NoAnswer, ProcessKey, ProcessRun, ServedBy};

    use super::{
        Above, Api, ApiChoice, Focused, Into, WalkStep, after_failed_parent, api_of, depth_reached,
        into_window, names_a_list, probed, provider_used, redirected, walk_step,
    };
    use crate::platform::Value;

    /// A console's provider is used only when its text area shows one
    /// visible range whose font name is a string, NVDA's formatted console
    /// (`UIAHandler/utils.py` 337 to 396); any other answer, a miss
    /// included, reads it through MSAA. The listener, which makes no
    /// connection, counts it unchecked.
    #[test]
    fn a_consoles_provider_is_used_only_when_it_reports_formatting() {
        use verbatim_model::ThreadId;
        use verbatim_model::window::ServingProcess;
        use verbatim_protocol::peer::Time;
        use verbatim_windows_calls::api::uia::{ConditionValue, TreeStep};
        use verbatim_windows_calls::utf16::Utf16;

        use super::{AUTOMATION_ID_TEXT_AREA, FONT_NAME, probe};
        use crate::platform::{CallError, Condition, GoneBy, Style, WindowFacts};
        use crate::scripted::{Scripted, el, scripted, scripted_listener};

        let console = WindowHandle::of::<40>();
        let facts = Some(WindowFacts {
            class: "ConsoleWindowClass".to_owned(),
            process: ServingProcess::Process(Pid::of::<70>()),
            program: Pid::of::<71>(),
            thread: ThreadId::new(72).expect("a thread"),
            visible: true,
            topmost: false,
            style: Style(0),
        });
        let world = |platform: &mut Scripted| {
            let script = platform.world();
            script.now(Time(0));
            script.provider(console, Ok::<_, CallError>(ProviderAnswer::Provider));
            script.window(console, facts.clone());
        };
        let text_area = Condition::Property(
            crate::values::uia::AUTOMATION_ID,
            ConditionValue::Text(Utf16::from(AUTOMATION_ID_TEXT_AREA)),
        );
        let reads_text = |platform: &mut Scripted, ranges: Vec<&'static str>, font: Value| {
            let script = platform.world();
            script.window_element(console, &[], Ok::<_, CallError>(el("console")));
            let area = Ok::<_, CallError>(Some(el("text area")));
            script.walk(el("console"), TreeStep::FirstChild, &text_area, &[], area);
            let ranges = ranges.into_iter().map(el).collect::<Vec<_>>();
            script.visible(el("text area"), Ok::<_, CallError>(Some(ranges)));
            script.attribute(el("range"), FONT_NAME, Ok::<_, CallError>(font));
        };
        let answer = |platform: &mut Scripted| probe(platform, console).expect("a probe").answer;

        let mut formatted = scripted();
        world(&mut formatted);
        reads_text(
            &mut formatted,
            vec!["range"],
            Value::Text("Consolas".to_owned()),
        );
        assert_eq!(answer(&mut formatted), ProviderAnswer::Provider);

        let mut unformatted = scripted();
        world(&mut unformatted);
        reads_text(&mut unformatted, vec!["range"], Value::Absent);
        assert_eq!(answer(&mut unformatted), ProviderAnswer::NoProvider);

        let mut two_ranges = scripted();
        world(&mut two_ranges);
        let script = two_ranges.world();
        script.window_element(console, &[], Ok::<_, CallError>(el("console")));
        let area = Ok::<_, CallError>(Some(el("text area")));
        script.walk(el("console"), TreeStep::FirstChild, &text_area, &[], area);
        let ranges = Some(vec![el("range"), el("other range")]);
        script.visible(el("text area"), Ok::<_, CallError>(ranges));
        assert_eq!(answer(&mut two_ranges), ProviderAnswer::NoProvider);

        let mut unreadable = scripted();
        world(&mut unreadable);
        let gone =
            Err::<verbatim_windows_calls::object::ObjectId, _>(CallError::Gone(GoneBy::Check));
        unreadable.world().window_element(console, &[], gone);
        assert_eq!(answer(&mut unreadable), ProviderAnswer::NoProvider);

        let mut listener = scripted_listener();
        world(&mut listener);
        assert_eq!(answer(&mut listener), ProviderAnswer::Provider);
    }

    const WINDOW: WindowHandle = WindowHandle::of::<22>();
    const OTHER: WindowHandle = WindowHandle::of::<23>();

    const fn verdict(window: WindowHandle, backend: Backend) -> Verdict {
        Verdict { window, backend }
    }

    /// A hung window is read by plain calls whatever its class or Core's
    /// verdict says, and is not probed: NVDA returns before any API class
    /// once `isHungAppWindow` is true (`nvda/source/NVDAObjects/window/__init__.py`
    /// 97 to 98).
    #[test]
    fn a_hung_window_is_read_plain_whatever_else_is_known() {
        let sent = [verdict(WINDOW, Backend::Uia)];
        assert_eq!(
            api_of(WINDOW, true, Some(Backend::Uia), &sent),
            ApiChoice::Plain
        );
        assert_eq!(api_of(WINDOW, true, None, &[]), ApiChoice::Plain);
    }

    /// A window's class decides before Core's verdict on it: NVDA's
    /// `isUIAWindow` judges the class lists before its cached answer and
    /// its probe (`nvda/source/NVDAObjects/window/__init__.py` 113 to 116,
    /// `nvda/source/UIAHandler/__init__.py` 1344 to 1361).
    #[test]
    fn a_windows_class_decides_before_a_verdict() {
        let sent = [verdict(WINDOW, Backend::Msaa)];
        let by_class = Some(Backend::Uia);
        assert_eq!(
            api_of(WINDOW, false, by_class, &sent),
            ApiChoice::Of(Backend::Uia)
        );
    }

    /// Core's verdict on the window decides when its class does not; a
    /// verdict on another window decides nothing, and with none the window
    /// is probed, as NVDA asks `UiaHasServerSideProvider` when its cache has
    /// no answer (`nvda/source/UIAHandler/__init__.py` 1344 to 1361).
    #[test]
    fn a_verdict_on_the_window_decides_before_a_probe() {
        let sent = [verdict(OTHER, Backend::Msaa), verdict(WINDOW, Backend::Uia)];
        assert_eq!(
            api_of(WINDOW, false, None, &sent),
            ApiChoice::Of(Backend::Uia)
        );
        let elsewhere = [verdict(OTHER, Backend::Uia)];
        assert_eq!(api_of(WINDOW, false, None, &elsewhere), ApiChoice::Probe);
        assert_eq!(api_of(WINDOW, false, None, &[]), ApiChoice::Probe);
    }

    /// A probe that found a provider reads the window through UI
    /// Automation; one that found none, timed out or failed reads it
    /// through MSAA, as NVDA's helper answers "no provider" on a cancelled
    /// or failed call (`docs/parity/backends.md`, "The UIA provider
    /// probe").
    #[test]
    fn a_probe_decides_ui_automation_only_for_a_provider() {
        assert_eq!(probed(ProviderAnswer::Provider), Backend::Uia);
        for answer in [
            ProviderAnswer::NoProvider,
            ProviderAnswer::TimedOut,
            ProviderAnswer::Failed,
        ] {
            assert_eq!(probed(answer), Backend::Msaa, "{answer:?}");
        }
    }

    /// A list view's provider is used only from Windows Forms, whose list
    /// views have no MSAA implementation
    /// (`nvda/source/UIAHandler/__init__.py` 1349 to 1359); any other
    /// class's provider is used.
    #[test]
    fn a_list_views_provider_is_used_only_from_windows_forms() {
        assert!(!provider_used("SysListView32"));
        assert!(provider_used("WindowsForms10.SysListView32.app.0.1"));
        assert!(provider_used("RichEditD2DPT"));
    }

    /// A step into a window keeps the object it reached when that is in the
    /// window's API, and otherwise takes the window's own element or its
    /// client object (`nvda/source/NVDAObjects/IAccessible/__init__.py`
    /// 564 to 578); a hung window is read plain, and the listener's walk
    /// stops at a window read through MSAA (ADR 0003, "A UI Automation
    /// focus read").
    #[test]
    fn a_step_into_a_window_reaches_its_apis_object() {
        let uia = Api::Of(Backend::Uia);
        let msaa = Api::Of(Backend::Msaa);
        let cases = [
            (Api::Plain, Some((Backend::Uia, 1)), false, Into::Plain),
            (uia, Some((Backend::Uia, 1)), false, Into::Reached(1)),
            (msaa, Some((Backend::Msaa, 1)), true, Into::Reached(1)),
            (uia, Some((Backend::Msaa, 1)), false, Into::Element),
            (uia, None, true, Into::Element),
            (msaa, Some((Backend::Uia, 1)), false, Into::Client),
            (msaa, None, false, Into::Client),
            (msaa, Some((Backend::Uia, 1)), true, Into::Stop),
            (msaa, None, true, Into::Stop),
        ];
        for (api, reached, stops, into) in cases {
            assert_eq!(
                into_window(api, reached, stops),
                into,
                "{api:?} {reached:?} {stops}"
            );
        }
    }

    const fn ids(object: i32, child: i32) -> MsaaIds {
        MsaaIds {
            window: WINDOW,
            object,
            child,
        }
    }

    /// `ROLE_SYSTEM_LIST`.
    const LIST: Value = Value::I4(33);

    /// A focus event at child 0 of an object whose role is a list, or on
    /// the client object of a window whose class holds `SysListView32`, may
    /// be about its focused child; any other may not
    /// (`nvda/source/IAccessibleHandler/__init__.py` 741 to 743).
    #[test]
    fn a_focus_on_a_list_or_a_list_views_client_may_be_redirected() {
        let cases = [
            (ids(-4, 0), Some(&LIST), Some("Static"), true),
            (ids(3, 0), Some(&LIST), None, true),
            // The role is not a list's, or is of a child.
            (ids(3, 0), Some(&Value::I4(34)), Some("Static"), false),
            (ids(3, 0), None, Some("Static"), false),
            (ids(3, 2), Some(&LIST), Some("Static"), false),
            // A list view's client, at any child.
            (ids(-4, 2), None, Some("SysListView32"), true),
            (
                ids(-4, 0),
                None,
                Some("WindowsForms10.SysListView32.app"),
                true,
            ),
            // A list view's object other than its client.
            (ids(0, 0), None, Some("SysListView32"), false),
            (ids(-4, 0), None, None, false),
        ];
        for (ids, role, class, list) in cases {
            assert_eq!(
                names_a_list(ids, role, class),
                list,
                "{ids:?} {role:?} {class:?}"
            );
        }
    }

    /// A list's focus redirects the event to an integer child above 0
    /// other than the event's, as NVDA builds its `realObj`; an object of
    /// its own (child 0), the event's own child, a focus in another window
    /// or one that could not be read redirect nothing
    /// (`nvda/source/IAccessibleHandler/__init__.py` 744 to 757).
    #[test]
    fn a_lists_focused_child_redirects_the_event() {
        let focused = |child, window| Some(Focused { child, window });
        let here = Some(WINDOW);
        assert_eq!(redirected(ids(-4, 0), focused(1, here)), Some(1));
        assert_eq!(redirected(ids(-4, 2), focused(1, here)), Some(1));
        assert_eq!(redirected(ids(-4, 0), focused(0, here)), None);
        assert_eq!(redirected(ids(-4, 1), focused(1, here)), None);
        assert_eq!(redirected(ids(-4, 0), focused(1, Some(OTHER))), None);
        assert_eq!(redirected(ids(-4, 0), focused(1, None)), None);
        assert_eq!(redirected(ids(-4, 0), None), None);
    }

    const NOTEPAD: ServedBy = ServedBy::Process(ProcessKey::Run(ProcessRun {
        pid: Pid::of::<8120>(),
        created: 1,
    }));
    const HOST: ServedBy = ServedBy::Process(ProcessKey::Run(ProcessRun {
        pid: Pid::of::<7000>(),
        created: 1,
    }));
    const TOP: WindowHandle = WindowHandle::of::<30>();
    const CHILD: WindowHandle = WindowHandle::of::<31>();

    const fn node(process: ServedBy) -> Above<&'static str> {
        Above::Node {
            node: "above",
            process,
        }
    }

    /// A walk takes each container of its own process, as NVDA's walk up
    /// the focus's containers does (`nvda/source/api.py` 109 to 147), and
    /// ends at the top and at the desktop, which NVDA reaches as its last
    /// container.
    #[test]
    fn a_walk_takes_its_processs_containers_to_the_top() {
        let step = |above| walk_step(NOTEPAD, (CHILD, TOP), above);
        assert_eq!(step(node(NOTEPAD)), WalkStep::Take("above"));
        assert_eq!(step(node(ServedBy::Plain)), WalkStep::End(WalkEnd::Top));
        assert_eq!(step(Above::Top), WalkStep::End(WalkEnd::Top));
    }

    /// A walk ends at the edge of its subject's process: past a top-level
    /// window the top, and below one a boundary the chain goes on from by
    /// plain windows (ADR 0003, "A UI Automation focus read"); a node of
    /// another process, or of one not known to be its own, is not taken.
    #[test]
    fn a_walk_ends_at_the_edge_of_its_process() {
        let from_top = walk_step(NOTEPAD, (TOP, TOP), node(HOST));
        assert_eq!(from_top, WalkStep::End(WalkEnd::Top));
        let from_child = walk_step(NOTEPAD, (CHILD, TOP), node(HOST));
        assert_eq!(from_child, WalkStep::End(WalkEnd::ProcessBoundary));
        let unread = walk_step(NOTEPAD, (CHILD, TOP), node(ServedBy::Unreadable));
        assert_eq!(unread, WalkStep::End(WalkEnd::ProcessBoundary));
        // Two processes that cannot be read are not known to be one.
        let unread = ServedBy::Unreadable;
        let both_unread = walk_step(unread, (CHILD, TOP), node(unread));
        assert_eq!(both_unread, WalkStep::End(WalkEnd::ProcessBoundary));
        let plain = Above::Plain {
            at: OTHER,
            process: HOST,
        };
        let crossed = walk_step(NOTEPAD, (CHILD, TOP), plain);
        assert_eq!(crossed, WalkStep::<&str>::End(WalkEnd::ProcessBoundary));
    }

    /// Within its process, a walk ends at a hung window, which the chain
    /// goes on from by plain calls, as NVDA reads a hung window as a plain
    /// window (`nvda/source/NVDAObjects/window/__init__.py` 97 to 98), and
    /// the listener's at a window read through MSAA, which the outpost goes
    /// on from (ADR 0003, "A UI Automation focus read").
    #[test]
    fn a_walk_ends_at_a_hung_window_and_the_listeners_at_an_msaa_one() {
        let plain = Above::Plain {
            at: OTHER,
            process: NOTEPAD,
        };
        let hung = walk_step(NOTEPAD, (CHILD, TOP), plain);
        assert_eq!(hung, WalkStep::<&str>::End(WalkEnd::PlainFrom(OTHER)));
        let msaa = Above::Msaa {
            at: OTHER,
            process: NOTEPAD,
        };
        let stopped = walk_step(NOTEPAD, (CHILD, TOP), msaa);
        assert_eq!(stopped, WalkStep::<&str>::End(WalkEnd::Msaa(OTHER)));
    }

    /// A walk is at its depth once it has taken that many nodes.
    #[test]
    fn a_walk_is_at_its_depth_once_it_has_taken_as_many() {
        assert!(!depth_reached(7, 8));
        assert!(depth_reached(8, 8));
        assert!(depth_reached(0, 0));
    }

    /// A parent that cannot be read ends the walk where the chain goes on
    /// from the window above, as NVDA's goes on from a window when an
    /// object's parent fails, unless the subject itself is at its top-level
    /// window with nothing taken, when the read's failure is the walk's.
    #[test]
    fn a_failed_parent_read_goes_on_from_the_window_above() {
        let why = NoAnswer::Failed(AppFailure::TimedOut);
        let above = || Some(TOP);
        let on = Some(WalkEnd::ParentFailed {
            why,
            from: Some(TOP),
        });
        assert_eq!(after_failed_parent(0, (CHILD, TOP), why, above), on);
        assert_eq!(after_failed_parent(1, (TOP, TOP), why, above), on);
        assert_eq!(
            after_failed_parent(1, (CHILD, TOP), why, || None),
            Some(WalkEnd::ParentFailed { why, from: None })
        );
        // A walk that fails with the read asks for no parent window.
        let unread = || panic!("the parent window is read");
        assert_eq!(after_failed_parent(0, (TOP, TOP), why, unread), None);
    }
}
