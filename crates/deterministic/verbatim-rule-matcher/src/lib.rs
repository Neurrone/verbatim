//! Judges the rules of extensions by the answers in a [`Table`], each for one
//! control in it. [`Judge`] says whether a rule applies, and gives the
//! questions that are still open; it calls nothing.
//!
//! Tier: logic, since Core and the readers both apply rules. It has no thread,
//! no I/O and nothing Windows-specific, and it knows the types of a parsed rule
//! (`verbatim-rule-types`) and not the parser, which its tests alone use.
//!
//! A judgement goes in rounds. Every rule is judged for every control read
//! together; the questions of those still open are asked together and answered by
//! one [`Table::round`]; then those rules are judged again. Each round answers all
//! it asked, so the rounds end: a path of a rule takes one for each of its steps,
//! or two for an `active-child`, and one more where a fact read on demand stands at
//! its end; the control's own facts, the action
//! and a program's version each add theirs.
//!
//! - **An open fact decides nothing.** `all-of` is false if one part is,
//!   `any-of` true if one is, and otherwise either is open if a part is; `not`
//!   leaves open what is open. A fact that could not be read makes its test
//!   false, and so a `not` around it true.
//! - **The cheaper is asked first,** in an `any-of` too: the order is that of
//!   `Price` (`question.rs`). What a fact costs stands with it in `facts!`
//!   (`table.rs`), or is what the rule types say of the flag or pattern
//!   (`Says::is_on_demand`, `Pattern::is_on_demand`); a way to other controls, or a
//!   count of children, costs the same as a fact read on demand. A way to another
//!   control is asked with the facts wanted there.
//! - **A way has three ends:** other controls, none, or unreadable where the
//!   control it starts from no longer answers. Only the second is
//!   `missing = true`. A list of which the rest could not be read, of a control
//!   that answers, ends there for a `child`, and has no number for a
//!   `child-count`.
//! - **A question is judged by its own answer.** A whole list of children serves
//!   for a shorter one only where that has none.
//! - **The limit** counts the other controls a rule looked at in the order it
//!   looks, wherever they stand in its match, so no `not` turns it into a match.
//!   It counts only what is in the table, which other rules fill too, so a rule
//!   that another part decides anyway can be over it or not by what they asked:
//!   `not.all-of` of a child in a list of 1,001 and a parent that is not so
//!   matches while nobody has the list.
//! - **Over the limit is an outcome of its own,** so that the log can name the
//!   rule.
//! - **A match gives what its action needs,** its target or its texts. The paths
//!   it found stay here, since nothing else uses them.
//! - **Every rule on a window is judged by one function,** [`WindowJudge`], in the
//!   readers and in Core: the classes seen, then the interface. A [`SeenClass`]
//!   is made there alone.
//! - **A refusal that the listener judges** is told what is known of the event and
//!   its window, and says what it still needs of the window, or that nothing does
//!   ([`WindowJudge::refusal`]).
//! - **An installed rule's name of a class is compared with the real one too,**
//!   so that no later renaming breaks it.

#![forbid(unsafe_code)]
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]

mod early;
mod happened;
mod holds;
mod judging;
mod question;
mod table;
#[cfg(test)]
mod tests;
mod truth;
mod values;
mod windows;

use std::collections::BTreeMap;

use verbatim_model::Backend;
use verbatim_rule_types::{
    ControlPath, ControlRule, EventAction, EventRule, LevelChange, Origin, SpokenText, TextChange,
    TextSource, WindowRule,
};

use holds::Holds as _;
use judging::Judging;
use table::Known;
use truth::{OpenSoFar, Paths, Truth};

pub use early::{EarlyEvent, EarlyWindow, is_of};
pub use happened::{Happened, MsaaStart};
pub use question::{ControlNumber, Many, NamedBy, Question, Questions, Way};
pub use table::{Answer, Ask, Class, End, HeldFacts, NamedChild, Table, Told};
pub use windows::{KnownWindow, Near, OpenWindow, SeenClass, WindowJudge, WindowOutcome};

/// Why a rule cannot be judged, however much more is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unjudged {
    /// It would look at more than
    /// [`MOST_CONTROLS_SEEN`](verbatim_rule_types::MOST_CONTROLS_SEEN) other controls.
    OverLimit,
    /// It looks at the windows past the edge of the control's program, and one could not
    /// be read.
    WindowUnread,
}

/// What a table says of one rule.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome<T> {
    /// It applies, with what its action needs of other controls or texts.
    Matched(T),
    /// It does not.
    Not,
    /// It does not, since it cannot be judged, for this reason, so that no `not` makes it
    /// match. No log line tells its author yet.
    Unjudged(Unjudged),
    /// These are to be answered first.
    Open(Questions),
}

impl<T> From<Truth<T>> for Outcome<T> {
    fn from(truth: Truth<T>) -> Self {
        match truth {
            Truth::Yes(found) => Self::Matched(found),
            Truth::No => Self::Not,
            Truth::Unjudged(why) => Self::Unjudged(why),
            Truth::Open(open) => Self::Open(open.questions),
        }
    }
}

/// The texts a rule's action copies, each as its source has it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Copied {
    /// Those it gives the control, `None` for a source that is missing.
    pub texts: BTreeMap<SpokenText, Option<String>>,
    /// The one its level is read from, or `None` if there is none to read.
    pub level: Option<String>,
}

/// Judges the rules of one kind of module by one table.
#[derive(Clone, Copy, Debug)]
pub struct Judge<'a> {
    known: &'a Known,
    origin: Origin,
}

impl<'a> Judge<'a> {
    /// For modules of this origin: an installed one's names of a class are
    /// also compared with the real class ("Wrapped class names" in
    /// `docs/design/extension-rules.md`).
    #[must_use]
    pub const fn new<I, K: Ord>(table: &'a Table<I, K>, origin: Origin) -> Self {
        let known = table.known();
        Self { known, origin }
    }

    const fn judging(&self, of: ControlNumber) -> Judging<'a> {
        Judging::new(self.known, of, self.origin)
    }

    /// Whether a rule applies to the window. One that takes a part of the class
    /// is told the raw one, one that renames it that or the unwrapped one, and
    /// one that chooses the interface the class they made.
    #[must_use]
    pub fn window(&self, of: ControlNumber, rule: &WindowRule) -> Outcome<()> {
        let judging = &mut self.judging(of);
        let own = judging.own();
        let truth = match rule {
            WindowRule::ReadWith { when, .. } => when.holds(judging, own),
            WindowRule::TakePart { when, .. } => when.holds(judging, ()),
            WindowRule::Rename { when, step, .. } => when.holds(judging, *step),
        };
        truth.map(|_| ()).into()
    }

    /// Whether a rule applies to the control of an event: a `redirect-focus` does only
    /// where it finds the control that gets the focus ([`Self::redirect`]).
    #[must_use]
    pub fn event(&self, of: ControlNumber, rule: &EventRule, happened: &Happened) -> Outcome<()> {
        let judging = &mut self.judging(of);
        let applies = match Redirect::of(rule) {
            Some(redirect) => redirect.target(judging, happened).map(|_| ()),
            None => applies(judging, rule, happened).map(|_| ()),
        };
        applies.into()
    }

    /// The control that gets the focus by a `redirect-focus`, where it applies.
    #[must_use]
    pub fn redirect(
        &self,
        of: ControlNumber,
        rule: Redirect<'_>,
        happened: &Happened,
    ) -> Outcome<ControlNumber> {
        rule.target(&mut self.judging(of), happened).into()
    }

    /// Whether a rule applies to the control, which was read through `backend`,
    /// and the texts its action copies.
    #[must_use]
    pub fn control(
        &self,
        of: ControlNumber,
        rule: &ControlRule,
        backend: Backend,
    ) -> Outcome<Copied> {
        if !rule.backends.each().contains(&backend) {
            return Outcome::Not;
        }
        let judging = &mut self.judging(of);
        let own = judging.own();
        let matched = rule.when.holds(judging, own);
        matched.then(|found| copies(rule, judging, &found)).into()
    }
}

/// A rule that gives the focus to another control. Made only by [`Redirect::of`].
#[derive(Clone, Copy, Debug)]
pub struct Redirect<'a> {
    rule: &'a EventRule,
    /// Its path to that control.
    to: &'a ControlPath,
}

impl<'a> Redirect<'a> {
    /// `rule`, if it is one.
    #[must_use]
    pub const fn of(rule: &'a EventRule) -> Option<Self> {
        match &rule.action {
            EventAction::RedirectFocus(to, _) => Some(Self { rule, to }),
            EventAction::Refuse(_)
            | EventAction::AllowAnySource(_)
            | EventAction::Focus(..)
            | EventAction::UseInnerWindow => None,
        }
    }

    fn target(self, judging: &mut Judging<'_>, happened: &Happened) -> Truth<ControlNumber> {
        let found = applies(judging, self.rule, happened);
        found.then(|found| judging.target(self.to, &found))
    }
}

/// Whether the match of `rule` holds of what `happened`, with what it found.
fn applies(judging: &mut Judging<'_>, rule: &EventRule, happened: &Happened) -> Truth {
    if !rule.action.events().contains(&happened.event()) {
        return Truth::No;
    }
    match &rule.when {
        Some(when) => when.holds(judging, happened),
        None => Truth::of(true),
    }
}

/// What the action of a rule whose match holds copies. All of it is asked for at
/// once, since the rule needs all.
fn copies(rule: &ControlRule, judging: &mut Judging<'_>, found: &Paths) -> Truth<Copied> {
    let changed = rule.changes.get();
    let texts = changed
        .texts
        .iter()
        .filter_map(|(to, change)| match change {
            TextChange::Set(source, _) => Some((Some(*to), source)),
            TextChange::Clear | TextChange::Transform(_) => None,
        });
    let level = match &changed.level {
        Some(LevelChange::From(source)) => Some((None, source)),
        Some(LevelChange::To(_)) | None => None,
    };
    let mut copied = Copied::default();
    let mut open = OpenSoFar::default();
    for (to, source) in texts.chain(level) {
        let (path, text) = match source {
            TextSource::Written(_) => continue,
            TextSource::Own(text) => (None, *text),
            TextSource::Of(path, text) => (Some(path), *text),
        };
        let copy = judging.copied(path, text, found);
        match copy.no_cheaper_than(question::Price::Nearby) {
            Truth::Yes(text) => match to {
                Some(to) => {
                    copied.texts.insert(to, text);
                }
                None => copied.level = text,
            },
            Truth::No => return Truth::No,
            Truth::Open(more) => open.add(more),
            Truth::Unjudged(why) => return open.or(Truth::Unjudged(why)),
        }
    }
    open.or(Truth::Yes(copied))
}
