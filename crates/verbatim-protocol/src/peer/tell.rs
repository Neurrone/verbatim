//! The tells: the events a reader heard, one type per source and kind
//! (`docs/design/typed-protocol.md`, section 7.1), as items of the follow
//! they were heard under (`docs/design/rewrite/design.md`, "Items"). Each
//! kind's payload is in its variant, so a kind cannot come with another's
//! payload, and the kind of each tell is the generated [`EventKind`], which
//! is never sent.

mod event_kinds;

use serde::{Deserialize, Serialize};
use verbatim_names_ids::NamesIds;

use super::failure::NoAnswer;
use super::identity::Identity;
use super::ids::{TokenRef, UiaNodeRef, names_no_ids};
use super::matcher::{WrongKind, of_kind};
use super::message::{Time, Worked};
use super::program::ProcessKey;
use super::properties::UiaProperty;
use super::read::{PropertyReads, Reading};
use super::window::{TellWindow, WindowFacts};
use verbatim_model::objects::{ElementKey, MsaaIds, Probe};
use verbatim_model::property::PropertyId;
use verbatim_model::{ThreadId, WindowHandle};

pub use event_kinds::{EVENT_KINDS, EventKind, EventKindEntry, Merge, Teller, UiaEvent, WinEvent};

/// A property and its new value, the value of the property's own kind:
/// made by [`PropertyChange::new`], which the decoding calls too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "(UiaProperty, Reading)", into = "(UiaProperty, Reading)")]
pub struct PropertyChange {
    property: UiaProperty,
    value: Reading,
}

impl PropertyChange {
    /// `property` changed to `value`, `Ok(None)` when it has none, or why
    /// its read failed.
    ///
    /// # Errors
    ///
    /// [`WrongKind`] when the value is not of the property's kind.
    pub fn new(property: UiaProperty, value: Reading) -> Result<Self, WrongKind> {
        if let Ok(Some(value)) = &value {
            of_kind(property.id(), value)?;
        }
        Ok(Self { property, value })
    }

    /// The property.
    #[must_use]
    pub const fn property(&self) -> UiaProperty {
        self.property
    }

    /// Its new value, `Ok(None)` when it has none, or why its read failed.
    #[must_use]
    pub const fn value(&self) -> &Reading {
        &self.value
    }
}

impl TryFrom<(UiaProperty, Reading)> for PropertyChange {
    type Error = WrongKind;

    fn try_from((property, value): (UiaProperty, Reading)) -> Result<Self, WrongKind> {
        Self::new(property, value)
    }
}

impl From<PropertyChange> for (UiaProperty, Reading) {
    fn from(change: PropertyChange) -> Self {
        (change.property, change.value)
    }
}

impl UiaEvent {
    /// The property whose change it tells, `None` for any other kind.
    #[must_use]
    pub fn property(&self) -> Option<PropertyId> {
        match self {
            Self::PropertyChanged(change) => Some(change.property().id()),
            Self::MenuOpened
            | Self::ElementSelected
            | Self::WindowOpened
            | Self::Notification { .. }
            | Self::Progress { .. }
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
/// fn told(ids: MsaaIds) -> WinEventTell {
///     WinEventTell {
///         event: WinEvent::Focus,
///         ids,
///         thread: EventThread::NotReported,
///         at: Time(0),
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
        MergeKey::of(self.event.kind(), None, Merged::Object(self.ids))
    }
}

/// A UI Automation focus, as the listener checked it.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct UiaFocusTell {
    /// The element.
    pub element: Told,
    /// The values cached with it.
    pub cached: PropertyReads,
    /// Its nearest window, with the facts it is judged on: a focus in no
    /// window found is not told, as Core takes none.
    pub window: Box<WindowFacts>,
    /// What the listener found at delivery.
    pub checked: Checked,
    /// The program that serves it.
    pub process: ProcessKey,
    /// When the reader received it.
    pub at: Time,
}

/// A UI Automation event other than a focus, from the listener or an
/// outpost's follow.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct UiaTell {
    /// What happened, with what its kind brings.
    pub event: UiaEvent,
    /// The element.
    pub element: Told,
    /// The values cached with it.
    pub cached: PropertyReads,
    /// The window it is judged by, with the facts it is judged on.
    pub window: TellWindow,
    /// The program that serves it.
    pub process: ProcessKey,
    /// When the reader received it.
    pub at: Time,
}

impl UiaTell {
    /// The event's key, `None` for one never merged.
    #[must_use]
    pub fn merge_key(&self) -> Option<MergeKey> {
        let of = Merged::element(self.element.runtime_id().clone());
        MergeKey::of(self.event.kind(), self.event.property(), of)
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
}

impl HungTell {
    /// The event's key: one of the same window.
    #[must_use]
    pub fn merge_key(&self) -> Option<MergeKey> {
        let ids = MsaaIds {
            window: self.window.window.handle,
            object: 0,
            child: 0,
        };
        MergeKey::of(EventKind::HungWindow, None, Merged::Object(ids))
    }
}

/// A change signal of the terminal the follow names, told with the
/// terminal's node.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct TerminalTell {
    /// The terminal's node.
    pub node: UiaNodeRef,
    /// The values cached with it.
    pub cached: PropertyReads,
    /// The window it is judged by.
    pub window: TellWindow,
    /// The program that serves it.
    pub process: ProcessKey,
    /// When the reader received it.
    pub at: Time,
}

impl TerminalTell {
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
/// fn told(tell: verbatim_protocol::peer::tell::TerminalTell) -> ListenerTell {
///     ListenerTell::Terminal(tell)
/// }
/// ```
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub enum ListenerTell {
    /// A `WinEvent`.
    WinEvent(WinEventTell),
    /// A UI Automation focus.
    UiaFocus(UiaFocusTell),
    /// Another UI Automation event of the desktop's, with what the listener
    /// found at its delivery.
    Uia {
        /// The event.
        tell: UiaTell,
        /// What the listener found.
        checked: Checked,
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
/// use verbatim_protocol::peer::tell::{OutpostTell, WinEventTell};
///
/// fn told(tell: WinEventTell) -> OutpostTell {
///     OutpostTell::WinEvent(tell)
/// }
/// ```
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub enum OutpostTell {
    /// A UI Automation event of the followed element.
    Uia(UiaTell),
    /// A change signal of the followed terminal.
    Terminal(TerminalTell),
    /// A UI Automation event's window was hung.
    Hung(HungTell),
}

impl OutpostTell {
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
pub enum Told {
    /// An element the reader keeps.
    Element {
        /// It.
        token: TokenRef,
        /// Its runtime id.
        runtime_id: ElementKey,
    },
    /// An element the reader keeps nothing for.
    Followed {
        /// Its runtime id.
        runtime_id: ElementKey,
    },
}

impl Told {
    /// Its runtime id.
    #[must_use]
    pub const fn runtime_id(&self) -> &ElementKey {
        match self {
            Self::Element { runtime_id, .. } | Self::Followed { runtime_id } => runtime_id,
        }
    }

    /// Which object it is.
    #[must_use]
    pub fn identity(&self) -> Identity {
        Identity::element(self.runtime_id().clone())
    }
}

/// What a waiting event and a newer one that replaces it share. The readers
/// and Core's queue merge by it alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeKey {
    kind: EventKind,
    property: Option<PropertyId>,
    of: Merged,
}

/// What events are merged by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Merged {
    /// An element, made only by [`Merged::element`].
    Element(ElementKey),
    /// An MSAA object.
    Object(MsaaIds),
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
    /// The key of an event of kind `kind`, of the property `property` for a
    /// property's change, about `of`; `None` for one never merged.
    #[must_use]
    pub fn of(kind: EventKind, property: Option<PropertyId>, of: Merged) -> Option<Self> {
        let of = match (kind.entry().merge, of) {
            (Merge::Never, _) => return None,
            (Merge::Window, Merged::Object(ids)) => Merged::Window(ids.window),
            (Merge::Object | Merge::Window, of) => of,
        };
        Some(Self { kind, property, of })
    }
}

/// What the listener found at an event's delivery, by the calls NVDA's
/// handler for it makes.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct Checked {
    /// The provider probe of its nearest window, when one was needed.
    pub probe: Option<Probe>,
    /// Whether the element has the keyboard focus, when read, or why the
    /// read has no answer.
    pub keyboard_focus: Option<Result<bool, NoAnswer>>,
    /// Of the elements kept with the event's runtime id.
    pub kept: Kept,
    /// The one worker job that made the calls
    /// (`docs/design/logging-latency.md`, section 5).
    pub worked: Worked,
}

/// For each element the listener keeps with an event's runtime id, whether it
/// still has the keyboard focus. Some came with other events than a focus, and
/// a runtime id can be used again, so each answers for itself alone.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct Kept(Vec<(TokenRef, Result<bool, NoAnswer>)>);

impl Kept {
    /// Whether `element` still has the keyboard focus, or why its read has
    /// no answer; `None` for one not among them.
    #[must_use]
    pub fn of(&self, element: &TokenRef) -> Option<Result<bool, NoAnswer>> {
        let mut kept = self.0.iter();
        kept.find_map(|(each, focused)| each.is(element).then_some(*focused))
    }
}

impl FromIterator<(TokenRef, Result<bool, NoAnswer>)> for Kept {
    fn from_iter<T: IntoIterator<Item = (TokenRef, Result<bool, NoAnswer>)>>(kept: T) -> Self {
        Self(kept.into_iter().collect())
    }
}

names_no_ids!(Time, Worked, ElementKey, WinEventTell, UiaEvent);

#[cfg(test)]
mod tests {
    use super::event_kinds::UIA_FOCUS_CACHED;
    use super::*;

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

    /// A UI Automation focus carries what the overrides read.
    #[test]
    fn a_uia_focus_carries_what_the_overrides_read() {
        assert_eq!(EventKind::UiaFocus.entry().cached, UIA_FOCUS_CACHED);
        assert_eq!(EventKind::UiaFocus.entry().merge, Merge::Never);
    }

    /// A property's change of another kind than the property's is refused
    /// by its one parse, on the wire as at its constructor.
    #[test]
    fn a_property_change_of_another_kind_is_refused() {
        use verbatim_model::property::{Number, PropertyValue};
        let name = UiaProperty::of(PropertyId::Name).unwrap();
        let text = Ok(Some(PropertyValue::Text("Save".to_owned())));
        assert!(PropertyChange::new(name, text).is_ok());
        let number = Ok(Some(PropertyValue::Number(Number(1.0))));
        assert!(PropertyChange::new(name, number.clone()).is_err());
        assert!(PropertyChange::new(name, Ok(None)).is_ok());
        let wire = serde_json::to_string(&(name, number)).unwrap();
        assert!(serde_json::from_str::<PropertyChange>(&wire).is_err());
    }

    /// Each kind the listener tells comes back as that kind from its tell,
    /// with the program the tell names; and each an outpost tells, from its
    /// follow's tell.
    #[test]
    fn each_tell_is_of_its_own_kind_and_program() {
        use super::super::fixtures::{
            RUN, followed, sent, tell, uia_event, win_event, window_of_class,
        };
        let run = ProcessKey::Run(RUN);
        for kind in EVENT_KINDS.iter().copied() {
            if kind == EventKind::TerminalChanged {
                continue;
            }
            let told = tell(kind, 3);
            assert_eq!(told.kind(), kind);
            let program = win_event(kind).is_none().then_some(run);
            assert_eq!(told.program(), program, "{kind:?}");
            if let Some(event) = uia_event(kind) {
                let followed = followed(event, 3);
                assert_eq!((followed.kind(), followed.program()), (kind, run));
            }
        }
        let hung = OutpostTell::Hung(HungTell {
            window: window_of_class(1, "Window"),
            process: run,
            at: Time(0),
        });
        assert_eq!((hung.kind(), hung.program()), (EventKind::HungWindow, run));
        let terminal = OutpostTell::Terminal(TerminalTell {
            node: sent(4, 1),
            cached: PropertyReads(Vec::new()),
            window: Ok(None),
            process: run,
            at: Time(0),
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
