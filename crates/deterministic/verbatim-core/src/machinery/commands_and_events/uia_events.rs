//! UI Automation's events as Core queues them: the intake of what the listener and the
//! outposts tell, each message parsed once as it comes, and its element's facts.
//!
//! Each event is a struct of its own with private fields, which this file alone makes, of
//! its own message. One whose message lacks what its kind brings, or that breaks another
//! rule of its reader's, makes none. Its element was held as the message was taken, so it
//! is released all the same.

use verbatim_model::property::{Property, props};
use verbatim_protocol::peer::tell::{Changed, StateBy};
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{
    AppFailure, AppName, Cached, Checked, DesktopElement, DesktopEvent, DesktopTell, EventKind,
    FollowedEvent, FollowedTell, HungTell, Identity, InNoWindowTell, NoAnswer, NoWindow,
    OutpostTell, ProcessKey, Program, TerminalTell, UiaFocusTell, UiaForRules,
};
use verbatim_rule_types::{ProgramName, Property as OfRules, UiaPlainKind};

use self::other::Other;
use super::event::{EventElement, EventObject, ServedWindow, SourceEvent, ToldIn};
use super::event_data::On;
use super::event_judging::{NearWindow, RuleEvent};
use super::event_names::Named;
use crate::machinery::focus::{FocusHandle, FocusView, WhichControl};
use crate::machinery::reducer::{Decision, Defect, Dropped};
use crate::machinery::settings_apps_and_rules::rules::Generation;

/// A property as an event brought it: its value, none, or why its read failed.
pub(in crate::machinery) type Read<P> = Result<Option<<P as Property>::Value>, AppFailure>;

/// What every UI Automation event but the caret's and the text's brings of its element, as
/// NVDA's base cache request has it (`UIAHandler/__init__.py` 61 to 74).
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct ElementFacts {
    pub(in crate::machinery) name: Read<props::Name>,
    pub(in crate::machinery) role: Read<props::Role>,
    pub(in crate::machinery) class_name: Read<props::ClassName>,
    pub(in crate::machinery) automation_id: Read<props::AutomationId>,
    pub(in crate::machinery) framework: Read<props::FrameworkId>,
    pub(in crate::machinery) provider: Read<props::ProviderDescription>,
    pub(in crate::machinery) control_type: Read<props::ControlType>,
    /// The window it is itself.
    pub(in crate::machinery) own_window: Read<props::NativeWindow>,
    pub(in crate::machinery) has_text: Read<props::HasTextPattern>,
}

/// What `cached` holds of `P`, which its event brings; its reader's defect where it lacks it.
fn brought<P: Property>(cached: &Cached) -> Result<Read<P>, Defect> {
    let read = cached.answer(P::ID).ok_or(Defect::Uncached)?;
    // `Cached` holds each value as its property's kind, so it is taken.
    let value = read.value.clone();
    Ok(value.map(|value| value.and_then(P::take)))
}

impl ElementFacts {
    /// Those that `cached` holds.
    ///
    /// # Errors
    ///
    /// The reader's defect, where one is missing.
    pub(crate) fn parse(cached: &Cached) -> Result<Self, Defect> {
        Ok(Self {
            name: brought::<props::Name>(cached)?,
            role: brought::<props::Role>(cached)?,
            class_name: brought::<props::ClassName>(cached)?,
            automation_id: brought::<props::AutomationId>(cached)?,
            framework: brought::<props::FrameworkId>(cached)?,
            provider: brought::<props::ProviderDescription>(cached)?,
            control_type: brought::<props::ControlType>(cached)?,
            own_window: brought::<props::NativeWindow>(cached)?,
            has_text: brought::<props::HasTextPattern>(cached)?,
        })
    }
}

/// An element that `element` names, which its reader keeps in a window.
fn placed(element: EventElement) -> Result<EventElement, Defect> {
    match element.token().object().window() {
        Some(_) => Ok(element),
        None => Err(Defect::Unplaced),
    }
}

/// The program that the window of `element` is of, which its reader read as it placed the
/// element.
fn owner(element: &EventElement) -> Option<&ProgramName> {
    element.token().object().window()?.program.name()
}

/// The program of an element that `process` serves in `window`, `None` where it is the one
/// that owns the window: in a console, whose elements the console host serves
/// (`NVDAObjects/UIA/__init__.py` 2336 to 2346).
fn own_program(process: ProcessKey, window: &WindowFacts) -> Option<ProcessKey> {
    let console = window.window.raw.class.is("ConsoleWindowClass");
    (!console).then_some(process)
}

/// A UI Automation focus, as the listener told it.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct UiaFocus {
    element: EventElement,
    facts: ElementFacts,
    window: Box<WindowFacts>,
    process: ProcessKey,
}

impl UiaFocus {
    /// That of `tell`, with what the listener found at its delivery, which the join alone
    /// judges.
    pub(crate) fn told(tell: UiaFocusTell) -> Result<(Self, Checked), Decision> {
        let identity = tell.identity();
        let element = EventElement::new(tell.token, identity);
        let focus = Self {
            element: placed(element).map_err(Decision::Defect)?,
            facts: ElementFacts::parse(&tell.cached).map_err(Decision::Defect)?,
            window: tell.window,
            process: tell.process,
        };
        Ok((focus, tell.checked))
    }

    /// Its element.
    pub(in crate::machinery) const fn element(&self) -> &EventElement {
        &self.element
    }

    /// What it brought of it.
    pub(in crate::machinery) const fn facts(&self) -> &ElementFacts {
        &self.facts
    }

    /// Its nearest window.
    pub(in crate::machinery) const fn window(&self) -> &WindowFacts {
        &self.window
    }

    /// The process that serves it.
    pub(in crate::machinery) const fn process(&self) -> ProcessKey {
        self.process
    }

    /// The program its window is of.
    pub(in crate::machinery) fn program(&self) -> Option<&ProgramName> {
        owner(&self.element)
    }

    /// The program it is of, as [`own_program`].
    pub(in crate::machinery) fn own_program(&self) -> Option<ProcessKey> {
        own_program(self.process, &self.window)
    }

    /// It as the rules of `by` see it.
    pub(in crate::machinery) fn for_rules<'a>(&'a self, by: &'a Generation) -> RuleEvent<'a> {
        let window = (NearWindow::Of(&self.window), self.program());
        RuleEvent::uia(
            UiaForRules::Plain(UiaPlainKind::Focus),
            &self.facts,
            window,
            by,
        )
    }
}

/// A UI Automation event other than a focus, which the listener told of an element
/// anywhere on the desktop.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) struct UiaDesktopEvent {
    said: Said,
    facts: ElementFacts,
    place: Place,
}

/// What happened, with what its kind alone brings.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
enum Said {
    /// A progress bar's value changed.
    // TODO(port): its handler, which takes all of it.
    Progress {
        percent: verbatim_model::Percent,
        place: Option<(i32, i32)>,
        offscreen: Read<props::Offscreen>,
    },
    /// A live region changed.
    // TODO(port): its handler, which takes how urgent it is.
    LiveRegionChanged { live: Read<props::LiveSetting> },
    /// Any other.
    Other(Other),
}

/// Where its element is.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
enum Place {
    /// In this window, served by `process`.
    InWindow {
        element: InWindow,
        window: Box<WindowFacts>,
        process: ProcessKey,
    },
    /// In none that the listener found.
    InNone {
        identity: Identity,
        why: NoWindow,
        /// The program that serves it.
        program: Program,
    },
}

/// An element in a window.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
enum InWindow {
    /// The listener keeps it. Its reference names its window's program.
    Kept(EventElement),
    /// A progress bar, which the listener does not keep.
    Unkept {
        identity: Identity,
        /// Its window's program.
        program: AppName,
    },
}

mod other {
    //! The one match that says which events bring a fact of their own.

    use verbatim_model::property::props;
    use verbatim_protocol::peer::{Cached, DesktopEvent};

    use super::{Defect, Said, brought};

    /// An event that brings no fact of its own beside its element's.
    #[derive(Debug, serde::Serialize, serde::Deserialize)]
    pub(super) struct Other(DesktopEvent);

    impl Other {
        pub(super) const fn event(&self) -> &DesktopEvent {
            &self.0
        }
    }

    impl Said {
        /// What `event` says, with what `cached` holds for its kind alone.
        pub(super) fn parse(event: DesktopEvent, cached: &Cached) -> Result<Self, Defect> {
            Ok(match event {
                DesktopEvent::Progress { percent, place } => Self::Progress {
                    percent,
                    place,
                    offscreen: brought::<props::Offscreen>(cached)?,
                },
                DesktopEvent::LiveRegionChanged => Self::LiveRegionChanged {
                    live: brought::<props::LiveSetting>(cached)?,
                },
                event @ (DesktopEvent::MenuOpened
                | DesktopEvent::ElementSelected
                | DesktopEvent::WindowOpened
                | DesktopEvent::Notification { .. }
                | DesktopEvent::SelectionAdded
                | DesktopEvent::SelectionRemoved
                | DesktopEvent::ToolTipOpened
                | DesktopEvent::SystemAlert
                | DesktopEvent::LayoutInvalidated
                | DesktopEvent::DragStarted
                | DesktopEvent::DragCancelled
                | DesktopEvent::DragCompleted
                | DesktopEvent::DragEffect { .. }
                | DesktopEvent::DropTargetEffect { .. }
                | DesktopEvent::ActiveTextPosition) => Self::Other(Other(event)),
            })
        }
    }
}

impl UiaDesktopEvent {
    /// The event of `tell`, of an element in a window.
    pub(in crate::machinery) fn in_window(tell: DesktopTell) -> Result<Self, Decision> {
        let identity = tell.element.identity();
        let element = match tell.element {
            DesktopElement::Element { token, .. } => {
                let element = EventElement::new(token, identity);
                InWindow::Kept(placed(element).map_err(Decision::Defect)?)
            }
            DesktopElement::Unkept { program, .. } => InWindow::Unkept { identity, program },
        };
        let place = Place::InWindow {
            element,
            window: tell.window,
            process: tell.process,
        };
        Self::parse(tell.event, &tell.cached, place).map_err(Decision::Defect)
    }

    /// The event of `tell`, of an element in no window. Nothing of one whose reader broke
    /// its own rule as it looked for its window is judged.
    pub(in crate::machinery) fn in_no_window(tell: InNoWindowTell) -> Result<Self, Decision> {
        match tell.why {
            NoWindow::Unread(NoAnswer::Defect) => {
                return Err(Decision::Dropped(Dropped::ReaderBroke));
            }
            NoWindow::InNone | NoWindow::Unread(NoAnswer::Gone | NoAnswer::Failed(_)) => {}
        }
        let place = Place::InNone {
            identity: tell.identity(),
            why: tell.why,
            program: tell.program,
        };
        Self::parse(tell.event, &tell.cached, place).map_err(Decision::Defect)
    }

    fn parse(event: DesktopEvent, cached: &Cached, place: Place) -> Result<Self, Defect> {
        Ok(Self {
            said: Said::parse(event, cached)?,
            facts: ElementFacts::parse(cached)?,
            place,
        })
    }

    /// Its kind.
    pub(in crate::machinery) const fn kind(&self) -> EventKind {
        match &self.said {
            Said::Progress { .. } => EventKind::UiaProgress,
            Said::LiveRegionChanged { .. } => EventKind::UiaLiveRegionChanged,
            Said::Other(other) => other.event().kind(),
        }
    }

    /// What it says, `None` for a kind that brings a fact of its own, which no handler
    /// takes yet.
    pub(in crate::machinery) const fn other(&self) -> Option<&DesktopEvent> {
        match &self.said {
            Said::Other(other) => Some(other.event()),
            Said::Progress { .. } | Said::LiveRegionChanged { .. } => None,
        }
    }

    /// It as the rules of `by` see it, `None` for a kind that no rule can name.
    pub(in crate::machinery) fn for_rules<'a>(
        &'a self,
        by: &'a Generation,
    ) -> Option<RuleEvent<'a>> {
        let happened = match &self.said {
            // No rule can name it, by its row of the protocol's `event_kinds!`.
            Said::Progress { .. } => None,
            Said::LiveRegionChanged { .. } => DesktopEvent::LiveRegionChanged.for_rules(),
            Said::Other(other) => other.event().for_rules(),
        };
        let window = (self.window(), self.program());
        Some(RuleEvent::uia(happened?, &self.facts, window, by))
    }

    /// What it brought of its element.
    pub(in crate::machinery) const fn facts(&self) -> &ElementFacts {
        &self.facts
    }

    /// Its window, or why it has none, and the process that serves it.
    pub(in crate::machinery) const fn told_in(&self) -> ToldIn<'_> {
        match &self.place {
            Place::InWindow {
                window, process, ..
            } => (Ok(Some(window)), *process),
            Place::InNone { why, program, .. } => {
                let window = match why {
                    NoWindow::InNone => Ok(None),
                    NoWindow::Unread(why) => Err(*why),
                };
                (window, program.key)
            }
        }
    }

    /// Its window, as it is judged by it.
    pub(in crate::machinery) const fn window(&self) -> NearWindow<'_> {
        NearWindow::told(self.told_in().0)
    }

    /// The program its window is of, or for an element in no window the one that serves
    /// it, `None` where that is not known.
    pub(in crate::machinery) fn program(&self) -> Option<&ProgramName> {
        match &self.place {
            Place::InWindow { element, .. } => match element {
                InWindow::Kept(element) => owner(element),
                InWindow::Unkept { program, .. } => program.read(),
            },
            Place::InNone { program, .. } => program.name.read(),
        }
    }

    /// The process of the program that its element is of, NVDA's `processID`, as the focus's
    /// is ([`Control::program`](crate::machinery::object::Control::program)).
    pub(in crate::machinery) fn program_key(&self) -> Option<ProcessKey> {
        match &self.place {
            Place::InWindow {
                element,
                window,
                process,
            } => own_program(*process, window).or_else(|| match element {
                InWindow::Kept(element) => element.token().object().window()?.program.key(),
                InWindow::Unkept { .. } => None,
            }),
            Place::InNone { program, .. } => Some(program.key),
        }
    }

    /// Which object its element is.
    pub(in crate::machinery) const fn identity(&self) -> &Identity {
        match &self.place {
            Place::InWindow { element, .. } => match element {
                InWindow::Kept(element) => element.identity(),
                InWindow::Unkept { identity, .. } => identity,
            },
            Place::InNone { identity, .. } => identity,
        }
    }

    /// Its element, as the control the event is about.
    pub(in crate::machinery) fn on(&self) -> On {
        On::Element(match &self.place {
            Place::InWindow {
                element: InWindow::Kept(element),
                ..
            } => EventObject::Element(element.clone()),
            Place::InWindow {
                element: InWindow::Unkept { identity, .. },
                ..
            }
            | Place::InNone { identity, .. } => EventObject::Followed(identity.clone()),
        })
    }
}

/// Whom a follow is for, whose every event is about that control: the watch holds it, and
/// each of its events.
// TODO(port): a second follower adds its variant.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) enum FollowedControl {
    /// The committed focus, as the event control this handle names.
    Focus(#[serde(with = "crate::machinery::saved::held")] FocusHandle),
}

impl FollowedControl {
    /// It, as the control an event is about.
    pub(in crate::machinery) fn on(&self) -> On {
        match self {
            Self::Focus(handle) => On::Focus(handle.clone()),
        }
    }

    /// Which control it is, as `focus`, the focus's record, stands.
    pub(in crate::machinery) fn which(&self, focus: FocusView<'_>) -> WhichControl {
        match self {
            Self::Focus(handle) => focus.which(handle),
        }
    }
}

/// The window of a followed control, as its outpost found it for an event.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
enum FollowedWindow {
    In(Box<WindowFacts>),
    None,
    NotFound(NoAnswer),
}

impl From<Result<Option<Box<WindowFacts>>, NoAnswer>> for FollowedWindow {
    fn from(told: Result<Option<Box<WindowFacts>>, NoAnswer>) -> Self {
        match told {
            Ok(Some(window)) => Self::In(window),
            Ok(None) => Self::None,
            Err(why) => Self::NotFound(why),
        }
    }
}

impl FollowedWindow {
    const fn found(&self) -> Result<Option<&WindowFacts>, NoAnswer> {
        match self {
            Self::In(window) => Ok(Some(window)),
            Self::None => Ok(None),
            Self::NotFound(why) => Err(*why),
        }
    }
}

/// A UI Automation event of a followed control, which an outpost told.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) struct UiaFollowedEvent {
    said: Followed,
    of: FollowedControl,
    window: FollowedWindow,
    process: ProcessKey,
}

/// What happened to it.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
enum Followed {
    /// This of it changed, with the facts that the change brought.
    Property(Changed, ElementFacts),
    /// Its text changed.
    Text,
    /// The selection of its text changed, or its caret moved.
    Caret,
}

impl UiaFollowedEvent {
    fn told(tell: FollowedTell, of: FollowedControl) -> Result<Self, Defect> {
        let said = match tell.event {
            FollowedEvent::PropertyChanged(changed) => {
                Followed::Property(changed, ElementFacts::parse(&tell.cached)?)
            }
            FollowedEvent::TextChanged => Followed::Text,
            FollowedEvent::TextSelectionChanged => Followed::Caret,
        };
        Ok(Self {
            said,
            of,
            window: tell.window.into(),
            process: tell.process,
        })
    }

    /// Its kind.
    pub(in crate::machinery) const fn kind(&self) -> EventKind {
        match self.said {
            Followed::Property(..) => EventKind::UiaPropertyChanged,
            Followed::Text => EventKind::UiaTextChanged,
            Followed::Caret => EventKind::UiaTextSelectionChanged,
        }
    }

    /// What changed, `None` for the text and the caret.
    #[cfg(any(test, feature = "sim"))]
    pub(in crate::machinery) const fn changed(&self) -> Option<Changed> {
        match self.said {
            Followed::Property(changed, _) => Some(changed),
            Followed::Text | Followed::Caret => None,
        }
    }

    /// NVDA's name for it.
    pub(in crate::machinery) const fn named(&self) -> Named {
        match self.said {
            Followed::Property(changed, _) => Named::of_change(changed),
            Followed::Text => Named::TextChange,
            Followed::Caret => Named::Caret,
        }
    }

    /// What it brought of the control, `None` as [`Self::changed`].
    pub(in crate::machinery) const fn facts(&self) -> Option<&ElementFacts> {
        match &self.said {
            Followed::Property(_, facts) => Some(facts),
            Followed::Text | Followed::Caret => None,
        }
    }

    /// It as the rules of `by` see it, whose control's window is of `program`, as a follow
    /// names only a process. `None` for what no rule can name.
    pub(super) const fn for_rules<'a>(
        &'a self,
        program: Option<&'a ProgramName>,
        by: &'a Generation,
    ) -> Option<RuleEvent<'a>> {
        let (changed, facts) = match &self.said {
            Followed::Property(changed, facts) => (*changed, facts),
            Followed::Text | Followed::Caret => return None,
        };
        let changed = match changed {
            Changed::Name => OfRules::Name,
            Changed::Value => OfRules::Value,
            Changed::Description => OfRules::HelpText,
            Changed::ItemStatus => OfRules::ItemStatus,
            Changed::States(StateBy::ToggleState) => OfRules::ToggleState,
            Changed::States(StateBy::IsEnabled) => OfRules::IsEnabled,
            Changed::States(StateBy::ExpandState) => OfRules::ExpandState,
            Changed::Suggestions => return None,
        };
        let window = (NearWindow::told(self.window.found()), program);
        Some(RuleEvent::followed(changed, facts, window, by))
    }

    /// The control it is about.
    pub(in crate::machinery) const fn of(&self) -> &FollowedControl {
        &self.of
    }

    /// Its window, and the process that serves it.
    pub(in crate::machinery) const fn told_in(&self) -> ToldIn<'_> {
        (self.window.found(), self.process)
    }
}

/// A change signal of a followed terminal, which an outpost told.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) struct TerminalEvent {
    of: FollowedControl,
    window: FollowedWindow,
    process: ProcessKey,
}

impl TerminalEvent {
    fn told(tell: TerminalTell, of: FollowedControl) -> Self {
        Self {
            of,
            window: tell.window.into(),
            process: tell.process,
        }
    }

    /// The control it is about.
    pub(in crate::machinery) const fn of(&self) -> &FollowedControl {
        &self.of
    }

    /// Its window, and the process that serves it.
    pub(in crate::machinery) const fn told_in(&self) -> ToldIn<'_> {
        (self.window.found(), self.process)
    }
}

/// The event `tell` of a follow for `of`. A hung window's is about the window alone.
pub(in crate::machinery) fn followed(
    tell: OutpostTell,
    of: FollowedControl,
) -> Result<SourceEvent, Decision> {
    Ok(match tell {
        OutpostTell::Uia(tell) => {
            let event = UiaFollowedEvent::told(tell, of).map_err(Decision::Defect)?;
            SourceEvent::UiaFollowed(event)
        }
        OutpostTell::Terminal(tell) => SourceEvent::Terminal(TerminalEvent::told(tell, of)),
        OutpostTell::Hung(tell) => hung(tell),
    })
}

/// Whether the outpost of `tell` broke a rule of its own as it looked for its window, which
/// is then taken as not found, so that the change is said all the same.
pub(in crate::machinery) const fn broke_finding_window(tell: &OutpostTell) -> bool {
    let window = match tell {
        OutpostTell::Uia(tell) => &tell.window,
        OutpostTell::Terminal(tell) => &tell.window,
        OutpostTell::Hung(_) => return false,
    };
    matches!(window, Err(NoAnswer::Defect))
}

/// The window of `tell`, which a reader found hung.
pub(in crate::machinery) fn hung(tell: HungTell) -> SourceEvent {
    SourceEvent::Hung(ServedWindow {
        facts: tell.window,
        serving: tell.process,
    })
}
