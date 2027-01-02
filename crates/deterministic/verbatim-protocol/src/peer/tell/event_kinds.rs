//! The table of the kinds of event: each kind's name, who tells it, what its
//! tell carries and how it merges, with the events and the kinds it generates.

use serde::{Deserialize, Serialize};
use verbatim_model::property::props;
use verbatim_model::{NotificationKind, NotificationProcessing, Percent};
use verbatim_rule_types::{MsaaKind, UiaPlainKind};

use super::Changed;
#[cfg(any(test, feature = "fixtures"))]
use crate::peer::fixtures::Example;
use crate::peer::{AppFailure, CachedId};

/// What every UI Automation event carries of its element but the caret's and
/// the text's, which are heard only on a followed control, whose facts Core
/// keeps. It holds what NVDA's base cache request does that Core reads
/// (`UIAHandler/__init__.py` 61 to 74), by which a control's behaviours and
/// the rules of extensions tell it apart. A property's change carries no more,
/// since Core reads the property as it handles the change.
///
/// One list for every kind, which no extension grows, since a registration
/// is a recorded call and a changed one fails every recording (Claude,
/// 2026-12-25). Two kinds add one property each, which no other needs:
/// [`UIA_PROGRESS_CACHED`] and [`UIA_LIVE_CACHED`].
pub(super) const UIA_CACHED: &[CachedId] = &[
    CachedId::of_type::<props::Name>(),
    CachedId::of_type::<props::Role>(),
    CachedId::of_type::<props::ClassName>(),
    CachedId::of_type::<props::AutomationId>(),
    CachedId::of_type::<props::NativeWindow>(),
    CachedId::of_type::<props::Process>(),
    CachedId::of_type::<props::HasTextPattern>(),
    CachedId::of_type::<props::FrameworkId>(),
    CachedId::of_type::<props::ProviderDescription>(),
    CachedId::of_type::<props::ControlType>(),
];

/// What a range value heard anywhere on the desktop carries: whether the
/// control is off screen too, as NVDA says nothing of a progress bar that is
/// (`NVDAObjects/behaviors.py` 44 to 52). No other kind heard desktop-wide
/// asks it, since it can cost seconds under load
/// (`books/dev/src/explanation/architecture.md`).
const UIA_PROGRESS_CACHED: &[CachedId] = &facts_and(CachedId::of_type::<props::Offscreen>());

/// What a live region's change carries: how urgent it is too, by which NVDA
/// speaks an assertive one before what waits
/// (`NVDAHelper/__init__.py` 314).
const UIA_LIVE_CACHED: &[CachedId] = &facts_and(CachedId::of_type::<props::LiveSetting>());

/// [`UIA_CACHED`] and `more`.
const fn facts_and(more: CachedId) -> [CachedId; UIA_CACHED.len() + 1] {
    let mut all = [more; UIA_CACHED.len() + 1];
    let (facts, _) = all.split_at_mut(UIA_CACHED.len());
    facts.copy_from_slice(UIA_CACHED);
    all
}

/// Who tells Core of a kind of event (ADR 0003, "Who holds what": each
/// kind of event has exactly one teller, so no event reaches Core twice by
/// two routes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Teller {
    /// The focus listener's desktop-wide `WinEvent` hook.
    ListenerHook,
    /// The focus listener's UI Automation focus handler.
    ListenerFocusHandler,
    /// The focus listener's UI Automation global event group.
    ListenerGlobalGroup,
    /// An outpost's UI Automation group on the objects Core names in
    /// `Follow`.
    OutpostFollowGroup,
    /// A console host's outpost, which keeps the console's five events.
    ConsoleHost,
    /// An outpost, of the terminal Core names in `Follow`.
    OutpostTerminal,
    /// The reader that hears the window's event: the focus listener, or an
    /// outpost under a follow.
    AnyReader,
}

/// Where a waiting event is replaced by a newer one of the same kind about the
/// same object, by the same [`MergeKey`](super::MergeKey) in both places: at the
/// reader, where NVDA's limiters merge, and in Core's queue, where NVDA merges
/// nothing (`eventHandler.py` 48 to 87), so that a merge there is right only
/// for a kind of which NVDA, handling both, says what the newer says. No kind
/// is merged in Core's queue alone. NVDA's UI Automation limiter keeps the
/// older of two, and the newer is kept here (`docs/parity/backends.md`, "Two
/// UIA events of one element in one flush").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Merge {
    /// Nowhere: each is spoken, or ends something, by itself.
    Never,
    /// At the reader alone: Core handles each that reaches it, as NVDA says
    /// what each carries.
    AtTheReader,
    /// At the reader and in Core's queue.
    Throughout,
}

/// One kind's entry: everything Core and the readers share about it,
/// declared in one place. The interface event each kind comes from is
/// [`source`](super::event_source::source)'s to say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventKindEntry {
    /// Its name, as an extension names it.
    pub name: &'static str,
    /// Who tells it.
    pub teller: Teller,
    /// The properties its tell carries, read from the event's cache with
    /// no call. Empty for a `WinEvent`, which carries only its arguments.
    pub cached: &'static [CachedId],
    /// Where a newer one replaces a waiting one.
    pub merge: Merge,
}

/// What rules know of a UI Automation event by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiaForRules<'a> {
    /// Its kind alone.
    Plain(UiaPlainKind),
    /// It is a notification.
    Notification {
        /// What it is about, in its program's words.
        activity: &'a str,
    },
}

/// The rule kind that a `WinEvent`'s row ends with: `unnamed` for none.
macro_rules! msaa_rule_kind {
    (unnamed) => {
        None
    };
    ($kind:ident) => {
        Some(MsaaKind::$kind)
    };
}

/// The pattern of a UI Automation event's row in [`DesktopEvent::for_rules`]: it binds
/// `$told` to what a rule knows of the event besides its kind, where its last word
/// is `itself`.
macro_rules! uia_rule_pattern {
    ($told:ident, Notification, itself) => {
        Self::Notification {
            activity: $told,
            ..
        }
    };
    ($told:ident, $event:ident, $word:ident) => {
        Self::$event { .. }
    };
}

/// What a UI Automation event's row says by its last word that rules know of it:
/// `unnamed` for nothing, and `itself` for more than its kind, which a
/// notification tells and no other. On any other row that word is taken for the name
/// of a kind, and there is none of that name, so it does not compile, and nor does
/// any other word on a notification's.
macro_rules! uia_rule_kind {
    ($told:ident, Notification, itself) => {
        Some(UiaForRules::Notification { activity: $told })
    };
    ($told:ident, Notification, $word:ident) => {
        compile_error!("rules know a notification by more than its kind: its row ends `itself`")
    };
    ($told:ident, $event:ident, unnamed) => {
        None
    };
    ($told:ident, $event:ident, $kind:ident) => {
        Some(UiaForRules::Plain(UiaPlainKind::$kind))
    };
}

/// Declares the `WinEvent`s, which the listener's hook tells, the UI Automation
/// events of the desktop, which its global group tells, those of a followed
/// element, which an outpost's follow tells, and the kinds that are none of
/// these. It generates from them each sender's own event, the kinds that its
/// handlers hear, the fieldless [`EventKind`] of them all, its table row and
/// each event's `kind()`, so the table and the tells cannot disagree, and no
/// sender can tell another's event. The last word of a `WinEvent`'s row and of a
/// desktop event's is the kind that a rule names it by, by which the
/// listener and Core both judge it.
macro_rules! event_kinds {
    (
        win: {
            $(
                $(#[$wdoc:meta])*
                $wvar:ident $({ $($wfield:ident : $wty:ty),* $(,)? })?
                    => $wkind:ident [$wname:literal, $wmerge:ident, $wrule:ident]
            ),* $(,)?
        }
        desktop: {
            $(
                $(#[$ddoc:meta])*
                $dvar:ident $({ $($dfield:ident : $dty:ty),* $(,)? })?
                    => $dkind:ident [$dname:literal, $dcached:expr, $dmerge:ident, $drule:ident]
            ),* $(,)?
        }
        followed: {
            $(
                $(#[$fdoc:meta])*
                $fvar:ident $(($ftuple:ty))?
                    => $fkind:ident [$fname:literal, $fcached:expr, $fmerge:ident]
            ),* $(,)?
        }
        own: {
            $(
                $(#[$odoc:meta])*
                $okind:ident [$oname:literal, $oteller:ident, $ocached:expr, $omerge:ident]
            ),* $(,)?
        }
    ) => {
        /// A `WinEvent`, by its kind, with what its kind brings: the
        /// hook's own arguments, nothing read for it but the input
        /// desktop's opening at a switch.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub enum WinEvent {
            $(
                $(#[$wdoc])*
                $wvar $({ $(
                    #[allow(missing_docs)]
                    $wfield: $wty
                ),* })?,
            )*
        }

        /// A UI Automation event of anywhere on the desktop, other than a
        /// focus, with what its kind brings: the listener's alone to tell.
        #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub enum DesktopEvent {
            $(
                $(#[$ddoc])*
                $dvar $({ $(
                    #[allow(missing_docs)]
                    $dfield: $dty
                ),* })?,
            )*
        }

        /// A UI Automation event of a followed element, with what its kind
        /// brings: an outpost's alone to tell.
        #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub enum FollowedEvent {
            $(
                $(#[$fdoc])*
                $fvar $(($ftuple))?,
            )*
        }

        /// A kind of [`DesktopEvent`], which a handler of the desktop's group
        /// hears, named and written as its [`EventKind`] is.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub enum DesktopKind {
            $( $(#[$ddoc])* $dkind, )*
        }

        /// A kind of [`FollowedEvent`], which a handler of a follow's group
        /// hears, named and written as its [`EventKind`] is.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub enum FollowedKind {
            $( $(#[$fdoc])* $fkind, )*
        }

        impl From<DesktopKind> for EventKind {
            fn from(kind: DesktopKind) -> Self {
                match kind {
                    $( DesktopKind::$dkind => Self::$dkind, )*
                }
            }
        }

        impl From<FollowedKind> for EventKind {
            fn from(kind: FollowedKind) -> Self {
                match kind {
                    $( FollowedKind::$fkind => Self::$fkind, )*
                }
            }
        }

        /// Every kind of [`DesktopEvent`], in [`EventKind`]'s order.
        pub(super) const DESKTOP_KINDS: &[DesktopKind] = &[
            $( DesktopKind::$dkind, )*
        ];

        /// One kind of event, generated from the tells, never sent: each
        /// tell's kind, by which Core's table, merges and logs name it.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
        pub enum EventKind {
            $( $(#[$wdoc])* $wkind, )*
            $( $(#[$ddoc])* $dkind, )*
            $( $(#[$fdoc])* $fkind, )*
            $( $(#[$odoc])* $okind, )*
        }

        impl WinEvent {
            /// Its kind.
            #[must_use]
            pub const fn kind(&self) -> EventKind {
                match self {
                    $( Self::$wvar { .. } => EventKind::$wkind, )*
                }
            }

            /// The kind that a rule names it by, `None` for one that no rule is
            /// judged on.
            #[must_use]
            pub const fn rule_kind(&self) -> Option<MsaaKind> {
                match self {
                    $( Self::$wvar { .. } => msaa_rule_kind!($wrule), )*
                }
            }
        }

        impl DesktopEvent {
            /// Its kind.
            #[must_use]
            pub const fn kind(&self) -> EventKind {
                match self {
                    $( Self::$dvar { .. } => EventKind::$dkind, )*
                }
            }

            /// What rules know of it by itself, `None` for a kind that no rule
            /// can name.
            #[must_use]
            pub fn for_rules(&self) -> Option<UiaForRules<'_>> {
                match self {
                    $( uia_rule_pattern!(told, $dvar, $drule) => uia_rule_kind!(told, $dvar, $drule), )*
                }
            }
        }

        impl FollowedEvent {
            /// Its kind.
            #[must_use]
            pub const fn kind(&self) -> EventKind {
                match self {
                    $( Self::$fvar { .. } => EventKind::$fkind, )*
                }
            }
        }

        #[cfg(any(test, feature = "fixtures"))]
        impl WinEvent {
            /// One of `kind`, its fields the examples of their types; `None`
            /// for a kind that is no `WinEvent`'s.
            #[must_use]
            pub fn example(kind: EventKind) -> Option<Self> {
                match kind {
                    $( EventKind::$wkind => Some(Self::$wvar $({ $(
                        $wfield: Example::example()
                    ),* })?), )*
                    $( EventKind::$dkind => None, )*
                    $( EventKind::$fkind => None, )*
                    $( EventKind::$okind => None, )*
                }
            }
        }

        #[cfg(any(test, feature = "fixtures"))]
        impl DesktopEvent {
            /// One of `kind`, its fields the examples of their types; `None`
            /// for a kind that is no desktop event's.
            #[must_use]
            pub fn example(kind: EventKind) -> Option<Self> {
                match kind {
                    $( EventKind::$dkind => Some(Self::$dvar $({ $(
                        $dfield: Example::example()
                    ),* })?), )*
                    $( EventKind::$wkind => None, )*
                    $( EventKind::$fkind => None, )*
                    $( EventKind::$okind => None, )*
                }
            }
        }

        #[cfg(any(test, feature = "fixtures"))]
        impl FollowedEvent {
            /// One of `kind`, its field the example of its type; `None`
            /// for a kind that is no followed event's.
            #[must_use]
            pub fn example(kind: EventKind) -> Option<Self> {
                match kind {
                    $( EventKind::$fkind => Some(Self::$fvar $((<$ftuple>::example()))?), )*
                    $( EventKind::$wkind => None, )*
                    $( EventKind::$dkind => None, )*
                    $( EventKind::$okind => None, )*
                }
            }
        }

        impl EventKind {
            /// This kind's entry in the table.
            #[must_use]
            pub const fn entry(self) -> &'static EventKindEntry {
                match self {
                    $(
                        Self::$wkind => {
                            const ENTRY: EventKindEntry = EventKindEntry {
                                name: $wname,
                                teller: Teller::ListenerHook,
                                cached: &[],
                                merge: Merge::$wmerge,
                            };
                            &ENTRY
                        }
                    )*
                    $(
                        Self::$dkind => {
                            const ENTRY: EventKindEntry = EventKindEntry {
                                name: $dname,
                                teller: Teller::ListenerGlobalGroup,
                                cached: $dcached,
                                merge: Merge::$dmerge,
                            };
                            &ENTRY
                        }
                    )*
                    $(
                        Self::$fkind => {
                            const ENTRY: EventKindEntry = EventKindEntry {
                                name: $fname,
                                teller: Teller::OutpostFollowGroup,
                                cached: $fcached,
                                merge: Merge::$fmerge,
                            };
                            &ENTRY
                        }
                    )*
                    $(
                        Self::$okind => {
                            const ENTRY: EventKindEntry = EventKindEntry {
                                name: $oname,
                                teller: Teller::$oteller,
                                cached: $ocached,
                                merge: Merge::$omerge,
                            };
                            &ENTRY
                        }
                    )*
                }
            }
        }

        /// Every kind, in [`EventKind`]'s order.
        pub const EVENT_KINDS: &[EventKind] = &[
            $( EventKind::$wkind, )*
            $( EventKind::$dkind, )*
            $( EventKind::$fkind, )*
            $( EventKind::$okind, )*
        ];
    };
}

event_kinds! {
    win: {
        /// An MSAA focus.
        Focus => MsaaFocus ["focus", Never, Focus],
        /// A window came to the foreground.
        Foreground => Foreground ["foreground", Never, Foreground],
        /// A menu started.
        MenuStart => MenuStart ["menu start", Never, MenuStart],
        /// A menu ended.
        MenuEnd => MenuEnd ["menu end", Never, MenuEnd],
        /// A popup menu started.
        PopupStart => PopupStart ["popup start", Never, MenuStart],
        /// A popup menu ended.
        PopupEnd => PopupEnd ["popup end", Never, MenuEnd],
        /// The task switcher ended.
        SwitchEnd => SwitchEnd ["switch end", Never, unnamed],
        /// A scroll began.
        ScrollingStart => ScrollingStart ["scrolling start", Never, unnamed],
        /// The input desktop changed, and whether the new one can be opened:
        /// the user's, not a secure one.
        DesktopSwitch { input_desktop_open: bool }
            => DesktopSwitch ["desktop switch", Never, unnamed],
        /// An MSAA alert.
        Alert => Alert ["alert", Never, Alert],
        /// An object's name changed.
        NameChange => NameChange ["name change", Throughout, NameChange],
        /// An object's value changed.
        ValueChange => ValueChange ["value change", Throughout, ValueChange],
        /// An object's states changed.
        StateChange => StateChange ["state change", Throughout, StateChange],
        /// An object's description changed.
        DescriptionChange
            => DescriptionChange ["description change", Throughout, DescriptionChange],
        /// An object was selected.
        Selection => Selection ["selection", Throughout, Selection],
        /// An object was added to a selection.
        SelectionAdd => SelectionAdd ["selection add", Throughout, SelectionAdd],
        /// An object was removed from a selection.
        SelectionRemove => SelectionRemove ["selection remove", Throughout, SelectionRemove],
        /// The selection within a container changed.
        SelectionWithin => SelectionWithin ["selection within", Throughout, SelectionWithin],
        /// An object was shown.
        Show => Show ["show", Throughout, Show],
        /// An object was hidden.
        Hide => Hide ["hide", Throughout, Hide],
        /// A window was destroyed: told only of a window's own object. No rule
        /// is judged on it, since it is told with no class of its window and Core
        /// drops each.
        Destroy => Destroy ["destroy", Never, unnamed],
        /// The system caret moved, or was shown again after a move.
        SystemCaret => SystemCaret ["system caret", Throughout, unnamed],
        /// A live region changed.
        LiveRegionChange
            => LiveRegionChange ["live region change", Throughout, LiveRegionChange],
        /// An `IAccessible2` text's caret moved.
        Ia2CaretMoved => Ia2CaretMoved ["IAccessible2 caret moved", Throughout, unnamed],
        /// An `IAccessible2` document finished loading.
        Ia2DocumentLoadComplete
            => Ia2DocumentLoadComplete ["IAccessible2 document load complete", Never, unnamed],
        /// An `IAccessible2` object's attributes changed.
        Ia2AttributeChanged
            => Ia2AttributeChanged ["IAccessible2 attribute changed", Throughout, unnamed],
        /// An `IAccessible2` document's page changed.
        Ia2PageChanged
            => Ia2PageChanged ["IAccessible2 page changed", Throughout, unnamed],
    }
    desktop: {
        /// A UI Automation menu opened.
        MenuOpened => UiaMenuOpened ["UI Automation menu opened", UIA_CACHED, Never, MenuStart],
        /// A UI Automation element was selected.
        ElementSelected => UiaElementSelected ["UI Automation element selected",
            UIA_CACHED, Throughout, Selection],
        /// A UI Automation window opened, a toast candidate.
        WindowOpened => UiaWindowOpened ["UI Automation window opened", UIA_CACHED, Never, WindowOpen],
        /// A UI Automation notification, with its text, kind, processing
        /// and activity id.
        Notification {
            text: String,
            kind: NotificationKind,
            processing: NotificationProcessing,
            activity: String,
        } => UiaNotification ["UI Automation notification", UIA_CACHED, Never, itself],
        /// A UI Automation progress bar's range value changed, anywhere on
        /// the desktop, as its event's cache gave it: its percentage, and
        /// the centre of its rectangle, by which its last percentage is
        /// kept, `None` when it reports none.
        Progress { percent: Percent, place: Option<(i32, i32)> }
            => UiaProgress ["UI Automation progress", UIA_PROGRESS_CACHED, Throughout, unnamed],
        /// A UI Automation element was added to its container's selection.
        SelectionAdded => UiaSelectionAdded ["UI Automation element added to selection",
            UIA_CACHED, Throughout, SelectionAdd],
        /// A UI Automation element was removed from its container's
        /// selection.
        SelectionRemoved => UiaSelectionRemoved
            ["UI Automation element removed from selection",
            UIA_CACHED, Throughout, SelectionRemove],
        /// A UI Automation live region changed.
        LiveRegionChanged => UiaLiveRegionChanged ["UI Automation live region changed",
            UIA_LIVE_CACHED, AtTheReader, LiveRegionChange],
        /// A UI Automation tooltip opened.
        ToolTipOpened => UiaToolTipOpened ["UI Automation tooltip opened", UIA_CACHED, AtTheReader, ToolTipOpen],
        /// A UI Automation system alert.
        SystemAlert => UiaSystemAlert ["UI Automation system alert", UIA_CACHED, AtTheReader, Alert],
        /// The layout of a UI Automation element's children changed.
        LayoutInvalidated => UiaLayoutInvalidated ["UI Automation layout invalidated",
            UIA_CACHED, Throughout, unnamed],
        /// The dragging of a UI Automation element started.
        DragStarted => UiaDragStarted ["UI Automation drag started", UIA_CACHED, Throughout, unnamed],
        /// The dragging of a UI Automation element was cancelled.
        DragCancelled => UiaDragCancelled ["UI Automation drag cancelled", UIA_CACHED, Throughout, unnamed],
        /// The dragging of a UI Automation element was completed.
        DragCompleted => UiaDragCompleted ["UI Automation drag completed", UIA_CACHED, Throughout, unnamed],
        /// What dropping a dragged UI Automation element would do changed,
        /// to the text its event's cache gave.
        DragEffect { effect: Result<String, AppFailure> }
            => UiaDragEffect ["UI Automation drag effect", UIA_CACHED, AtTheReader, unnamed],
        /// What dropping on a UI Automation element would do changed, to
        /// the text its event's cache gave.
        DropTargetEffect { effect: Result<String, AppFailure> }
            => UiaDropTargetEffect ["UI Automation drop target effect", UIA_CACHED, AtTheReader, unnamed],
        /// The place being read in a UI Automation element's text moved, as
        /// at a jump to a link's target. The text range the event carries is
        /// not told: the listener holds it, and an outpost, which reads the
        /// document, cannot use another process's range.
        // TODO(port): the range, with browse mode, NVDA's one use of the
        // event (`UIAHandler/browseMode.py` 509).
        ActiveTextPosition => UiaActiveTextPosition ["UI Automation active text position changed",
            UIA_CACHED, Never, unnamed],
    }
    followed: {
        /// A property of a followed UI Automation element changed. Its value is
        /// read as the event is handled, so it is not told here.
        PropertyChanged(Changed) => UiaPropertyChanged ["UI Automation property changed",
            UIA_CACHED, Throughout],
        /// The text of a followed UI Automation element changed.
        TextChanged => UiaTextChanged ["UI Automation text changed", &[], Throughout],
        /// The text selection of a followed UI Automation element changed:
        /// its caret moved.
        TextSelectionChanged => UiaTextSelectionChanged
            ["UI Automation text selection changed", &[], Throughout],
    }
    own: {
        /// A UI Automation focus.
        UiaFocus ["UI Automation focus", ListenerFocusHandler, UIA_CACHED, Never],
        /// A change signal of the terminal `Follow` names: Windows
        /// Terminal's text-changed or caret event of the terminal's
        /// element, or one of the console host's five console events of its
        /// console window.
        TerminalChanged ["terminal changed", OutpostTerminal, &[],
            Throughout],
        /// The console's caret moved. No tell is of this kind yet, nor of the
        /// console's four others.
        // TODO(port): the tell of the five, with the terminal phase.
        ConsoleCaret ["console caret", ConsoleHost, &[], Throughout],
        /// A region of the console's screen changed.
        ConsoleUpdateRegion ["console update region", ConsoleHost, &[], Throughout],
        /// One character of the console's screen changed.
        ConsoleUpdateSimple ["console update simple", ConsoleHost, &[], Throughout],
        /// The console's screen scrolled.
        ConsoleUpdateScroll ["console update scroll", ConsoleHost, &[], Throughout],
        /// The console's layout changed.
        ConsoleLayout ["console layout", ConsoleHost, &[], Throughout],
        /// A UI Automation event came from a window that does not respond.
        HungWindow ["hung window", AnyReader, &[], Throughout],
    }
}

#[cfg(test)]
mod tests {
    use verbatim_model::property::PropertyId;
    use verbatim_rule_types::{Text, UiaKnown};

    use super::{CachedId, UIA_CACHED};

    /// The rules judge a text as the event arrives only if the event brings it.
    #[test]
    fn a_text_is_known_with_an_event_exactly_if_every_event_brings_it() {
        for text in Text::ALL {
            let brings = |each: &CachedId| PropertyId::from(*each) == text.property().id();
            assert_eq!(
                text.uia_known() == UiaKnown::Event,
                UIA_CACHED.iter().any(brings),
                "{}",
                text.name()
            );
        }
    }
}
