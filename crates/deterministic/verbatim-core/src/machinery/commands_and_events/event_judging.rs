//! The one gate an event passes as Core judges it on arrival: the rules on it,
//! then whether its window counts ([`acceptance`](super::acceptance)). It is
//! passed by a `WinEvent` at the drain, a listener's UI Automation event as it
//! arrives, and a UI Automation focus as it joins
//! ([`LastQueuedFocus`](crate::machinery::focus::last_queued_focus::LastQueuedFocus)). A watch's
//! event, which an outpost tells, and the report that a window is hung do not pass it.
//!
//! An event whose reader broke its own rule ([`uia_events`](super::uia_events)), or a
//! `WinEvent` whose window was never answered for or was left unread ([`Unread`]), ends
//! before it: nothing of it is judged.
//!
//! [`RuleEvent`] is the one view of an event that the rules have, here and at its turn
//! ([`rule_rounds`](crate::machinery::focus::rule_rounds)). What features see of it is
//! [`FeatureEvent`](super::event_data::FeatureEvent).

use verbatim_model::objects::{CHILDID_SELF, MsaaIds, objid};
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{EventKind, NoAnswer, UiaForRules, WinEvent, WinEventTell};
use verbatim_rule_matcher::{Answer, Ask, Happened, Told};
use verbatim_rule_types::{
    ControlFlag, ControlType, EventRule, ModuleName, MsaaKind, Pattern, ProgramName, Property,
    Rule, Text, window_facts,
};

use super::acceptance::{
    Acceptance, Background, Requested, WhyNot, accept_from_gone, should_accept,
};
use super::event_names::Named;
use super::uia_events::{ElementFacts, UiaDesktopEvent};
use crate::machinery::jobs::work::WindowRead;
use crate::machinery::reducer::{Decision, Defect, Dropped, Refusal, RuleSaw, Ruled};
use crate::machinery::settings_apps_and_rules::rules::source::of_window;
use crate::machinery::settings_apps_and_rules::rules::{AtArrival, Generation};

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

impl<'a> HookWindow<'a> {
    /// The window of the event of `tell`, as the drain read it, or the event as one whose
    /// window is never read.
    pub(in crate::machinery) fn read(
        tell: &'a WinEventTell,
        read: Option<&'a WindowRead>,
    ) -> Result<Self, Unread<'a>> {
        let unread = |why| Err(Unread { tell, why });
        let Some(read) = read else {
            return unread(WhyUnread::Missed);
        };
        Ok(match read {
            WindowRead::Found { facts, owner, .. } => Self::Read {
                facts,
                program: owner.name(),
            },
            WindowRead::Hung { facts, .. } => Self::Read {
                facts,
                program: None,
            },
            // Judged by acceptance, which takes the ends of rule 7 from a window gone.
            WindowRead::Gone => Self::Gone,
            WindowRead::Ignored => return unread(WhyUnread::Ignored),
            WindowRead::Unserved => return unread(WhyUnread::Unserved),
        })
    }
}

/// The nearest window of the control of an event, as far as its reader found it.
#[derive(Clone, Copy, Debug)]
pub(crate) enum NearWindow<'a> {
    /// Read, with these facts.
    Of(&'a WindowFacts),
    /// It has none.
    None,
    /// Not known: its read had no answer.
    NotFound,
}

impl<'a> NearWindow<'a> {
    /// The window that an event was told in.
    pub(in crate::machinery) const fn told(
        window: Result<Option<&'a WindowFacts>, NoAnswer>,
    ) -> Self {
        match window {
            Ok(Some(facts)) => Self::Of(facts),
            Ok(None) => Self::None,
            Err(NoAnswer::Gone | NoAnswer::Failed(_) | NoAnswer::Defect) => Self::NotFound,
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
/// and it is refused. Made only by [`HookWindow::read`].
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

/// An event as the rules see it, whether as it arrives or at its turn, with the rules that
/// it is judged by. All of it is of one event, which is why only this file writes one, from
/// what an event's own intake has of it.
#[derive(Clone, Debug)]
pub(in crate::machinery) struct RuleEvent<'a> {
    of: Of<'a>,
    by: &'a Generation,
}

/// What each kind of event brings.
#[derive(Clone, Debug)]
enum Of<'a> {
    /// A `WinEvent`.
    Msaa {
        kind: MsaaKind,
        ids: MsaaIds,
        window: HookWindow<'a>,
    },
    /// A UI Automation event of the desktop's.
    Uia {
        happened: UiaForRules<'a>,
        facts: &'a ElementFacts,
        window: NearWindow<'a>,
        program: Option<&'a ProgramName>,
    },
    /// The change of a property of a followed control.
    Followed {
        changed: Property,
        facts: &'a ElementFacts,
        window: NearWindow<'a>,
        program: Option<&'a ProgramName>,
    },
}

/// Which refusals were tried on an event before its turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::machinery) enum Tried {
    /// The listener's, and those judged as it arrived.
    AsItArrived,
    /// None: a follow's passes no gate.
    ByNobody,
}

/// What an event answers a rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::machinery) enum EventAnswer {
    /// This.
    Told(Told),
    /// Its source sends this, and it could not be read, or there is no window to have it.
    Failed,
    /// No event of its kind brings this.
    NotBrought,
}

impl EventAnswer {
    /// What was told, `None` where nothing was.
    pub(in crate::machinery) fn told(self) -> Option<Told> {
        match self {
            Self::Told(told) => Some(told),
            Self::Failed | Self::NotBrought => None,
        }
    }
}

impl<'a> RuleEvent<'a> {
    /// The `WinEvent` `event` of the object `ids` in `window`, judged by `by`, `None` for
    /// a kind that no rule can name.
    pub(in crate::machinery) fn msaa(
        event: WinEvent,
        ids: MsaaIds,
        window: HookWindow<'a>,
        by: &'a Generation,
    ) -> Option<Self> {
        let kind = event.rule_kind()?;
        let of = Of::Msaa { kind, ids, window };
        Some(Self { of, by })
    }

    /// A UI Automation event of the desktop's, that brought `facts` of its element, in
    /// `window`, which `program` owns.
    pub(super) const fn uia(
        happened: UiaForRules<'a>,
        facts: &'a ElementFacts,
        (window, program): (NearWindow<'a>, Option<&'a ProgramName>),
        by: &'a Generation,
    ) -> Self {
        let of = Of::Uia {
            happened,
            facts,
            window,
            program,
        };
        Self { of, by }
    }

    /// The change of `changed` of a followed control, as [`Self::uia`].
    pub(super) const fn followed(
        changed: Property,
        facts: &'a ElementFacts,
        (window, program): (NearWindow<'a>, Option<&'a ProgramName>),
        by: &'a Generation,
    ) -> Self {
        let of = Of::Followed {
            changed,
            facts,
            window,
            program,
        };
        Self { of, by }
    }

    /// What happened, as a rule names it.
    pub(in crate::machinery) fn happened(&self) -> Happened {
        match &self.of {
            Of::Msaa { kind, ids, .. } => Happened::Msaa {
                kind: *kind,
                object_id: ids.object,
                child_id: ids.child,
            },
            Of::Uia { happened, .. } => match *happened {
                UiaForRules::Plain(kind) => Happened::Uia(kind),
                UiaForRules::Notification { activity } => Happened::UiaNotification {
                    activity: activity.to_owned(),
                },
            },
            Of::Followed { changed, .. } => Happened::UiaChange(*changed),
        }
    }

    /// The program its window is of, or for an element in no window the one that serves
    /// it, `None` where that is not known, when only the rules for every program are tried
    /// on it.
    pub(in crate::machinery) const fn program(&self) -> Option<&'a ProgramName> {
        match &self.of {
            Of::Msaa { window, .. } => match window {
                HookWindow::Read { program, .. } => *program,
                HookWindow::Gone => None,
            },
            Of::Uia { program, .. } | Of::Followed { program, .. } => *program,
        }
    }

    /// The rules it is judged by.
    pub(in crate::machinery) const fn by(&self) -> &'a Generation {
        self.by
    }

    /// Which refusals were tried on it before its turn.
    pub(in crate::machinery) const fn tried(&self) -> Tried {
        match &self.of {
            Of::Msaa { .. } | Of::Uia { .. } => Tried::AsItArrived,
            Of::Followed { .. } => Tried::ByNobody,
        }
    }

    /// What it answers `ask`, with nothing read for it.
    pub(in crate::machinery) fn answer(&self, ask: Ask) -> EventAnswer {
        let (window, facts) = match &self.of {
            Of::Msaa { ids, window, .. } => {
                let window = match window {
                    HookWindow::Read { facts, .. } => NearWindow::Of(facts),
                    HookWindow::Gone => NearWindow::NotFound,
                };
                if ask == Ask::Flag(ControlFlag::IsWindowContent) {
                    let is = ids.object == objid::CLIENT && ids.child == CHILDID_SELF;
                    return EventAnswer::Told(Told::Flag(
                        ControlFlag::IsWindowContent,
                        Answer::Is(is),
                    ));
                }
                (window, None)
            }
            Of::Uia { facts, window, .. } | Of::Followed { facts, window, .. } => {
                (*window, Some(*facts))
            }
        };
        match self.by.of_window(window, self.program(), ask) {
            EventAnswer::NotBrought => {
                facts.map_or(EventAnswer::NotBrought, |facts| facts.answer(ask))
            }
            answered @ (EventAnswer::Told(_) | EventAnswer::Failed) => answered,
        }
    }
}

impl ElementFacts {
    /// What they answer `ask`. An element with no role or no control type is as one whose
    /// read of it failed.
    fn answer(&self, ask: Ask) -> EventAnswer {
        let told = match ask {
            Ask::Text(text) => {
                let read = match text {
                    Text::Name => &self.name,
                    Text::AutomationId => &self.automation_id,
                    Text::UiaClassName => &self.class_name,
                    Text::Framework => &self.framework,
                    Text::ProviderDescription => &self.provider,
                    Text::Value | Text::Description => return EventAnswer::NotBrought,
                };
                let read = read.as_ref().ok();
                read.map(|is| Told::Text(text, Answer::Is(is.clone())))
            }
            Ask::Role => {
                let role = self.role.ok().flatten();
                role.map(|role| Told::Role(Answer::Is(role)))
            }
            Ask::ControlType => {
                let number = self.control_type.ok().flatten();
                let is = number.and_then(ControlType::numbered);
                is.map(|is| Told::ControlType(Answer::Is(is)))
            }
            Ask::Supports(Pattern::Text) => {
                let has = self.has_text.ok();
                has.map(|has| Told::Supports(Pattern::Text, Answer::Is(has == Some(true))))
            }
            // It has a window of its own.
            Ask::Flag(flag @ ControlFlag::IsWindowContent) => {
                let own = self.own_window.ok();
                own.map(|own| Told::Flag(flag, Answer::Is(own.is_some())))
            }
            Ask::Supports(Pattern::Value | Pattern::Selection | Pattern::Table)
            | Ask::WindowClass
            | Ask::RawWindowClass
            | Ask::ParentWindowClass
            | Ask::TopLevelWindowClass
            | Ask::UnwrappedWindowClass
            | Ask::ApplicationVersion
            | Ask::States
            | Ask::Presentation
            | Ask::Attributes
            | Ask::Focus(_)
            | window_facts! { of_window! {} } => return EventAnswer::NotBrought,
        };
        told.map_or(EventAnswer::Failed, EventAnswer::Told)
    }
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

/// An event that no rule refused, with the others that matched, `None` for one that no
/// rule can name. Made only by [`rules`].
#[derive(Debug)]
pub(in crate::machinery) struct Passed<'a>(Option<Tested<'a>>);

/// A UI Automation event of the desktop's that the gate took, with where it may come from.
/// Made only by [`uia_event`], so that none is taken from any source that no rule matched.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) struct TakenUia {
    event: UiaDesktopEvent,
    from: TakenFrom,
}

impl TakenUia {
    /// The event.
    pub(in crate::machinery) const fn event(&self) -> &UiaDesktopEvent {
        &self.event
    }

    /// Where it may come from.
    pub(in crate::machinery) const fn from(&self) -> TakenFrom {
        self.from
    }
}

/// Where an event that the gate took may come from.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) enum TakenFrom {
    /// Anywhere: a rule takes it from any source.
    AnySource,
    /// Where NVDA takes its kind from, which a handler may judge still.
    ItsKinds,
}

/// An event that the rules were tried on.
#[derive(Debug)]
struct Tested<'a> {
    event: RuleEvent<'a>,
    /// As in [`Matched`].
    allows_any_source: Option<RuleOn<'a>>,
    /// As in [`Matched`].
    allows_repeat: Option<RuleOn<'a>>,
}

/// Tries on `event` the rules that it is judged by. A rule
/// sees the event's own window and ids, before any other control takes its place. What
/// shows a defect joins `did`.
pub(in crate::machinery) fn rules<'a>(
    event: Option<RuleEvent<'a>>,
    did: &mut Vec<Decision>,
) -> Result<Passed<'a>, Decision> {
    let Some(event) = event else {
        return Ok(Passed(None));
    };
    let Matched {
        refuses,
        allows_any_source,
        allows_repeat,
    } = event.by.on_arrival(&event, did);
    if let Some(rule) = refuses {
        let rule = event.by.rule_on(rule, &event);
        return Err(Decision::ByRule(rule, Ruled::Refused(RuleSaw::Event)));
    }
    Ok(Passed(Some(Tested {
        event,
        allows_any_source,
        allows_repeat,
    })))
}

impl Passed<'_> {
    /// Whether an event named `event`, `None` for one of a kind that acceptance never
    /// tests, counts from the window of `facts`, `None` where it has none, with background
    /// progress bars reported as `background` says. What a rule did, where it counts by that
    /// rule alone, joins `did`, and `Err` is why it does not count.
    pub(in crate::machinery) fn accept(
        &self,
        event: Option<Named>,
        facts: Option<&WindowFacts>,
        background: Background,
        did: &mut Vec<Decision>,
    ) -> Result<(), Decision> {
        let requested = Requested::default();
        self.lifts(should_accept(event, facts, background, &requested), did)
    }

    /// The same of the `WinEvent` `event` in `window`. One that is gone counts by no rule.
    pub(in crate::machinery) fn accept_heard(
        &self,
        event: WinEvent,
        window: HookWindow<'_>,
        background: Background,
        did: &mut Vec<Decision>,
    ) -> Result<(), Decision> {
        let event = Named::tested(event.kind());
        match window {
            HookWindow::Read { facts, .. } => self.accept(event, Some(facts), background, did),
            HookWindow::Gone => self.lifts(accept_from_gone(event), did),
        }
    }

    /// `judged`, unless a rule takes the event from any source.
    fn lifts(&self, judged: Acceptance, did: &mut Vec<Decision>) -> Result<(), Decision> {
        let why = match judged {
            Acceptance::Accepted(_) => return Ok(()),
            Acceptance::Refused(WhyNot::WindowGone) => {
                return Err(Decision::Dropped(Dropped::WindowGone));
            }
            Acceptance::Refused(why) => why,
        };
        let tested = self.0.as_ref();
        let by =
            tested.and_then(|tested| Some(tested.did(tested.allows_any_source?, Ruled::AnySource)));
        did.push(by.ok_or(Decision::Refused(Refusal::Acceptance(why)))?);
        Ok(())
    }

    /// What a rule that lets it repeat the last focus did, if one does.
    pub(in crate::machinery) fn repeats(&self) -> Option<Decision> {
        let tested = self.0.as_ref()?;
        Some(tested.did(tested.allows_repeat?, Ruled::Repeats))
    }

    /// Where it may come from.
    fn taken_from(&self) -> TakenFrom {
        let rule = (self.0.as_ref()).and_then(|tested| tested.allows_any_source);
        rule.map_or(TakenFrom::ItsKinds, |_| TakenFrom::AnySource)
    }

    /// What it says came to the front, `None` for an event that is no foreground.
    pub(in crate::machinery) fn in_front(&self) -> Option<CameToFront> {
        match self.0.as_ref()?.event.of {
            Of::Msaa { kind, ids, .. } => {
                (kind == MsaaKind::Foreground).then_some(CameToFront(ids))
            }
            Of::Uia { .. } | Of::Followed { .. } => None,
        }
    }
}

impl Tested<'_> {
    /// That `rule` did `did` to the event.
    fn did(&self, rule: RuleOn<'_>, did: Ruled) -> Decision {
        Decision::ByRule(self.event.by.rule_on(rule, &self.event), did)
    }
}

/// Judges a listener's UI Automation event other than a focus as it arrives, by
/// the rules of `by` and by acceptance (`UIAHandler/__init__.py` 819 to 832). A
/// notification of an element in no window counts by a rule alone, as
/// `shouldProcessUIANotificationEvent` has it (`appModuleHandler.py` 817 to 845); one whose
/// window was found and not read is in a window. The listener's callback drops were made
/// before it told. What a rule did to have it taken joins `did`, and `Err` is why nothing
/// is queued for it.
pub(in crate::machinery) fn uia_event(
    event: UiaDesktopEvent,
    by: &Generation,
    background: Background,
    did: &mut Vec<Decision>,
) -> Result<TakenUia, Decision> {
    let passed = rules(event.for_rules(by), did)?;
    if event.kind() == EventKind::UiaNotification
        && let NearWindow::None = event.window()
    {
        passed.lifts(Acceptance::Refused(WhyNot::InNoWindow), did)?;
    }
    let named = Named::tested(event.kind());
    passed.accept(named, event.window().facts(), background, did)?;
    let from = passed.taken_from();
    Ok(TakenUia { event, from })
}
