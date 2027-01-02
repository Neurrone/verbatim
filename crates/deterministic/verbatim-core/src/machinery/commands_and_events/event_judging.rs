//! The one gate an event passes as Core judges it on arrival: the rules on it,
//! then whether its window counts ([`acceptance`](super::acceptance)). It is
//! passed by a `WinEvent` at the drain, a listener's UI Automation event as it
//! arrives, and a UI Automation focus as it joins
//! ([`LastQueuedFocus`](crate::machinery::focus::last_queued_focus::LastQueuedFocus)). A watch's
//! event, which an outpost tells, and the report that a window is hung do not pass it.
//!
//! An event whose reader broke its own rule, or whose window was never answered
//! for or was left unread ([`Unread`]), ends before it: nothing of it is judged.

use std::collections::BTreeMap;

use verbatim_model::WindowHandle;
use verbatim_model::objects::MsaaIds;
use verbatim_protocol::peer::window::{TellWindow, WindowFacts};
use verbatim_protocol::peer::{
    Cached, CoreRef, DesktopElement, DesktopEvent, DesktopTell, InNoWindowTell, NoAnswer, NoWindow,
    Token, UiaFocusTell, UiaForRules, WinEvent, WinEventTell,
};
use verbatim_rule_matcher::Happened;
use verbatim_rule_types::{EventRule, ModuleName, ProgramName, Rule, UiaPlainKind};

use super::acceptance::{
    Acceptance, Background, Requested, WhyNot, accept_from_gone, should_accept,
};
use super::event_names::Named;
use crate::machinery::jobs::work::WindowRead;
use crate::machinery::reducer::{Decision, Defect, Dropped, Refusal, RuleSaw, Ruled};
use crate::machinery::settings_apps_and_rules::rules::{AtArrival, Generation};

/// The window of a `WinEvent`, as the drain read it.
#[derive(Clone, Copy, Debug)]
enum HookWindow<'a> {
    /// Read.
    Read {
        /// Its facts.
        facts: &'a WindowFacts,
        /// The program it is of, `None` where that is not known, when only the rules
        /// for every program are tried on its events. The read of a hung window does
        /// not say it, so a rule for named programs is not tried there. Of the events a
        /// rule can name, each is refused as hung later but a menu's end and a caret's
        /// show.
        program: Option<&'a ProgramName>,
    },
    /// Gone.
    Gone,
}

/// The nearest window of the control of an event, as far as its reader found it.
#[derive(Clone, Copy, Debug)]
pub(in crate::machinery) enum NearWindow<'a> {
    /// Read, with these facts.
    Of(&'a WindowFacts),
    /// It has none.
    None,
    /// Not known: its read had no answer.
    NotFound,
}

impl<'a> NearWindow<'a> {
    /// The window a reader told as `window`, `None` where the reader broke its own rule
    /// reading it, so that nothing of the event is judged.
    pub(in crate::machinery) const fn told(window: &'a TellWindow) -> Option<Self> {
        Some(match window {
            Ok(Some(facts)) => Self::Of(facts),
            Ok(None) => Self::None,
            Err(why) => return Self::unread(*why),
        })
    }

    /// The window the listener found none for, `None` as in [`Self::told`].
    const fn in_none(why: NoWindow) -> Option<Self> {
        match why {
            NoWindow::InNone => Some(Self::None),
            NoWindow::Unread(why) => Self::unread(why),
        }
    }

    /// A window whose read has no answer, `None` as in [`Self::told`].
    const fn unread(why: NoAnswer) -> Option<Self> {
        match why {
            NoAnswer::Gone | NoAnswer::Failed(_) => Some(Self::NotFound),
            NoAnswer::Defect => None,
        }
    }

    /// Its facts, if they were read.
    pub(in crate::machinery) const fn facts(self) -> Option<&'a WindowFacts> {
        match self {
            Self::Of(facts) => Some(facts),
            Self::None | Self::NotFound => None,
        }
    }
}

/// A `WinEvent` whose window is never read. It passes no gate: no rule is tried on it,
/// and it is refused. Made only by [`Arrived::win_event`].
#[derive(Clone, Copy, Debug)]
pub(in crate::machinery) struct Unread<'a> {
    tell: &'a WinEventTell,
    why: WhyUnread,
}

/// Why it is not.
#[derive(Clone, Copy, Debug)]
enum WhyUnread {
    /// A process Core ignores serves it.
    Ignored,
    /// No program Core can name serves it.
    Unserved,
    /// The drain read none for it, which breaks a rule of Core's own.
    Missed,
}

impl Unread<'_> {
    /// What it says came to the front, `None` for an event that is no foreground.
    pub(in crate::machinery) fn in_front(&self) -> Option<CameToFront> {
        match self.why {
            WhyUnread::Ignored | WhyUnread::Unserved => CameToFront::told(self.tell),
            WhyUnread::Missed => None,
        }
    }

    /// Its refusal.
    pub(in crate::machinery) const fn refusal(&self) -> Decision {
        match self.why {
            WhyUnread::Ignored => Decision::Refused(Refusal::Ignored),
            WhyUnread::Unserved => Decision::Refused(Refusal::Unserved),
            WhyUnread::Missed => Decision::Defect(Defect::AcceptanceMissed),
        }
    }
}

/// The window of a foreground that no rule refused, by its event's ids. Made only by
/// [`Passed::in_front`] and [`Unread::in_front`].
#[derive(Clone, Copy, Debug)]
pub(in crate::machinery) struct CameToFront(MsaaIds);

impl CameToFront {
    fn told(tell: &WinEventTell) -> Option<Self> {
        (tell.event == WinEvent::Foreground).then_some(Self(tell.ids))
    }

    /// The ids of its event.
    pub(in crate::machinery) const fn ids(self) -> MsaaIds {
        self.0
    }
}

/// An event as it arrives, with all that a rule on it may name before anything
/// is asked: all of it of one event, which is why only this file writes one.
#[derive(Clone, Debug)]
pub(in crate::machinery) struct Arrived<'a>(Of<'a>);

/// What each kind of event brings.
#[derive(Clone, Debug)]
enum Of<'a> {
    /// A `WinEvent`, whose window the drain read.
    WinEvent {
        tell: &'a WinEventTell,
        window: HookWindow<'a>,
    },
    /// A UI Automation focus.
    Focus(&'a UiaFocusTell),
    /// Another UI Automation event, of an element in a window.
    Uia(&'a DesktopTell),
    /// The same of one in no window, which is the tell's as [`NearWindow::in_none`]
    /// reads it.
    UiaInNoWindow {
        tell: &'a InNoWindowTell,
        window: NearWindow<'a>,
    },
}

impl<'a> Arrived<'a> {
    /// The event of `tell`, whose window the drain read among `reads`, or it as one whose
    /// window is never read.
    pub(in crate::machinery) fn win_event(
        tell: &'a WinEventTell,
        reads: &'a BTreeMap<WindowHandle, WindowRead>,
    ) -> Result<Self, Unread<'a>> {
        let unread = |why| Err(Unread { tell, why });
        let Some(read) = reads.get(&tell.ids.window) else {
            return unread(WhyUnread::Missed);
        };
        let window = match read {
            WindowRead::Found { facts, owner, .. } => HookWindow::Read {
                facts,
                program: owner.name(),
            },
            WindowRead::Hung { facts, .. } => HookWindow::Read {
                facts,
                program: None,
            },
            // Judged by acceptance, which takes the ends of rule 7 from a window gone.
            WindowRead::Gone => HookWindow::Gone,
            WindowRead::Ignored => return unread(WhyUnread::Ignored),
            WindowRead::Unserved => return unread(WhyUnread::Unserved),
        };
        Ok(Self(Of::WinEvent { tell, window }))
    }

    /// The UI Automation focus of `tell`.
    pub(in crate::machinery) const fn focus(tell: &'a UiaFocusTell) -> Self {
        Self(Of::Focus(tell))
    }

    /// The UI Automation event of `tell`, `None` where [`NearWindow::in_none`] has none.
    fn in_no_window(tell: &'a InNoWindowTell) -> Option<Self> {
        let window = NearWindow::in_none(tell.why)?;
        Some(Self(Of::UiaInNoWindow { tell, window }))
    }

    /// What the rules know of it, `None` for a kind that no rule can name.
    pub(in crate::machinery) fn happened(&self) -> Option<Happened> {
        match self.0 {
            Of::WinEvent { tell, .. } => msaa(tell),
            Of::Focus(_) => Some(Happened::Uia(UiaPlainKind::Focus)),
            Of::Uia(tell) => uia(&tell.event),
            Of::UiaInNoWindow { tell, .. } => uia(&tell.event),
        }
    }

    /// Its name, `None` for a kind that acceptance never tests.
    fn named(&self) -> Option<Named> {
        match self.0 {
            Of::WinEvent { tell, .. } => Named::tested(tell.event.kind(), None),
            Of::Focus(_) => Some(Named::GainFocus),
            Of::Uia(tell) => Named::tested(tell.event.kind(), None),
            Of::UiaInNoWindow { tell, .. } => Named::tested(tell.event.kind(), None),
        }
    }

    /// Its window.
    pub(in crate::machinery) const fn window(&self) -> NearWindow<'a> {
        match self.0 {
            Of::WinEvent { window, .. } => match window {
                HookWindow::Read { facts, .. } => NearWindow::Of(facts),
                HookWindow::Gone => NearWindow::NotFound,
            },
            Of::Focus(tell) => NearWindow::Of(&tell.window),
            Of::Uia(tell) => NearWindow::Of(&tell.window),
            Of::UiaInNoWindow { window, .. } => window,
        }
    }

    /// The program its window is of, or for an element in no window the one that serves
    /// it, `None` where that is not known, when only the
    /// rules for every program are tried on it.
    pub(in crate::machinery) fn program(&self) -> Option<&'a ProgramName> {
        match self.0 {
            Of::WinEvent { window, .. } => match window {
                HookWindow::Read { program, .. } => program,
                HookWindow::Gone => None,
            },
            Of::Focus(tell) => placed_in(&tell.token),
            Of::Uia(tell) => match &tell.element {
                DesktopElement::Element { token, .. } => placed_in(token),
                DesktopElement::Unkept { program, .. } => program.read(),
            },
            Of::UiaInNoWindow { tell, .. } => tell.program.name.read(),
        }
    }

    /// What it brought of its element, `None` for a `WinEvent`.
    pub(in crate::machinery) const fn cached(&self) -> Option<&'a Cached> {
        match self.0 {
            Of::WinEvent { .. } => None,
            Of::Focus(tell) => Some(&tell.cached),
            Of::Uia(tell) => Some(&tell.cached),
            Of::UiaInNoWindow { tell, .. } => Some(&tell.cached),
        }
    }
}

/// The program that the window of `element` is of, which its reader read as it placed
/// the element.
fn placed_in(element: &CoreRef<Token>) -> Option<&ProgramName> {
    element.object().window()?.program.name()
}

/// The rules that matched, the first for each thing one does to an event as it arrives.
/// [`rules`] takes it apart by name, so that what a new one does is acted on.
#[derive(Debug, Default)]
pub(in crate::machinery) struct Matched<'a> {
    /// The one that refuses it.
    pub(in crate::machinery) refuses: Option<RuleOn<'a>>,
    /// The one that takes it wherever it comes from.
    pub(in crate::machinery) allows_any_source: Option<RuleOn<'a>>,
    /// The one that lets it repeat the last focus.
    pub(in crate::machinery) allows_repeat: Option<RuleOn<'a>>,
}

impl<'a> Matched<'a> {
    /// Keeps `on`, which does `does`, if it is the first that does.
    pub(in crate::machinery) fn add(&mut self, does: AtArrival, on: RuleOn<'a>) {
        let first = match does {
            AtArrival::Refuses => &mut self.refuses,
            AtArrival::AllowsAnySource => &mut self.allows_any_source,
            AtArrival::AllowsRepeat => &mut self.allows_repeat,
        };
        first.get_or_insert(on);
    }
}

/// A rule on events, with its module's name.
#[derive(Clone, Copy, Debug)]
pub(in crate::machinery) struct RuleOn<'a> {
    /// The module.
    pub(in crate::machinery) module: &'a ModuleName,
    /// The rule, by its own name.
    pub(in crate::machinery) rule: &'a Rule<EventRule>,
}

/// An event that no rule refused. Made only by [`rules`].
#[derive(Debug)]
pub(in crate::machinery) struct Passed<'a> {
    event: Arrived<'a>,
    by: &'a Generation,
    /// As in [`Matched`].
    allows_any_source: Option<RuleOn<'a>>,
    /// As in [`Matched`].
    allows_repeat: Option<RuleOn<'a>>,
}

/// Tries on `event` the rules of `by`, those its reader judged it by. A rule
/// sees the event's own window and ids, before any other control takes its place.
pub(in crate::machinery) fn rules<'a>(
    event: Arrived<'a>,
    by: &'a Generation,
) -> Result<Passed<'a>, Decision> {
    let Matched {
        refuses,
        allows_any_source,
        allows_repeat,
    } = by.on_arrival(&event);
    if let Some(rule) = refuses {
        let rule = by.rule_on(rule, &event);
        return Err(Decision::ByRule(rule, Ruled::Refused(RuleSaw::Event)));
    }
    Ok(Passed {
        event,
        by,
        allows_any_source,
        allows_repeat,
    })
}

impl Passed<'_> {
    /// Whether its window counts, with background progress bars reported as
    /// `background` says: `Ok` has what a rule did, where it counts by that rule alone,
    /// and `Err` is why it does not. A window that is gone counts by no rule.
    pub(in crate::machinery) fn accept(
        &self,
        background: Background,
    ) -> Result<Option<Decision>, Decision> {
        let event = self.event.named();
        let judged = match self.event.0 {
            Of::WinEvent {
                window: HookWindow::Gone,
                ..
            } => accept_from_gone(event),
            Of::WinEvent {
                window: HookWindow::Read { .. },
                ..
            }
            | Of::Focus(_)
            | Of::Uia(_)
            | Of::UiaInNoWindow { .. } => {
                let facts = self.event.window().facts();
                let requested = Requested::default();
                should_accept(event, facts, background, &requested)
            }
        };
        match judged {
            Acceptance::Accepted(_) => Ok(None),
            Acceptance::Refused(WhyNot::WindowGone) => Err(Decision::Dropped(Dropped::WindowGone)),
            Acceptance::Refused(why) => match self.allows_any_source {
                Some(rule) => Ok(Some(self.did(rule, Ruled::AnySource))),
                None => Err(Decision::Refused(Refusal::Acceptance(why))),
            },
        }
    }

    /// What a rule that lets it repeat the last focus did, if one does.
    pub(in crate::machinery) fn repeats(&self) -> Option<Decision> {
        let rule = self.allows_repeat?;
        Some(self.did(rule, Ruled::Repeats))
    }

    /// That `rule` did `did` to it.
    fn did(&self, rule: RuleOn<'_>, did: Ruled) -> Decision {
        Decision::ByRule(self.by.rule_on(rule, &self.event), did)
    }

    /// What it says came to the front, `None` for an event that is no foreground.
    pub(in crate::machinery) fn in_front(&self) -> Option<CameToFront> {
        match self.event.0 {
            Of::WinEvent { tell, .. } => CameToFront::told(tell),
            Of::Focus(_) | Of::Uia(_) | Of::UiaInNoWindow { .. } => None,
        }
    }
}

/// Judges a listener's UI Automation event other than a focus, of an element in a
/// window, as it arrives, by
/// the rules of `by` and by acceptance (`UIAHandler/__init__.py` 819 to 832). The
/// listener's callback drops were made before it told. `Ok` has what a rule did to
/// have it taken, and `Err` is why nothing is queued for it.
pub(in crate::machinery) fn uia_event(
    tell: &DesktopTell,
    by: &Generation,
    background: Background,
) -> Result<Option<Decision>, Decision> {
    rules(Arrived(Of::Uia(tell)), by)?.accept(background)
}

/// The same of an element in no window.
pub(in crate::machinery) fn uia_in_no_window(
    tell: &InNoWindowTell,
    by: &Generation,
    background: Background,
) -> Result<Option<Decision>, Decision> {
    let Some(arrived) = Arrived::in_no_window(tell) else {
        return Err(Decision::Dropped(Dropped::ReaderBroke));
    };
    rules(arrived, by)?.accept(background)
}

/// What the rules know of the `WinEvent` of `tell`, `None` for a kind that no
/// rule is judged on.
fn msaa(tell: &WinEventTell) -> Option<Happened> {
    tell.event.rule_kind().map(|kind| Happened::Msaa {
        kind,
        object_id: tell.ids.object,
        child_id: tell.ids.child,
    })
}

/// What the rules know of the UI Automation event `event`, `None` for a kind
/// that no rule is judged on as it arrives.
fn uia(event: &DesktopEvent) -> Option<Happened> {
    event.for_rules().map(|what| match what {
        UiaForRules::Plain(kind) => Happened::Uia(kind),
        UiaForRules::Notification { activity } => Happened::UiaNotification {
            activity: activity.to_owned(),
        },
    })
}
