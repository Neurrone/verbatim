//! The tells: the events a reader heard, one type per source and kind,
//! as items of the follow
//! they were heard under (ADR 0007, "The rewrite", "How Core asks the readers"). Each
//! kind's payload is in its variant, so a kind cannot come with another's
//! payload, and the kind of each tell is the generated [`EventKind`], which
//! is never sent. A tell that holds references is declared again as Core
//! holds it, in `held`, with the turn between the two.

mod event_kinds;
mod held;

use std::fmt;

use serde::{Deserialize, Serialize};
use verbatim_names_ids::NamesIds;

use super::failure::NoAnswer;
use super::identity::Identity;
use super::ids::names_no_ids;
use super::matcher::{WrongKind, of_kind};
use super::message::{Time, Worked};
use super::program::ProcessKey;
use super::properties::UiaProperty;
use super::read::{Cached, Reading};
use super::reference::{ReaderRef, Token, UiaNode};
use super::window::{TellWindow, WindowFacts};
use verbatim_model::objects::{ElementKey, MsaaIds, Probe};
use verbatim_model::property::PropertyId;
use verbatim_model::{ThreadId, TraceId, WindowHandle};

pub use held::{Checked, Kept, OutpostTell, TerminalTell, Told, UiaFocusTell, UiaTell};

pub use event_kinds::{EVENT_KINDS, EventKind, EventKindEntry, Merge, Teller, UiaEvent, WinEvent};

/// Which property a change of the states is of: the three UI Automation gives
/// a control's states by that are followed. A rule of an extension names it
/// (`docs/design/extension-rules.md`, `state-change`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StateBy {
    /// Its toggle state: checked, pressed or neither.
    ToggleState,
    /// Whether it is enabled.
    IsEnabled,
    /// Whether it is expanded.
    ExpandState,
}

/// What a property's change is of, as its event names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Changed {
    /// The states, by one of the properties they are made of.
    States(StateBy),
    /// Any other property: never the states, which [`PropertyChange::new`]
    /// refuses here.
    Property(UiaProperty),
}

impl Changed {
    /// The property Core is told of.
    #[must_use]
    pub const fn id(self) -> PropertyId {
        match self {
            Self::States(_) => PropertyId::States,
            Self::Property(property) => property.id(),
        }
    }
}

impl From<UiaProperty> for Changed {
    fn from(property: UiaProperty) -> Self {
        Self::Property(property)
    }
}

/// Why a property's change was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WrongChange {
    /// Its value is of another kind than the property's.
    Value(WrongKind),
    /// It is of the states, and does not say by which property.
    States,
}

impl From<WrongKind> for WrongChange {
    fn from(wrong: WrongKind) -> Self {
        Self::Value(wrong)
    }
}

impl fmt::Display for WrongChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Value(wrong) => wrong.fmt(f),
            Self::States => {
                write!(
                    f,
                    "a change of the states names no property they are made of"
                )
            }
        }
    }
}

impl std::error::Error for WrongChange {}

/// A property and its new value, the value of the property's own kind:
/// made by [`PropertyChange::new`], which the decoding calls too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "(Changed, Reading)", into = "(Changed, Reading)")]
pub struct PropertyChange {
    changed: Changed,
    value: Reading,
}

impl PropertyChange {
    /// `changed` changed to `value`, `Ok(None)` when it has none, or why
    /// its read failed.
    ///
    /// # Errors
    ///
    /// [`WrongChange`] when the value is not of the property's kind, or the
    /// states changed and it is not said by what.
    pub fn new(changed: impl Into<Changed>, value: Reading) -> Result<Self, WrongChange> {
        let changed = changed.into();
        if matches!(changed, Changed::Property(property) if property.id() == PropertyId::States) {
            return Err(WrongChange::States);
        }
        if let Ok(Some(value)) = &value {
            of_kind(changed.id(), value)?;
        }
        Ok(Self { changed, value })
    }

    /// What changed.
    #[must_use]
    pub const fn changed(&self) -> Changed {
        self.changed
    }

    /// Its new value, `Ok(None)` when it has none, or why its read failed.
    #[must_use]
    pub const fn value(&self) -> &Reading {
        &self.value
    }
}

impl TryFrom<(Changed, Reading)> for PropertyChange {
    type Error = WrongChange;

    fn try_from((changed, value): (Changed, Reading)) -> Result<Self, WrongChange> {
        Self::new(changed, value)
    }
}

impl From<PropertyChange> for (Changed, Reading) {
    fn from(change: PropertyChange) -> Self {
        (change.changed, change.value)
    }
}

impl UiaEvent {
    /// The property whose change it tells, `None` for any other kind.
    #[must_use]
    pub fn property(&self) -> Option<PropertyId> {
        self.changed().map(Changed::id)
    }

    /// What changed, for a property's change, `None` for any other kind.
    #[must_use]
    pub fn changed(&self) -> Option<Changed> {
        match self {
            Self::PropertyChanged(change) => Some(change.changed()),
            Self::MenuOpened
            | Self::ElementSelected
            | Self::WindowOpened
            | Self::Notification { .. }
            | Self::Progress { .. }
            | Self::SelectionAdded
            | Self::SelectionRemoved
            | Self::LiveRegionChanged
            | Self::ToolTipOpened
            | Self::SystemAlert
            | Self::LayoutInvalidated
            | Self::DragStarted
            | Self::DragCancelled
            | Self::DragCompleted
            | Self::DragEffect { .. }
            | Self::DropTargetEffect { .. }
            | Self::ActiveTextPosition
            | Self::TextChanged
            | Self::TextSelectionChanged => None,
        }
    }
}

/// `idEventThread`, which Windows may give as 0: the thread that raised a
/// `WinEvent`, or that Windows named none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EventThread {
    /// This thread.
    Known(ThreadId),
    /// Windows gave 0.
    NotReported,
}

impl EventThread {
    /// The thread the hook's `idEventThread` names.
    #[must_use]
    pub const fn of(raw: u32) -> Self {
        match ThreadId::new(raw) {
            Some(thread) => Self::Known(thread),
            None => Self::NotReported,
        }
    }
}

/// A `WinEvent` as the hook heard it: the event's own arguments, nothing
/// read for it but what NVDA's callback reads, so a fact about its window
/// is read only by Core's drain, after the event is drained.
///
/// ```compile_fail,E0560
/// use verbatim_protocol::peer::tell::{EventThread, WinEvent, WinEventTell};
/// use verbatim_protocol::peer::Time;
/// use verbatim_model::objects::MsaaIds;
///
/// fn told(ids: MsaaIds, trace: verbatim_model::TraceId) -> WinEventTell {
///     WinEventTell {
///         event: WinEvent::Focus,
///         ids,
///         thread: EventThread::NotReported,
///         at: Time(0),
///         trace,
///         process: verbatim_model::Pid::of::<4>(),
///     }
/// }
/// ```
///
/// A desktop switch cannot be told without its input desktop:
///
/// ```compile_fail,E0533
/// use verbatim_protocol::peer::tell::WinEvent;
///
/// let switched = WinEvent::DesktopSwitch;
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WinEventTell {
    /// What happened, with what its kind brings.
    pub event: WinEvent,
    /// The object it names, a window's own object taken as its client's
    /// but for a destroy, and the desktop's for an end whose window is
    /// gone or for no window.
    pub ids: MsaaIds,
    /// The thread that raised it.
    pub thread: EventThread,
    /// When the hook received it.
    pub at: Time,
    /// The trace its event began.
    pub trace: TraceId,
}

impl WinEventTell {
    /// Which object it names.
    #[must_use]
    pub const fn identity(&self) -> Identity {
        Identity::object(self.ids)
    }

    /// The event's key, `None` for one never merged.
    #[must_use]
    pub fn merge_key(&self) -> Option<MergeKey> {
        let of = Merged::Object(self.ids, self.thread);
        MergeKey::of(self.event.kind(), None, of)
    }
}

/// A UI Automation focus, as the listener checked it.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct ReaderUiaFocusTell {
    /// The element.
    pub element: ReaderTold,
    /// The values cached with it.
    pub cached: Cached,
    /// Its nearest window, with the facts it is judged on: a focus in no
    /// window found is not told, as Core takes none.
    pub window: Box<WindowFacts>,
    /// What the listener found at delivery.
    pub checked: ReaderChecked,
    /// The program that serves it.
    pub process: ProcessKey,
    /// When the reader received it.
    pub at: Time,
    /// The trace its event began.
    pub trace: TraceId,
}

/// A UI Automation event other than a focus, from the listener or an
/// outpost's follow.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct ReaderUiaTell {
    /// What happened, with what its kind brings.
    pub event: UiaEvent,
    /// The element.
    pub element: ReaderTold,
    /// The values cached with it.
    pub cached: Cached,
    /// The window it is judged by, with the facts it is judged on.
    pub window: TellWindow,
    /// The program that serves it.
    pub process: ProcessKey,
    /// When the reader received it.
    pub at: Time,
    /// The trace its event began.
    pub trace: TraceId,
}

impl ReaderUiaTell {
    /// The event's key, `None` for one never merged.
    #[must_use]
    pub fn merge_key(&self) -> Option<MergeKey> {
        let of = Merged::element(self.element.runtime_id().clone());
        MergeKey::of(self.event.kind(), self.event.changed(), of)
    }
}

/// A window found hung while a UI Automation event was handled.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct HungTell {
    /// The window, with its facts.
    pub window: Box<WindowFacts>,
    /// The program that serves it.
    pub process: ProcessKey,
    /// When the reader received the event.
    pub at: Time,
    /// The trace its event began.
    pub trace: TraceId,
}

impl HungTell {
    /// The event's key: one of the same window.
    #[must_use]
    pub fn merge_key(&self) -> Option<MergeKey> {
        let window = Merged::Window(self.window.window.handle);
        MergeKey::of(EventKind::HungWindow, None, window)
    }
}

/// A change signal of the terminal the follow names, told with the
/// terminal's node.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct ReaderTerminalTell {
    /// The terminal's node.
    pub node: ReaderRef<UiaNode>,
    /// The values cached with it.
    pub cached: Cached,
    /// The window it is judged by.
    pub window: TellWindow,
    /// The program that serves it.
    pub process: ProcessKey,
    /// When the reader received it.
    pub at: Time,
    /// The trace its event began.
    pub trace: TraceId,
}

impl ReaderTerminalTell {
    /// The event's key: one of the follow's one node.
    #[must_use]
    pub fn merge_key(&self) -> Option<MergeKey> {
        MergeKey::of(EventKind::TerminalChanged, None, Merged::Node)
    }
}

/// An event the listener heard, by its source and kind.
///
/// A listener tells no followed node, which only an outpost's follow names:
///
/// ```compile_fail,E0599
/// use verbatim_protocol::peer::tell::ListenerTell;
///
/// fn told(tell: verbatim_protocol::peer::tell::ReaderTerminalTell) -> ListenerTell {
///     ListenerTell::Terminal(tell)
/// }
/// ```
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub enum ListenerTell {
    /// A `WinEvent`.
    WinEvent(WinEventTell),
    /// A UI Automation focus.
    UiaFocus(ReaderUiaFocusTell),
    /// Another UI Automation event of the desktop's, with what the listener
    /// found at its delivery.
    Uia {
        /// The event.
        tell: ReaderUiaTell,
        /// What the listener found.
        checked: ReaderChecked,
    },
    /// A UI Automation event's window was hung.
    Hung(HungTell),
}

impl ListenerTell {
    /// The program its element is of, `None` for a `WinEvent`, which names
    /// none: Core's drain reads its window's.
    #[must_use]
    pub const fn program(&self) -> Option<ProcessKey> {
        match self {
            Self::WinEvent(_) => None,
            Self::UiaFocus(tell) => Some(tell.process),
            Self::Uia { tell, .. } => Some(tell.process),
            Self::Hung(tell) => Some(tell.process),
        }
    }

    /// Its kind.
    #[must_use]
    pub const fn kind(&self) -> EventKind {
        match self {
            Self::WinEvent(tell) => tell.event.kind(),
            Self::UiaFocus(_) => EventKind::UiaFocus,
            Self::Uia { tell, .. } => tell.event.kind(),
            Self::Hung(_) => EventKind::HungWindow,
        }
    }

    /// The event's key, `None` for one never merged.
    #[must_use]
    pub fn merge_key(&self) -> Option<MergeKey> {
        match self {
            Self::WinEvent(tell) => tell.merge_key(),
            Self::UiaFocus(_) => None,
            Self::Uia { tell, .. } => tell.merge_key(),
            Self::Hung(tell) => tell.merge_key(),
        }
    }
}

/// An event an outpost heard under a follow, by its source and kind.
///
/// An outpost tells no `WinEvent`, which only the listener hears:
///
/// ```compile_fail,E0599
/// use verbatim_protocol::peer::tell::{ReaderOutpostTell, WinEventTell};
///
/// fn told(tell: WinEventTell) -> ReaderOutpostTell {
///     ReaderOutpostTell::WinEvent(tell)
/// }
/// ```
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub enum ReaderOutpostTell {
    /// A UI Automation event of the followed element.
    Uia(ReaderUiaTell),
    /// A change signal of the followed terminal.
    Terminal(ReaderTerminalTell),
    /// A UI Automation event's window was hung.
    Hung(HungTell),
}

impl ReaderOutpostTell {
    /// The program its element is of.
    #[must_use]
    pub const fn program(&self) -> ProcessKey {
        match self {
            Self::Uia(tell) => tell.process,
            Self::Terminal(tell) => tell.process,
            Self::Hung(tell) => tell.process,
        }
    }

    /// Its kind.
    #[must_use]
    pub const fn kind(&self) -> EventKind {
        match self {
            Self::Uia(tell) => tell.event.kind(),
            Self::Terminal(_) => EventKind::TerminalChanged,
            Self::Hung(_) => EventKind::HungWindow,
        }
    }

    /// The event's key, `None` for one never merged.
    #[must_use]
    pub fn merge_key(&self) -> Option<MergeKey> {
        match self {
            Self::Uia(tell) => tell.merge_key(),
            Self::Terminal(tell) => tell.merge_key(),
            Self::Hung(tell) => tell.merge_key(),
        }
    }
}

/// The UI Automation element a tell names.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub enum ReaderTold {
    /// An element the reader keeps.
    Element {
        /// It.
        token: ReaderRef<Token>,
        /// Its runtime id.
        runtime_id: ElementKey,
    },
    /// An element the reader keeps nothing for.
    Followed {
        /// Its runtime id.
        runtime_id: ElementKey,
    },
}

impl ReaderTold {
    /// Its runtime id.
    #[must_use]
    pub const fn runtime_id(&self) -> &ElementKey {
        match self {
            Self::Element { runtime_id, .. } | Self::Followed { runtime_id } => runtime_id,
        }
    }
}

/// What a waiting event and a newer one that replaces it share. The readers
/// merge by it alone, and Core's queue by what [`MergeKey::in_core`] leaves.
/// Changes of the states by two properties are two, as NVDA's limiter keeps
/// them by the property's own id
/// (`nvdaHelper/local/UIAEventLimiter/eventRecord.h`), so each says what it
/// is of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeKey {
    kind: EventKind,
    changed: Option<Changed>,
    of: Merged,
}

/// What events are merged by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Merged {
    /// An element, made only by [`Merged::element`].
    Element(ElementKey),
    /// An MSAA object, with the thread that raised its event, both of which
    /// NVDA's limiter keys an event by
    /// (`IAccessibleHandler/orderedWinEventLimiter.py` 89).
    Object(MsaaIds, EventThread),
    /// The one node of their follow.
    Node,
    /// A window.
    Window(WindowHandle),
}

impl Merged {
    /// The element with `runtime_id`.
    #[must_use]
    pub const fn element(runtime_id: ElementKey) -> Self {
        Self::Element(runtime_id)
    }
}

impl MergeKey {
    /// The key of an event of kind `kind`, of what `changed` for a
    /// property's change, about `of`; `None` for one never merged.
    #[must_use]
    pub fn of(kind: EventKind, changed: Option<Changed>, of: Merged) -> Option<Self> {
        match kind.entry().merge {
            Merge::Never => None,
            Merge::AtTheReader | Merge::Throughout => Some(Self { kind, changed, of }),
        }
    }

    /// The key as Core's queue merges by it; `None` for a kind merged at the
    /// reader alone.
    #[must_use]
    pub fn in_core(self) -> Option<Self> {
        match self.kind.entry().merge {
            Merge::Never | Merge::AtTheReader => None,
            Merge::Throughout => Some(self),
        }
    }
}

/// What the listener found at an event's delivery, by the calls NVDA's
/// handler for it makes.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct ReaderChecked {
    /// The provider probe of its nearest window, when one was needed.
    pub probe: Option<Probe>,
    /// Whether the element has the keyboard focus, when read, or why the
    /// read has no answer.
    pub keyboard_focus: Option<Result<bool, NoAnswer>>,
    /// Of the elements kept with the event's runtime id.
    pub kept: ReaderKept,
    /// The one worker job that made the calls
    /// (ADR 0011, "Logging and latency").
    pub worked: Worked,
}

/// For each element the listener keeps for a focus event with an event's
/// runtime id, but one that had no keyboard focus as its own event was
/// checked, whether it still has the keyboard focus. A runtime id can be used
/// again, so each answers for itself alone.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct ReaderKept(Vec<(ReaderRef<Token>, Result<bool, NoAnswer>)>);

impl FromIterator<(ReaderRef<Token>, Result<bool, NoAnswer>)> for ReaderKept {
    fn from_iter<T: IntoIterator<Item = (ReaderRef<Token>, Result<bool, NoAnswer>)>>(
        kept: T,
    ) -> Self {
        Self(kept.into_iter().collect())
    }
}

names_no_ids!(Time, Worked, ElementKey, WinEventTell, UiaEvent);

#[cfg(test)]
mod tests {
    use super::super::read::{PropertyRead, PropertyReads};
    use super::event_kinds::UIA_CACHED;
    use super::*;
    use crate::peer::CachedId;

    /// Each kind's name is its own, and each kind is listed once.
    #[test]
    fn every_kind_is_declared_once_with_its_own_name() {
        for (at, kind) in EVENT_KINDS.iter().enumerate() {
            let others = EVENT_KINDS
                .iter()
                .enumerate()
                .filter(|(other, _)| *other != at);
            for (_, other) in others {
                assert_ne!(kind, other);
                assert_ne!(kind.entry().name, other.entry().name);
            }
        }
    }

    /// A `WinEvent` carries no cached property, and a hooked one is told by
    /// the listener's hook or the console host.
    #[test]
    fn a_win_event_carries_no_cached_property() {
        let events = [
            WinEvent::Focus,
            WinEvent::DesktopSwitch {
                input_desktop_open: true,
            },
        ];
        for event in events {
            let entry = event.kind().entry();
            assert!(entry.cached.is_empty(), "{}", entry.name);
            assert!(matches!(
                entry.teller,
                Teller::ListenerHook | Teller::ConsoleHost
            ));
        }
    }

    /// Every UI Automation event carries the one list, a control's facts
    /// as a rule matches them, but the caret's and the text's, which carry
    /// nothing, as Verbatim's own kinds do. A progress bar's says whether it is
    /// off screen too, and a followed control's change whether its value says
    /// it is read-only.
    #[test]
    fn every_uia_event_but_the_carets_and_the_texts_carries_the_one_list() {
        let bare = [
            EventKind::UiaTextChanged,
            EventKind::UiaTextSelectionChanged,
            EventKind::TerminalChanged,
            EventKind::HungWindow,
        ];
        for kind in EVENT_KINDS {
            let entry = kind.entry();
            let win = matches!(entry.teller, Teller::ListenerHook | Teller::ConsoleHost);
            let mut expected: Vec<CachedId> = if win || bare.contains(kind) {
                Vec::new()
            } else {
                UIA_CACHED.to_vec()
            };
            if *kind == EventKind::UiaProgress {
                expected.push(CachedId::Offscreen);
            } else if *kind == EventKind::UiaPropertyChanged {
                expected.push(CachedId::ValueIsReadOnly);
            } else if *kind == EventKind::UiaLiveRegionChanged {
                expected.push(CachedId::LiveSetting);
            }
            assert_eq!(entry.cached, expected, "{kind:?}");
        }
        assert_eq!(EventKind::UiaFocus.entry().merge, Merge::Never);
    }

    /// A `WinEvent` takes the place of a waiting one of its kind, object and
    /// raising thread alone, as NVDA keys its caches
    /// (`IAccessibleHandler/orderedWinEventLimiter.py` 52 to 90).
    #[test]
    fn a_win_event_is_merged_with_one_of_its_thread_alone() {
        let raised = |thread| {
            let mut told = super::super::fixtures::win(
                WinEvent::NameChange,
                super::super::fixtures::client(1),
            );
            told.thread = EventThread::of(thread);
            told.merge_key()
        };
        assert!(raised(7).is_some());
        assert_eq!(raised(7), raised(7));
        assert_ne!(raised(7), raised(8));
        assert_ne!(raised(7), raised(0));
    }

    /// A property's change of another kind than the property's is refused
    /// by its one parse, on the wire as at its constructor.
    #[test]
    fn a_property_change_of_another_kind_is_refused() {
        use verbatim_model::property::{Number, PropertyValue};
        let name = UiaProperty::of(PropertyId::Name).unwrap();
        let text = Ok(Some(PropertyValue::Text("Save".to_owned())));
        assert!(PropertyChange::new(name, text).is_ok());
        let number = Ok(Some(PropertyValue::Number(Number::finite(1.0).unwrap())));
        assert!(PropertyChange::new(name, number.clone()).is_err());
        assert!(PropertyChange::new(name, Ok(None)).is_ok());
        let wire = serde_json::to_string(&(Changed::Property(name), number)).unwrap();
        assert!(serde_json::from_str::<PropertyChange>(&wire).is_err());
    }

    /// A change of the states says which property they changed by, and two such
    /// changes merge only when it is the same one.
    #[test]
    fn a_change_of_the_states_says_by_what() {
        let states = UiaProperty::of(PropertyId::States).unwrap();
        assert_eq!(
            PropertyChange::new(states, Ok(None)),
            Err(WrongChange::States)
        );
        let by = |by| PropertyChange::new(Changed::States(by), Ok(None)).unwrap();
        let toggled = by(StateBy::ToggleState);
        let wire = serde_json::to_string(&toggled).unwrap();
        assert_eq!(
            serde_json::from_str::<PropertyChange>(&wire).unwrap(),
            toggled
        );
        let key = |change| {
            let event = UiaEvent::PropertyChanged(change);
            MergeKey::of(event.kind(), event.changed(), Merged::Node)
        };
        assert_eq!(key(toggled.clone()), key(toggled.clone()));
        assert_ne!(key(toggled), key(by(StateBy::IsEnabled)));
    }

    /// A tell with a cached value of another kind than its property's, or
    /// with no trace, does not decode, and a change takes its property's
    /// place among the cached values.
    #[test]
    fn a_tell_of_a_wrong_kind_or_no_trace_does_not_decode() {
        use verbatim_model::property::PropertyValue;
        let cached = |value| {
            PropertyReads(vec![PropertyRead {
                id: PropertyId::Name,
                value: Ok(Some(value)),
            }])
        };
        let text = |text: &str| PropertyValue::Text(text.to_owned());
        assert!(Cached::new(cached(PropertyValue::Flag(true))).is_err());
        let mut tell = super::super::fixtures::focus(3);
        tell.cached = Cached::new(cached(text("Save"))).unwrap();
        let wire = serde_json::to_string(&tell).unwrap();
        assert!(serde_json::from_str::<ReaderUiaFocusTell>(&wire).is_ok());
        let named = serde_json::to_string(&cached(text("Save"))).unwrap();
        let flagged = serde_json::to_string(&cached(PropertyValue::Flag(true))).unwrap();
        let trace = format!(",\"trace\":\"{}\"", tell.trace);
        for (part, broken) in [(named.as_str(), flagged.as_str()), (trace.as_str(), "")] {
            assert!(wire.contains(part), "{wire}");
            let wire = wire.replacen(part, broken, 1);
            assert!(serde_json::from_str::<ReaderUiaFocusTell>(&wire).is_err());
        }
        let name = UiaProperty::of(PropertyId::Name).unwrap();
        let change = PropertyChange::new(name, Ok(Some(text("Saved")))).unwrap();
        let after = tell.cached.with(&change);
        assert_eq!(after, Cached::new(cached(text("Saved"))).unwrap());
    }

    /// Each kind the listener tells comes back as that kind from its tell,
    /// with the program the tell names; and each an outpost tells, from its
    /// follow's tell.
    #[test]
    fn each_tell_is_of_its_own_kind_and_program() {
        use super::super::fixtures::{RUN, followed, sent, tell, window_of_class};
        let run = ProcessKey::Run(RUN);
        for kind in EVENT_KINDS.iter().copied() {
            if kind == EventKind::TerminalChanged {
                continue;
            }
            let told = tell(kind, 3);
            assert_eq!(told.kind(), kind);
            let program = WinEvent::example(kind).is_none().then_some(run);
            assert_eq!(told.program(), program, "{kind:?}");
            if let Some(event) = UiaEvent::example(kind) {
                let followed = followed(event, 3);
                assert_eq!((followed.kind(), followed.program()), (kind, run));
            }
        }
        let hung = ReaderOutpostTell::Hung(HungTell {
            window: window_of_class(1, "Window"),
            process: run,
            at: Time(0),
            trace: super::super::fixtures::TRACE,
        });
        assert_eq!((hung.kind(), hung.program()), (EventKind::HungWindow, run));
        let terminal = ReaderOutpostTell::Terminal(ReaderTerminalTell {
            node: sent(4, 1),
            cached: Cached::default(),
            window: Ok(None),
            process: run,
            at: Time(0),
            trace: super::super::fixtures::TRACE,
        });
        assert_eq!(
            (terminal.kind(), terminal.program()),
            (EventKind::TerminalChanged, run)
        );
    }

    /// A `WinEvent` names its object by its ids.
    #[test]
    fn a_win_event_names_its_object() {
        let ids = MsaaIds {
            window: WindowHandle::of::<5>(),
            object: -4,
            child: 2,
        };
        let tell = super::super::fixtures::win(WinEvent::Alert, ids);
        assert_eq!(
            format!("{:?}", tell.identity()),
            format!("{:?}", Identity::object(ids))
        );
    }

    /// A thread of 0 is none reported, never a thread.
    #[test]
    fn thread_zero_is_not_reported() {
        assert_eq!(EventThread::of(0), EventThread::NotReported);
        assert_eq!(
            EventThread::of(7),
            EventThread::Known(ThreadId::new(7).unwrap())
        );
    }

    /// A `WinEvent` of an object merges with one of the same object and
    /// kind; a hung window's merges by its window.
    #[test]
    fn merge_keys_come_from_the_kind_and_the_object() {
        let ids = MsaaIds {
            window: WindowHandle::of::<5>(),
            object: -4,
            child: 2,
        };
        let tell = |event| WinEventTell {
            event,
            ids,
            thread: EventThread::NotReported,
            at: Time(0),
            trace: super::super::fixtures::TRACE,
        };
        assert_eq!(
            tell(WinEvent::NameChange).merge_key(),
            tell(WinEvent::NameChange).merge_key()
        );
        assert_ne!(
            tell(WinEvent::NameChange).merge_key(),
            tell(WinEvent::StateChange).merge_key()
        );
        assert_eq!(tell(WinEvent::Focus).merge_key(), None);
    }
}
