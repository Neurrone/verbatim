//! The platform over the world server: every call answered from a recorded
//! world, as Windows answers the ones it stands for.

use verbatim_model::peer::ProviderAnswer;
use verbatim_model::peer::window::ServingProcess;

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use verbatim_model::peer::{AppFailure, ElementKey, ThreadId, Time};
use verbatim_model::peer::{HeldIds, MsaaIds};
use verbatim_model::{DEFECT_TARGET, Pid, WindowHandle};
use verbatim_world::format::{
    Action, ElementId, Hwnd, ObjectId, ProcessEvent, Subject, Unit, Value as Recorded,
};
use verbatim_world::{
    Access as Reading, Ancestor as Above, CacheRequest, Cached, Condition as View, Deed, Endpoint,
    Range, Refusal, Server, SimTime, Walk as Step, Why,
};

use crate::platform::{
    Access, Ancestor, Call, CallError, Condition, End, Field, Opens, Platform, RangeUnit,
    TextLength, ThreadWindows, Value, Walk, WindowFacts,
};
use crate::rig::Reference;
use crate::values::uia;
use verbatim_model::peer::{AppName, ProcessKey, ProcessRun, Program};

/// The properties the readers read, by UI Automation's names for them.
const PROPERTIES: &[(i32, &str)] = &[
    (30001, "BoundingRectangle"),
    (30002, "ProcessId"),
    (30003, "ControlType"),
    (30005, "Name"),
    (30006, "AcceleratorKey"),
    (30007, "AccessKey"),
    (30008, "HasKeyboardFocus"),
    (30009, "IsKeyboardFocusable"),
    (30010, "IsEnabled"),
    (30011, "AutomationId"),
    (30012, "ClassName"),
    (30013, "HelpText"),
    (30016, "IsControlElement"),
    (30017, "IsContentElement"),
    (30019, "IsPassword"),
    (30020, "NativeWindowHandle"),
    (30022, "IsOffscreen"),
    (30024, "FrameworkId"),
    (30025, "IsRequiredForForm"),
    (30045, "ValueValue"),
    (30046, "ValueIsReadOnly"),
    (30047, "RangeValueValue"),
    (30059, "SelectionSelection"),
    (30062, "GridRowCount"),
    (30063, "GridColumnCount"),
    (30064, "GridItemRow"),
    (30065, "GridItemColumn"),
    (30070, "ExpandCollapseExpandCollapseState"),
    (30079, "SelectionItemIsSelected"),
    (30086, "ToggleToggleState"),
    (30103, "IsDataValidForForm"),
    (30104, "ControllerFor"),
    (30107, "ProviderDescription"),
    (30152, "PositionInSet"),
    (30153, "SizeOfSet"),
    (30154, "Level"),
    (30159, "FullDescription"),
    (30174, "IsDialog"),
];

/// The properties that say whether a pattern is supported, which a world
/// records by the pattern.
const PATTERNS: &[(i32, &str)] = &[(30037, "Selection"), (30040, "Text"), (30043, "Value")];

fn named(all: &'static [(i32, &str)], id: i32) -> Option<String> {
    let mut all = all.iter();
    all.find_map(|(number, name)| (*number == id).then(|| (*name).to_owned()))
}

/// The text attributes the readers read, by UI Automation's names for them.
const ATTRIBUTES: &[(i32, &str)] = &[(uia::CULTURE, "Culture")];

/// What a read asks for by name. One that `all` lacks is asked for by its
/// number, which no world has, so that the server logs a miss.
fn asked(all: &'static [(i32, &str)], id: i32) -> String {
    named(all, id).unwrap_or_else(|| id.to_string())
}

fn property(id: i32) -> String {
    asked(PROPERTIES, id)
}

pub use crate::rig::{stepping, unstrayed};

/// An element as a reader holds it.
#[derive(Clone, Debug)]
pub struct Element {
    id: ElementId,
    cache: Cached,
    _reference: Reference,
}

/// An MSAA object as a reader holds it: by the ids its identity string
/// names, which a capture records each object by, so that one reached from
/// another has them as its event ids, as NVDA's object built with no event
/// takes them from `IAccIdentity`
/// (`NVDAObjects/IAccessible/__init__.py` 799 to 808).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Object {
    id: ObjectId,
}

const fn reached(id: ObjectId) -> Object {
    Object { id }
}

/// One worker's platform.
#[derive(Clone, Debug)]
pub struct WorldPlatform {
    server: Rc<RefCell<Server>>,
    /// When its calls are made.
    pub now: SimTime,
    /// The windows whose provider probe times out, which a probe answers as
    /// having none, as NVDA's cancelled `UiaHasServerSideProvider` does
    /// (`docs/parity/backends.md`). A recording holds no probe's time, so a
    /// test names the busy windows.
    pub busy: BTreeSet<WindowHandle>,
    /// How many new connections to an application it and the platforms
    /// that share this count have made: calls of `window_element`, UI
    /// Automation's `ElementFromHandle`.
    pub connections: Rc<Cell<u32>>,
}

/// A deed's answer: one the recording lacks is a defect of the replay,
/// which the server's `did` already logged with its why, and which fails
/// the replay.
#[expect(
    clippy::map_err_ignore,
    reason = "the server's `did` already logs the missed deed with its why, which fails the replay"
)]
fn deed_answer(done: Result<(), Why>) -> Call<()> {
    done.map_err(|_| CallError::Defect)
}

fn refused(refusal: &Refusal) -> CallError {
    match refusal {
        Refusal::Gone => CallError::Gone,
        // The server logs a miss, which fails the replay: a read the
        // recording lacks is a defect of the replay.
        Refusal::Miss(_) => CallError::Defect,
    }
}

#[expect(
    clippy::panic,
    clippy::panic_in_result_fn,
    reason = "a value of a type the recorder does not record means the recording lacks a read, which must fail the replay loudly"
)]
fn value(value: Recorded) -> Call<Value> {
    Ok(match value {
        Recorded::Empty | Recorded::NotSupported => Value::Absent,
        Recorded::Bool(value) => Value::Bool(value),
        Recorded::I4(value) => Value::I4(value),
        Recorded::R8(value) => Value::R8(value.0),
        Recorded::Text(value) => Value::Text(value),
        Recorded::I4s(values) => Value::I4s(values),
        Recorded::R8s(values) => Value::R8s(values.into_iter().map(|value| value.0).collect()),
        Recorded::Mixed => Value::Mixed,
        // As the Windows platform decodes a failure, and reads an object
        // where a value is read as one it cannot use.
        Recorded::Failed(code) => return Err(CallError::Failed(AppFailure::of_code(code))),
        Recorded::Element(_) | Recorded::Elements(_) => {
            return Err(CallError::Failed(AppFailure::Unreadable));
        }
        Recorded::Other(kind) => panic!("a value of VARTYPE {kind} was read, and is not recorded"),
    })
}

const fn access(access: Access) -> Reading {
    match access {
        Access::Plain => Reading::Plain,
        Access::IgnoreDefault => Reading::IgnoreDefault,
    }
}

#[expect(
    clippy::panic,
    reason = "a condition no recorded world can answer means a reader asked what no recording holds, which must fail the replay loudly"
)]
fn view(condition: &Condition) -> View {
    match condition {
        Condition::Raw => View::All,
        Condition::Control => View::Control,
        Condition::Property(id, Value::I4(value)) => View::Property {
            name: property(*id),
            value: Recorded::I4(*value),
        },
        Condition::Property(..) => panic!("no reader's condition is {condition:?}"),
        Condition::Not(not) => View::Not(Box::new(view(not))),
    }
}

/// What an element is cached with.
fn request(cache: &[i32]) -> CacheRequest {
    let (mut properties, mut patterns) = (BTreeSet::new(), BTreeSet::new());
    for id in cache {
        match named(PATTERNS, *id) {
            Some(pattern) => patterns.insert(pattern),
            None => properties.insert(property(*id)),
        };
    }
    CacheRequest {
        properties,
        patterns,
    }
}

const fn endpoint(end: End) -> Endpoint {
    match end {
        End::Start => Endpoint::Start,
        End::Finish => Endpoint::End,
    }
}

const fn unit(unit: RangeUnit) -> Unit {
    match unit {
        RangeUnit::Character => Unit::Character,
        RangeUnit::Word => Unit::Word,
        RangeUnit::Line => Unit::Line,
        RangeUnit::Paragraph => Unit::Paragraph,
        RangeUnit::Page => Unit::Page,
        RangeUnit::Document => Unit::Document,
    }
}

const fn object(ids: MsaaIds) -> ObjectId {
    ObjectId {
        hwnd: Hwnd(ids.window.0),
        object: ids.object,
        child: ids.child,
    }
}

const fn ids(object: ObjectId) -> MsaaIds {
    MsaaIds {
        window: WindowHandle(object.hwnd.0),
        object: object.object,
        child: object.child,
    }
}

fn handle(hwnd: Option<Hwnd>) -> Option<WindowHandle> {
    hwnd.map(|hwnd| WindowHandle(hwnd.0))
}

impl WorldPlatform {
    /// A platform over a server, whose calls are made at time 0 until
    /// [`Self::now`] is set.
    #[must_use]
    pub fn new(server: Rc<RefCell<Server>>) -> Self {
        Self {
            server,
            now: SimTime(0),
            busy: BTreeSet::new(),
            connections: Rc::new(Cell::new(0)),
        }
    }

    /// The registration thread's registration on `element`, which is a call
    /// to it, with the element it is made on.
    pub(crate) fn registers_on(&self, element: &Element) -> Call<ElementId> {
        let id = element.id.clone();
        self.read(|server, now| server.runtime_id(now, id))?;
        Ok(element.id.clone())
    }

    /// Makes one read of the world.
    fn read<T>(&self, read: impl FnOnce(&mut Server, SimTime) -> Result<T, Refusal>) -> Call<T> {
        read(&mut self.server.borrow_mut(), self.now).map_err(|refusal| refused(&refusal))
    }

    /// The sender of an event [`Server::next`] released, with `cache` as it
    /// arrived.
    ///
    /// # Errors
    ///
    /// When the event has none.
    pub fn event_sender(&self, event: usize, cache: &[i32]) -> Call<Element> {
        let request = request(cache);
        let cache = self.read(|server, now| server.event_sender(now, event, request))?;
        Ok(Element {
            id: cache.element.clone(),
            cache,
            _reference: Reference,
        })
    }

    fn hold(&self, id: ElementId, cache: &[i32]) -> Call<Element> {
        let request = request(cache);
        let cache = self.read(|server, now| server.build_cache(now, id.clone(), request))?;
        Ok(Element {
            id,
            cache,
            _reference: Reference,
        })
    }
}

/// The world's proof that a thread may block, which opens only the world's
/// elements: the world's threads are a test's, none of which must stay
/// responsive.
#[derive(Clone, Copy, Debug, Default)]
pub struct WorldMayBlock;

impl Opens<Element> for WorldMayBlock {}

impl Platform for WorldPlatform {
    type Element = Element;
    type Range = Range;
    type Object = Object;
    type MayBlock = WorldMayBlock;

    /// Counts the stray for [`unstrayed`], and keeps its reference, as the
    /// world has no registration thread to release it on.
    fn stray(element: Element) {
        crate::rig::count_stray();
        std::mem::forget(element);
    }

    fn now(&mut self) -> Time {
        Time(self.now.0)
    }

    fn focused(&mut self, cache: &[i32]) -> Call<Element> {
        let id = self.read(Server::focused)?;
        self.hold(id, cache)
    }

    fn window_element(&mut self, window: WindowHandle, cache: &[i32]) -> Call<Element> {
        self.connections
            .set(self.connections.get().saturating_add(1));
        let id = self.read(|server, now| server.element_from_window(now, Hwnd(window.0)))?;
        self.hold(id, cache)
    }

    fn refresh(&mut self, element: &Element, cache: &[i32]) -> Call<Element> {
        self.hold(element.id.clone(), cache)
    }

    fn cached(&mut self, element: &Element, id: i32, reading: Access) -> Call<Value> {
        let cache = element.cache.clone();
        if let Some(name) = named(PATTERNS, id) {
            let has = self.read(|server, now| server.cached_pattern(now, cache, name))?;
            return Ok(Value::Bool(has));
        }
        let name = property(id);
        value(self.read(|server, now| server.cached_property(now, cache, name, access(reading)))?)
    }

    fn current(&mut self, element: &Element, id: i32, reading: Access) -> Call<Value> {
        let element = element.id.clone();
        if let Some(name) = named(PATTERNS, id) {
            let has = self.read(|server, now| server.pattern(now, element, name))?;
            return Ok(Value::Bool(has));
        }
        let name = property(id);
        value(self.read(|server, now| server.property(now, element, name, access(reading)))?)
    }

    fn elements(&mut self, element: &Element, id: i32) -> Call<Vec<Element>> {
        let (element, name) = (element.id.clone(), property(id));
        let plain = Reading::Plain;
        let named = match self.read(|server, now| server.property(now, element, name, plain))? {
            Recorded::Empty | Recorded::NotSupported => Vec::new(),
            Recorded::Element(id) => vec![id],
            Recorded::Elements(ids) => ids,
            other @ (Recorded::Bool(_)
            | Recorded::I4(_)
            | Recorded::R8(_)
            | Recorded::Text(_)
            | Recorded::I4s(_)
            | Recorded::R8s(_)
            | Recorded::Mixed
            | Recorded::Failed(_)
            | Recorded::Other(_)) => {
                return value(other).and(Err(CallError::Failed(AppFailure::Unreadable)));
            }
        };
        let named = named.into_iter();
        named
            .map(|id| self.hold(id, &[uia::NATIVE_WINDOW]))
            .collect()
    }

    fn runtime_id(&mut self, element: &Element) -> Call<ElementKey> {
        let id = element.id.clone();
        crate::platform::element_key(self.read(|server, now| server.runtime_id(now, id))?)
    }

    fn same(&mut self, one: &Element, other: &Element) -> Call<bool> {
        let (one, other) = (one.id.clone(), other.id.clone());
        self.read(|server, now| server.same_element(now, one, other))
    }

    fn walk(
        &mut self,
        from: &Element,
        to: Walk,
        condition: &Condition,
        cache: &[i32],
    ) -> Call<Option<Element>> {
        let to = match to {
            Walk::Parent => Step::Parent,
            Walk::FirstChild => Step::FirstChild,
            Walk::LastChild => Step::LastChild,
            Walk::Next => Step::Next,
            Walk::Previous => Step::Previous,
            Walk::Normalize => Step::Normalize,
        };
        let (from, view) = (from.id.clone(), view(condition));
        let found = self.read(|server, now| server.walk(now, from, to, view))?;
        found.map(|id| self.hold(id, cache)).transpose()
    }

    // A recording keeps an element's text only as its text was read, so a
    // text it lacks is a miss of the recording, which fails the replay.
    fn document(&mut self, element: &Element) -> Call<Option<Range>> {
        let id = element.id.clone();
        self.read(|server, now| server.document_range(now, id))
            .map(Some)
    }

    fn selection(&mut self, element: &Element) -> Call<Option<Vec<Range>>> {
        let id = element.id.clone();
        self.read(|server, now| server.selection(now, id)).map(Some)
    }

    fn visible(&mut self, element: &Element) -> Call<Option<Vec<Range>>> {
        let id = element.id.clone();
        self.read(|server, now| server.visible_ranges(now, id))
            .map(Some)
    }

    fn text(&mut self, range: &Range, length: TextLength) -> Call<Vec<u16>> {
        let range = range.clone();
        let most = match length {
            TextLength::Most(most) => Some(most.get()),
            TextLength::Whole => None,
        };
        let text = self.read(|server, now| server.text(now, range, most))?;
        Ok(text.encode_utf16().collect())
    }

    fn compare(&mut self, range: &Range, end: End, other: &Range, other_end: End) -> Call<i64> {
        let (range, other) = (range.clone(), other.clone());
        let (end, other_end) = (endpoint(end), endpoint(other_end));
        self.read(|server, now| server.compare_endpoints(now, range, end, other, other_end))
    }

    fn expand(&mut self, range: &Range, to: RangeUnit) -> Call<Range> {
        let range = range.clone();
        self.read(|server, now| server.expand(now, range, unit(to)))
    }

    fn move_by(&mut self, range: &Range, by: RangeUnit, count: i32) -> Call<(Range, i32)> {
        let range = range.clone();
        let moved = self.read(|server, now| server.move_range(now, range, unit(by), count))?;
        Ok((moved.range, moved.moved))
    }

    fn extend(&mut self, range: &Range, characters: i32) -> Call<Range> {
        let (range, end, unit) = (range.clone(), Endpoint::End, Unit::Character);
        let moved =
            self.read(|server, now| server.move_endpoint(now, range, end, unit, characters))?;
        Ok(moved.range)
    }

    fn set_end(&mut self, range: &Range, end: End, other: &Range, other_end: End) -> Call<Range> {
        let (range, other) = (range.clone(), other.clone());
        let (end, other_end) = (endpoint(end), endpoint(other_end));
        self.read(|server, now| server.set_endpoint(now, range, end, other, other_end))
    }

    fn attribute(&mut self, range: &Range, attribute: i32) -> Call<Value> {
        let (range, name) = (range.clone(), asked(ATTRIBUTES, attribute));
        value(self.read(|server, now| server.attribute(now, range, name))?)
    }

    fn locale(&mut self, id: i32) -> Option<String> {
        // The languages of the worlds recorded so far.
        const LOCALES: &[(i32, &str)] = &[(0x407, "de-DE"), (0x409, "en-US"), (0x809, "en-GB")];
        let locale = named(LOCALES, id);
        assert!(locale.is_some(), "locale {id} has no language tag here");
        locale
    }

    fn select(&mut self, range: &Range) -> Call<()> {
        let deed = Deed::Act(Action::SelectText {
            element: range.element.clone(),
            span: range.span,
        });
        let done = self.server.borrow_mut().did(self.now, deed);
        deed_answer(done)
    }

    fn set_focus(&mut self, element: &Element) -> Call<()> {
        let deed = Deed::Act(Action::SetFocus(Subject::Element(element.id.clone())));
        let done = self.server.borrow_mut().did(self.now, deed);
        deed_answer(done)
    }

    fn take_focus(&mut self, object: &Object) -> Call<()> {
        let deed = Deed::Act(Action::SetFocus(Subject::Object(object.id)));
        let done = self.server.borrow_mut().did(self.now, deed);
        deed_answer(done)
    }

    fn program(&mut self, process: Pid) -> Option<Program> {
        let Pid(pid) = process;
        let process = self.read(|server, now| server.process(now, pid)).ok()?;
        (process.event == ProcessEvent::Start).then(|| program(&process))
    }

    fn provider(&mut self, window: WindowHandle) -> Call<ProviderAnswer> {
        if self.busy.contains(&window) {
            return Ok(ProviderAnswer::TimedOut);
        }
        let facts = self.read(|server, now| server.window(now, Hwnd(window.0)))?;
        Ok(if facts.uia_server_side {
            ProviderAnswer::Provider
        } else {
            ProviderAnswer::NoProvider
        })
    }

    fn hung(&mut self, window: WindowHandle) -> bool {
        let facts = self.read(|server, now| server.window(now, Hwnd(window.0)));
        // A window that has gone is not hung.
        facts.is_ok_and(|facts| facts.hung)
    }

    fn message(&mut self, window: WindowHandle, message: u32, w: u64, l: i64) -> Call<i64> {
        let window = Hwnd(window.0);
        let answer = self.read(|server, now| server.message(now, window, message, w, l, None))?;
        Ok(answer.answer)
    }

    fn object(&mut self, ids: MsaaIds) -> Call<Object> {
        let id = object(ids);
        self.read(|server, now| server.object(now, id))?;
        Ok(Object { id })
    }

    fn object_window(&mut self, object: &Object) -> Call<WindowHandle> {
        Ok(WindowHandle(object.id.hwnd.0))
    }

    fn object_ids(&mut self, object: &Object) -> HeldIds {
        let ids = ids(object.id);
        HeldIds {
            event: Some(ids),
            held_child: ids.child,
        }
    }

    fn object_identity(&mut self, _: &Object) -> Option<Vec<u8>> {
        None
    }

    /// A world records each object by the ids its identity gives.
    fn object_address(&mut self, object: &Object) -> Option<MsaaIds> {
        Some(ids(object.id))
    }

    /// A world records each object by the address its identity gives, and
    /// an answer naming the address of the object asked is that object, as
    /// a live `CHILDID_SELF` answer is.
    fn same_object(&mut self, one: &Object, other: &Object) -> bool {
        one.id == other.id
    }

    fn field(&mut self, object: &Object, field: Field) -> Call<Value> {
        let id = object.id;
        let fields = self.read(|server, now| server.object(now, id))?;
        value(match field {
            Field::Role => fields.role,
            Field::State => fields.states,
            Field::Name => fields.name,
            Field::Value => fields.value,
            Field::Description => fields.description,
            Field::Shortcut => fields.shortcut,
            Field::Location => fields.location,
        })
    }

    fn object_parent(&mut self, object: &Object) -> Call<Option<Object>> {
        let id = object.id;
        let parent = self.read(|server, now| server.object_parent(now, id))?;
        Ok(parent.map(reached))
    }

    fn object_children(&mut self, object: &Object) -> Call<Vec<Object>> {
        let id = object.id;
        let children = self.read(|server, now| server.object_children(now, id))?;
        Ok(children.into_iter().map(reached).collect())
    }

    /// The count of the children the world recorded of the object, as
    /// `AccessibleChildren` read them.
    fn object_child_count(&mut self, object: &Object) -> Call<i32> {
        let id = object.id;
        let children = self.read(|server, now| server.object_children(now, id))?;
        i32::try_from(children.len()).map_err(|error| {
            tracing::error!(target: DEFECT_TARGET, ?object, %error,
                "a recorded object's children past `i32`");
            CallError::Defect
        })
    }

    fn object_focus(&mut self, object: &Object) -> Call<Option<Object>> {
        let id = object.id;
        let focus = self.read(|server, now| server.object_focus(now, id))?;
        Ok(focus.map(reached))
    }

    /// A world records no step between objects, so a replay that makes one
    /// lacks a read: a defect of the replay, as every miss is.
    fn object_step(
        &mut self,
        object: &Object,
        step: crate::platform::Step,
    ) -> Call<crate::platform::Stepped<Object>> {
        tracing::error!(target: DEFECT_TARGET, ?object, ?step,
            "a recorded world holds no step between MSAA objects");
        Err(CallError::Defect)
    }

    /// A world records a child by its parent's ids with its child id.
    fn object_child(&mut self, object: &Object, child: i32) -> Object {
        Object {
            id: ObjectId { child, ..object.id },
        }
    }
}

impl crate::platform::Windows for WorldPlatform {
    fn window(&mut self, window: WindowHandle) -> Option<WindowFacts> {
        const TOPMOST: u32 = 0x8;
        let facts = self
            .read(|server, now| server.window(now, Hwnd(window.0)))
            .ok()?;
        Some(WindowFacts {
            class: facts.class,
            process: ServingProcess::Process(Pid(facts.pid)),
            // A recorded window's process is its owner's, as
            // `GetWindowThreadProcessId` answers.
            program: Pid(facts.pid),
            thread: ThreadId::new(facts.tid)?,
            visible: facts.visible,
            topmost: facts.exstyle & TOPMOST != 0,
            style: crate::platform::Style(facts.style),
        })
    }

    fn plain(&mut self, window: WindowHandle) -> crate::platform::PlainRead {
        const VISIBLE: u32 = 0x1000_0000;
        const DISABLED: u32 = 0x0800_0000;
        let read = self.server.borrow_mut().window(self.now, Hwnd(window.0));
        match read {
            Ok(facts) => crate::platform::PlainRead::Found(crate::platform::PlainFacts {
                text: facts.text,
                visible: facts.style & VISIBLE != 0,
                disabled: facts.style & DISABLED != 0,
            }),
            // The server logs a miss, which fails the replay: a read the
            // recording lacks is a defect of the replay.
            Err(Refusal::Gone | Refusal::Miss(_)) => crate::platform::PlainRead::Gone,
        }
    }

    fn ancestor(&mut self, window: WindowHandle, which: Ancestor) -> Option<WindowHandle> {
        let which = match which {
            Ancestor::Parent => Above::Parent,
            Ancestor::Root => Above::Root,
            Ancestor::RootOwner => Above::RootOwner,
        };
        let found = self.read(|server, now| server.window_ancestor(now, Hwnd(window.0), which));
        handle(found.ok()?)
    }

    fn desktop(&mut self) -> Option<WindowHandle> {
        handle(self.read(Server::desktop_window).ok())
    }

    fn foreground(&mut self) -> Option<WindowHandle> {
        handle(self.read(Server::foreground_window).ok()?)
    }

    fn foreground_thread(&mut self) -> Option<ThreadWindows> {
        let thread = self.read(|server, now| server.gui_thread(now, 0)).ok()?;
        Some(ThreadWindows {
            active: handle(thread.active),
            focus: handle(thread.focus),
        })
    }
}

/// A recorded process as a message names it: one the recorder could open, by
/// its run, with its creation time as recorded, or one it refused, of which
/// Windows says only the name, which Verbatim does not read.
///
/// # Panics
///
/// If the record is broken: neither refused nor given its creation time,
/// which the recorder writes only of a process it was refused.
#[must_use]
#[expect(
    clippy::panic,
    reason = "a broken process record means the recording is broken, which must fail the replay loudly"
)]
pub fn program(process: &verbatim_world::format::Process) -> Program {
    let pid = Pid(process.pid);
    match (process.refused, process.created) {
        (None, Some(created)) => Program {
            key: ProcessKey::Run(ProcessRun { pid, created }),
            name: AppName::of(&process.identity),
        },
        (Some(_), _) => Program {
            key: ProcessKey::Unopenable(pid),
            name: AppName::NotRead,
        },
        (None, None) => {
            panic!(
                "the recorded process {process:?} was neither refused nor given its creation time"
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use verbatim_world::format::{Helper, Process, ProcessEvent, WorldTime};

    use super::*;

    fn process(refused: Option<i32>, created: Option<u64>) -> Process {
        Process {
            t: WorldTime(5),
            ended: None,
            pid: 7,
            refused,
            created,
            image: "app.exe".to_owned(),
            identity: "app".to_owned(),
            event: ProcessEvent::Start,
            helper: Helper::Absent,
            product: None,
            version: None,
            architecture: None,
        }
    }

    #[test]
    fn a_process_opened_or_refused_is_named_as_recorded() {
        let opened = Program {
            key: ProcessKey::Run(ProcessRun {
                pid: Pid(7),
                created: 9,
            }),
            name: AppName::of("app"),
        };
        assert_eq!(program(&process(None, Some(9))), opened);
        let refused = Program {
            key: ProcessKey::Unopenable(Pid(7)),
            name: AppName::NotRead,
        };
        assert_eq!(program(&process(Some(-5), None)), refused);
    }

    #[test]
    #[should_panic(expected = "pid: 7")]
    fn a_process_neither_refused_nor_given_its_creation_time_is_a_broken_record() {
        let _ = program(&process(None, None));
    }
}

#[cfg(test)]
#[path = "world_tests.rs"]
mod world_tests;
