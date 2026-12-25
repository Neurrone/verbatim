//! An event as a reader hears it: what the callback stamps on it, and the
//! calls NVDA's handler for it makes as it is delivered, which the
//! listener's check worker makes (ADR 0003, "Terms"). Core judges what they
//! find.

mod check;

use std::collections::BTreeSet;
use std::num::NonZeroU64;
use std::sync::Arc;
use verbatim_log::{self as log, Category};
use verbatim_windows_calls::api::uia::UiaPropertyId;

use verbatim_model::class::Class;
use verbatim_model::objects::ElementKey;
use verbatim_model::objects::WindowRelation;
use verbatim_model::property::{Number, PropertyId, PropertyValue, ValueKind};
use verbatim_model::window::ServingProcess;
use verbatim_model::{
    NotificationKind, NotificationProcessing, Origin, Percent, Pid, Role, TraceId, WindowHandle,
};
use verbatim_protocol::peer::window::{Active, InFront, Topmost, WindowFacts};
use verbatim_protocol::peer::{
    AppFailure, Cached, CachedId, Changed, EventKind, HungTell, NodeWindow, ProcessKey, Program,
    ProgramOf, PropertyChange, PropertyReads, ServedBy, StateBy, Time, UiaEvent, UiaProperty,
};

use crate::node::top;
use crate::platform::{Access, Ancestor, CallErrorExt, UnopenedElement, Value, Windows};
use crate::platform::{CallError, CallbackApis, WindowReads, cached};
use crate::values::{self, Nearest, Unread, uia};
use verbatim_windows_calls::api::{
    ClockApi, EventNumbers, Missed, Misses, ProcessApi, WindowsApi, Witnessed,
};

use check::facet;
pub use check::{CheckedElement, CheckedEvent, EventCheck};

/// The traces a reader's events begin: `origin`'s, each numbered as its
/// callback is entered from the reader's one count ([`EventNumbers`]),
/// which its live sinks share and its `delivered` lines hold.
#[derive(Debug)]
pub struct EventTraces {
    origin: Origin,
    numbers: Arc<EventNumbers>,
}

impl EventTraces {
    /// The traces of `origin`'s events, none begun yet.
    #[must_use]
    pub fn new(origin: Origin) -> Self {
        Self {
            origin,
            numbers: Arc::default(),
        }
    }

    /// The count its events are numbered from, which its sinks take.
    #[must_use]
    pub fn numbers(&self) -> Arc<EventNumbers> {
        Arc::clone(&self.numbers)
    }

    /// The trace of the event numbered `number`.
    #[must_use]
    pub const fn of(&self, number: NonZeroU64) -> TraceId {
        TraceId::new(self.origin, number)
    }
}

/// An event, as the callback that heard it posts it. The callback reads
/// Windows' own state and the event's cache, and decides nothing.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
#[serde(bound(deserialize = "E: crate::saved::Element"))]
pub struct Heard<E> {
    /// What it says.
    pub about: About,
    /// The object it names.
    pub object: Object<E>,
}

/// What the listener's callbacks hand its root: a UI Automation event of
/// the desktop's, or a `WinEvent` its hook kept.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
#[serde(bound(deserialize = "E: crate::saved::Element"))]
pub enum Listened<E> {
    /// A UI Automation event.
    Uia(Heard<E>),
    /// A `WinEvent`, told as the hook heard it.
    WinEvent(verbatim_protocol::peer::WinEventTell),
}

/// What a UI Automation event says, by its kind.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub enum Said {
    /// The focus moved to its element.
    Focus,
    /// Another event of its element, with what its kind brings.
    Uia(UiaEvent),
    /// A change signal of a followed terminal.
    Terminal,
}

impl Said {
    /// Its kind.
    #[must_use]
    pub const fn kind(&self) -> EventKind {
        match self {
            Self::Focus => EventKind::UiaFocus,
            Self::Uia(event) => event.kind(),
            Self::Terminal => EventKind::TerminalChanged,
        }
    }

    /// What an event of `kind` says that brings nothing beside its
    /// element; `None` for any other.
    const fn bare(kind: EventKind, brought: &Brought) -> Option<Self> {
        let event = match (kind, brought) {
            (EventKind::UiaFocus, Brought::Nothing) => return Some(Self::Focus),
            (EventKind::TerminalChanged, Brought::Nothing) => return Some(Self::Terminal),
            (EventKind::UiaMenuOpened, Brought::Nothing) => UiaEvent::MenuOpened,
            (EventKind::UiaElementSelected, Brought::Nothing) => UiaEvent::ElementSelected,
            (EventKind::UiaWindowOpened, Brought::Nothing) => UiaEvent::WindowOpened,
            (EventKind::UiaSelectionAdded, Brought::Nothing) => UiaEvent::SelectionAdded,
            (EventKind::UiaSelectionRemoved, Brought::Nothing) => UiaEvent::SelectionRemoved,
            (EventKind::UiaLiveRegionChanged, Brought::Nothing) => UiaEvent::LiveRegionChanged,
            (EventKind::UiaToolTipOpened, Brought::Nothing) => UiaEvent::ToolTipOpened,
            (EventKind::UiaSystemAlert, Brought::Nothing) => UiaEvent::SystemAlert,
            (EventKind::UiaLayoutInvalidated, Brought::Nothing) => UiaEvent::LayoutInvalidated,
            (EventKind::UiaDragStarted, Brought::Nothing) => UiaEvent::DragStarted,
            (EventKind::UiaDragCancelled, Brought::Nothing) => UiaEvent::DragCancelled,
            (EventKind::UiaDragCompleted, Brought::Nothing) => UiaEvent::DragCompleted,
            (EventKind::UiaActiveTextPosition, Brought::Nothing) => UiaEvent::ActiveTextPosition,
            (EventKind::UiaTextChanged, Brought::Nothing) => UiaEvent::TextChanged,
            (EventKind::UiaTextSelectionChanged, Brought::Nothing) => {
                UiaEvent::TextSelectionChanged
            }
            _ => return None,
        };
        Some(Self::Uia(event))
    }
}

/// What a handler's invocation brings beside its sender. A desktop-wide
/// property's change brings nothing: its value is read from the event's
/// cache ([`brings`]), as NVDA reads the property and not the value the
/// event names.
#[derive(Debug)]
pub enum Brought {
    /// Nothing.
    Nothing,
    /// A followed property's change, with its new value, or why it could not
    /// be read.
    Change(Followed, Result<Value, AppFailure>),
    /// A notification's, as the event names them.
    Notification {
        /// What it says.
        text: String,
        /// `NotificationKind`'s number.
        kind: i32,
        /// `NotificationProcessing`'s number.
        processing: i32,
        /// Its activity's id.
        activity: String,
    },
}

/// The ids an event of `kind` is cached with beside its control's facts,
/// from which what it brings is read.
fn brings(kind: EventKind) -> &'static [UiaPropertyId] {
    const PROGRESS: &[UiaPropertyId] = &[
        uia::RANGE_VALUE,
        uia::RANGE_MINIMUM,
        uia::RANGE_MAXIMUM,
        uia::BOUNDING_RECTANGLE,
    ];
    let of_its_own = [
        (EventKind::UiaProgress, PROGRESS),
        (EventKind::UiaDragEffect, &[uia::DRAG_DROP_EFFECT]),
        (EventKind::UiaDropTargetEffect, &[uia::DROP_TARGET_EFFECT]),
    ];
    let found = of_its_own.into_iter().find(|(each, _)| *each == kind);
    found.map_or(&[], |(_, ids)| ids)
}

/// What an event says beside its object.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct About {
    /// What happened, with what its kind brings.
    pub said: Said,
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
    pub cached: Cached,
    /// The trace it began.
    pub trace: TraceId,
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
    /// Its kind.
    #[must_use]
    pub const fn kind(&self) -> EventKind {
        self.said.kind()
    }

    /// The report that its window is hung, if it is, of the program
    /// `process`. No reader keeps a mark of one: Core alone judges when a
    /// stall begins and ends.
    #[must_use]
    pub fn hang(&self, process: ProcessKey) -> Option<HungTell> {
        let window = self.hung.clone()?;
        Some(HungTell {
            window,
            process,
            at: self.at,
            trace: self.trace,
        })
    }
}

/// The UI Automation element an event names.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
#[serde(bound(
    serialize = "E: serde::Serialize",
    deserialize = "E: crate::saved::Element"
))]
pub struct Object<E> {
    /// It.
    #[serde(with = "crate::saved::unopened")]
    pub element: UnopenedElement<E>,
    /// Its runtime id, from the event's cache.
    pub runtime_id: ElementKey,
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
    ///
    /// # Errors
    ///
    /// `P`'s miss, a replay's alone.
    pub fn read<P: Windows>(platform: &mut P) -> Result<Self, P::Miss> {
        let foreground = match platform.foreground()? {
            Some(handle) => platform
                .window(handle)?
                .map(|facts| -> Result<Foreground, P::Miss> {
                    Ok(Foreground {
                        handle,
                        class: Class::of(facts.class),
                        process: facts.process,
                        root_owner: platform.ancestor(handle, Ancestor::RootOwner)?,
                    })
                }),
            None => None,
        };
        let thread = platform.foreground_thread()?;
        Ok(Self {
            foreground: foreground.transpose()?,
            active: thread.and_then(|thread| thread.active),
        })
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

/// A changed property as UI Automation reads it. The followed properties
/// ([`FOLLOWED`]) are all ones it reads, so one it has no read of is a
/// defect of theirs, logged and not read.
fn uia_property(id: PropertyId) -> Option<UiaProperty> {
    let property = UiaProperty::of(id);
    if property.is_none() {
        log::defect!(
            Category::Events,
            ?id,
            "a followed property's change names a property UI Automation does not read"
        );
    }
    property
}

/// What a followed property's change is told as, none as [`uia_property`].
fn changed(followed: Followed) -> Option<Changed> {
    match followed {
        Followed::States(by) => Some(Changed::States(by)),
        Followed::Property(id) => uia_property(id).map(Changed::Property),
    }
}

/// The cache request of an event of `kind` that tells a change of
/// `changed`: what its sender is to be cached with for [`uia_heard`], its
/// runtime id and its process always among it.
#[must_use]
pub fn uia_cache(kind: EventKind, changed: Option<PropertyId>) -> Vec<UiaPropertyId> {
    let cached = kind.entry().cached.iter().copied().map(UiaProperty::from);
    let all: Vec<_> = cached.chain(changed.and_then(uia_property)).collect();
    let mut cache = values::cache_for(&all);
    cache.extend([uia::RUNTIME_ID, uia::PROCESS_ID]);
    cache.extend(brings(kind));
    cache
}

/// What a UI Automation callback posts for an event of `kind` whose sender
/// is `sender`, cached as [`uia_cache`] asks, and which brings `brought`:
/// its runtime id, its own window, its process and what its kind caches,
/// each from the cache, and the stamps every event takes ([`stamped`]). A property
/// of the sender's nearest window is read from `nearest`, a follow's window
/// ([`crate::run::FollowedElement`]), or else from the sender's own window, and has no value
/// when the sender has none. Its API makes no call into an application.
///
/// # Errors
///
/// [`NotHeard`] for an event that is not told to Core.
pub fn uia_heard<P: CallbackApis + Witnessed>(
    api: &mut P,
    kind: EventKind,
    (sender, nearest): (P::Element, Option<WindowHandle>),
    brought: Brought,
    trace: TraceId,
) -> Result<Heard<P::Element>, NotHeard> {
    if unwanted(api, kind, &sender)? {
        return Err(NotHeard::Unwanted);
    }
    let runtime_id = match values::cached_runtime_id(api, &sender) {
        Ok(id) => id.ok_or(NotHeard::NoRuntimeId)?,
        // Logged as a defect where it was read.
        Err(CallError::Defect) => return Err(NotHeard::Defect),
        // The sender went while its cache was filled.
        Err(CallError::Failed(_) | CallError::Gone(_)) => return Err(NotHeard::Gone),
        Err(CallError::Refused) => return Err(NotHeard::Refused),
        Err(CallError::Missed(miss)) => return Err(NotHeard::Missed(miss)),
    };
    let window = values::own_window(api, &sender).map_err(NotHeard::Missed)?;
    let nearest = Nearest::of(nearest, window);
    // A process that cannot be read is none: the event is not heard.
    let process = match cached(api, &sender, uia::PROCESS_ID, Access::DefaultIfLacking).or_fail() {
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
        Err(CallError::Missed(miss)) => return Err(NotHeard::Missed(miss)),
        // Its window's process stands in.
        Err(error) => {
            error.log_taken("an event's process, taken as its window's");
            None
        }
    };
    let cached =
        values::read_element(api, &sender, nearest, kind.entry().cached).map_err(not_heard)?;
    let cached = told_cached(cached)?;
    let said = said(api, kind, (&sender, nearest), brought)?;
    let about = stamped(
        &mut WindowReads::new(api),
        said,
        (process, window),
        cached,
        trace,
    )
    .map_err(|miss| NotHeard::Missed(miss.into()))?
    .ok_or(NotHeard::NoProcess)?;
    // Put on its way only once it is heard, so that no path drops it in
    // transit.
    let object = Object {
        element: UnopenedElement::of::<P>(sender),
        runtime_id,
    };
    Ok(Heard { about, object })
}

/// Whether an event of `kind` is dropped by its sender's role, read from
/// the event's cache with no call, since Core would do nothing with it (ADR
/// 0003): a notification of a terminal's text area, one for each few lines
/// of its output, as a terminal's text is read for what is new and not told
/// by them; and a range value's change of anything but a progress bar, as a
/// scroll bar raises it too. A focused slider's is told by its follow; one
/// whose thumb has the focus is told by neither, where NVDA speaks it
/// (`SensitiveSlider.event_valueChange`, `NVDAObjects/UIA/__init__.py` 2714).
fn unwanted<P: CallbackApis + Witnessed>(
    api: &mut P,
    kind: EventKind,
    sender: &P::Element,
) -> Result<bool, NotHeard> {
    if !matches!(kind, EventKind::UiaNotification | EventKind::UiaProgress) {
        return Ok(false);
    }
    let mut read =
        values::read_element(api, sender, Nearest::Unread, &[CachedId::Role]).map_err(not_heard)?;
    // A role that could not be read drops nothing: Core judges the event.
    Ok(match read.0.pop().map(|role| role.value) {
        Some(Ok(Some(PropertyValue::Role(role)))) if kind == EventKind::UiaNotification => {
            role == Role::Terminal
        }
        Some(Ok(Some(PropertyValue::Role(role)))) => role != Role::ProgressBar,
        _ => false,
    })
}

/// What an event of `kind` from `sender` says, which brings `brought`.
///
/// # Errors
///
/// [`NotHeard`] as [`uia_heard`].
fn said<P: CallbackApis + Witnessed>(
    api: &mut P,
    kind: EventKind,
    (sender, nearest): (&P::Element, Nearest),
    brought: Brought,
) -> Result<Said, NotHeard> {
    let event = match (kind, brought) {
        (EventKind::UiaPropertyChanged, Brought::Change(property, value)) => {
            UiaEvent::PropertyChanged(property_changed(api, (sender, nearest), (property, value))?)
        }
        (EventKind::UiaProgress, Brought::Nothing) => progress(api, (sender, nearest))?,
        (EventKind::UiaDragEffect, Brought::Nothing) => UiaEvent::DragEffect {
            effect: brought_value(api, sender, uia::DRAG_DROP_EFFECT)?.map(values::text_of),
        },
        (EventKind::UiaDropTargetEffect, Brought::Nothing) => UiaEvent::DropTargetEffect {
            effect: brought_value(api, sender, uia::DROP_TARGET_EFFECT)?.map(values::text_of),
        },
        (
            EventKind::UiaNotification,
            Brought::Notification {
                text,
                kind,
                processing,
                activity,
            },
        ) => UiaEvent::Notification {
            text,
            kind: notification_kind(kind),
            processing: notification_processing(processing),
            activity,
        },
        (kind, brought) => {
            return Said::bare(kind, &brought).ok_or_else(|| {
                log::defect!(
                    Category::Events,
                    ?kind,
                    "a handler heard an event of a kind no handler hears so; it is dropped"
                );
                NotHeard::Defect
            });
        }
    };
    Ok(Said::Uia(event))
}

/// The value of `property` an event of `sender`'s is cached with, or why it
/// could not be read.
///
/// # Errors
///
/// [`NotHeard`] as [`uia_heard`].
fn brought_value<P: CallbackApis + Witnessed>(
    api: &mut P,
    sender: &P::Element,
    property: UiaPropertyId,
) -> Result<Result<Value, AppFailure>, NotHeard> {
    match cached(api, sender, property, Access::DefaultIfLacking).or_fail() {
        Ok(value) => Ok(Ok(value)),
        Err(CallError::Failed(failure)) => Ok(Err(failure)),
        Err(CallError::Refused) => Err(NotHeard::Refused),
        // A defect is logged where it was read. A cached property's read never
        // answers gone: `Asked` makes that the property's failure.
        Err(CallError::Defect | CallError::Gone(_)) => Err(NotHeard::Defect),
        Err(CallError::Missed(miss)) => Err(NotHeard::Missed(miss)),
    }
}

/// A progress bar's change, from its event's cache: its percentage along
/// its range, as NVDA's overlay makes it (`ProgressBar._get_value`,
/// `NVDAObjects/UIA/__init__.py` 2939), and the centre of its rectangle.
///
/// # Errors
///
/// [`NotHeard::NoValue`] for one with no finite range value.
fn progress<P: CallbackApis + Witnessed>(
    api: &mut P,
    (sender, nearest): (&P::Element, Nearest),
) -> Result<UiaEvent, NotHeard> {
    let Ok(Value::R8(value)) = brought_value(api, sender, uia::RANGE_VALUE)? else {
        return Err(NotHeard::NoValue);
    };
    let mut bound = |id| match brought_value(api, sender, id)? {
        Ok(Value::R8(bound)) => Ok(bound),
        // A bound not given is UI Automation's default.
        Ok(Value::Absent) => Ok(0.0),
        Ok(_) => Err(NotHeard::NoValue),
        Err(failure) => {
            log::debug!(
                Category::Events,
                ?failure,
                "a progress bar's bound is unread"
            );
            Err(NotHeard::NoValue)
        }
    };
    let (low, high) = (bound(uia::RANGE_MINIMUM)?, bound(uia::RANGE_MAXIMUM)?);
    let percent = Percent::of_range(value, low, high).ok_or(NotHeard::NoValue)?;
    let mut read =
        values::read_element(api, sender, nearest, &[CachedId::Rect]).map_err(not_heard)?;
    let place = match read.0.pop().map(|rect| rect.value) {
        Some(Ok(Some(PropertyValue::Rect(rect)))) => Some(rect.centre()),
        _ => None,
    };
    Ok(UiaEvent::Progress { percent, place })
}

/// UI Automation's `NotificationKind`, a number it does not name being any
/// other kind.
const fn notification_kind(kind: i32) -> NotificationKind {
    match kind {
        0 => NotificationKind::ItemAdded,
        1 => NotificationKind::ItemRemoved,
        2 => NotificationKind::ActionCompleted,
        3 => NotificationKind::ActionAborted,
        _ => NotificationKind::Other,
    }
}

/// UI Automation's `NotificationProcessing`. A number it does not name asks
/// for nothing to be left out, since NVDA says such a notification too: its
/// default handler looks at no processing (`event_UIA_notification`,
/// `NVDAObjects/UIA/__init__.py` 2528).
const fn notification_processing(processing: i32) -> NotificationProcessing {
    match processing {
        0 => NotificationProcessing::ImportantAll,
        1 => NotificationProcessing::ImportantMostRecent,
        3 => NotificationProcessing::MostRecent,
        4 => NotificationProcessing::CurrentThenMostRecent,
        _ => NotificationProcessing::All,
    }
}

/// Why a UI Automation event is not told to Core ([`uia_heard`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotHeard {
    /// Its sender has no runtime id, so nothing can name it to Core.
    NoRuntimeId,
    /// Windows names no process for it.
    NoProcess,
    /// Its sender, or a window read with it, was gone when its cache was
    /// read: the event is not heard, as NVDA drops an event whose object it
    /// cannot make (`nvda/source/UIAHandler/__init__.py`,
    /// `IUIAutomationEventHandler_HandleAutomationEvent`).
    Gone,
    /// Core would do nothing with it, by its sender's role ([`unwanted`]).
    Unwanted,
    /// A progress bar's change with no range value to tell.
    NoValue,
    /// A read of its cache was refused, which a callback's reads never are:
    /// a defect.
    Refused,
    /// A read of its cache broke the reader's own rule, logged as
    /// a defect where it was found.
    Defect,
    /// A read the replay's recording does not answer, which its source
    /// listed; never live.
    Missed(Missed),
}

/// The values an event was cached with, as its tell carries them.
///
/// # Errors
///
/// [`NotHeard::Defect`], logged, for a value not of its property's kind,
/// which only a defect of the reads gives.
fn told_cached(reads: PropertyReads) -> Result<Cached, NotHeard> {
    Cached::new(reads).map_err(|wrong| {
        log::defect!(
            Category::Events,
            ?wrong,
            "an event's cached value is not of its property's kind; the event is dropped"
        );
        NotHeard::Defect
    })
}

/// Why an event whose sender's cache could not be read is not heard.
const fn not_heard(unread: Unread) -> NotHeard {
    match unread {
        Unread::Gone(_) => NotHeard::Gone,
        Unread::Refused => NotHeard::Refused,
        Unread::Defect => NotHeard::Defect,
        Unread::Missed(miss) => NotHeard::Missed(miss),
    }
}

/// A changed property with its new value. Core's states and description are
/// made of several properties, so theirs come from the event's cache: a changed
/// help text is no description where there is a full one, as NVDA reads both
/// again (`_get_description`, `NVDAObjects/UIA/__init__.py` 1931). Whether there are
/// suggestions is a call, which Core asks for.
///
/// # Errors
///
/// [`NotHeard`] when what is read from the sender's cache could not be
/// read, as the event's own read of that cache drops it: a window read with
/// it gone (`Gone`), a refusal or a defect.
fn property_changed<P: CallbackApis + Witnessed>(
    api: &mut P,
    (sender, nearest): (&P::Element, Nearest),
    (followed, value): (Followed, Result<Value, AppFailure>),
) -> Result<PropertyChange, NotHeard> {
    let Some(changed) = changed(followed) else {
        return Err(NotHeard::Defect);
    };
    let property = changed.id();
    let value = match value {
        // A failed property keeps its kind, logged as it was read.
        _ if matches!(property, PropertyId::States | PropertyId::Description) => {
            let read = if property == PropertyId::States {
                values::read_changed_states(api, sender, nearest)
            } else {
                values::read_element(api, sender, nearest, &[CachedId::Description])
            };
            let mut read = read.map_err(not_heard)?;
            read.0.pop().map_or(Ok(None), |read| read.value)
        }
        // A new value of a type no reader reads is told as unread.
        Err(failure) => Err(failure),
        // A value can be missing; no other text can (`values::text_of`).
        Ok(Value::Text(text)) if property == PropertyId::Value => {
            Ok(Some(PropertyValue::Text(text)))
        }
        Ok(value) if property != PropertyId::Value && property.entry().kind == ValueKind::Text => {
            Ok(Some(PropertyValue::Text(values::text_of(value))))
        }
        Ok(Value::R8(number)) => {
            let number = Number::finite(number).ok_or_else(|| {
                log::handled!(
                    Category::Events,
                    ?property,
                    number,
                    "a changed property's number is not finite; it is told as unread"
                );
                AppFailure::Unreadable
            });
            number.map(|number| Some(PropertyValue::Number(number)))
        }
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
    // A value of another kind than the property's is none, as a reader
    // takes a value of a type it does not read for the property.
    PropertyChange::new(changed, value).or_else(|wrong| {
        log::handled!(
            Category::Events,
            ?wrong,
            "a changed property's value is not of its kind, taken as none"
        );
        PropertyChange::new(changed, Ok(None)).map_err(|none| {
            log::defect!(
                Category::Events,
                ?none,
                "no value was refused as a changed property's"
            );
            NotHeard::Defect
        })
    })
}

/// What every event is stamped with as it arrives: its process, the one
/// its window's names when the event names none, what Windows says of that
/// process, the time, and its window's facts when that window is hung.
/// `None` for an event whose process Windows does not name, as for a window
/// that has gone: nothing tells Core of an event of a process it was not
/// told of.
fn stamped<A: WindowsApi + ProcessApi + ClockApi<Unread = <A as Misses>::Miss> + Witnessed>(
    platform: &mut WindowReads<'_, A>,
    said: Said,
    (process, window): (Option<Pid>, Option<WindowHandle>),
    cached: Cached,
    trace: TraceId,
) -> Result<Option<About>, A::Miss> {
    // UI Automation's own process for the element first, and with none the
    // window's serving process; a console whose host is unread names none.
    let process = match (process, window) {
        (Some(pid), _) => pid,
        (None, None) => return Ok(None),
        (None, Some(window)) => match platform.window(window)?.map(|facts| facts.process) {
            Some(ServingProcess::Process(pid)) => pid,
            Some(ServingProcess::UnreadConsole) | None => return Ok(None),
        },
    };
    let program = platform.program(process)?;
    let hung = match window {
        Some(window) if platform.hung(window)? => acceptance(platform, window)?,
        Some(_) | None => None,
    };
    Ok(Some(About {
        said,
        process,
        program,
        at: platform.now()?,
        hung,
        cached,
        trace,
    }))
}

/// The facts Core's acceptance test judges a window by, from calls to
/// Windows alone. A window that does not exist is none.
///
/// # Errors
///
/// `P`'s miss, a replay's alone.
pub fn acceptance<P: Windows>(
    platform: &mut P,
    window: WindowHandle,
) -> Result<Option<Box<WindowFacts>>, P::Miss> {
    Ok(facts(platform, window)?.map(Box::new))
}

fn facts<P: Windows>(
    platform: &mut P,
    window: WindowHandle,
) -> Result<Option<WindowFacts>, P::Miss> {
    let Some(own) = platform.window(window)? else {
        return Ok(None);
    };
    let Some(root) = top(platform, window, Ancestor::Root)? else {
        return Ok(None);
    };
    let Some(root_owner) = top(platform, window, Ancestor::RootOwner)? else {
        return Ok(None);
    };
    let parent = platform.ancestor(window, Ancestor::Parent)?;
    let front = Front::read(platform)?;
    let parent_class = match parent {
        Some(parent) => platform
            .window(parent)?
            .map(|parent| Class::of(parent.class)),
        None => None,
    };
    let Some(root_facts) = platform.window(root)? else {
        return Ok(None);
    };
    let desktop = platform.desktop()? == Some(window);
    let Some(own_facet) = facet(platform, window)? else {
        return Ok(None);
    };
    let Some(root_facet) = facet(platform, root)? else {
        return Ok(None);
    };
    let Some(root_owner_facet) = facet(platform, root_owner)? else {
        return Ok(None);
    };
    let mut facts = WindowFacts {
        parent_class,
        topmost: Topmost::of(own.topmost, root_facts.topmost),
        foreground: None,
        active: None,
        desktop,
        window: own_facet,
        root: root_facet,
        root_owner: root_owner_facet,
    };
    front.judge(&mut facts);
    Ok(Some(facts))
}

/// The properties an outpost follows on the focus, and only there, each by
/// UI Automation's id, with the property Core is told of when it changes:
/// name, value (of the `Value` or the `RangeValue` pattern), the
/// state-bearing toggle, enabled, and expand/collapse properties, the help
/// text (a description change), the `ControllerFor` relation (suggestions
/// opened or closed), and the item status, which Core uses for nothing yet, as
/// only NVDA's app modules act on it. NVDA's local group follows them all but
/// the range value (`localEventHandlerGroupUIAPropertyIds`,
/// `UIAHandler/__init__.py` 247), which it follows desktop-wide, for progress
/// bars anywhere.
/// The one list: the outpost's registration reads it live, the replay's
/// delivery of a recorded property change reads it, and through
/// `verbatim_uia::followed_properties` UI Automation's proxy is told not to
/// raise these from `WinEvent`s and the event recorder records them.
pub const FOLLOWED: [(UiaPropertyId, Followed); 9] = [
    (uia::NAME, Followed::Property(PropertyId::Name)),
    (uia::VALUE, Followed::Property(PropertyId::Value)),
    (uia::RANGE_VALUE, Followed::Property(PropertyId::RangeValue)),
    (uia::TOGGLE_STATE, Followed::States(StateBy::ToggleState)),
    (uia::IS_ENABLED, Followed::States(StateBy::IsEnabled)),
    (uia::EXPAND_STATE, Followed::States(StateBy::ExpandState)),
    (uia::HELP_TEXT, Followed::Property(PropertyId::Description)),
    (
        uia::CONTROLLER_FOR,
        Followed::Property(PropertyId::Suggestions),
    ),
    (uia::ITEM_STATUS, Followed::Property(PropertyId::ItemStatus)),
];

/// What Core is told of when a followed property changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Followed {
    /// The states, which three followed properties make, and by which.
    States(StateBy),
    /// Any other property.
    Property(PropertyId),
}

impl Followed {
    /// The property Core is told of.
    #[must_use]
    pub const fn id(self) -> PropertyId {
        match self {
            Self::States(_) => PropertyId::States,
            Self::Property(id) => id,
        }
    }
}

#[cfg(test)]
#[path = "event_tests.rs"]
mod stamp_tests;

#[cfg(test)]
mod tests;
