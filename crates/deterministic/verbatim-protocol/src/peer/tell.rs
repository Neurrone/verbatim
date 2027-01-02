//! The tells: the events a reader heard, one type per source and kind,
//! as items of the follow
//! they were heard under (ADR 0007, "The rewrite", "How Core asks the readers"). Each
//! kind's payload is in its variant, so a kind cannot come with another's
//! payload, and the kind of each tell is the generated [`EventKind`], which
//! is never sent. A tell that holds references is declared again as Core
//! holds it, in `held`, with the turn between the two.

mod event_kinds;
pub mod event_source;
mod held;
mod window_found;

use std::borrow::Cow;

use serde::{Deserialize, Serialize};
use verbatim_names_ids::NamesIds;

use super::failure::NoAnswer;
use super::ids::names_no_ids;
use super::message::{Time, Worked};
use super::program::{AppName, ProcessKey, Program};
use super::read::Cached;
use super::reference::{ReaderRef, Token, UiaNode};
use super::window::{TellWindow, WindowFacts};
use verbatim_model::objects::{ElementKey, MsaaIds, Probe};
use verbatim_model::property::PropertyId;
use verbatim_model::{ThreadId, TraceId, WindowHandle};

pub use held::*;

pub use event_kinds::*;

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

/// What a property's change is of, as its event names it: each property an
/// outpost follows. It says no value, which Core reads as it handles the event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Changed {
    /// The name.
    Name,
    /// The value, whichever of its patterns gives it.
    Value,
    /// The states, by one of the properties they are made of.
    States(StateBy),
    /// The description.
    Description,
    /// Whether there are suggestions.
    Suggestions,
    /// The item status.
    ItemStatus,
}

impl Changed {
    /// The property Core is told of.
    #[must_use]
    pub const fn id(self) -> PropertyId {
        match self {
            Self::Name => PropertyId::Name,
            Self::Value => PropertyId::Value,
            Self::States(_) => PropertyId::States,
            Self::Description => PropertyId::Description,
            Self::Suggestions => PropertyId::Suggestions,
            Self::ItemStatus => PropertyId::ItemStatus,
        }
    }
}

impl FollowedEvent {
    /// What changed, for a property's change, `None` for any other kind.
    #[must_use]
    pub const fn changed(&self) -> Option<Changed> {
        match self {
            Self::PropertyChanged(changed) => Some(*changed),
            Self::TextChanged | Self::TextSelectionChanged => None,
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

/// What every event carries, whatever its kind. The callback that heard a
/// `WinEvent` makes it. An event of UI Automation carries its two facts apart, in
/// what is known about it, until the reader that tells it makes the stamp of them.
/// Core's arrival of the event reads it. A message holds its fields among the
/// tell's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventStamp {
    /// When the reader received the event.
    pub at: Time,
    /// The trace the event began.
    pub trace: TraceId,
}

/// A `WinEvent` as the hook heard it: the event's own arguments, nothing
/// read for it but what NVDA's callback reads, so a fact about its window
/// is read only by Core's drain, after the event is drained. A desktop switch
/// cannot be told without its input desktop.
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
    /// What the reader's callback stamped on it.
    #[serde(flatten)]
    pub stamp: EventStamp,
}

impl WinEventTell {
    /// The event's key, `None` for one never merged.
    #[must_use]
    pub fn merge_key(&self) -> Option<MergeKey<'static>> {
        let of = Merged::Object(self.ids, self.thread);
        MergeKey::of(self.event.kind(), None, of)
    }
}

/// A UI Automation focus, as the listener checked it. Its element is always one that
/// the listener keeps, since Core can do nothing with a focus it cannot ask about.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct ReaderUiaFocusTell {
    /// The element.
    pub token: ReaderRef<Token>,
    /// Its runtime id.
    pub runtime_id: ElementKey,
    /// The values cached with it.
    pub cached: Cached,
    /// Its nearest window, with the facts it is judged on: a focus in no
    /// window found is not told, as Core takes none.
    pub window: Box<WindowFacts>,
    /// What the listener found at delivery.
    pub checked: ReaderChecked,
    /// The program that serves it.
    pub process: ProcessKey,
    /// What the reader's callback stamped on it.
    #[serde(flatten)]
    pub stamp: EventStamp,
}

/// A UI Automation event of the desktop's other than a focus, of an element
/// that the listener found in a window.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct ReaderDesktopTell {
    /// What happened, with what its kind brings.
    pub event: DesktopEvent,
    /// The element.
    pub element: ReaderDesktopElement,
    /// The values cached with it.
    pub cached: Cached,
    /// The window it is judged by, with the facts it is judged on.
    #[serde(with = "window_found")]
    pub window: Box<WindowFacts>,
    /// The program that serves it.
    pub process: ProcessKey,
    /// What the reader's callback stamped on it.
    #[serde(flatten)]
    pub stamp: EventStamp,
}

impl ReaderDesktopTell {
    /// The event's key, `None` for one never merged.
    #[must_use]
    pub fn merge_key(&self) -> Option<MergeKey<'_>> {
        let of = Merged::element(self.element.runtime_id());
        MergeKey::of(self.event.kind(), None, of)
    }
}

/// A UI Automation event of the desktop's other than a focus, of an element
/// that the listener found in no window. The listener keeps nothing of it, since
/// Core could ask nothing of it.
#[derive(Debug, Serialize, Deserialize)]
pub struct InNoWindowTell {
    /// What happened, with what its kind brings.
    pub event: DesktopEvent,
    /// The element's runtime id.
    pub runtime_id: ElementKey,
    /// The values cached with it.
    pub cached: Cached,
    /// Why there is no window.
    pub why: NoWindow,
    /// The program that serves the element, by which it is judged, as no window
    /// has an owner here.
    pub program: Program,
    /// The one worker job that looked for the window.
    pub worked: Worked,
    /// What the reader's callback stamped on it.
    #[serde(flatten)]
    pub stamp: EventStamp,
}

impl InNoWindowTell {
    /// The event's key, `None` for one never merged: what the event would have
    /// in a window, so that a newer one replaces a waiting one of either.
    #[must_use]
    pub fn merge_key(&self) -> Option<MergeKey<'_>> {
        let of = Merged::element(&self.runtime_id);
        MergeKey::of(self.event.kind(), None, of)
    }
}

/// Why the listener found no window for an event's element.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoWindow {
    /// The element is in none, or its window had ended by the time it was read, or the walk
    /// to a notification's failed, which NVDA takes as none.
    InNone,
    /// The window could not be read.
    Unread(NoAnswer),
}

/// A UI Automation event of a followed element, from an outpost.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct ReaderFollowedTell {
    /// What happened, with what its kind brings.
    pub event: FollowedEvent,
    /// The element.
    pub element: ReaderTold,
    /// The values cached with it.
    pub cached: Cached,
    /// The window it is judged by, with the facts it is judged on.
    pub window: TellWindow,
    /// The program that serves it.
    pub process: ProcessKey,
    /// What the reader's callback stamped on it.
    #[serde(flatten)]
    pub stamp: EventStamp,
}

impl ReaderFollowedTell {
    /// The event's key, `None` for one never merged.
    #[must_use]
    pub fn merge_key(&self) -> Option<MergeKey<'_>> {
        let of = Merged::element(self.element.runtime_id());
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
    /// What the reader's callback stamped on the event.
    #[serde(flatten)]
    pub stamp: EventStamp,
}

impl HungTell {
    /// The event's key: one of the same window.
    #[must_use]
    pub fn merge_key(&self) -> Option<MergeKey<'static>> {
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
    /// What the reader's callback stamped on it.
    #[serde(flatten)]
    pub stamp: EventStamp,
}

impl ReaderTerminalTell {
    /// The event's key: one of the follow's one node.
    #[must_use]
    pub fn merge_key(&self) -> Option<MergeKey<'static>> {
        MergeKey::of(EventKind::TerminalChanged, None, Merged::Node)
    }
}

/// An event the listener heard, by its source and kind.
///
/// A listener tells no followed node, which only an outpost's follow names.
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
        tell: ReaderDesktopTell,
        /// What the listener found.
        checked: ReaderChecked,
    },
    /// The same of an element in no window.
    UiaInNoWindow(InNoWindowTell),
    /// A UI Automation event's window was hung.
    Hung(HungTell),
}

impl ListenerTell {
    /// What its reader's callback stamped on it.
    #[must_use]
    pub const fn stamp(&self) -> EventStamp {
        match self {
            Self::WinEvent(tell) => tell.stamp,
            Self::UiaFocus(tell) => tell.stamp,
            Self::Uia { tell, .. } => tell.stamp,
            Self::UiaInNoWindow(tell) => tell.stamp,
            Self::Hung(tell) => tell.stamp,
        }
    }

    /// The program its element is of, `None` for a `WinEvent`, which names
    /// none: Core's drain reads its window's.
    #[must_use]
    pub const fn program(&self) -> Option<ProcessKey> {
        match self {
            Self::WinEvent(_) => None,
            Self::UiaFocus(tell) => Some(tell.process),
            Self::Uia { tell, .. } => Some(tell.process),
            Self::UiaInNoWindow(tell) => Some(tell.program.key),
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
            Self::UiaInNoWindow(tell) => tell.event.kind(),
            Self::Hung(_) => EventKind::HungWindow,
        }
    }

    /// The event's key, `None` for one never merged.
    #[must_use]
    pub fn merge_key(&self) -> Option<MergeKey<'_>> {
        match self {
            Self::WinEvent(tell) => tell.merge_key(),
            Self::UiaFocus(_) => None,
            Self::Uia { tell, .. } => tell.merge_key(),
            Self::UiaInNoWindow(tell) => tell.merge_key(),
            Self::Hung(tell) => tell.merge_key(),
        }
    }
}

/// An event an outpost heard under a follow, by its source and kind.
///
/// An outpost tells no `WinEvent`, which only the listener hears.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub enum ReaderOutpostTell {
    /// A UI Automation event of the followed element.
    Uia(ReaderFollowedTell),
    /// A change signal of the followed terminal.
    Terminal(ReaderTerminalTell),
    /// A UI Automation event's window was hung.
    Hung(HungTell),
}

impl ReaderOutpostTell {
    /// What its reader's callback stamped on it.
    #[must_use]
    pub const fn stamp(&self) -> EventStamp {
        match self {
            Self::Uia(tell) => tell.stamp,
            Self::Terminal(tell) => tell.stamp,
            Self::Hung(tell) => tell.stamp,
        }
    }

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
    pub fn merge_key(&self) -> Option<MergeKey<'_>> {
        match self {
            Self::Uia(tell) => tell.merge_key(),
            Self::Terminal(tell) => tell.merge_key(),
            Self::Hung(tell) => tell.merge_key(),
        }
    }
}

/// The element of a desktop event, which the listener found in a window.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub enum ReaderDesktopElement {
    /// An element the listener keeps, whose reference names its window's program.
    Element {
        /// It.
        token: ReaderRef<Token>,
        /// Its runtime id.
        runtime_id: ElementKey,
    },
    /// A progress bar, which the listener does not keep, as its change is spoken
    /// from what came with it.
    Unkept {
        /// Its runtime id.
        runtime_id: ElementKey,
        /// The name of the program that owns its window, which for a console
        /// window is not the one that serves it.
        program: AppName,
    },
}

impl ReaderDesktopElement {
    /// Its runtime id.
    #[must_use]
    pub const fn runtime_id(&self) -> &ElementKey {
        match self {
            Self::Element { runtime_id, .. } | Self::Unkept { runtime_id, .. } => runtime_id,
        }
    }
}

/// The UI Automation element an event of a follow names.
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
/// is of. A tell's own borrows its element's id, since a reader compares it
/// with those of all that wait.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeKey<'a> {
    kind: EventKind,
    changed: Option<Changed>,
    of: Merged<'a>,
}

/// What events are merged by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Merged<'a> {
    /// An element, made only by [`Merged::element`].
    Element(Cow<'a, ElementKey>),
    /// An MSAA object, with the thread that raised its event, both of which
    /// NVDA's limiter keys an event by
    /// (`IAccessibleHandler/orderedWinEventLimiter.py` 89).
    Object(MsaaIds, EventThread),
    /// The one node of their follow.
    Node,
    /// A window.
    Window(WindowHandle),
}

impl<'a> Merged<'a> {
    /// The element with `runtime_id`.
    #[must_use]
    pub const fn element(runtime_id: &'a ElementKey) -> Self {
        Self::Element(Cow::Borrowed(runtime_id))
    }
}

impl<'a> MergeKey<'a> {
    /// The key of an event of kind `kind`, of what `changed` for a
    /// property's change, about `of`; `None` for one never merged.
    #[must_use]
    pub fn of(kind: EventKind, changed: Option<Changed>, of: Merged<'a>) -> Option<Self> {
        match kind.entry().merge {
            Merge::Never => None,
            Merge::AtTheReader | Merge::Throughout => Some(Self { kind, changed, of }),
        }
    }

    /// The key as Core's queue merges by it; `None` for a kind merged at the
    /// reader alone.
    #[must_use]
    pub fn in_core(self) -> Option<MergeKey<'static>> {
        let Self { kind, changed, of } = self;
        let of = match of {
            Merged::Element(id) => Merged::Element(Cow::Owned(id.into_owned())),
            Merged::Object(ids, thread) => Merged::Object(ids, thread),
            Merged::Node => Merged::Node,
            Merged::Window(window) => Merged::Window(window),
        };
        match kind.entry().merge {
            Merge::Never | Merge::AtTheReader => None,
            Merge::Throughout => Some(MergeKey { kind, changed, of }),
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

names_no_ids!(
    Time,
    Worked,
    ElementKey,
    EventStamp,
    WinEventTell,
    InNoWindowTell,
    AppName,
    DesktopEvent,
    FollowedEvent
);

#[cfg(test)]
mod tests {
    use super::super::read::{PropertyRead, PropertyReads};
    use verbatim_model::objects::objid;
    use verbatim_model::property::props;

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

    /// Every UI Automation event carries the one list, a control's facts
    /// as a rule matches them, but the caret's and the text's, which carry
    /// nothing, as Verbatim's own kinds do. A progress bar's says whether it is
    /// off screen too.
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
                expected.push(CachedId::of_type::<props::Offscreen>());
            } else if *kind == EventKind::UiaLiveRegionChanged {
                expected.push(CachedId::of_type::<props::LiveSetting>());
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

    /// A change of the states says which property they changed by, and two such
    /// changes merge only when it is the same one.
    #[test]
    fn a_change_of_the_states_says_by_what() {
        let toggled = Changed::States(StateBy::ToggleState);
        let wire = serde_json::to_string(&toggled).unwrap();
        assert_eq!(serde_json::from_str::<Changed>(&wire).unwrap(), toggled);
        let key = |changed| {
            let event = FollowedEvent::PropertyChanged(changed);
            MergeKey::of(event.kind(), event.changed(), Merged::Node)
        };
        assert_eq!(key(toggled), key(toggled));
        assert_ne!(key(toggled), key(Changed::States(StateBy::IsEnabled)));
    }

    /// A tell with a cached value of another kind than its property's, or
    /// with no trace, does not decode. Its text holds the stamp's fields among
    /// its own.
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
        let trace = format!(",\"trace\":\"{}\"", tell.stamp.trace);
        assert!(wire.ends_with(&format!(",\"at\":0{trace}}}")), "{wire}");
        for (part, broken) in [(named.as_str(), flagged.as_str()), (trace.as_str(), "")] {
            assert!(wire.contains(part), "{wire}");
            let wire = wire.replacen(part, broken, 1);
            assert!(serde_json::from_str::<ReaderUiaFocusTell>(&wire).is_err());
        }
    }

    /// Each kind the listener tells comes back as that kind from its tell,
    /// with the program the tell names; and each an outpost tells, from its
    /// follow's tell.
    #[test]
    fn each_tell_is_of_its_own_kind_and_program() {
        use super::super::fixtures::{RUN, followed, sent, tell, window_of_class};
        let run = ProcessKey::Run(RUN);
        for kind in EVENT_KINDS.iter().copied() {
            if matches!(
                kind.entry().teller,
                Teller::OutpostTerminal | Teller::ConsoleHost
            ) {
                continue;
            }
            if let Some(event) = FollowedEvent::example(kind) {
                let followed = followed(event, 3);
                assert_eq!((followed.kind(), followed.program()), (kind, run));
                continue;
            }
            let told = tell(kind, 3);
            assert_eq!(told.kind(), kind);
            let program = WinEvent::example(kind).is_none().then_some(run);
            assert_eq!(told.program(), program, "{kind:?}");
        }
        let hung = ReaderOutpostTell::Hung(HungTell {
            window: window_of_class(1, "Window"),
            process: run,
            stamp: super::super::fixtures::STAMP,
        });
        assert_eq!((hung.kind(), hung.program()), (EventKind::HungWindow, run));
        let terminal = ReaderOutpostTell::Terminal(ReaderTerminalTell {
            node: sent(4, 1),
            cached: Cached::default(),
            window: Ok(None),
            process: run,
            stamp: super::super::fixtures::STAMP,
        });
        assert_eq!(
            (terminal.kind(), terminal.program()),
            (EventKind::TerminalChanged, run)
        );
    }

    /// An event of an element in a window and one in no window have one key, so the
    /// newer of them replaces the other.
    #[test]
    fn an_event_in_a_window_and_one_in_none_have_one_merge_key() {
        use super::super::fixtures::{RUN, program, uia, uia_in_no_window};
        let none = (NoWindow::InNone, program(RUN));
        let in_none = |event, id| uia_in_no_window(event, id, none.clone());
        let selected = uia(DesktopEvent::ElementSelected, 7);
        let same = in_none(DesktopEvent::ElementSelected, 7);
        assert!(same.merge_key().is_some());
        assert_eq!(selected.merge_key(), same.merge_key());
        for other in [
            in_none(DesktopEvent::ElementSelected, 8),
            in_none(DesktopEvent::LayoutInvalidated, 7),
        ] {
            assert_ne!(selected.merge_key(), other.merge_key());
        }
        assert_eq!(in_none(DesktopEvent::MenuOpened, 7).merge_key(), None);
    }

    /// A tell of an element in a window does not decode without the window's facts.
    #[test]
    fn a_tell_in_a_window_does_not_decode_with_none() {
        let tell = super::super::fixtures::uia(DesktopEvent::ElementSelected, 7);
        let mut wire = serde_json::to_value(&tell).unwrap();
        let read = |wire| serde_json::from_value::<ReaderDesktopTell>(wire);
        assert!(read(wire.clone()).is_ok());
        for none in [Ok(None), Err(NoAnswer::Gone)] {
            let none: TellWindow = none;
            wire["window"] = serde_json::to_value(none).unwrap();
            assert!(read(wire.clone()).is_err(), "{wire}");
        }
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

    /// Events merge only when their kind and what they are about are the same:
    /// for a `WinEvent` its window, object and child, for an element its
    /// runtime id whatever its token, and for a hung window that window.
    #[test]
    fn merge_keys_come_from_the_kind_and_the_object() {
        use super::super::fixtures::{changed, followed_tell, tell, told, win, window_of_class};
        let ids = MsaaIds {
            window: WindowHandle::of::<5>(),
            object: objid::CLIENT,
            child: 2,
        };
        let named = |ids| win(WinEvent::NameChange, ids);
        let key = named(ids).merge_key();
        assert!(key.is_some());
        assert_eq!(key, named(ids).merge_key());
        let window = WindowHandle::of::<6>();
        let object = objid::WINDOW;
        for other in [
            win(WinEvent::StateChange, ids),
            named(MsaaIds { window, ..ids }),
            named(MsaaIds { object, ..ids }),
            named(MsaaIds { child: 3, ..ids }),
        ] {
            assert_ne!(key, other.merge_key(), "{other:?}");
        }
        assert_eq!(win(WinEvent::Focus, ids).merge_key(), None);

        let name = |token| followed_tell(changed(PropertyId::Name), token);
        let (first, second) = (name(1), name(2));
        assert_ne!(first.merge_key(), second.merge_key());
        let again = ReaderFollowedTell {
            element: ReaderTold::Followed {
                runtime_id: told(1).runtime_id().clone(),
            },
            ..second
        };
        assert_eq!(first.merge_key(), again.merge_key());

        let hung = |handle| {
            let ListenerTell::Hung(mut tell) = tell(EventKind::HungWindow, 1) else {
                unreachable!()
            };
            tell.window = window_of_class(handle, "Window");
            tell
        };
        assert_eq!(hung(1).merge_key(), hung(1).merge_key());
        assert_ne!(hung(1).merge_key(), hung(2).merge_key());
    }
}
