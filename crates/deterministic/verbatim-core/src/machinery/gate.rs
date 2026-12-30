//! The one gate an event passes as Core judges it on arrival: the rules on it,
//! then whether its window counts ([`acceptance`](super::acceptance)). It is
//! passed by a `WinEvent` at the drain, a listener's UI Automation event as it
//! arrives, and a UI Automation focus as it joins
//! ([`LastQueuedFocus`](super::queue::last_focus::LastQueuedFocus)). A watch's
//! event, which an outpost tells, and the report that a window is hung do not pass it.
//!
//! An event whose reader broke its own rule, or whose window was never answered
//! for or was left unread ([`Unread`]), ends before it: nothing of it is judged.

use verbatim_model::objects::MsaaIds;
use verbatim_protocol::peer::window::{TellWindow, WindowFacts};
use verbatim_protocol::peer::{
    Cached, NoAnswer, Told, UiaEvent, UiaFocusTell, UiaForRules, UiaTell, WinEvent, WinEventTell,
};
use verbatim_rule_matcher::Happened;
use verbatim_rule_types::{EventRule, ModuleName, ProgramName, Rule, UiaPlainKind};

use super::acceptance::{
    Acceptance, Background, Requested, WhyNot, accept_from_gone, should_accept,
};
use super::named::Named;
use super::reducer::{ByRule, Decision, Dropped, Refusal, RuleSaw};
use super::rules::{AtArrival, Generation};

/// The window of a `WinEvent`, as the drain read it.
#[derive(Clone, Copy, Debug)]
pub(in crate::machinery) enum HookWindow<'a> {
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
            Err(NoAnswer::Gone | NoAnswer::Failed(_)) => Self::NotFound,
            Err(NoAnswer::Defect) => return None,
        })
    }

    /// Its facts, if they were read.
    pub(in crate::machinery) const fn facts(self) -> Option<&'a WindowFacts> {
        match self {
            Self::Of(facts) => Some(facts),
            Self::None | Self::NotFound => None,
        }
    }
}

/// Why the window of a `WinEvent` is never read. Its event passes no gate: no rule is
/// tried on it, and it is refused for this.
#[derive(Clone, Copy, Debug)]
pub(in crate::machinery) enum Unread {
    /// A process Core ignores serves it.
    Ignored,
    /// No program Core can name serves it.
    Unserved,
}

impl From<Unread> for Decision {
    fn from(why: Unread) -> Self {
        Self::Refused(match why {
            Unread::Ignored => Refusal::Ignored,
            Unread::Unserved => Refusal::Unserved,
        })
    }
}

/// The window of a foreground that no rule refused, by its event's ids. Made only by
/// [`Passed::in_front`] and [`CameToFront::unread`].
#[derive(Clone, Copy, Debug)]
pub(in crate::machinery) struct CameToFront(MsaaIds);

impl CameToFront {
    fn told(tell: &WinEventTell) -> Option<Self> {
        (tell.event == WinEvent::Foreground).then_some(Self(tell.ids))
    }

    /// What the event of `tell`, whose window was left unread and which no rule is
    /// therefore tried on, says came to the front.
    pub(in crate::machinery) fn unread(tell: &WinEventTell, _: Unread) -> Option<Self> {
        Self::told(tell)
    }

    /// The ids of its event.
    pub(in crate::machinery) const fn ids(self) -> MsaaIds {
        self.0
    }
}

/// An event as it arrives, with all that a rule on it may name before anything
/// is asked. The program of a control of UI Automation is `None` where it is not known,
/// when only the rules for every program are tried on it.
#[derive(Clone, Debug)]
pub(in crate::machinery) enum Arrived<'a> {
    /// A `WinEvent`, whose window the drain read.
    WinEvent {
        tell: &'a WinEventTell,
        window: HookWindow<'a>,
    },
    /// A UI Automation focus.
    Focus {
        tell: &'a UiaFocusTell,
        program: Option<&'a ProgramName>,
    },
    /// Another UI Automation event, with what it brought of its element.
    Uia {
        event: &'a UiaEvent,
        cached: &'a Cached,
        window: NearWindow<'a>,
        program: Option<&'a ProgramName>,
    },
}

impl<'a> Arrived<'a> {
    /// What the rules know of it, `None` for a kind that no rule can name.
    pub(in crate::machinery) fn happened(&self) -> Option<Happened> {
        match self {
            Self::WinEvent { tell, .. } => msaa(tell),
            Self::Focus { .. } => Some(Happened::Uia(UiaPlainKind::Focus)),
            Self::Uia { event, .. } => uia(event),
        }
    }

    /// Its name, `None` for a kind that acceptance never tests.
    fn named(&self) -> Option<Named> {
        match self {
            Self::WinEvent { tell, .. } => Named::tested(tell.event.kind(), None),
            Self::Focus { .. } => Some(Named::GainFocus),
            Self::Uia { event, .. } => Named::tested(event.kind(), event.changed()),
        }
    }

    /// Its window.
    pub(in crate::machinery) const fn window(&self) -> NearWindow<'a> {
        match self {
            Self::WinEvent { window, .. } => match window {
                HookWindow::Read { facts, .. } => NearWindow::Of(facts),
                HookWindow::Gone => NearWindow::NotFound,
            },
            Self::Focus { tell, .. } => NearWindow::Of(&tell.window),
            Self::Uia { window, .. } => *window,
        }
    }

    /// The program its window is of.
    pub(in crate::machinery) const fn program(&self) -> Option<&'a ProgramName> {
        match self {
            Self::WinEvent { window, .. } => match window {
                HookWindow::Read { program, .. } => *program,
                HookWindow::Gone => None,
            },
            Self::Focus { program, .. } | Self::Uia { program, .. } => *program,
        }
    }

    /// What it brought of its element, `None` for a `WinEvent`.
    pub(in crate::machinery) const fn cached(&self) -> Option<&'a Cached> {
        match self {
            Self::WinEvent { .. } => None,
            Self::Focus { tell, .. } => Some(&tell.cached),
            Self::Uia { cached, .. } => Some(cached),
        }
    }
}

/// The rules that matched, the first for each thing one does to an event as it arrives.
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

impl From<RuleOn<'_>> for ByRule {
    fn from(on: RuleOn<'_>) -> Self {
        Self::new(on.module, &on.rule.id)
    }
}

/// An event that no rule refused. Made only by [`rules`].
#[derive(Debug)]
pub(in crate::machinery) struct Passed<'a> {
    event: Arrived<'a>,
    matched: Matched<'a>,
}

/// Tries on `event` the rules of `by`, those its reader judged it by. A rule
/// sees the event's own window and ids, before any other control takes its place.
pub(in crate::machinery) fn rules<'a>(
    event: Arrived<'a>,
    by: &'a Generation,
) -> Result<Passed<'a>, Decision> {
    let matched = by.on_arrival(&event);
    if let Some(rule) = matched.refuses {
        return Err(Decision::RefusedByRule {
            by: rule.into(),
            saw: RuleSaw::Event,
        });
    }
    Ok(Passed { event, matched })
}

impl Passed<'_> {
    /// Whether its window counts, with background progress bars reported as
    /// `background` says; `Err` is why it does not.
    pub(in crate::machinery) fn accept(&self, background: Background) -> Result<(), Decision> {
        let event = self.event.named();
        let judged = match self.event {
            Arrived::WinEvent {
                window: HookWindow::Gone,
                ..
            } => accept_from_gone(event),
            Arrived::WinEvent {
                window: HookWindow::Read { .. },
                ..
            }
            | Arrived::Focus { .. }
            | Arrived::Uia { .. } => {
                let facts = self.event.window().facts();
                let requested = Requested::default();
                should_accept(event, facts, &self.matched, background, &requested)
            }
        };
        match judged {
            Acceptance::Accepted(_) => Ok(()),
            Acceptance::Refused(WhyNot::WindowGone) => Err(Decision::Dropped(Dropped::WindowGone)),
            Acceptance::Refused(why) => Err(Decision::Refused(Refusal::Acceptance(why))),
        }
    }

    /// Whether a rule lets it repeat the last focus.
    pub(in crate::machinery) const fn may_repeat(&self) -> bool {
        self.matched.allows_repeat.is_some()
    }

    /// What it says came to the front, `None` for an event that is no foreground.
    pub(in crate::machinery) fn in_front(&self) -> Option<CameToFront> {
        match self.event {
            Arrived::WinEvent { tell, .. } => CameToFront::told(tell),
            Arrived::Focus { .. } | Arrived::Uia { .. } => None,
        }
    }
}

/// Judges a listener's UI Automation event other than a focus as it arrives, by
/// the rules of `by` and by acceptance (`UIAHandler/__init__.py` 819 to 832). The
/// listener's callback drops were made before it told. `Err` is why nothing is
/// queued for it.
pub(in crate::machinery) fn uia_event(
    tell: &UiaTell,
    by: &Generation,
    background: Background,
) -> Result<(), Decision> {
    let Some(window) = NearWindow::told(&tell.window) else {
        return Err(Decision::Dropped(Dropped::ReaderBroke));
    };
    let placed = match &tell.element {
        Told::Element { token, .. } => token.object().window(),
        Told::Followed { .. } => None,
    };
    let arrived = Arrived::Uia {
        event: &tell.event,
        cached: &tell.cached,
        window,
        program: placed.and_then(|window| window.program.name()),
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
fn uia(event: &UiaEvent) -> Option<Happened> {
    event.for_rules().map(|what| match what {
        UiaForRules::Plain(kind) => Happened::Uia(kind),
        UiaForRules::Notification { activity } => Happened::UiaNotification {
            activity: activity.to_owned(),
        },
    })
}
