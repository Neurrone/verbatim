//! An event as a reader hears it: what the callback stamps on it, and the
//! calls NVDA's handler for it makes as it is delivered, which the
//! listener's check worker makes (ADR 0003, "Readers tell, Core asks"). Core
//! judges what they find.

mod check;

use std::collections::BTreeSet;
use verbatim_log::{self as log, Category};
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::api::uia::numbers::{notification_kind, notification_processing};

use verbatim_model::objects::ElementKey;
use verbatim_model::property::{PropertyValue, props};
use verbatim_model::window::ServingProcess;
use verbatim_model::{
    NotificationKind, NotificationProcessing, Percent, Pid, Role, TraceId, WindowHandle,
};
use verbatim_protocol::peer::window::{TellWindow, WindowFacts};
use verbatim_protocol::peer::{
    AppFailure, AppName, Cached, CachedId, Changed, DesktopEvent, DesktopKind, EventKind,
    EventStamp, FollowedEvent, FollowedKind, HungTell, NodeWindow, ProcessKey, Program, ProgramOf,
    PropertyReads, ServedBy, Time, UiaForRules, UiaProperty,
};

use crate::node::AnswerPrograms;
use crate::platform::{Access, CallErrorExt, UnopenedElement, Value};
use crate::platform::{CallError, CallbackApis, cached};
use crate::values::{self, Nearest, Unread, uia};
use verbatim_protocol::peer::tell::event_source::FOLLOWED;
use verbatim_rule_matcher::{Answer, Happened};
use verbatim_rule_types::{EarlyText, Text, UiaPlainKind};
use verbatim_window_facts::{WindowReads, Windows, acceptance};
use verbatim_windows_calls::api::{
    ClockApi, Missed, Misses, ProcessApi, UiaCallback, WindowsApi, Witnessed,
};

pub use check::{CheckedEvent, EventCheck, FoundEvent, PlacedElement, RefusedBy, UnplacedEvent};

/// An event that says `S`, as the callback that heard it posts it. The callback reads
/// Windows' own state and the event's cache, and decides nothing.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
#[serde(bound(deserialize = "E: crate::saved::Element, S: serde::Deserialize<'de>"))]
pub struct Heard<E, S> {
    /// What it says.
    pub about: About<S>,
    /// The object it names.
    pub object: Object<E>,
}

impl About<DesktopSaid> {
    /// Its kind.
    #[must_use]
    pub const fn kind(&self) -> EventKind {
        self.said.kind()
    }

    /// What the rules know of it, `None` for a kind that no rule can name.
    pub(crate) fn happened(&self) -> Option<Happened> {
        match &self.said {
            DesktopSaid::Focus => Some(Happened::Uia(UiaPlainKind::Focus)),
            DesktopSaid::Uia(event) => event.for_rules().map(|what| match what {
                UiaForRules::Plain(kind) => Happened::Uia(kind),
                UiaForRules::Notification { activity } => Happened::UiaNotification {
                    activity: activity.to_owned(),
                },
            }),
        }
    }

    /// The texts of its element that a refusal may name, which every event the
    /// listener hears came with.
    pub(crate) fn early_texts(&self) -> Vec<(EarlyText, Answer<Option<String>>)> {
        let answer = |of: &EarlyText| {
            let id = Text::from(*of).property().id();
            let answer = match self.cached.answer(id).map(|answer| &answer.value) {
                Some(Ok(Some(PropertyValue::Text(text)))) => Answer::Is(Some(text.clone())),
                Some(Ok(None)) => Answer::Is(None),
                Some(
                    Ok(Some(_))
                    | Err(AppFailure::TimedOut | AppFailure::Unreadable | AppFailure::Code(_)),
                )
                | None => Answer::Unreadable,
            };
            (*of, answer)
        };
        EarlyText::ALL.iter().map(answer).collect()
    }
}

/// What a UI Automation event of the desktop's says, by its kind: all that the
/// listener's handlers hear.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub enum DesktopSaid {
    /// The focus moved to its element.
    Focus,
    /// Another event of its element, with what its kind brings.
    Uia(DesktopEvent),
}

impl DesktopSaid {
    /// Its kind.
    #[must_use]
    pub const fn kind(&self) -> EventKind {
        match self {
            Self::Focus => EventKind::UiaFocus,
            Self::Uia(event) => event.kind(),
        }
    }
}

/// What an event of a follow's says, by its kind: all that an outpost's handlers
/// hear.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub enum FollowSaid {
    /// An event of its element, with what its kind brings.
    Uia(FollowedEvent),
    /// A change signal of a followed terminal.
    Terminal,
}

impl FollowSaid {
    /// Its kind.
    #[must_use]
    pub const fn kind(&self) -> EventKind {
        match self {
            Self::Uia(event) => event.kind(),
            Self::Terminal => EventKind::TerminalChanged,
        }
    }
}

/// What a handler of the desktop's registration hears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesktopHears {
    /// The focus.
    Focus,
    /// Another event of the desktop's, of this kind.
    Uia(DesktopKind),
}

impl From<DesktopHears> for EventKind {
    fn from(hears: DesktopHears) -> Self {
        match hears {
            DesktopHears::Focus => Self::UiaFocus,
            DesktopHears::Uia(kind) => kind.into(),
        }
    }
}

/// A kind of event that the handlers of one registration hear: the desktop's
/// ([`DesktopHears`]) or a follow's ([`FollowedKind`]). It gives what its events
/// say, so that no handler hears what another registration's do.
pub trait HeardKind: Copy + std::fmt::Debug + Into<EventKind> + Send + Sync + 'static {
    /// What its events say.
    type Said;

    /// What an event of this kind from `sender`, in its nearest window, says,
    /// which brings `brought`.
    ///
    /// # Errors
    ///
    /// [`NotHeard`] for an event that is not told to Core.
    fn said<P: CallbackApis + Witnessed>(
        self,
        api: &mut P,
        sender: (&P::Element, Nearest),
        brought: Brought,
    ) -> Result<Self::Said, NotHeard>;
}

impl HeardKind for DesktopHears {
    type Said = DesktopSaid;

    fn said<P: CallbackApis + Witnessed>(
        self,
        api: &mut P,
        (sender, nearest): (&P::Element, Nearest),
        brought: Brought,
    ) -> Result<DesktopSaid, NotHeard> {
        let kind = match (self, &brought) {
            (Self::Focus, Brought::Nothing) => return Ok(DesktopSaid::Focus),
            (Self::Focus, Brought::Change(_) | Brought::Notification { .. }) => {
                return Err(unasked(self));
            }
            (Self::Uia(kind), _) => kind,
        };
        let event = match (kind, brought) {
            (
                DesktopKind::UiaNotification,
                Brought::Notification {
                    text,
                    kind,
                    processing,
                    activity,
                },
            ) => DesktopEvent::Notification {
                text,
                kind: notification_kind(kind),
                processing: notification_processing(processing),
                activity,
            },
            (DesktopKind::UiaNotification, _)
            | (_, Brought::Change(_) | Brought::Notification { .. }) => return Err(unasked(self)),
            (DesktopKind::UiaProgress, Brought::Nothing) => progress(api, (sender, nearest))?,
            (DesktopKind::UiaDragEffect, Brought::Nothing) => DesktopEvent::DragEffect {
                effect: brought_value(api, sender, uia::DRAG_DROP_EFFECT)?.map(values::text_of),
            },
            (DesktopKind::UiaDropTargetEffect, Brought::Nothing) => {
                DesktopEvent::DropTargetEffect {
                    effect: brought_value(api, sender, uia::DROP_TARGET_EFFECT)?
                        .map(values::text_of),
                }
            }
            (DesktopKind::UiaMenuOpened, Brought::Nothing) => DesktopEvent::MenuOpened,
            (DesktopKind::UiaElementSelected, Brought::Nothing) => DesktopEvent::ElementSelected,
            (DesktopKind::UiaWindowOpened, Brought::Nothing) => DesktopEvent::WindowOpened,
            (DesktopKind::UiaSelectionAdded, Brought::Nothing) => DesktopEvent::SelectionAdded,
            (DesktopKind::UiaSelectionRemoved, Brought::Nothing) => DesktopEvent::SelectionRemoved,
            (DesktopKind::UiaLiveRegionChanged, Brought::Nothing) => {
                DesktopEvent::LiveRegionChanged
            }
            (DesktopKind::UiaToolTipOpened, Brought::Nothing) => DesktopEvent::ToolTipOpened,
            (DesktopKind::UiaSystemAlert, Brought::Nothing) => DesktopEvent::SystemAlert,
            (DesktopKind::UiaLayoutInvalidated, Brought::Nothing) => {
                DesktopEvent::LayoutInvalidated
            }
            (DesktopKind::UiaDragStarted, Brought::Nothing) => DesktopEvent::DragStarted,
            (DesktopKind::UiaDragCancelled, Brought::Nothing) => DesktopEvent::DragCancelled,
            (DesktopKind::UiaDragCompleted, Brought::Nothing) => DesktopEvent::DragCompleted,
            (DesktopKind::UiaActiveTextPosition, Brought::Nothing) => {
                DesktopEvent::ActiveTextPosition
            }
        };
        Ok(DesktopSaid::Uia(event))
    }
}

impl HeardKind for FollowedKind {
    type Said = FollowSaid;

    fn said<P: CallbackApis + Witnessed>(
        self,
        _api: &mut P,
        _sender: (&P::Element, Nearest),
        brought: Brought,
    ) -> Result<FollowSaid, NotHeard> {
        let event = match (self, brought) {
            (Self::UiaPropertyChanged, Brought::Change(changed)) => {
                FollowedEvent::PropertyChanged(changed)
            }
            (Self::UiaTextChanged, Brought::Nothing) => FollowedEvent::TextChanged,
            (Self::UiaTextSelectionChanged, Brought::Nothing) => {
                FollowedEvent::TextSelectionChanged
            }
            (Self::UiaPropertyChanged, Brought::Nothing)
            | (Self::UiaTextChanged | Self::UiaTextSelectionChanged, Brought::Change(_))
            | (_, Brought::Notification { .. }) => return Err(unasked(self)),
        };
        Ok(FollowSaid::Uia(event))
    }
}

/// Why an invocation that brings what none of a handler of `kind` does is not
/// heard: logged as a defect.
fn unasked(kind: impl Into<EventKind>) -> NotHeard {
    let kind = kind.into();
    log::defect!(
        Category::Events,
        ?kind,
        "a handler heard an event of a kind no handler hears so; it is dropped"
    );
    NotHeard::Defect
}

/// What a handler's invocation brings beside its sender. A property's change
/// brings no value, since NVDA uses the one the event names for nothing
/// (`UIAHandler/__init__.py` 973): Core reads a followed one as it handles the
/// event, and one heard over the whole desktop comes from the event's cache
/// ([`brings`]).
#[derive(Debug)]
pub enum Brought {
    /// Nothing.
    Nothing,
    /// A followed property's change.
    Change(Changed),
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
pub struct About<S> {
    /// What happened, with what its kind brings.
    pub said: S,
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
pub type Programs = BTreeSet<Program>;

/// Adds the programs `window` names to `programs`, the one that serves it as
/// the answer whose reads `reads` holds read it. An answer that read none names
/// a window placed for an earlier answer of this reader, whose programs its root
/// was given with that one.
pub(crate) fn named_programs(programs: &mut Programs, window: &NodeWindow, reads: &AnswerPrograms) {
    if let ServedBy::Process(key) = window.process {
        programs.extend(reads.read(key).cloned());
    }
    if let ProgramOf::Owner(program) = &window.program {
        programs.insert(program.clone());
    }
}

impl<S> About<S> {
    /// The program `process`, which is told as the event's, with the name its
    /// callback read: none for a process that had ended by then, or when the one
    /// told is another run of its id.
    #[must_use]
    pub fn told_program(&self, process: ProcessKey) -> Program {
        let read = self.program.as_ref();
        let read = read.filter(|program| program.key == process);
        read.cloned().unwrap_or(Program {
            key: process,
            name: AppName::NotRead,
        })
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
            stamp: self.stamp(),
        })
    }

    /// What Core is told with every event.
    #[must_use]
    pub const fn stamp(&self) -> EventStamp {
        EventStamp {
            at: self.at,
            trace: self.trace,
        }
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

/// The cache request of an event of `kind`: what its sender is to be cached
/// with for [`uia_heard`], its runtime id and its process always among it. A
/// followed property's change is not cached with that property, since Core reads
/// it as it handles the change.
#[must_use]
pub fn uia_cache(kind: EventKind) -> Vec<UiaPropertyId> {
    let cached = kind.entry().cached.iter().copied().map(UiaProperty::from);
    let all: Vec<_> = cached.collect();
    let mut cache = values::cache_for(&all);
    cache.extend([uia::RUNTIME_ID, uia::PROCESS_ID]);
    cache.extend(brings(kind));
    cache
}

/// What a UI Automation callback posts for an event of the kind `hears` whose sender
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
pub(crate) fn uia_heard<P: CallbackApis + Witnessed, K: HeardKind>(
    api: &mut P,
    hears: K,
    (sender, nearest): (P::Element, Option<WindowHandle>),
    brought: Brought,
    trace: TraceId,
) -> Result<Heard<P::Element, K::Said>, NotHeard> {
    let kind = hears.into();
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
    let said = hears.said(api, (&sender, nearest), brought)?;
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
/// 0003): a range value's change of anything but a progress bar, as a
/// scroll bar raises it too. Windows' own progress bar control raises none,
/// so its `WinEvent`s tell of it. A focused slider's is told by its follow; one
/// whose thumb has the focus is told by neither, where NVDA speaks it
/// (`SensitiveSlider.event_valueChange`, `NVDAObjects/UIA/__init__.py` 2714).
fn unwanted<P: CallbackApis + Witnessed>(
    api: &mut P,
    kind: EventKind,
    sender: &P::Element,
) -> Result<bool, NotHeard> {
    if kind != EventKind::UiaProgress {
        return Ok(false);
    }
    let mut read = values::read_element(
        api,
        sender,
        Nearest::Unread,
        &[CachedId::of_type::<props::Role>()],
    )
    .map_err(not_heard)?;
    // A role that could not be read drops nothing: Core judges the event.
    Ok(match read.0.pop().map(|role| role.value) {
        Some(Ok(Some(PropertyValue::Role(role)))) => role != Role::ProgressBar,
        _ => false,
    })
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
) -> Result<DesktopEvent, NotHeard> {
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
        values::read_element(api, sender, nearest, &[CachedId::of_type::<props::Rect>()])
            .map_err(not_heard)?;
    let place = match read.0.pop().map(|rect| rect.value) {
        Some(Ok(Some(PropertyValue::Rect(rect)))) => Some(rect.centre()),
        _ => None,
    };
    Ok(DesktopEvent::Progress { percent, place })
}

/// UI Automation's `NotificationKind`, a number it does not name being any
/// other kind.
const fn notification_kind(kind: i32) -> NotificationKind {
    match kind {
        notification_kind::ITEM_ADDED => NotificationKind::ItemAdded,
        notification_kind::ITEM_REMOVED => NotificationKind::ItemRemoved,
        notification_kind::ACTION_COMPLETED => NotificationKind::ActionCompleted,
        notification_kind::ACTION_ABORTED => NotificationKind::ActionAborted,
        _ => NotificationKind::Other,
    }
}

/// UI Automation's `NotificationProcessing`. A number it does not name asks
/// for nothing to be left out, since NVDA says such a notification too: its
/// default handler looks at no processing (`event_UIA_notification`,
/// `NVDAObjects/UIA/__init__.py` 2528).
const fn notification_processing(processing: i32) -> NotificationProcessing {
    match processing {
        notification_processing::IMPORTANT_ALL => NotificationProcessing::ImportantAll,
        notification_processing::IMPORTANT_MOST_RECENT => {
            NotificationProcessing::ImportantMostRecent
        }
        notification_processing::MOST_RECENT => NotificationProcessing::MostRecent,
        notification_processing::CURRENT_THEN_MOST_RECENT => {
            NotificationProcessing::CurrentThenMostRecent
        }
        _ => NotificationProcessing::All,
    }
}

/// An invocation of a handler added to hear events of one kind, sorted into its
/// sender and what it brings, with no call made.
#[derive(Debug)]
pub struct Arrived<E, K> {
    kind: K,
    sender: E,
    brought: Brought,
}

impl<E, K: HeardKind> Arrived<E, K> {
    /// What a handler for `kind` is called back with; `None` for an invocation it
    /// drops: the change of a property that is not followed, or one of a kind that no
    /// handler is registered for, which is logged.
    #[must_use]
    pub fn of(kind: K, callback: UiaCallback<E>) -> Option<Self> {
        let (sender, brought) = match callback {
            // A property's own handler: the event says that it changed.
            UiaCallback::Property { sender, .. }
                if kind.into() != EventKind::UiaPropertyChanged =>
            {
                (sender, Brought::Nothing)
            }
            UiaCallback::Focus { sender }
            | UiaCallback::Event { sender, .. }
            | UiaCallback::ActiveTextPosition { sender } => (sender, Brought::Nothing),
            UiaCallback::Property {
                sender, property, ..
            } => {
                let (_, changed) = FOLLOWED.iter().find(|(each, _)| *each == property)?;
                (sender, Brought::Change(*changed))
            }
            UiaCallback::Notification {
                sender,
                kind,
                processing,
                display,
                activity,
            } => {
                let brought = Brought::Notification {
                    text: display.lossy(),
                    kind,
                    processing,
                    activity: activity.lossy(),
                };
                (sender, brought)
            }
            UiaCallback::Structure { .. } => {
                log::defect!(
                    Category::Uia,
                    ?kind,
                    "an invocation of a kind the plan registers no handler for; it is dropped"
                );
                return None;
            }
        };
        Some(Self {
            kind,
            sender,
            brought,
        })
    }

    /// The event, which began `trace`, heard on the callback's thread with no call
    /// into the application ([`uia_heard`]); `None` for one that is not heard, which is
    /// logged.
    pub fn heard<P: CallbackApis<Element = E> + Witnessed>(
        self,
        api: &mut P,
        trace: TraceId,
    ) -> Option<Heard<E, K::Said>> {
        self.heard_near(api, None, trace)
    }

    /// The same, of an element followed in its nearest window, `window`, with what
    /// that window's facts are now.
    pub fn heard_in<P: CallbackApis<Element = E> + Witnessed>(
        self,
        api: &mut P,
        window: WindowHandle,
        trace: TraceId,
    ) -> Option<(TellWindow, Heard<E, K::Said>)> {
        let facts = acceptance(&mut WindowReads::new(api), window).map_err(|miss| {
            CallError::Missed(miss.into()).into_message("a followed event's window facts")
        });
        let heard = self.heard_near(api, Some(window), trace)?;
        Some((facts, heard))
    }

    fn heard_near<P: CallbackApis<Element = E> + Witnessed>(
        self,
        api: &mut P,
        nearest: Option<WindowHandle>,
        trace: TraceId,
    ) -> Option<Heard<E, K::Said>> {
        let Self {
            kind,
            sender,
            brought,
        } = self;
        match uia_heard(api, kind, (sender, nearest), brought, trace) {
            Ok(heard) => {
                log::debug!(Category::Events, ?kind, "UI Automation event received");
                Some(heard)
            }
            Err(not) => {
                log_not_heard(kind.into(), not);
                None
            }
        }
    }
}

/// Logs why an event of `kind` is not heard.
fn log_not_heard(kind: EventKind, not: NotHeard) {
    match not {
        NotHeard::NoRuntimeId => {
            log::handled!(Category::Uia, ?kind, "an event's sender has no runtime id");
        }
        NotHeard::NoProcess => {
            log::handled!(
                Category::Uia,
                ?kind,
                "Windows names no process for an event's sender"
            );
        }
        NotHeard::Gone => {
            log::handled!(
                Category::Uia,
                ?kind,
                "an event's sender was gone as its cache was read"
            );
        }
        NotHeard::Unwanted => {
            log::debug!(
                Category::Uia,
                ?kind,
                "an event nothing is done with, by its sender's role, is dropped"
            );
        }
        NotHeard::NoValue => {
            log::handled!(
                Category::Uia,
                ?kind,
                "a progress bar's change has no range value to tell"
            );
        }
        NotHeard::Refused => {
            log::defect!(
                Category::Uia,
                ?kind,
                "a read of an event's cache was refused; the event is dropped"
            );
        }
        // Only a replay misses, and its source listed the miss.
        NotHeard::Missed(_) => {
            log::debug!(
                Category::Uia,
                ?kind,
                "an event whose read the recording does not answer is dropped"
            );
        }
        // Logged as a defect where it was found.
        NotHeard::Defect => {
            log::debug!(
                Category::Uia,
                ?kind,
                "an event whose cache read was a defect is dropped"
            );
        }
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

/// What every event is stamped with as it arrives: its process, the one
/// its window's names when the event names none, what Windows says of that
/// process, the time, and its window's facts when that window is hung.
/// `None` for an event whose process Windows does not name, as for a window
/// that has gone: nothing tells Core of an event of a process it was not
/// told of.
fn stamped<S, A: WindowsApi + ProcessApi + ClockApi<Unread = <A as Misses>::Miss> + Witnessed>(
    platform: &mut WindowReads<'_, A>,
    said: S,
    (process, window): (Option<Pid>, Option<WindowHandle>),
    cached: Cached,
    trace: TraceId,
) -> Result<Option<About<S>>, A::Miss> {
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

#[cfg(test)]
#[path = "event_tests.rs"]
mod stamp_tests;

#[cfg(test)]
mod routing_tests;

#[cfg(test)]
mod tests;
