//! An event as a reader hears it: what the callback stamps on it, and the
//! calls NVDA's handler for it makes as it is delivered, which the
//! listener's check worker makes (ADR 0003, "Terms"). Core judges what they
//! find.

use std::collections::{BTreeMap, BTreeSet};
use verbatim_windows_calls::api::uia::TreeStep;
use verbatim_windows_calls::api::uia::UiaPropertyId;

use verbatim_model::DEFECT_TARGET;
use verbatim_model::class::Class;
use verbatim_model::event_kind::EventKind;
use verbatim_model::objects::ElementKey;
use verbatim_model::objects::WindowRelation;
use verbatim_model::objects::{MsaaIds, Probe, probe_stands};
use verbatim_model::property::{Number, PropertyId, PropertyValue};
use verbatim_model::window::ServingProcess;
use verbatim_model::{Pid, Role, WindowHandle};
use verbatim_protocol::peer::window::{Active, Facet, InFront, TellWindow, Topmost, WindowFacts};
use verbatim_protocol::peer::{
    AppFailure, Id, MergeKey, Merged, NoAnswer, NodeWindow, Payload, ProcessKey, Program,
    ProgramOf, PropertyRead, PropertyReads, Reading, ServedBy, Tell, Time, Told, UiaProperty,
};

use crate::arena::{Lent, Names};
use crate::node::{AnswerPrograms, backend_by_class, nearest_window, place, probe, top};
use crate::platform::{
    Access, Ancestor, Call, CallError, Condition, Opens, Platform, UnopenedElement, Value, Windows,
};
use crate::platform::{Apis, WindowReads};
use crate::values::{self, Nearest, Unread, uia};
use verbatim_windows_calls::api::{ClockApi, ProcessApi, WindowsApi};

/// An event, as the callback that heard it posts it. The callback reads
/// Windows' own state and the event's cache, and decides nothing.
#[derive(serde::Serialize, Debug)]
pub struct Heard<E> {
    /// What it says.
    pub about: About,
    /// The object it names.
    pub object: Object<E>,
}

/// What an event says beside its object.
#[derive(serde::Serialize, Clone, Debug)]
pub struct About {
    /// What happened.
    pub kind: EventKind,
    /// The process that serves the object, as Windows names it.
    pub process: Pid,
    /// That process as a message names it, `None` once it had ended: read
    /// on the callback's thread, so it can be older than what the reader's
    /// root has taken since.
    // PERF(port): read again for each event, as the callback keeps nothing.
    pub program: Option<Program>,
    /// When it arrived.
    pub at: Time,
    /// Its window, if that was hung then.
    pub hung: Option<Box<WindowFacts>>,
    /// The properties its kind caches.
    pub cached: PropertyReads,
    /// What its kind brings beyond them.
    pub payload: Payload,
}

/// The programs the windows a message names are served by and of, as their
/// reader read them, so that its root knows each before Core is told what
/// names it, as it does an event's process.
pub type Programs = BTreeSet<ProcessKey>;

/// Adds the programs `window` names to `programs`.
pub fn named_programs(programs: &mut Programs, window: &NodeWindow) {
    if let ServedBy::Process(key) = window.process {
        programs.insert(key);
    }
    if let ProgramOf::Owner(program) = &window.program {
        programs.insert(program.key);
    }
}

impl About {
    /// The event as Core is told it, of the program `process`, with nothing
    /// found.
    #[must_use]
    pub fn tell(self, process: ProcessKey, object: Told, window: TellWindow) -> Tell {
        Tell {
            kind: self.kind,
            process,
            at: self.at,
            object,
            cached: self.cached,
            payload: self.payload,
            window,
            checked: None,
        }
    }

    /// The report that its window is hung, if it is, of the program
    /// `process`. No reader keeps a mark of one: Core alone judges when a
    /// stall begins and ends.
    #[must_use]
    pub fn hang(&self, process: ProcessKey) -> Option<Tell> {
        let facts = self.hung.clone()?;
        let about = Self {
            kind: EventKind::HungWindow,
            cached: PropertyReads::default(),
            payload: Payload::None,
            ..self.clone()
        };
        let window = Told::Msaa(MsaaIds {
            window: facts.window.handle,
            object: 0,
            child: 0,
        });
        Some(about.tell(process, window, Ok(Some(facts))))
    }
}

/// The object an event names.
#[derive(serde::Serialize, Debug)]
pub enum Object<E> {
    /// A UI Automation element.
    Uia {
        /// It.
        element: UnopenedElement<E>,
        /// Its runtime id, from the event's cache.
        runtime_id: ElementKey,
    },
    /// An MSAA object.
    Msaa(Box<Msaa>),
}

/// An MSAA object an event names, with what Windows says as it arrives.
#[derive(serde::Serialize, Clone, Debug)]
pub struct Msaa {
    /// Its ids.
    pub ids: MsaaIds,
    /// Its window, with its facts ([`acceptance`]).
    pub window: TellWindow,
    /// What is in front.
    pub front: Front,
}

/// What Windows says is in front, each `None` where Windows names none.
#[derive(serde::Serialize, Clone, Debug)]
pub struct Front {
    /// The foreground window, with its facts; `None` when Windows names
    /// none, or it has gone by the time its facts are read.
    pub foreground: Option<Foreground>,
    /// The active window of the foreground thread.
    pub active: Option<WindowHandle>,
}

/// The foreground window, with the facts a window is judged against.
#[derive(serde::Serialize, Clone, Debug)]
pub struct Foreground {
    /// The window.
    pub handle: WindowHandle,
    /// Its class.
    pub class: Class,
    /// The process that serves it.
    pub process: ServingProcess,
    /// Its root owner.
    pub root_owner: Option<WindowHandle>,
}

impl Front {
    /// What is in front now.
    pub fn read<P: Windows>(platform: &mut P) -> Self {
        let foreground = platform.foreground().and_then(|handle| {
            let facts = platform.window(handle)?;
            Some(Foreground {
                handle,
                class: Class::of(facts.class),
                process: facts.process,
                root_owner: platform.ancestor(handle, Ancestor::RootOwner),
            })
        });
        let thread = platform.foreground_thread();
        Self {
            foreground,
            active: thread.and_then(|thread| thread.active),
        }
    }

    /// The foreground window.
    #[must_use]
    pub fn window(&self) -> Option<WindowHandle> {
        self.foreground.as_ref().map(|foreground| foreground.handle)
    }

    /// Has a window's facts say how it stands to what is in front. No window
    /// stands to a missing one, as none does to NVDA's 0 for it
    /// (`eventHandler.py` 537 and 544 to 553).
    pub fn judge(&self, facts: &mut WindowFacts) {
        // What is in front is top-level, so it is over what has it as root.
        let relation = |window, root, to: WindowHandle| {
            if to == window {
                WindowRelation::Equal
            } else if to == root {
                WindowRelation::Under
            } else {
                WindowRelation::Outside
            }
        };
        let (window, root) = (facts.window.handle, facts.root.handle);
        let root_owner = facts.root_owner.handle;
        facts.foreground = self.foreground.as_ref().map(|front| InFront {
            window: front.handle,
            class: front.class.clone(),
            process: front.process,
            window_is: relation(window, root, front.handle),
            root_owner_is: relation(root_owner, root_owner, front.handle),
            same_root_owner: front.root_owner == Some(root_owner),
        });
        facts.active = self.active.map(|active| Active {
            window: active,
            window_is: relation(window, root, active),
        });
    }
}

/// UI Automation's number for the process id, which every event's cache
/// holds.
const PROCESS_ID: UiaPropertyId = UiaPropertyId(30002);

/// The properties of an event of `kind` its callback reads from the
/// event's cache, with `changed`, the property whose change it tells.
fn uia_cached(
    kind: EventKind,
    changed: Option<PropertyId>,
) -> (Vec<UiaProperty>, Vec<UiaProperty>) {
    // The check worker reads the parent's id, which is a call.
    let cached = kind.entry().cached.iter().copied();
    let cached = cached.filter(|id| *id != PropertyId::ParentAutomationId);
    let cached: Vec<_> = cached.filter_map(uia_property).collect();
    let all = cached
        .iter()
        .copied()
        .chain(changed.and_then(uia_property))
        .collect();
    (cached, all)
}

/// `id` as UI Automation reads it. The event table names only properties
/// UI Automation reads for a UI Automation event, so one it has no read of
/// is a defect of the table, logged and not read.
fn uia_property(id: PropertyId) -> Option<UiaProperty> {
    let property = UiaProperty::of(id);
    if property.is_none() {
        tracing::error!(target: DEFECT_TARGET, ?id,
            "a UI Automation event names a property UI Automation does not read");
    }
    property
}

/// The cache request of an event of `kind` that tells a change of
/// `changed`: what its sender is to be cached with for [`uia_heard`].
#[must_use]
pub fn uia_cache(kind: EventKind, changed: Option<PropertyId>) -> Vec<UiaPropertyId> {
    let (_, all) = uia_cached(kind, changed);
    let mut cache = values::cache_for(&all);
    cache.push(PROCESS_ID);
    cache
}

/// What a UI Automation callback posts for an event of `kind` whose sender
/// is `sender`, cached as [`uia_cache`] asks, and which tells `change`, a
/// changed property with its new value, or why the value could not be
/// read, for a property-change event:
/// its runtime id, its own window, its process from the cache, what its
/// kind caches, and the stamps every event takes ([`stamped`]). A property
/// of the sender's nearest window is read from `nearest`, a follow's window
/// ([`crate::run::FollowedElement`]), or else from the sender's own window, and has no value
/// when the sender has none.
///
/// # Errors
///
/// [`NotHeard`] for an event that is not told to Core.
pub fn uia_heard<P: Apis>(
    platform: &mut Platform<P>,
    kind: EventKind,
    (sender, nearest): (P::Element, Option<WindowHandle>),
    change: Option<(PropertyId, Result<Value, AppFailure>)>,
) -> Result<Heard<P::Element>, NotHeard> {
    let (cached, _) = uia_cached(kind, change.as_ref().map(|(property, _)| *property));
    let runtime_id = platform
        .runtime_id(&sender)
        .map_err(NotHeard::NoRuntimeId)?;
    let window = values::own_window(platform, &sender);
    let nearest = Nearest::of(nearest, window);
    // A process that cannot be read is none: the event is not heard.
    let process = match platform.cached(&sender, PROCESS_ID, Access::Plain) {
        // A process id of 0, or below, names no process.
        Ok(Value::I4(pid)) => u32::try_from(pid).ok().and_then(Pid::known),
        Ok(
            Value::Absent
            | Value::Bool(_)
            | Value::R8(_)
            | Value::Text(_)
            | Value::I4s(_)
            | Value::R8s(_)
            | Value::Mixed,
        ) => None,
        // The event's cache request always holds the process, so a failed
        // read is a defect, logged as one; its window's process stands in.
        Err(error) => {
            values::cache_failed(PROCESS_ID, error);
            None
        }
    };
    let cached = values::read_element(platform, &sender, nearest, &cached).map_err(not_heard)?;
    let payload = change.map(|change| property_changed(platform, (&sender, nearest), change));
    let payload = payload.transpose()?;
    let about = stamped(
        &mut platform.reads(),
        kind,
        (process, window),
        cached,
        payload,
    )
    .ok_or(NotHeard::NoProcess)?;
    // Put on its way only once it is heard, so that no path drops it in
    // transit.
    let object = Object::Uia {
        element: UnopenedElement::of::<P>(sender),
        runtime_id,
    };
    Ok(Heard { about, object })
}

/// Why a UI Automation event is not told to Core ([`uia_heard`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotHeard {
    /// Its sender's runtime id could not be read, for this error.
    NoRuntimeId(CallError),
    /// Windows names no process for it.
    NoProcess,
    /// Its sender, or a window read with it, was gone when its cache was
    /// read: the event is not heard, as NVDA drops an event whose object it
    /// cannot make (`nvda/source/UIAHandler/__init__.py`,
    /// `IUIAutomationEventHandler_HandleAutomationEvent`).
    Gone,
    /// A read of its cache was refused, which a callback's reads never are:
    /// a defect.
    Refused,
    /// A read of its cache broke the reader's own rule, logged on the
    /// defect target where it was found.
    Defect,
}

/// Why an event whose sender's cache could not be read is not heard.
const fn not_heard(unread: Unread) -> NotHeard {
    match unread {
        Unread::Gone => NotHeard::Gone,
        Unread::Refused => NotHeard::Refused,
        Unread::Defect => NotHeard::Defect,
    }
}

/// A changed property with its new value. Core's states are made of several
/// properties, so theirs comes from the event's cache. Whether there are
/// suggestions is a call, which Core asks for.
///
/// # Errors
///
/// [`NotHeard`] when the states read from the sender's cache could not be
/// read, as the event's own read of that cache drops it: a window read with
/// it gone (`Gone`), a refusal or a defect.
fn property_changed<P: Apis>(
    platform: &mut Platform<P>,
    (sender, nearest): (&P::Element, Nearest),
    (property, value): (PropertyId, Result<Value, AppFailure>),
) -> Result<Payload, NotHeard> {
    let value = match value {
        // A failed property keeps its kind, logged as it was read.
        _ if property == PropertyId::States => {
            let states = uia_property(property).into_iter().collect::<Vec<_>>();
            let mut states =
                values::read_element(platform, sender, nearest, &states).map_err(not_heard)?;
            states.0.pop().map_or(Ok(None), |states| states.value)
        }
        // A new value of a type no reader reads is told as unread.
        Err(failure) => Err(failure),
        Ok(Value::Text(text)) if !text.is_empty() => Ok(Some(PropertyValue::Text(text))),
        Ok(Value::R8(number)) => Ok(Some(PropertyValue::Number(Number(number)))),
        Ok(
            Value::Absent
            | Value::Bool(_)
            | Value::I4(_)
            | Value::Text(_)
            | Value::I4s(_)
            | Value::R8s(_)
            | Value::Mixed,
        ) => Ok(None),
    };
    Ok(Payload::PropertyChanged { property, value })
}

/// What a sink of the listener's hooks hands the root of `callback`, heard
/// by a hook set for `hooked` among `kinds`: the filter's kept event, if
/// anything, built by [`win_heard`]; nothing for an event the filter drops,
/// one filtered over a replayed read the recording lacks, which the replay
/// listed, or a kind told nothing of ([`crate::win_event::told`]).
pub fn hooked_heard<A: WindowsApi + ProcessApi + ClockApi, E>(
    api: &mut A,
    hooked: crate::win_event::Hooked,
    kinds: &[crate::win_event::WinEventKind],
    callback: verbatim_windows_calls::api::MsaaCallback,
) -> Option<Heard<E>> {
    use crate::win_event::{ApiReads, Hooked, RawWinEvent, filter, told};
    let verbatim_windows_calls::api::MsaaCallback::WinEvent {
        event,
        window,
        object,
        child,
        ..
    } = callback;
    let raw = RawWinEvent {
        event,
        hwnd: window,
        id_object: object,
        id_child: child,
    };
    let mut reads = ApiReads::new(api);
    let kept = filter(raw, kinds, hooked == Hooked::DesktopName, &mut reads);
    if reads.missed() {
        return None;
    }
    let kept = kept?;
    // Every wanted event, with its raw id, which tells apart the events
    // one kind stands for, such as the four console updates.
    tracing::debug!(
        kind = ?kept.kind,
        event = format_args!("{event:#06x}"),
        hwnd = window,
        id_object = kept.id_object,
        id_child = child,
        "WinEvent received"
    );
    let kind = told(kept.kind)?;
    let ids = MsaaIds {
        window: WindowHandle::from(window),
        object: kept.id_object,
        child,
    };
    win_heard(&mut WindowReads(api), kind, ids)
}

/// What a `WinEvent` callback posts for an event of `kind` naming `ids`, its
/// window Windows' null handle for none: the window it
/// is taken to name ([`named_window`]), with its facts, what is in front,
/// and the stamps every event takes ([`stamped`]). `None` for an event with
/// no window, or whose process Windows does not name.
pub fn win_heard<A: WindowsApi + ProcessApi + ClockApi, E>(
    platform: &mut WindowReads<'_, A>,
    kind: EventKind,
    ids: MsaaIds,
) -> Option<Heard<E>> {
    let named = Some(ids.window).filter(|window| window.0 != 0);
    let (handle, window) = named_window(platform, kind, named)?;
    let ids = MsaaIds {
        window: handle,
        ..ids
    };
    let front = Front::read(platform);
    let object = Object::Msaa(Box::new(Msaa { ids, window, front }));
    let cached = PropertyReads::default();
    // The old listener's read and NVDA's (`processDesktopSwitchWinEvent`),
    // made as the event arrives.
    let payload = (kind == EventKind::DesktopSwitch).then(|| Payload::DesktopSwitch {
        input_desktop_open: platform.input_desktop_opens(),
    });
    let about = stamped(platform, kind, (None, Some(handle)), cached, payload)?;
    Some(Heard { about, object })
}

/// What every event is stamped with as it arrives: its process, the one
/// its window's names when the event names none, what Windows says of that
/// process, the time, and its window's facts when that window is hung.
/// `None` for an event whose process Windows does not name, as for a window
/// that has gone: nothing tells Core of an event of a process it was not
/// told of.
fn stamped<A: WindowsApi + ProcessApi + ClockApi>(
    platform: &mut WindowReads<'_, A>,
    kind: EventKind,
    (process, window): (Option<Pid>, Option<WindowHandle>),
    cached: PropertyReads,
    payload: Option<Payload>,
) -> Option<About> {
    // UI Automation's own process for the element first, and with none the
    // window's serving process; a console whose host is unread names none.
    let process = match process {
        Some(pid) => pid,
        None => match platform.window(window?)?.process {
            ServingProcess::Process(pid) => pid,
            ServingProcess::UnreadConsole => return None,
        },
    };
    let program = platform.program(process);
    let hung = window.filter(|window| platform.hung(*window));
    let hung = hung.and_then(|window| acceptance(platform, window));
    Some(About {
        kind,
        process,
        program,
        at: platform.now(),
        hung,
        cached,
        payload: payload.unwrap_or(Payload::None),
    })
}

/// The calls to make as an event is delivered.
#[derive(serde::Serialize, Debug)]
pub struct EventCheck<E> {
    /// The event.
    pub about: About,
    /// The element it names.
    pub element: UnopenedElement<E>,
    /// Its runtime id.
    pub runtime_id: ElementKey,
    /// The application's probes of the last half second, by window.
    pub probes: BTreeMap<WindowHandle, Probe>,
}

/// What the calls found.
#[derive(serde::Serialize, Debug)]
pub struct CheckedEvent<E> {
    /// The event, with the properties found beside those that came with it.
    pub about: About,
    /// The runtime id of the element it names.
    pub runtime_id: ElementKey,
    /// The element, in its nearest window when the check placed it there.
    pub element: CheckedElement<E>,
    /// That window's owner ([`Programs`]).
    pub programs: Programs,
    /// That window's facts.
    pub window: TellWindow,
    /// The probe of its window that stands, when its class does not say.
    pub probe: Option<Probe>,
    /// Whether it has the keyboard focus, when read.
    pub keyboard_focus: Option<Result<bool, NoAnswer>>,
    /// Whether each kept element still has it.
    pub kept: Vec<(Id, Result<bool, NoAnswer>)>,
}

/// A checked event's element, with the nearest window the same check found
/// it in, in which its root can keep it.
#[derive(serde::Serialize, Debug)]
pub enum CheckedElement<E> {
    /// Found in its nearest window.
    Placed(Lent<E>),
    /// In no window the check found.
    Unplaced(UnopenedElement<E>),
}

impl<E> CheckedElement<E> {
    /// The element, let go of its window.
    #[must_use]
    pub fn into_element(self) -> UnopenedElement<E> {
        match self {
            Self::Placed(lent) => lent.into_element(),
            Self::Unplaced(element) => element,
        }
    }
}

impl<E> EventCheck<E> {
    /// What a newer event replaces it by.
    pub(crate) fn merge_key(&self) -> Option<MergeKey> {
        let element = Merged::element(self.runtime_id.clone());
        MergeKey::of(self.about.kind, &self.about.payload, element)
    }
}

impl<E: Clone> EventCheck<E> {
    /// Makes the calls, on it and on the kept elements with its runtime id, in
    /// the order of NVDA's handler for the event
    /// (`UIAHandler/__init__.py` 874 to 960 for a focus, 819 to 832 for the
    /// others, and 1114 to 1119 for a notification).
    pub(crate) fn run<P: Apis<Element = E>>(
        self,
        platform: &mut Platform<P>,
        kept: &Names<E>,
        may_block: &impl Opens<E>,
    ) -> CheckedEvent<E> {
        let Self {
            about,
            element,
            runtime_id,
            probes,
        } = self;
        // It is opened on the worker, which hands a copy back to its root.
        let element = element.open(may_block);
        let notification = about.kind == EventKind::UiaNotification;
        let focus = matches!(about.kind, EventKind::UiaFocus | EventKind::UiaMenuOpened);
        let mut found = CheckedEvent {
            element: CheckedElement::Unplaced(UnopenedElement::of::<P>(element.clone())),
            programs: Programs::new(),
            window: Ok(None),
            about: about.clone(),
            runtime_id,
            probe: None,
            keyboard_focus: None,
            kept: Vec::new(),
        };
        let window = match nearest_window(platform, &element) {
            Ok(Some(window)) => window,
            Ok(None) => return found,
            // NVDA's notification handler takes a failed walk as no window.
            Err(error) if notification => {
                let _ = error.into_message("a notification's walk to its window is no window");
                return found;
            }
            Err(error) => {
                found.window = Err(error.into_message("the walk to the event's window"));
                return found;
            }
        };
        if !notification {
            found.probe = standing_probe(&probes, platform, window);
        }
        if focus {
            let kept = kept.iter();
            let kept = kept.map(|(id, kept)| {
                let element = kept.element.clone().open(may_block);
                (*id, has_focus(platform, &element))
            });
            found.kept = kept.collect();
        }
        found.window = Ok(acceptance(platform, window));
        // The event's process was read as it was stamped.
        let mut reads = AnswerPrograms::seeded(about.process, about.program.clone());
        let placed = place(platform, &mut reads, window).ok();
        if let Some((place, _)) = placed {
            named_programs(&mut found.programs, &place);
            let element = found.element.into_element();
            found.element = CheckedElement::Placed(Lent::new(element, place));
        }
        if focus {
            focus_reads(&about, platform, &element, &mut found);
        }
        found
    }
}

/// The reads NVDA's focus handler makes once it has accepted the window:
/// what chooses the element's class, then its own keyboard focus.
fn focus_reads<P: Apis>(
    about: &About,
    platform: &mut Platform<P>,
    element: &P::Element,
    found: &mut CheckedEvent<P::Element>,
) {
    // A cached value whose read failed is none, as NVDA's getters empty a
    // failed read; the failure was logged as it was read.
    let cached = |id| match &about.cached.answer(id)?.value {
        Ok(value) => value.as_ref(),
        Err(AppFailure::TimedOut | AppFailure::Unreadable | AppFailure::Code(_)) => None,
    };
    let is = |role| cached(PropertyId::Role) == Some(&PropertyValue::Role(role));
    let class =
        |name: &str| cached(PropertyId::ClassName) == Some(&PropertyValue::Text(name.to_owned()));
    let unnamed = cached(PropertyId::Name).is_none();
    if is(Role::MenuItem) && class("NetUITWMenuItem") && unnamed {
        let sibling = platform.walk(element, TreeStep::Previous, &Condition::Raw, &[]);
        let sibling = sibling
            .map(|sibling| sibling.is_some())
            .map_err(|error| error.into_message("a placeholder's sibling read"));
        // NVDA's placeholder, whose focus is allowed with no read.
        if sibling != Ok(true) {
            return;
        }
    }
    // The task switcher's item is told by its parent.
    if is(Role::ListItem) && class("ListViewItem") {
        let parent = values::parent_automation_id(platform, element);
        let answers = &mut found.about.cached.0;
        answers.retain(|answer| answer.id != PropertyId::ParentAutomationId);
        answers.push(PropertyRead {
            id: PropertyId::ParentAutomationId,
            // Core takes a parent whose read failed as none, as NVDA's is
            // no switcher.
            value: parent_reading(parent),
        });
    }
    found.keyboard_focus = Some(has_focus(platform, element));
}

/// The probe of a window its class does not decide: one of `probes` begun
/// in the last half second stands, as NVDA's `isUIAWindow` keeps its
/// answers.
fn standing_probe<P: Apis>(
    probes: &BTreeMap<WindowHandle, Probe>,
    platform: &mut Platform<P>,
    window: WindowHandle,
) -> Option<Probe> {
    if backend_by_class(platform, window).is_some() {
        return None;
    }
    let began_us = platform.now().0;
    let standing = probes.get(&window);
    let standing = standing.filter(|probe| probe_stands(probe.began_us, began_us));
    if let Some(standing) = standing {
        return Some(*standing);
    }
    match probe(platform, window) {
        Ok(probe) => Some(probe),
        // A window gone has no probe: its facts, read next, say it is gone.
        Err(CallError::Gone) => None,
        Err(error @ (CallError::Failed(_) | CallError::Refused | CallError::Defect)) => {
            let _ = error.into_message("a checked event's probe");
            None
        }
    }
}

/// The parent's automation id as the tell carries it: a failed read keeps
/// its kind. A parent gone has no id, so the item is no task switcher's, as
/// an element whose parent cannot be made has none. A refusal, which an
/// event's check never meets, and a defect are logged on the defect target
/// and sent as none: a checked event is always told, since its check runs
/// once its event was heard, so it has no way to be dropped.
fn parent_reading(parent: Call<Option<String>>) -> Reading {
    match parent {
        Ok(id) => Ok(id.map(PropertyValue::Text)),
        Err(error) => match error.into_message("a parent's automation id read") {
            NoAnswer::Failed(why) => Err(why),
            NoAnswer::Gone | NoAnswer::Defect => Ok(None),
        },
    }
}

fn has_focus<P: Apis>(platform: &mut Platform<P>, element: &P::Element) -> Result<bool, NoAnswer> {
    match platform.current(element, uia::HAS_KEYBOARD_FOCUS, Access::Plain) {
        Ok(Value::Bool(focused)) => Ok(focused),
        Ok(other) => {
            let why = AppFailure::Unreadable;
            tracing::debug!(?other, ?why, "a keyboard focus read answered no Boolean");
            Err(NoAnswer::Failed(why))
        }
        Err(error) => Err(error.into_message("a keyboard focus read")),
    }
}

fn facet<P: Windows>(platform: &mut P, handle: WindowHandle) -> Option<Facet> {
    let facts = platform.window(handle)?;
    Some(Facet {
        handle,
        class: Class::of(facts.class),
        process: facts.process,
        thread: facts.thread,
    })
}

/// The window an MSAA event is taken to name, with its facts: the desktop for
/// none, and for one that has gone with the menu, the popup or the switcher
/// that ended (`IAccessibleHandler/internalWinEventHandler.py` 112 to 136).
pub fn named_window<P: Windows>(
    platform: &mut P,
    kind: EventKind,
    window: Option<WindowHandle>,
) -> Option<(WindowHandle, TellWindow)> {
    let ends = matches!(
        kind,
        EventKind::SwitchEnd | EventKind::MenuEnd | EventKind::PopupEnd
    );
    let window = match window {
        Some(window) if !ends || platform.window(window).is_some() => window,
        _ => platform.desktop()?,
    };
    Some((window, Ok(acceptance(platform, window))))
}

/// The facts Core's acceptance test judges a window by, from calls to
/// Windows alone. A window that does not exist is none.
pub fn acceptance<P: Windows>(platform: &mut P, window: WindowHandle) -> Option<Box<WindowFacts>> {
    facts(platform, window).map(Box::new)
}

fn facts<P: Windows>(platform: &mut P, window: WindowHandle) -> Option<WindowFacts> {
    let own = platform.window(window)?;
    let root = top(platform, window, Ancestor::Root)?;
    let root_owner = top(platform, window, Ancestor::RootOwner)?;
    let parent = platform.ancestor(window, Ancestor::Parent);
    let front = Front::read(platform);
    let mut facts = WindowFacts {
        parent_class: parent
            .and_then(|parent| platform.window(parent))
            .map(|parent| Class::of(parent.class)),
        topmost: Topmost::of(own.topmost, platform.window(root)?.topmost),
        foreground: None,
        active: None,
        desktop: platform.desktop() == Some(window),
        window: facet(platform, window)?,
        root: facet(platform, root)?,
        root_owner: facet(platform, root_owner)?,
    };
    front.judge(&mut facts);
    Some(facts)
}

/// The properties an outpost follows on the focus, each by UI Automation's
/// id, with the property Core is told of when it changes (UI Automation's
/// focus properties, NVDA's local group's properties), in UI Automation's
/// order, read by the outpost's registration live and by the replay's
/// delivery of a recorded property change.
pub const FOLLOWED: [(UiaPropertyId, PropertyId); 8] = [
    (crate::values::uia::NAME, PropertyId::Name),
    (crate::values::uia::VALUE, PropertyId::Value),
    (crate::values::uia::RANGE_VALUE, PropertyId::RangeValue),
    (crate::values::uia::TOGGLE_STATE, PropertyId::States),
    (crate::values::uia::IS_ENABLED, PropertyId::States),
    (crate::values::uia::EXPAND_STATE, PropertyId::States),
    (crate::values::uia::HELP_TEXT, PropertyId::Description),
    (crate::values::uia::CONTROLLER_FOR, PropertyId::Suggestions),
];

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use tracing::Level;
    use verbatim_model::Pid;
    use verbatim_model::event_kind::EventKind;
    use verbatim_protocol::peer::{AppFailure, NoAnswer, Payload, PropertyReads, Time};

    use super::{About, CheckedEvent, EventCheck, has_focus};
    use crate::arena::Names;
    use crate::platform::{Access, CallError, Condition, UnopenedElement, Value};
    use crate::scripted::{Apis, MayBlock, el, logged, scripted};
    use crate::values::uia;
    use verbatim_windows_calls::api::uia::{TreeStep, UiaPropertyId};
    use verbatim_windows_calls::object::ObjectId;

    /// The check of a focus on "sender", which is no window, whose walk up
    /// to its nearest window answers `walk`; of a notification when
    /// `notification`.
    fn checked(
        notification: bool,
        walk: Result<Option<ObjectId>, CallError>,
    ) -> CheckedEvent<ObjectId> {
        let mut script = scripted();
        script
            .world()
            .caches("sender", uia::NATIVE_WINDOW, &Value::Absent);
        let windowed = Condition::Not(Box::new(Condition::Property(
            UiaPropertyId(30020),
            verbatim_windows_calls::api::uia::ConditionValue::I4(0),
        )));
        let walk_to = (TreeStep::Normalize, &windowed, &[UiaPropertyId(30020)]);
        if walk == Err(CallError::Refused) {
            // The walk is the check's first counted call.
            script.world().refuse_from(0);
        } else {
            script
                .world()
                .walk(el("sender"), walk_to.0, walk_to.1, walk_to.2, walk);
        }
        let (kind, payload) = if notification {
            let payload = Payload::Notification {
                kind: verbatim_model::NotificationKind::Other,
                processing: verbatim_model::NotificationProcessing::All,
                text: String::new(),
                activity: String::new(),
            };
            (EventKind::UiaNotification, payload)
        } else {
            (EventKind::UiaFocus, Payload::None)
        };
        let check = EventCheck {
            about: About {
                kind,
                process: Pid(8120),
                program: None,
                at: Time(0),
                hung: None,
                cached: PropertyReads::default(),
                payload,
            },
            element: UnopenedElement::of::<Apis>(el("sender")),
            runtime_id: verbatim_protocol::peer::fixtures::element_key(&[42, 1]),
            probes: BTreeMap::new(),
        };
        let found = check.run(&mut script, &Names::new(), &MayBlock);
        assert!(script.world().done(), "{script:?}");
        found
    }

    /// A walk to the event's window that failed is sent with why, logged
    /// once where the check takes it: a failure at debug, and a refusal,
    /// which an event's check never meets, as a defect. A notification's is
    /// no window, as NVDA's handler takes it, logged the same.
    #[test]
    fn a_failed_walk_to_the_events_window_is_sent_with_why() {
        let timed_out = || Err(CallError::Failed(AppFailure::TimedOut));
        let (found, lines) = logged(|| checked(false, timed_out()));
        assert_eq!(format!("{:?}", found.window), "Err(Failed(TimedOut))");
        assert_eq!(lines, [(false, Level::DEBUG)]);
        let (found, lines) = logged(|| checked(false, Err(CallError::Refused)));
        assert_eq!(format!("{:?}", found.window), "Err(Defect)");
        assert_eq!(lines, [(true, Level::ERROR)]);
        let (found, lines) = logged(|| checked(true, timed_out()));
        assert_eq!(format!("{:?}", found.window), "Ok(None)");
        assert_eq!(lines, [(false, Level::DEBUG)]);
        let (found, lines) = logged(|| checked(false, Ok(None)));
        assert_eq!(format!("{:?}", found.window), "Ok(None)");
        assert_eq!(lines, []);
    }

    /// The check of a focus on "sender", cached with `cached`, in Notepad's
    /// document window, every call it makes scripted, the further reads
    /// its cached values ask scripted by `more`, its own keyboard focus
    /// read when `reads_focus`.
    fn focus_checked(
        cached: PropertyReads,
        more: impl FnOnce(&mut crate::scripted::Script),
        reads_focus: bool,
    ) -> CheckedEvent<ObjectId> {
        use crate::platform::{Ancestor, Style, WindowFacts};
        use verbatim_model::window::ServingProcess;
        use verbatim_model::{ThreadId, WindowHandle};
        let facts = |class: &str| WindowFacts {
            class: class.to_owned(),
            process: ServingProcess::Process(Pid(8120)),
            program: Pid(8120),
            thread: ThreadId::new(8124).expect("a thread"),
            visible: true,
            topmost: false,
            style: Style(0),
        };
        let mut script = scripted();
        let world = script.world();
        world.caches("sender", uia::NATIVE_WINDOW, &Value::I4(31));
        world.window(WindowHandle(31), Some(facts("RichEditD2DPT")));
        world.window(WindowHandle(30), Some(facts("Notepad")));
        world.ancestor(WindowHandle(31), Ancestor::Root, Some(WindowHandle(30)));
        world.ancestor(
            WindowHandle(31),
            Ancestor::RootOwner,
            Some(WindowHandle(30)),
        );
        world.ancestor(WindowHandle(31), Ancestor::Parent, Some(WindowHandle(30)));
        world.desktop(Some(WindowHandle(10)));
        world.foreground(Some(WindowHandle(30)));
        world.foreground_thread(None);
        world.ancestor(
            WindowHandle(30),
            Ancestor::RootOwner,
            Some(WindowHandle(30)),
        );
        world.now(Time(0));
        // Its class does not decide its interface: its provider is asked.
        world.provider(
            WindowHandle(31),
            Ok::<_, CallError>(verbatim_model::objects::ProviderAnswer::Provider),
        );
        if reads_focus {
            world.current(
                el("sender"),
                uia::HAS_KEYBOARD_FOCUS,
                Access::Plain,
                Ok(Value::Bool(true)),
            );
        }
        more(world);
        let check = EventCheck {
            about: About {
                kind: EventKind::UiaFocus,
                process: Pid(8120),
                program: None,
                at: Time(0),
                hung: None,
                cached,
                payload: Payload::None,
            },
            element: UnopenedElement::of::<Apis>(el("sender")),
            runtime_id: verbatim_protocol::peer::fixtures::element_key(&[42, 1]),
            probes: BTreeMap::new(),
        };
        let found = check.run(&mut script, &Names::new(), &MayBlock);
        assert!(script.world().done(), "{script:?}");
        found
    }

    /// The check of a focus on Notepad's document in its own window: the
    /// window's facts are read, the element is placed in it, and its own
    /// keyboard focus is read, as NVDA's focus handler does.
    #[test]
    fn a_focus_in_its_window_is_placed_with_its_keyboard_focus() {
        let found = focus_checked(PropertyReads::default(), |_| {}, true);
        assert!(
            matches!(found.element, super::CheckedElement::Placed(_)),
            "{:?}",
            found.element
        );
        assert_eq!(found.keyboard_focus, Some(Ok(true)));
        assert!(matches!(found.window, Ok(Some(_))), "{:?}", found.window);
        assert!(found.probe.is_some(), "{:?}", found.probe);
    }

    /// A focused item of a list view, as the task switcher's are, is told
    /// with its parent's automation id, which tells the switcher's apart
    /// (NVDA's `UIAHandler` chooses the switcher's class by it).
    #[test]
    fn a_list_view_items_focus_is_told_with_its_parents_automation_id() {
        use verbatim_model::Role;
        use verbatim_model::property::{PropertyId, PropertyValue};
        use verbatim_protocol::peer::PropertyRead;
        let cached = PropertyReads(vec![
            PropertyRead {
                id: PropertyId::Role,
                value: Ok(Some(PropertyValue::Role(Role::ListItem))),
            },
            PropertyRead {
                id: PropertyId::ClassName,
                value: Ok(Some(PropertyValue::Text("ListViewItem".to_owned()))),
            },
        ]);
        let found = focus_checked(
            cached,
            |world| {
                let cache = [uia::AUTOMATION_ID];
                world.walk(
                    el("sender"),
                    TreeStep::Parent,
                    &Condition::Raw,
                    &cache,
                    Ok::<_, CallError>(Some(el("switcher"))),
                );
                world.caches(
                    "switcher",
                    uia::AUTOMATION_ID,
                    &Value::Text("SwitchItemListControl".to_owned()),
                );
            },
            true,
        );
        let parent = found
            .about
            .cached
            .0
            .iter()
            .find(|read| read.id == PropertyId::ParentAutomationId);
        assert_eq!(
            parent.map(|read| &read.value),
            Some(&Ok(Some(PropertyValue::Text(
                "SwitchItemListControl".to_owned()
            ))))
        );
        assert_eq!(found.keyboard_focus, Some(Ok(true)));
    }

    /// An unnamed Office menu item with no item before it is NVDA's
    /// placeholder, whose focus is allowed with no read of its own keyboard
    /// focus; with an item before it, its keyboard focus is read.
    #[test]
    fn an_office_menu_placeholders_focus_reads_no_keyboard_focus() {
        use verbatim_model::Role;
        use verbatim_model::property::{PropertyId, PropertyValue};
        use verbatim_protocol::peer::PropertyRead;
        let cached = || {
            PropertyReads(vec![
                PropertyRead {
                    id: PropertyId::Role,
                    value: Ok(Some(PropertyValue::Role(Role::MenuItem))),
                },
                PropertyRead {
                    id: PropertyId::ClassName,
                    value: Ok(Some(PropertyValue::Text("NetUITWMenuItem".to_owned()))),
                },
            ])
        };
        for (before, focus) in [(None, None), (Some(el("before")), Some(Ok(true)))] {
            let found = focus_checked(
                cached(),
                |world| {
                    world.walk(
                        el("sender"),
                        TreeStep::Previous,
                        &Condition::Raw,
                        &[],
                        Ok::<_, CallError>(before),
                    );
                },
                before.is_some(),
            );
            assert_eq!(found.keyboard_focus, focus, "{before:?}");
        }
    }

    /// A keyboard focus read that answers no Boolean is unreadable; one that
    /// failed keeps its kind; a refusal is a defect. Each is logged once.
    #[test]
    fn a_keyboard_focus_read_with_no_answer_says_why() {
        let debug = vec![(false, Level::DEBUG)];
        let cases = [
            (Ok(Value::Bool(true)), Ok(true), Vec::new()),
            (
                Ok(Value::I4(1)),
                Err(NoAnswer::Failed(AppFailure::Unreadable)),
                debug.clone(),
            ),
            (
                Err(CallError::Failed(AppFailure::TimedOut)),
                Err(NoAnswer::Failed(AppFailure::TimedOut)),
                debug,
            ),
            (Err(CallError::Gone), Err(NoAnswer::Gone), Vec::new()),
            (
                Err(CallError::Refused),
                Err(NoAnswer::Defect),
                vec![(true, Level::ERROR)],
            ),
        ];
        for (answer, expected, expected_lines) in cases {
            let mut script = scripted();
            let focus = uia::HAS_KEYBOARD_FOCUS;
            if answer == Err(CallError::Refused) {
                // The read is the only counted call.
                script.world().refuse_from(0);
            } else {
                script
                    .world()
                    .current(el("sender"), focus, Access::Plain, answer);
            }
            let (focused, lines) = logged(|| has_focus(&mut script, &el("sender")));
            assert_eq!(focused, expected);
            assert_eq!(lines, expected_lines, "{expected:?}");
            assert!(script.world().done(), "{script:?}");
        }
    }
}

#[cfg(test)]
#[path = "event_tests.rs"]
mod stamp_tests;
