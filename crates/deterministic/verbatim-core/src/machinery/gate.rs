//! The one gate an event passes as Core judges it on arrival: the rules on it,
//! then whether its window counts ([`acceptance`](super::acceptance)). It is
//! passed by a `WinEvent` at the drain, a listener's UI Automation event as it
//! arrives, and a UI Automation focus as it joins
//! ([`LastQueuedFocus`](super::queue::last_focus::LastQueuedFocus)). A watch's
//! event, which an outpost tells, and a hung window's do not pass it.
//!
//! An event whose reader broke its own rule, or whose window was never answered
//! for, ends before it: nothing of it is judged.

use std::collections::BTreeMap;

use verbatim_extension_rules::OnEvent;
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{
    Cached, NoAnswer, NodeWindow, Told, UiaEvent, UiaFocusTell, UiaTell, WinEvent, WinEventTell,
};
use verbatim_rule_matcher::Happened;
use verbatim_rule_types::{EventRule, ModuleName, MsaaKind, ProgramName, Rule, UiaPlainKind};

use super::acceptance::{
    Acceptance, Background, Requested, WhyNot, accept_from_gone, should_accept,
};
use super::named::Named;
use super::reducer::{Decision, Dropped, Refusal};
use super::rules::Generation;

/// The window of an event, as far as it was read.
#[derive(Clone, Copy, Debug)]
pub(in crate::machinery) enum InWindow<'a> {
    /// Read, with these facts.
    Of(&'a WindowFacts),
    /// None: a UI Automation event's walk found none, or had no answer.
    None,
    /// A `WinEvent`'s, gone.
    Gone,
    /// Never read, for this reason: no rule is tried on its event.
    NotRead(Unread),
}

/// Why a window is never read.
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

/// An event as it arrives, with all that a rule on it may name before anything
/// is asked.
#[derive(Clone, Debug)]
pub(in crate::machinery) struct Arrived<'a> {
    /// What the rules know of it, `None` for a kind that no rule can name.
    #[expect(dead_code, reason = "no rule on an event reaches Core yet")]
    happened: Option<Happened>,
    /// Its name, `None` for a kind that acceptance never tests.
    named: Option<Named>,
    /// Its window.
    window: InWindow<'a>,
    /// The program its window is of, `None` where that is not known.
    #[expect(dead_code, reason = "no rule on an event reaches Core yet")]
    program: Option<&'a ProgramName>,
    /// What it brought of its element, `None` for a `WinEvent`.
    #[expect(dead_code, reason = "no rule on an event reaches Core yet")]
    cached: Option<&'a Cached>,
}

impl<'a> Arrived<'a> {
    /// The `WinEvent` of `tell`, whose window the drain read as `window`, of
    /// `program`.
    pub(in crate::machinery) fn win_event(
        tell: &WinEventTell,
        window: InWindow<'a>,
        program: Option<&'a ProgramName>,
    ) -> Self {
        Self {
            happened: msaa(tell),
            named: Named::tested(tell.event.kind(), None),
            window,
            program,
            cached: None,
        }
    }

    /// The UI Automation focus of `tell`, whose element the listener placed in
    /// `placed`.
    pub(in crate::machinery) fn focus(
        tell: &'a UiaFocusTell,
        placed: Option<&'a NodeWindow>,
    ) -> Self {
        Self {
            happened: Some(Happened::Uia(UiaPlainKind::Focus)),
            named: Some(Named::GainFocus),
            window: InWindow::Of(&tell.window),
            program: placed.and_then(|window| window.program.name()),
            cached: Some(&tell.cached),
        }
    }
}

/// The rules that matched, the first for each action. Made only by the gate.
#[derive(Debug, Default)]
pub(in crate::machinery) struct Matched<'a>(BTreeMap<OnEvent, RuleOn<'a>>);

impl<'a> Matched<'a> {
    /// `rule` alone, matched for `action`, for a test.
    #[cfg(test)]
    pub(in crate::machinery) fn only(action: OnEvent, rule: RuleOn<'a>) -> Self {
        Self(BTreeMap::from([(action, rule)]))
    }

    /// The rule that does `action`, if one matched.
    pub(in crate::machinery) fn does(&self, action: OnEvent) -> Option<RuleOn<'a>> {
        self.0.get(&action).copied()
    }
}

/// A rule on events, with its module's name.
#[derive(Clone, Copy, Debug)]
#[expect(dead_code, reason = "no rule on an event reaches Core yet")]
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
    matched: Matched<'a>,
}

/// Why an event is not queued. Its one use, [`Self::why`], logs the rule that
/// refused it too, so that neither is written without the other.
#[derive(Debug)]
pub(in crate::machinery) struct Stopped {
    /// The line that names the rule, `None` where none refused it.
    by: Option<Box<Decision>>,
    why: Decision,
}

impl Stopped {
    /// Why, for the caller to log, once `log` wrote the line that names the
    /// rule.
    pub(in crate::machinery) fn why(self, log: impl FnOnce(Decision)) -> Decision {
        if let Some(by) = self.by {
            log(*by);
        }
        self.why
    }
}

/// Stopped by no rule.
impl From<Decision> for Stopped {
    fn from(why: Decision) -> Self {
        Self { by: None, why }
    }
}

/// Tries on `event` the rules of `by`, those its reader judged it by.
#[expect(
    clippy::unnecessary_wraps,
    reason = "no rule on an event reaches Core yet"
)]
pub(in crate::machinery) fn rules<'a>(
    event: Arrived<'a>,
    _by: &'a Generation,
) -> Result<Passed<'a>, Stopped> {
    // No rule on an event that Core would judge loads yet (`Core::supported`).
    Ok(Passed {
        event,
        matched: Matched::default(),
    })
}

impl<'a> Passed<'a> {
    /// Whether its window counts, with background progress bars reported as
    /// `background` says; `Err` is why it does not.
    pub(in crate::machinery) fn accept(&self, background: Background) -> Result<(), Decision> {
        let accept = |facts| {
            let requested = Requested::default();
            should_accept(
                self.event.named,
                facts,
                &self.matched,
                background,
                &requested,
            )
        };
        let judged = match self.event.window {
            InWindow::Of(facts) => accept(Some(facts)),
            InWindow::None => accept(None),
            InWindow::Gone => accept_from_gone(self.event.named),
            InWindow::NotRead(why) => return Err(why.into()),
        };
        match judged {
            Acceptance::Accepted(_) => Ok(()),
            Acceptance::Refused(WhyNot::WindowGone) => Err(Decision::Dropped(Dropped::WindowGone)),
            Acceptance::Refused(why) => Err(Decision::Refused(Refusal::Acceptance(why))),
        }
    }

    /// The rules that matched.
    #[expect(dead_code, reason = "no rule on an event reaches Core yet")]
    pub(in crate::machinery) const fn matched(&self) -> &Matched<'a> {
        &self.matched
    }

    /// Whether its window was read or found gone, and not left unread.
    pub(in crate::machinery) const fn was_read(&self) -> bool {
        !matches!(self.event.window, InWindow::NotRead(_))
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
) -> Result<(), Stopped> {
    // A UI Automation window's facts, as the listener read them: a walk
    // with no answer gives no window.
    let window = match &tell.window {
        Ok(Some(facts)) => InWindow::Of(facts),
        // The reader broke its own rule reading the window: nothing of it
        // is judged.
        Err(NoAnswer::Defect) => return Err(Decision::Dropped(Dropped::ReaderBroke).into()),
        Ok(None) | Err(NoAnswer::Gone | NoAnswer::Failed(_)) => InWindow::None,
    };
    let placed = match &tell.element {
        Told::Element { token, .. } => token.object().window(),
        Told::Followed { .. } => None,
    };
    let arrived = Arrived {
        happened: uia(&tell.event),
        named: Named::tested(tell.event.kind(), tell.event.changed()),
        window,
        program: placed.and_then(|window| window.program.name()),
        cached: Some(&tell.cached),
    };
    rules(arrived, by)?.accept(background)?;
    Ok(())
}

/// What the rules know of the `WinEvent` of `tell`, `None` for a kind that no
/// rule can name.
fn msaa(tell: &WinEventTell) -> Option<Happened> {
    let kind = match tell.event {
        WinEvent::Focus => MsaaKind::Focus,
        WinEvent::Foreground => MsaaKind::Foreground,
        WinEvent::MenuStart | WinEvent::PopupStart => MsaaKind::MenuStart,
        WinEvent::MenuEnd | WinEvent::PopupEnd => MsaaKind::MenuEnd,
        WinEvent::Alert => MsaaKind::Alert,
        WinEvent::NameChange => MsaaKind::NameChange,
        WinEvent::ValueChange => MsaaKind::ValueChange,
        WinEvent::StateChange => MsaaKind::StateChange,
        WinEvent::DescriptionChange => MsaaKind::DescriptionChange,
        WinEvent::Selection => MsaaKind::Selection,
        WinEvent::SelectionAdd => MsaaKind::SelectionAdd,
        WinEvent::SelectionRemove => MsaaKind::SelectionRemove,
        WinEvent::SelectionWithin => MsaaKind::SelectionWithin,
        WinEvent::Show => MsaaKind::Show,
        WinEvent::Hide => MsaaKind::Hide,
        WinEvent::Destroy => MsaaKind::Destroy,
        WinEvent::LiveRegionChange => MsaaKind::LiveRegionChange,
        WinEvent::SwitchEnd
        | WinEvent::ScrollingStart
        | WinEvent::DesktopSwitch { .. }
        | WinEvent::SystemCaret
        | WinEvent::Ia2CaretMoved
        | WinEvent::Ia2DocumentLoadComplete
        | WinEvent::Ia2AttributeChanged
        | WinEvent::Ia2PageChanged
        | WinEvent::ConsoleCaret
        | WinEvent::ConsoleUpdateRegion
        | WinEvent::ConsoleUpdateSimple
        | WinEvent::ConsoleUpdateScroll
        | WinEvent::ConsoleLayout => return None,
    };
    Some(Happened::Msaa {
        kind,
        object_id: tell.ids.object,
        child_id: tell.ids.child,
    })
}

/// What the rules know of the UI Automation event `event`, `None` for a kind
/// that no rule can name, and for one that only a watch's teller sends.
fn uia(event: &UiaEvent) -> Option<Happened> {
    let kind = match event {
        UiaEvent::Notification { activity, .. } => {
            let activity = activity.clone();
            return Some(Happened::UiaNotification { activity });
        }
        UiaEvent::MenuOpened => UiaPlainKind::MenuStart,
        UiaEvent::ElementSelected => UiaPlainKind::Selection,
        UiaEvent::SelectionAdded => UiaPlainKind::SelectionAdd,
        UiaEvent::SelectionRemoved => UiaPlainKind::SelectionRemove,
        UiaEvent::LiveRegionChanged => UiaPlainKind::LiveRegionChange,
        UiaEvent::WindowOpened => UiaPlainKind::WindowOpen,
        UiaEvent::ToolTipOpened => UiaPlainKind::ToolTipOpen,
        UiaEvent::SystemAlert => UiaPlainKind::Alert,
        UiaEvent::Progress { .. }
        | UiaEvent::LayoutInvalidated
        | UiaEvent::DragStarted
        | UiaEvent::DragCancelled
        | UiaEvent::DragCompleted
        | UiaEvent::DragEffect { .. }
        | UiaEvent::DropTargetEffect { .. }
        | UiaEvent::ActiveTextPosition
        | UiaEvent::PropertyChanged(_)
        | UiaEvent::TextChanged
        | UiaEvent::TextSelectionChanged => return None,
    };
    Some(Happened::Uia(kind))
}
