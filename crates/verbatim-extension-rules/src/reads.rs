//! What a rule makes Verbatim read ("What can be matched" and "What it costs"
//! in the design): each question that a rule asks and that is not answered
//! already by the moment the rule is judged.
//!
//! The log prints these, and what matches the rules asks them, each only once
//! everything else in its rule still matches.

use std::collections::BTreeSet;
use std::fmt;

use verbatim_model::Backend;
use verbatim_rule_types::{
    ControlPath, ControlRule, EventAction, EventRule, LevelChange, Pattern, Relative, TextChange,
    TextSource, WindowRule,
};

use crate::moment::Moment;
use crate::names::Fact;
use crate::uses::{Used, Uses};

/// One question about one control.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Read {
    /// The control.
    pub of: Place,
    /// What is asked.
    pub what: Asked,
}

/// Where a control is that a rule reads.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Place {
    /// Where the steps begin.
    pub from: Start,
    /// The steps from there; none for the control there itself. Only
    /// [`Start::Own`] has any.
    pub steps: Vec<Relative>,
}

/// A control that is found without a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Start {
    /// The one the rule is judged for, or the window of a rule on a window.
    Own,
    /// The committed focus.
    CurrentFocus,
    /// What fills the window with the keyboard inside the rule's control, which
    /// `use-inner-window` puts in that control's place.
    InnerWindow,
}

/// What is asked of a control.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Asked {
    /// Whether there is one, and which: the last step of its place. An
    /// `ancestor`, `child` or `active-child` may look at as many controls as a
    /// rule may ([`MOST_CONTROLS_SEEN`](verbatim_rule_types::MOST_CONTROLS_SEEN)).
    Itself,
    /// This, of the control or its window; never what only an event has.
    Fact(Fact),
    /// Whether it offers this pattern.
    Pattern(Pattern),
    /// All that is read of a control that gets the focus, since it takes the
    /// place of the one that reported it.
    AsFocus,
}

impl Place {
    /// The control or window the rule is judged for.
    pub(crate) const OWN: Self = Self::at(Start::Own);
    /// The committed focus.
    pub(crate) const CURRENT_FOCUS: Self = Self::at(Start::CurrentFocus);

    const fn at(from: Start) -> Self {
        let steps = Vec::new();
        Self { from, steps }
    }

    /// The control one step from here.
    pub(crate) fn near(&self, step: Relative) -> Self {
        let mut place = self.clone();
        place.steps.push(step);
        place
    }
}

/// Whether this is known of the control at `of` by `moment`, whether or not a
/// rule names it. What Core keeps of the committed focus and may have changed
/// since is not. Every fact is placed here by name, so that a new one does not
/// compile until it is.
fn is_known(of: &Place, fact: Fact, moment: Moment) -> bool {
    let is_own = *of == Place::OWN;
    let is_focus = *of == Place::CURRENT_FOCUS;
    match fact {
        // Core's own, and the event's.
        Fact::WindowsBuild
        | Fact::Kind
        | Fact::Property
        | Fact::Activity
        | Fact::ObjectId
        | Fact::ChildId
        | Fact::IsCurrentFocus
        | Fact::InCurrentFocusWindow => true,
        Fact::WindowClass
        | Fact::RawWindowClass
        | Fact::UnwrappedWindowClass
        | Fact::TopLevelWindowClass
        | Fact::ParentWindowClass
        | Fact::WindowControlId
        | Fact::Role
        | Fact::AutomationId => is_own || is_focus,
        Fact::States
        | Fact::UiaClassName
        | Fact::Framework
        | Fact::ProviderDescription
        | Fact::ControlType => is_own,
        // The one read before an MSAA focus is accepted has none of these.
        Fact::Name | Fact::Value | Fact::Description | Fact::Presentation => {
            is_own && !matches!(moment, Moment::FocusRead(_))
        }
        // Read with the focus, but not with each control of a dialog's text.
        Fact::Attributes => {
            let is_focus_read = matches!(moment, Moment::Turn(event) if event.focus().is_some());
            is_focus || (is_own && is_focus_read)
        }
        // An event's ids say it, and UI Automation's element. An MSAA object
        // that no event named is asked who it is.
        Fact::IsWindowContent => is_own && moment != Moment::ControlRead(Backend::Msaa),
        Fact::ApplicationVersion
        | Fact::ChildCount
        | Fact::FocusInside
        | Fact::WindowFocused
        // Asked by pattern.
        | Fact::Supports => false,
    }
}

/// Whether what `used` asks at `of` is known by `moment`, or else its read.
fn read(of: &Place, used: Used, moment: Moment) -> Option<Read> {
    let (of, what) = match used {
        Used::Fact(fact) if is_known(of, fact, moment) => return None,
        Used::Fact(fact) => (of.clone(), Asked::Fact(fact)),
        Used::Pattern(Pattern::Text | Pattern::Value) if *of == Place::OWN => return None,
        Used::Pattern(pattern) => (of.clone(), Asked::Pattern(pattern)),
        Used::Relative(step) => (of.near(step), Asked::Itself),
        // Core holds which control it is.
        Used::CurrentFocus => return None,
    };
    Some(Read { of, what })
}

/// The reads of one rule at one moment.
struct Reads {
    moment: Moment,
    found: BTreeSet<Read>,
}

impl Reads {
    const fn new(moment: Moment) -> Self {
        let found = BTreeSet::new();
        Self { moment, found }
    }

    fn of_match(&mut self, matched: &impl Uses) {
        matched.uses(&Place::OWN, &mut |of, used| {
            self.found.extend(read(of, used, self.moment));
        });
    }

    /// Each control along the path. Gives where it ends.
    fn along(&mut self, path: &ControlPath) -> Place {
        path.steps().fold(Place::OWN, |of, step| {
            let read = read(&of, Used::Relative(step), self.moment);
            self.found.extend(read);
            of.near(step)
        })
    }

    fn of_copy(&mut self, source: &TextSource) {
        let (of, text) = match source {
            TextSource::Written(_) => return,
            TextSource::Own(text) => (Place::OWN, *text),
            TextSource::Of(path, text) => (self.along(path), *text),
        };
        let used = Used::Fact(Fact::from(text));
        self.found.extend(read(&of, used, self.moment));
    }
}

/// See [`Judged::reads`](crate::Judged::reads).
pub(crate) fn of_window_rule(rule: &WindowRule, moment: Moment) -> BTreeSet<Read> {
    let mut reads = Reads::new(moment);
    match rule {
        WindowRule::ReadWith { when, .. } => reads.of_match(when),
        // The real class alone.
        WindowRule::TakePart { .. } => {}
        WindowRule::Rename { when, .. } => reads.of_match(when),
    }
    reads.found
}

/// See [`Judged::reads`](crate::Judged::reads).
pub(crate) fn of_event_rule(rule: &EventRule, moment: Moment) -> BTreeSet<Read> {
    let mut reads = Reads::new(moment);
    if let Some(when) = &rule.when {
        reads.of_match(when);
    }
    let takes_the_place = match &rule.action {
        EventAction::RedirectFocus(path, _) => reads.along(path),
        EventAction::UseInnerWindow => Place::at(Start::InnerWindow),
        EventAction::Refuse(_) | EventAction::AllowAnySource(_) | EventAction::Focus(..) => {
            return reads.found;
        }
    };
    reads.found.insert(Read {
        of: takes_the_place,
        what: Asked::AsFocus,
    });
    reads.found
}

/// See [`Judged::reads`](crate::Judged::reads).
pub(crate) fn of_control_rule(rule: &ControlRule, moment: Moment) -> BTreeSet<Read> {
    let mut reads = Reads::new(moment);
    reads.of_match(&rule.when);
    let changed = rule.changes.get();
    for change in changed.texts.values() {
        match change {
            TextChange::Set(source, _) => reads.of_copy(source),
            TextChange::Clear | TextChange::Transform(_) => {}
        }
    }
    match &changed.level {
        Some(LevelChange::From(source)) => reads.of_copy(source),
        Some(LevelChange::To(_)) | None => {}
    }
    reads.found
}

/// As a rule would write it: `parent.role`, or `current-focus.states`.
impl fmt::Display for Read {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let from = match self.of.from {
            Start::Own => None,
            Start::CurrentFocus => Some("current-focus"),
            Start::InnerWindow => Some("the inner window"),
        };
        let steps = self.of.steps.iter().map(|step| step.name());
        let (asked, end) = match self.what {
            Asked::Itself => (None, ""),
            Asked::Fact(fact) => (Some(fact.name().to_owned()), ""),
            Asked::Pattern(pattern) => (Some(format!("supports.{}", pattern.name())), ""),
            Asked::AsFocus => (None, " as the focus"),
        };
        let words = from.into_iter().chain(steps).map(str::to_owned);
        let words: Vec<String> = words.chain(asked).collect();
        write!(f, "{}{end}", words.join("."))
    }
}
