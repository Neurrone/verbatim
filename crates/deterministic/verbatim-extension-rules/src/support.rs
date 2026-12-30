//! What the Verbatim that loads a file can act on yet, and the refusal of a
//! rule that needs more.

use std::collections::{BTreeMap, BTreeSet};

use verbatim_model::Backend;
use verbatim_rule_types::{Behaviour, Event, FocusKind, OneStep, Pattern, Relative};

use crate::action::{Action, OnEvent, WindowKey};
use crate::moment::Moment;
use crate::names::Fact;
use crate::refusal::{NOT_YET, Report};
use crate::uses::Used;

/// What the Verbatim that loads a file can act on yet, of the default nothing.
/// A rule that needs more is refused by the name of what it needs, so that it
/// never seems to work. `kind = "any"` names no kind, so it loads though some
/// of what it covers never comes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Supported {
    /// What is judged at each moment; at one that is not here, nothing.
    pub judged: BTreeMap<Moment, Judges>,
    /// The behaviours Core has.
    pub behaviours: BTreeSet<Behaviour>,
    /// The events it hears.
    pub events: BTreeSet<Event>,
    /// Whether a rule may name a role or a state that the model lacks, which no
    /// control has: never but in a test of the format itself.
    pub planned_names: bool,
    /// Whether a module may silence Verbatim in its programs, `sleep-mode`.
    pub sleep_mode: bool,
}

/// What a rule judged at one moment may do and ask there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Judges {
    /// What it may do.
    pub actions: BTreeSet<Action>,
    /// The facts it may name, of any control it may go to.
    pub facts: BTreeSet<Fact>,
    /// Those that a rule which says `read-with` may name besides, and one that
    /// says `read-class-as` may not.
    pub facts_to_read_with: BTreeSet<Fact>,
    /// The patterns it may test.
    pub patterns: BTreeSet<Pattern>,
    /// The steps it may take to another control.
    pub relatives: BTreeSet<Relative>,
    /// Whether it may ask of the committed focus.
    pub current_focus: bool,
    /// Whether the program is known there, so that a rule of a module for some
    /// programs alone is judged.
    pub programs: bool,
}

impl Supported {
    /// Whether what is judged at `at` has this. Where nothing is judged, what the
    /// rule itself asks for says so, and not its program.
    fn has(&self, needed: Needed, reads_with: bool, at: Moment) -> bool {
        let judges = self.judged.get(&at);
        judges.map_or(needed == Needed::Program, |judges| {
            judges.has(needed, reads_with)
        })
    }

    /// Everything the format has, at every moment: for tests of the format and
    /// of what judges its rules, since no Verbatim acts on all of it yet.
    #[must_use]
    pub fn whole_format() -> Self {
        let backends = [Backend::Uia, Backend::Msaa];
        let events = || backends.into_iter().flat_map(Event::sent_by);
        let of_event = |event| {
            [
                Moment::Early(event),
                Moment::Arrived(event),
                Moment::Turn(event),
            ]
        };
        let focuses = FocusKind::ALL.iter().copied().map(Moment::FocusRead);
        let moments = [Moment::BackendChosen]
            .into_iter()
            .chain(events().flat_map(of_event))
            .chain(focuses)
            .chain(backends.map(Moment::ControlRead));
        let one = OneStep::ALL.iter().copied().map(Relative::One);
        let judges = Judges {
            actions: Action::all().collect(),
            facts: Fact::all().collect(),
            facts_to_read_with: BTreeSet::new(),
            patterns: Pattern::ALL.iter().copied().collect(),
            relatives: one
                .chain([Relative::Ancestor, Relative::Child, Relative::ActiveChild])
                .collect(),
            current_focus: true,
            programs: true,
        };
        Self {
            judged: moments.map(|moment| (moment, judges.clone())).collect(),
            behaviours: Behaviour::ALL.iter().copied().collect(),
            events: events().collect(),
            planned_names: true,
            sleep_mode: true,
        }
    }
}

/// Something that the judging of a rule must be able to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Needed {
    Action(Action),
    Used(Used),
    /// The program of what it is judged for.
    Program,
}

impl From<Action> for Needed {
    fn from(action: Action) -> Self {
        Self::Action(action)
    }
}

impl From<Used> for Needed {
    fn from(used: Used) -> Self {
        Self::Used(used)
    }
}

impl Judges {
    /// Whether it has this, for a rule that says `read-with` or for another.
    fn has(&self, needed: Needed, reads_with: bool) -> bool {
        match needed {
            Needed::Action(action) => self.actions.contains(&action),
            Needed::Used(Used::Fact(fact)) => {
                self.facts.contains(&fact)
                    || (reads_with && self.facts_to_read_with.contains(&fact))
            }
            Needed::Used(Used::Pattern(pattern)) => self.patterns.contains(&pattern),
            Needed::Used(Used::Relative(relative)) => self.relatives.contains(&relative),
            Needed::Used(Used::CurrentFocus) => self.current_focus,
            Needed::Program => self.programs,
        }
    }
}

impl Needed {
    /// Its name.
    fn name(self) -> &'static str {
        match self {
            Self::Action(Action::Window(key)) => key.name(),
            Self::Action(Action::Event(does)) => does.name(),
            Self::Action(Action::Control(key)) => key.name(),
            Self::Used(Used::Fact(fact)) => fact.name(),
            Self::Used(Used::Pattern(pattern)) => pattern.name(),
            Self::Used(Used::Relative(relative)) => relative.name(),
            Self::Used(Used::CurrentFocus) => "current-focus",
            Self::Program => "applications",
        }
    }
}

impl Report<'_> {
    /// Notes that the rule being read asks for this at `path`.
    pub(crate) fn needs(&mut self, path: &str, needed: impl Into<Needed>) {
        self.needed.push((path.to_owned(), needed.into()));
    }

    /// Whether all that the rule just read needs is there at each of `moments`
    /// whose event is heard.
    pub(crate) fn has_all(&self, moments: &[Moment]) -> bool {
        let moments = self.heard(moments.to_vec());
        let reads_with = self.may_read_with();
        let has = |needed, at: &Moment| self.supported.has(needed, reads_with, *at);
        let mut needed = self.needed.iter();
        needed.all(|(_, needed)| moments.iter().all(|at| has(*needed, at)))
    }

    /// Whether the rule just read says `read-with`, or may have meant to: a
    /// mistake in its action can leave nothing known that it does, which is
    /// refused by itself.
    fn may_read_with(&self) -> bool {
        let action = |(_, needed): &(String, Needed)| match needed {
            Needed::Action(action) => Some(*action),
            Needed::Used(_) | Needed::Program => None,
        };
        let mut actions = self.needed.iter().filter_map(action).peekable();
        let is_unknown = actions.peek().is_none();
        is_unknown || actions.any(|action| action == Action::Window(WindowKey::ReadWith))
    }

    /// Whether anything is judged at one of `moments`.
    pub(crate) fn is_judged(&self, moments: &[Moment]) -> bool {
        let mut moments = moments.iter();
        moments.any(|at| self.supported.judged.contains_key(at))
    }

    /// Refuses what the rule just read needs and what is not judged at every
    /// one of its `moments`, or at none there is while a mistake hides them.
    pub(crate) fn refuse_unsupported(&mut self, moments: Option<&[Moment]>) {
        let supported = self.supported;
        let reads_with = self.may_read_with();
        for (path, needed) in std::mem::take(&mut self.needed) {
            let judged = &supported.judged;
            let is_somewhere = needed == Needed::Program
                || judged.values().any(|judges| judges.has(needed, reads_with));
            let mut moments = moments.unwrap_or_default().iter();
            let why = match moments.find(|moment| !supported.has(needed, reads_with, **moment)) {
                _ if !is_somewhere => NOT_YET.to_owned(),
                Some(moment) => format!("{NOT_YET} {moment}"),
                None => continue,
            };
            let name = needed.name();
            // What an action copies may be named as what it sets is.
            let is_key = path.starts_with("match") || matches!(needed, Needed::Action(_));
            let ends_path = is_key && path.rsplit('.').next() == Some(name);
            let reason = if ends_path {
                why
            } else {
                format!("`{name}` {why}")
            };
            self.refuse(&path, reason);
        }
    }

    /// Those of an event rule's `moments` whose event is heard at all. The
    /// others are of `kind = "any"`, since a kind named by itself is refused.
    pub(crate) fn heard(&self, moments: Vec<Moment>) -> Vec<Moment> {
        let is_heard = |moment: &Moment| {
            let event = moment.event();
            event.is_none_or(|event| self.supported.events.contains(&event))
        };
        moments.into_iter().filter(is_heard).collect()
    }
}

impl From<OnEvent> for Needed {
    fn from(does: OnEvent) -> Self {
        Self::Action(Action::Event(does))
    }
}
