//! Objects: finding the one a step names, its nearest window, and what a walk
//! up compares each node with. The relations from one object to another are
//! in `node/relations.rs`, NVDA's equality of two in `node/equality.rs`, and
//! the decisions made from facts already read in `node/choice.rs`.

pub(crate) use choice::WalkStep;
use choice::{Focused, list_role_read, names_a_list, redirected};
use verbatim_log::{self as log, Category};

mod choice;
#[cfg(test)]
mod decision_tests;
mod equality;
mod group_box;
mod relations;
mod windows;

pub(crate) use windows::given;

use verbatim_model::Role;
use verbatim_model::class::Class;
use verbatim_model::objects::ProviderAnswer;
use verbatim_windows_calls::api::uia::ConditionValue;
use verbatim_windows_calls::api::uia::TreeStep;
use verbatim_windows_calls::api::uia::numbers::attribute::FONT_NAME;
use verbatim_windows_calls::utf16::Utf16;

use std::collections::BTreeMap;
use verbatim_protocol::peer::batch::{Known, Redirect, Verdict};
use verbatim_protocol::peer::walk::UpBy;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::window::WindowFacts;

use verbatim_model::objects::ElementKey;
use verbatim_model::objects::RuntimeId;
use verbatim_model::objects::{CHILDID_SELF, MsaaIds, Probe, objid};
use verbatim_model::window::RawWindow;
use verbatim_model::window::Same;
use verbatim_model::window::ServingProcess;
use verbatim_model::{Backend, Pid, WindowHandle};
use verbatim_protocol::peer::{AppFailure, NodeWindow, ProcessKey, Program, ProgramOf, ServedBy};
use verbatim_windows_calls::api::uia::UiaPropertyId;

use crate::arena::{Arena, HeldObject, Names, Node, NotHeld, Still, WindowNode};
use crate::event::Programs;
use crate::platform::{
    Ancestor, Call, CallError, Condition, Field, GoneBy, Platform, SeenWindow, Value, or_none,
};
use crate::platform::{Apis, MsaaObject};
use crate::values::{Object, SaysFocus, own_window, uia};
use verbatim_window_facts::answers::{AskedProvider, CONSOLE_WINDOW_CLASS};
use verbatim_window_facts::{PlainFacts, PlainRead, Read, WindowNow, Windows, top};

/// The ids of `window`'s client object, which a window subject read
/// through MSAA names.
pub(crate) const fn client_ids(window: WindowHandle) -> MsaaIds {
    MsaaIds {
        window,
        object: objid::CLIENT,
        child: CHILDID_SELF,
    }
}

/// Which windows a step from one object to another asks by their own API. Any other is
/// read by plain calls to Windows.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Asks {
    /// Every window, past every edge: a path, or a walk down.
    Every,
    /// Those that a walk up asks, inside the program that serves its start.
    Up(Inside),
}

/// A walk up that has not met the edge of the program that serves its start.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Inside {
    /// What serves its start.
    pub(crate) from: ServedBy,
    /// By what it goes up. By [`UpBy::ParentPastEdge`] it asks only the windows of
    /// that program, and goes on past the edge; else it asks every window, and ends
    /// there.
    pub(crate) by: UpBy,
}

impl Inside {
    /// `window` with its `facts`, which the walk takes as NVDA's plain `Window`.
    pub(crate) fn plain<P: Apis>(self, (window, facts): (NodeWindow, PlainFacts)) -> Taken<P> {
        let says_focus = match self.by {
            UpBy::Parent | UpBy::Container => SaysFocus::No,
            UpBy::ParentPastEdge => SaysFocus::Yes,
        };
        Taken::Plain(window, facts, says_focus)
    }
}

/// Where a walk up is.
#[derive(Clone, Copy, Debug)]
pub(crate) enum WayUp {
    /// Inside the program that serves its start.
    Inside(Inside),
    /// Past the edge of that program, by [`UpBy::ParentPastEdge`]: it asks no window.
    Past,
}

/// What a walk or a path is lent beside its stops: Core's standing
/// verdicts, whether it is the listener's, which windows it asks, the probes it
/// makes, and an object its next step takes.
#[derive(Debug)]
pub(crate) struct Crossing<'a, P: Apis> {
    /// Core's standing verdicts, on every window probed in the last half
    /// second.
    pub(crate) verdicts: &'a [Verdict],
    /// Whether it stops at a window read through MSAA, as the listener's
    /// walk does (ADR 0003, "A UI Automation focus read").
    pub(crate) stops_at_msaa: bool,
    /// The probes it made of windows neither rules nor verdict decided.
    pub(crate) probes: Vec<Probe>,
    /// The client object of this window, which the step that put a skipped
    /// window's object back fetched ([`Finder::skipped`]), for the step up
    /// from that object to take, so that its application is asked for it once.
    pub(crate) client: Option<(WindowHandle, MsaaObject<P>)>,
    /// The role a walk read of the node its next step goes up from, so that
    /// [`Finder::skipped`] does not ask its application for it again; `None`
    /// where it read none.
    pub(crate) role: Option<Role>,
}

/// What a subject names: a node, or a window's own MSAA object not yet
/// fetched, which a step that needs the object fetches
/// ([`Finder::client`]).
#[derive(Debug)]
pub(crate) enum Reached<P: Apis> {
    /// An element the step fetched, its cache filled with what the step reads
    /// of it, so that nothing asks its application for it again.
    Fetched(Node<P>),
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
    Read(PlainFacts),
    /// Nothing: it was held, and a read reads it.
    Held,
}

/// One of a walk's `before`, resolved for the walk.
#[derive(Debug)]
pub(crate) enum Until<'k, P: Apis> {
    Runtime(&'k RuntimeId),
    Node(Node<P>),
    /// A kept window's own object, fetched at its first comparison.
    Kept(WindowNode),
    /// A plain window, met by its handle alone, and by a plain window alone.
    Plain(WindowHandle),
    /// A kept node released, or a window's object gone: met by nothing.
    Nothing,
}

/// The object one step along one of NVDA's relations from another.
#[derive(Debug)]
pub(crate) enum Relative<P: Apis> {
    /// An object, in the API of its window.
    Node(Node<P>),
    /// This window as NVDA's plain `Window`: the desktop, or one whose
    /// application is hung.
    Window(WindowHandle),
    /// This window, read through MSAA, which the listener does not read.
    Msaa(WindowHandle),
    /// This window, as [`Parent::Unheld`].
    Unheld(WindowHandle),
}

/// The object one step above another, by the API of its window.
#[derive(Debug)]
pub(crate) enum Parent<P: Apis> {
    /// It.
    Node(Node<P>),
    /// None: the top.
    Top,
    /// The desktop, this window, NVDA's plain `Window` (`NVDAObjects/window/__init__.py` 409 to 413),
    /// at which a walk up ends.
    Desktop(WindowHandle),
    /// The client object of this window, which this process serves, read through MSAA,
    /// which the listener's walk does not read.
    Msaa(WindowHandle, ServedBy),
    /// This window, read through UI Automation, which the listener reached by its
    /// handle alone: it holds no element of it, and only a new connection to its
    /// application gives one.
    Unheld(WindowHandle),
    /// This window, whose application is hung, or is one the walk does not ask
    /// ([`UpBy::ParentPastEdge`]): only plain calls read it.
    Plain(WindowHandle),
    /// This window, whose own MSAA object cannot be fetched: NVDA's plain
    /// `Window` (`nvda/source/NVDAObjects/__init__.py` 262 to 270). Its
    /// application is not hung, so a walk up takes it and goes on by window.
    Unread(WindowHandle),
}

/// What a walk up takes.
#[derive(Debug)]
pub(crate) enum Taken<P: Apis> {
    /// An object, in the API of its window.
    Node(Node<P>),
    /// A window whose own MSAA object cannot be fetched, or that is past the edge
    /// of the start's program, as NVDA's plain `Window`, with its facts, and whether
    /// its states say that it has the focus.
    Plain(NodeWindow, PlainFacts, SaysFocus),
}

// Derived, it would ask a platform to be cloned.
impl<P: Apis> Clone for Taken<P> {
    fn clone(&self) -> Self {
        match self {
            Self::Node(node) => Self::Node(node.clone()),
            Self::Plain(window, facts, says_focus) => {
                Self::Plain(window.clone(), facts.clone(), *says_focus)
            }
        }
    }
}

impl<P: Apis> Taken<P> {
    /// The window it is in, or is.
    pub(crate) const fn window(&self) -> &NodeWindow {
        match self {
            Self::Node(node) => &node.window,
            Self::Plain(window, ..) => window,
        }
    }
}

/// The view of the elements that are windows (NVDA's `windowTreeWalker`).
fn windows() -> Condition {
    let none = Condition::Property(uia::NATIVE_WINDOW, ConditionValue::I4(0));
    Condition::Not(Box::new(none))
}

/// The programs one answer knows, by process id, so that it reads each
/// process at most once however many of its windows it places and judges.
/// It is the answer's own scratch, made with the answer and
/// dropped with it, never a record of a program: no later answer meets it. A
/// process id used again is read afresh, but for the program of a kept
/// element's window, which is the one read as the element was placed. It begins with what its reader
/// knows already: an outpost's with its own program, an event's check with
/// the event's. A read that found the process
/// ended is kept as `None` for the rest of the answer.
#[derive(serde::Serialize, serde::Deserialize, Debug, Default)]
pub struct AnswerPrograms(BTreeMap<Pid, Option<Program>>);

impl AnswerPrograms {
    /// One that holds `program`, already read, as process `process`.
    #[must_use]
    pub fn seeded(process: Pid, program: Option<Program>) -> Self {
        Self(BTreeMap::from([(process, program)]))
    }

    /// The program `key` names, as this answer read it; `None` for one it did
    /// not read.
    pub(crate) fn read(&self, key: ProcessKey) -> Option<&Program> {
        let read = self.0.get(&key.pid())?.as_ref();
        read.filter(|program| program.key == key)
    }

    /// Process `process`'s program as this answer knows it, the inner `None`
    /// for one that had ended; `None` for one it is still to read.
    pub(crate) fn of(&self, process: Pid) -> Option<&Option<Program>> {
        self.0.get(&process)
    }

    /// Adds process `process`'s program, unless it knows that already.
    pub(crate) fn add(&mut self, process: Pid, program: Option<Program>) {
        self.0.entry(process).or_insert(program);
    }
}

/// A window's place among others, and its real class, with the process that
/// serves it and its program each read as a message names it, each process
/// once in what `platform` runs.
///
/// # Errors
///
/// [`CallError::Gone`] when it does not exist.
pub fn place<P: Apis>(
    platform: &mut Platform<P>,
    handle: WindowHandle,
) -> Call<(NodeWindow, RawWindow)> {
    let now = platform
        .window(handle)?
        .ok_or(CallError::Gone(GoneBy::Check))?;
    placed(platform, handle, now)
}

/// The same of a window that was read as `now` the moment before: with no call into an
/// application since, which would let the window go, or its handle name another.
fn placed<P: Apis>(
    platform: &mut Platform<P>,
    handle: WindowHandle,
    now: WindowNow,
) -> Call<(NodeWindow, RawWindow)> {
    let mut above = |which| -> Call<WindowHandle> {
        top(platform, handle, which)?.ok_or(CallError::Gone(GoneBy::Check))
    };
    let top_level = above(Ancestor::Root)?;
    let root_owner = above(Ancestor::RootOwner)?;
    let programs = WindowPrograms::read(platform, now.process, now.program)?;
    let desktop = platform.desktop()? == Some(handle);
    let window = NodeWindow {
        handle,
        top_level,
        root_owner,
        process: programs.serves(desktop),
        program: programs.owns(),
        thread: now.thread,
    };
    Ok((window, now.raw))
}

/// The program that serves a window and the one that owns it, which for a console
/// window are two. Each is `None` where Windows named none or it had ended.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub(crate) struct WindowPrograms {
    server: Option<Program>,
    owner: Option<Program>,
}

impl WindowPrograms {
    /// The programs of a window that `server` serves and the process `owner` owns.
    pub(crate) fn read<P: Apis>(
        platform: &mut Platform<P>,
        server: ServingProcess,
        owner: Pid,
    ) -> Read<Self> {
        let owner = platform.program(owner)?;
        let server = server_of(platform, server)?;
        Ok(Self { server, owner })
    }

    /// `server` and `owner`, for a test, which reads nothing.
    #[cfg(any(test, feature = "rig"))]
    pub(crate) const fn of_test(server: Option<Program>, owner: Option<Program>) -> Self {
        Self { server, owner }
    }

    /// Both, as its reader's root is given them.
    pub(crate) fn named(self) -> Programs {
        [self.server, self.owner].into_iter().flatten().collect()
    }

    /// What serves the window, as a message names it. The desktop window is always
    /// NVDA's plain `Window` (`NVDAObjects/window/__init__.py` 409 to 413).
    const fn serves(&self, desktop: bool) -> ServedBy {
        if desktop {
            ServedBy::Plain
        } else {
            served(self.server.as_ref())
        }
    }

    /// What owns the window, as a message names it.
    fn owns(&self) -> ProgramOf {
        let owner = self.owner.clone();
        owner.map_or(ProgramOf::Unreadable, ProgramOf::Owner)
    }

    /// The place of the window `facts` are of, whose programs these are.
    pub(crate) fn place(&self, facts: &WindowFacts) -> NodeWindow {
        NodeWindow {
            handle: facts.window.handle,
            top_level: facts.root.handle,
            root_owner: facts.root_owner.handle,
            process: self.serves(facts.desktop),
            program: self.owns(),
            thread: facts.window.thread,
        }
    }
}

/// The program of the process `server`, which serves a window, `None` when
/// Windows named none or it had ended.
fn server_of<P: Apis>(platform: &mut Platform<P>, server: ServingProcess) -> Read<Option<Program>> {
    match server {
        ServingProcess::Process(pid) => platform.program(pid),
        ServingProcess::UnreadConsole => Ok(None),
    }
}

/// `server`, the program that serves a window, as a message names it.
const fn served(server: Option<&Program>) -> ServedBy {
    match server {
        Some(program) => ServedBy::Process(program.key),
        None => ServedBy::Unreadable,
    }
}

/// An element's nearest window, `None` when it is in none
/// (`UIAHandler/__init__.py` `getNearestWindowHandle`).
///
/// # Errors
///
/// When a call fails.
pub(crate) fn nearest_window<P: Apis>(
    platform: &mut Platform<P>,
    element: &P::Element,
) -> Call<Option<WindowHandle>> {
    if let Some(own) = own_window(platform.api(), element)? {
        return Ok(Some(own));
    }
    let cache = [uia::NATIVE_WINDOW];
    let above = platform.walk(element, TreeStep::Normalize, &windows(), &cache)?;
    match above {
        Some(above) => Ok(own_window(platform.api(), &above)?),
        None => Ok(None),
    }
}

/// `window` as the rules have it seen, with the interface they say it is read
/// through, `None` when they do not say and its provider must be asked for.
/// `None` for a window that does not exist.
pub(crate) fn judged<P: Apis>(
    platform: &mut Platform<P>,
    window: WindowHandle,
) -> Call<Option<(SeenWindow, Option<Backend>)>> {
    let Some(seen) = platform.seen_window(window)? else {
        return Ok(None);
    };
    let backend = platform.backend_by_rules(&seen)?;
    Ok(Some((seen, backend)))
}

/// Whether a window's provider is one NVDA uses: any but an incomplete
/// console's ([`console_formatted`]).
fn usable<P: Apis>(platform: &mut Platform<P>, window: &SeenWindow) -> Read<bool> {
    if !window.class().is(CONSOLE_WINDOW_CLASS) {
        return Ok(true);
    }
    let console = platform.connecting();
    Ok(
        match console.map(|mut to| to.window_element(window.handle, &[])) {
            Some(console) => console_formatted(platform, (window.handle, console))?,
            // The listener makes no connection to an application,
            // which the check
            // needs, so it counts a console's provider unchecked: every console
            // of Windows 11 reports its formatting, so the two agree there.
            None => true,
        },
    )
}

/// The automation id of a console's text area.
const AUTOMATION_ID_TEXT_AREA: &str = "Text Area";

/// Whether a console's UI Automation provider is complete enough to read it
/// by, NVDA's default `winConsoleImplementation` (`UIAHandler/utils.py`
/// 337 to 396): its text area shows one visible range, whose font name is a
/// string, a console that reports its formatting. Any miss is an older
/// console, read through MSAA, as NVDA's exception handler answers; a
/// replay's miss is passed on.
fn console_formatted<P: Apis>(
    platform: &mut Platform<P>,
    (window, console): (WindowHandle, Call<P::Element>),
) -> Read<bool> {
    let formatted = |platform: &mut Platform<P>| -> Call<bool> {
        let console = console?;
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
        Ok(formatted) => Ok(formatted),
        Err(CallError::Missed(miss)) => Err(miss),
        Err(error) => {
            log::handled!(
                Category::Uia,
                window = window.get(),
                ?error,
                "a console's text could not be read, so it is read through MSAA, as NVDA does"
            );
            Ok(false)
        }
    }
}

/// A provider probe of `window`, timed from its start, with the window as it was after
/// it: one call into its application, which a busy one does not answer in time. A provider NVDA
/// does not use is none. A window that the rules decide once its program's
/// version is known is not asked.
///
/// # Errors
///
/// When the window has gone, or the call is refused.
pub(crate) fn probe<P: Apis>(
    platform: &mut Platform<P>,
    seen: &SeenWindow,
) -> Call<(Probe, WindowNow)> {
    let window = seen.handle;
    let began_us = platform.now().map_err(Into::into)?.0;
    let answer = if let Some(backend) = platform.backend_by_version(seen)? {
        ProviderAnswer::ByRule(backend)
    } else {
        let asked = match platform.provider(window)? {
            AskedProvider::Provider if !usable(platform, seen)? => AskedProvider::NoProvider,
            asked @ (AskedProvider::Provider
            | AskedProvider::NoProvider
            | AskedProvider::TimedOut
            | AskedProvider::Failed) => asked,
        };
        asked.into()
    };
    let now = platform
        .window(window)?
        .ok_or(CallError::Gone(GoneBy::Check))?;
    let probe = Probe {
        window,
        thread: now.thread,
        answer,
        began_us,
    };
    Ok((probe, now))
}

/// Finds the objects steps name.
pub(crate) struct Finder<'a, P: Apis> {
    pub(crate) platform: &'a mut Platform<P>,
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
        let (window, class) = place(self.platform, window)?;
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
    pub(crate) fn still_at(&mut self, was: &NodeWindow, real: &RawWindow) -> Call<()> {
        let (window, now) = place(self.platform, was.handle)?;
        // A process that cannot be read now or then is not known the same.
        let same = match window.process.same_process(was.process) {
            Same::Yes => window.thread == was.thread && now.class == real.class,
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
        let object = self.platform.object(client_ids(window.window.handle))?;
        Ok(window.fetched(object))
    }

    /// [`Self::client`] for the walk up `inside` to start from, or the window as NVDA's
    /// plain `Window` where its object cannot be fetched, as a step into it
    /// takes it ([`Parent::Unread`]).
    pub(crate) fn client_or_plain(
        &mut self,
        window: &WindowNode,
        inside: Inside,
    ) -> Call<Taken<P>> {
        self.still_at(&window.window, &window.class)?;
        let object = self.platform.object(client_ids(window.window.handle));
        let object = windows::given(object, "a walk's start not fetched: the window is plain")?;
        if let Some(object) = object {
            return Ok(Taken::Node(window.fetched(object)));
        }
        Ok(inside.plain(self.plain(window.window.handle)?))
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
                if let Some(child) = self.list_child(ids, &object)? {
                    object = self.platform.object_child(&object, child)?;
                }
            }
            Redirect::FocusChain => object = self.focus_chain(object)?,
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
    fn focus_chain(&mut self, mut object: MsaaObject<P>) -> Read<MsaaObject<P>> {
        let mut taken = vec![object.clone()];
        loop {
            let focus = or_none(self.platform.object_focus(&object), "an accFocus read").flatten();
            let Some(focus) = focus else {
                return Ok(object);
            };
            let mut paired = false;
            for was in &taken {
                if self.is_pair(was, &focus)? {
                    paired = true;
                    break;
                }
            }
            if paired {
                return Ok(object);
            }
            taken.push(focus.clone());
            object = focus;
        }
    }

    /// The focused child a focus event on a list is taken to be about
    /// ([`names_a_list`], [`redirected`]). A failed read is no role, and a
    /// failed focus read redirects nothing.
    fn list_child(&mut self, ids: MsaaIds, object: &MsaaObject<P>) -> Read<Option<i32>> {
        let role = list_role_read(ids)
            .then(|| {
                or_none(
                    self.platform.field(object, Field::Role),
                    "a list's role read",
                )
            })
            .flatten();
        let class = self
            .platform
            .window(ids.window)?
            .map(|facts| facts.raw.class);
        if !names_a_list(ids, role.as_ref(), class.as_ref().and_then(Class::name)) {
            return Ok(None);
        }
        let focus = or_none(self.platform.object_focus(object), "a list's focus read").flatten();
        let focused = match focus {
            Some(focus) => Some(Focused {
                // A child by its id is held by the list's own object; an
                // object of its own is held at child 0.
                child: self.platform.object_ids(&focus)?.held_child,
                window: or_none(
                    self.platform.object_window(&focus),
                    "a list child's window read",
                ),
            }),
            None => None,
        };
        Ok(redirected(ids, focused))
    }

    /// The program's focused element, by UI Automation. Only a UI
    /// Automation focus job asks for it, once Core has judged the focus's
    /// window by its own verdict, so no API is chosen here: NVDA's focus
    /// object is the element its focus event built, after the native test
    /// (`UIAHandler/__init__.py` 887 and 931). Its `cache`, which holds its own
    /// window, is filled as it is fetched. `None` for the listener's, which
    /// [connects](crate::platform::Connecting) to no application.
    pub(crate) fn focus(&mut self, cache: &[UiaPropertyId]) -> Option<Call<Node<P>>> {
        let element = self.platform.connecting()?.focused(cache);
        Some(element.and_then(|element| self.node(Object::Uia(element))))
    }

    /// A window's own element, its `cache` filled as [`Self::focus`]'s is;
    /// not there when no window has its handle, and `None` where that is.
    pub(crate) fn uia_window(
        &mut self,
        window: WindowHandle,
        cache: &[UiaPropertyId],
    ) -> Option<Call<Node<P>>> {
        let mut to = self.platform.connecting()?;
        let element = to.standing_window_element(window, cache);
        Some(element.and_then(|element| self.node_in(Object::Uia(element), window)))
    }

    /// A window's own MSAA object, not fetched until a step needs it; not
    /// there when no window has its handle.
    pub(crate) fn msaa_window(&mut self, window: WindowHandle) -> Call<WindowNode> {
        let (window, class) = place(self.platform, window)?;
        Ok(WindowNode { window, class })
    }

    /// `window` as NVDA's plain `Window`: its place, served by no program;
    /// not there when no window has its handle.
    pub(crate) fn plain(&mut self, window: WindowHandle) -> Call<(NodeWindow, PlainFacts)> {
        match self.platform.plain(window)? {
            PlainRead::Gone => Err(CallError::Gone(GoneBy::Check)),
            PlainRead::Found(facts) => {
                let (window, _class) = place(self.platform, window)?;
                let window = NodeWindow {
                    process: ServedBy::Plain,
                    ..window
                };
                Ok((window, facts))
            }
        }
    }

    /// A plain window's ancestors: by `GetAncestor(GA_PARENT)` alone, as
    /// `Window._get_parent` (`NVDAObjects/window/__init__.py` 287 to 293),
    /// with no probe. None or the desktop above ends the walk at the top; a
    /// plain window of `until`, the walk's `before`, ends it there, equal by
    /// its handle as to NVDA (`Window._isEqual`, 187 to 188); any other window
    /// goes on from it by plain windows.
    pub(crate) fn plain_end(
        &mut self,
        window: WindowHandle,
        until: &[Until<'_, P>],
    ) -> Read<ReaderCrossingWalkEnd> {
        let Some(parent) = self.platform.ancestor(window, Ancestor::Parent)? else {
            return Ok(ReaderCrossingWalkEnd::Exhausted);
        };
        if self.platform.desktop()? == Some(parent) {
            return Ok(ReaderCrossingWalkEnd::Exhausted);
        }
        let met = (0..)
            .zip(until)
            .find(|(_, known)| matches!(known, Until::Plain(held) if *held == parent));
        Ok(match met {
            Some((place, _)) => ReaderCrossingWalkEnd::Before(place),
            None => ReaderCrossingWalkEnd::PlainFrom(parent),
        })
    }

    /// An element's runtime id, `None` for one with none.
    pub(crate) fn runtime_id(&mut self, object: &Object<P>) -> Option<ElementKey> {
        match object {
            Object::Uia(element) => or_none(self.platform.runtime_id(element), "a runtime id read"),
            Object::Msaa(_) => None,
        }
    }

    /// The process that serves a window read as `now`, as a message names it.
    fn server(&mut self, now: &WindowNow) -> Read<ServedBy> {
        Ok(served(server_of(self.platform, now.process)?.as_ref()))
    }

    /// The same of `window`, read now.
    fn served_at(&mut self, window: WindowHandle) -> Read<ServedBy> {
        match self.platform.window(window)? {
            Some(now) => self.server(&now),
            // A window gone names no process.
            None => Ok(ServedBy::Unreadable),
        }
    }

    /// A walk's `before`, each kept node taken from the arena once before
    /// the walk. A kept window's object is fetched only when a comparison
    /// first needs it ([`Self::met`]), so a walk that ends earlier fetches
    /// none.
    ///
    /// # Errors
    ///
    /// [`CallError::Defect`] for a node Core names that the worker holds as
    /// another kind.
    pub(crate) fn until<'k>(&mut self, until: &'k [Known]) -> Call<Vec<Until<'k, P>>> {
        until
            .iter()
            .map(|known| match known {
                Known::Runtime(id) => Ok(Until::Runtime(id)),
                Known::Node(known) => match self.arena.node(known, self.names) {
                    Ok(HeldObject::Node(known)) => Ok(Until::Node(known)),
                    Ok(HeldObject::Window(known)) => Ok(Until::Kept(known)),
                    Ok(HeldObject::Plain(known)) => Ok(Until::Plain(known.handle)),
                    Err(NotHeld::Released) => Ok(Until::Nothing),
                    Err(NotHeld::WrongKind) => Err(CallError::Defect),
                },
            })
            .collect()
    }

    /// Which of `until`, a walk's `before`, `node` meets, with no call when
    /// there is none to meet, fetching a kept window's object at its first
    /// comparison and keeping what the fetch found for the rest of the walk.
    /// A window's object that has gone is met by nothing, as a node released
    /// is not; a fetch that fails otherwise fails the walk, whatever it
    /// compared before.
    /// A plain window is met by its handle, by a plain window alone.
    pub(crate) fn met(
        &mut self,
        taken: &Taken<P>,
        until: &mut [Until<'_, P>],
    ) -> Call<Option<u32>> {
        if until.is_empty() {
            return Ok(None);
        }
        let node = match taken {
            Taken::Node(node) => node,
            Taken::Plain(window, ..) => {
                let met = (0..).zip(until).find(
                    |(_, known)| matches!(known, Until::Plain(held) if *held == window.handle),
                );
                return Ok(met.map(|(place, _)| place));
            }
        };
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
                // No node of an application is a plain window.
                Until::Plain(_) | Until::Nothing => false,
            };
            if met {
                return Ok(Some(place));
            }
        }
        Ok(None)
    }
}
