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
    ControlPath, ControlRule, Event, EventAction, EventRule, FocusEvent, LevelChange, MsaaKind,
    Pattern, Relative, TextChange, TextSource, UiaKind, WindowRule,
};

use crate::moment::{Moment, is_carried, is_of_window};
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

/// Whether the answer is there by `moment` in every case, whether or not a rule
/// names it. Where that depends on which control it is, on what the last focus
/// left or on what the focus's ancestry kept, it is not. A fact that no list
/// here names counts as a read.
fn is_known(of: &Place, used: Used, moment: Moment) -> bool {
    match used {
        // Core's own.
        Used::CurrentFocus
        | Used::Fact(Fact::WindowsBuild | Fact::IsCurrentFocus | Fact::InCurrentFocusWindow) => {
            return true;
        }
        // Read once a program, for the first rule that needs it.
        Used::Fact(Fact::ApplicationVersion) => return false,
        Used::Fact(_) | Used::Pattern(_) | Used::Relative(_) => {}
    }
    match of.from {
        Start::Own if of.steps.is_empty() => is_known_of_own(used, moment),
        Start::Own => {
            // The ancestors are read with the focus (`EnteredRead`), but of one
            // that the last focus had too Core has only what it kept.
            let is_ancestor = matches!(of.steps.as_slice(), [Relative::Ancestor]);
            is_ancestor
                && matches!(moment, Moment::Turn(_))
                && moment.is_of_focus()
                && is_kept(used)
        }
        Start::CurrentFocus => is_kept(used) || is_in_class_read(used),
        Start::InnerWindow => false,
    }
}

/// What Core takes from its record of a control in the focus's ancestry, the
/// focus included (`FocusRead` in Core's `features/reads.rs`). The rest of that
/// record may have changed since.
const fn is_kept(used: Used) -> bool {
    matches!(
        used,
        Used::Fact(Fact::Role | Fact::AutomationId | Fact::Attributes)
    )
}

/// What Core keeps of the committed focus beside that, since its behaviours
/// were chosen from it (`ClassRead` in Core's `objects/behaviours.rs`): of its
/// window the class alone.
const fn is_in_class_read(used: Used) -> bool {
    matches!(
        used,
        Used::Fact(
            Fact::WindowClass
                | Fact::RawWindowClass
                | Fact::UnwrappedWindowClass
                | Fact::UiaClassName
                | Fact::Framework
        ) | Used::Pattern(Pattern::Text)
    )
}

/// [`is_known`] of the rule's own control or window.
fn is_known_of_own(used: Used, moment: Moment) -> bool {
    match moment {
        // Windows answers for the window.
        Moment::BackendChosen => is_of_window(used),
        Moment::Early(event) | Moment::Arrived(event) => is_carried(event, used),
        // `CandidateRead` in Core's `features/reads.rs`.
        Moment::FocusRead(kind) => {
            let backend = Backend::Msaa;
            is_carried(FocusEvent { backend, kind }.event(), used)
                || matches!(used, Used::Fact(Fact::Role | Fact::States))
        }
        Moment::Turn(event) => is_carried(event, used) || is_read_at_turn(event, used),
        // `ChildRead` in Core's `features/announcement/dialog.rs`, which has
        // less than the reads of the focus and its ancestors. An MSAA object
        // that no event named is asked who it is.
        Moment::ControlRead(backend) => {
            is_of_window(used)
                || matches!(
                    used,
                    Used::Fact(
                        Fact::Role
                            | Fact::States
                            | Fact::AutomationId
                            | Fact::UiaClassName
                            | Fact::Framework
                            | Fact::ProviderDescription
                            | Fact::ControlType
                    ) | Used::Pattern(Pattern::Text | Pattern::Value)
                )
                || (backend == Backend::Uia && used == Used::Fact(Fact::IsWindowContent))
        }
    }
}

/// Whether Core has this of the event's own control at its turn beside what the
/// event carries.
fn is_read_at_turn(event: Event, used: Used) -> bool {
    match event {
        // `FocusedRead` in Core's `features/reads.rs`, with the ancestors.
        Event::Msaa(MsaaKind::Focus | MsaaKind::Foreground | MsaaKind::MenuStart)
        | Event::Uia(UiaKind::Focus | UiaKind::Foreground | UiaKind::MenuStart) => matches!(
            used,
            Used::Fact(
                Fact::Role
                    | Fact::States
                    | Fact::Name
                    | Fact::Value
                    | Fact::Description
                    | Fact::Presentation
                    | Fact::Attributes
                    | Fact::AutomationId
                    | Fact::UiaClassName
                    | Fact::Framework
                    | Fact::ProviderDescription
                    | Fact::ControlType
            ) | Used::Pattern(Pattern::Text | Pattern::Value)
                | Used::Relative(Relative::Ancestor)
        ),
        // Of the focus or an ancestor of it the property alone is read
        // (`presented_after` in Core's `machinery/object.rs`), and of any other
        // control more.
        Event::Msaa(MsaaKind::StateChange) | Event::Uia(UiaKind::StateChange) => {
            is_kept(used) || used == Used::Fact(Fact::States)
        }
        Event::Msaa(MsaaKind::NameChange) | Event::Uia(UiaKind::NameChange) => {
            is_kept(used) || used == Used::Fact(Fact::Name)
        }
        Event::Msaa(MsaaKind::DescriptionChange) | Event::Uia(UiaKind::DescriptionChange) => {
            is_kept(used) || used == Used::Fact(Fact::Description)
        }
        // Not even the value of an edit field (`read_now` in Core's
        // `machinery/events.rs`).
        Event::Msaa(MsaaKind::ValueChange) | Event::Uia(UiaKind::ValueChange) => is_kept(used),
        // Made with no read (Core's `machinery/what/bare.rs` and `told.rs`), or
        // not handled by Core.
        Event::Msaa(
            MsaaKind::MenuEnd
            | MsaaKind::Alert
            | MsaaKind::Selection
            | MsaaKind::SelectionAdd
            | MsaaKind::SelectionRemove
            | MsaaKind::SelectionWithin
            | MsaaKind::Show
            | MsaaKind::Hide
            | MsaaKind::Destroy
            | MsaaKind::LiveRegionChange,
        )
        | Event::Uia(
            UiaKind::Alert
            | UiaKind::ItemStatusChange
            | UiaKind::Selection
            | UiaKind::SelectionAdd
            | UiaKind::SelectionRemove
            | UiaKind::LiveRegionChange
            | UiaKind::Notification
            | UiaKind::WindowOpen
            | UiaKind::ToolTipOpen
            | UiaKind::TextChange,
        ) => false,
    }
}

/// The read of what `used` asks at `of`, or `None` if it is known by `moment`.
fn read(of: &Place, used: Used, moment: Moment) -> Option<Read> {
    if is_known(of, used, moment) {
        return None;
    }
    let (of, what) = match used {
        Used::Fact(fact) => (of.clone(), Asked::Fact(fact)),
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
