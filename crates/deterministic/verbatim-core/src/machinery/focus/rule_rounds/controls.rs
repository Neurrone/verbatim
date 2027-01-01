//! The rules on a control as it is read: what they make of it, kept beside what the
//! application said of it. A copy, like every match, is of what the application said,
//! whatever other rules make of its source.
//!
//! A control of a program with no rule on controls costs a look at its modules, and one
//! that its own read rules out of every rule costs their ruling: neither costs a request.
//! A request that fails leaves the rules it was for undone, and those that matched before
//! it stand. Rules begun later apply from the control's next read, but for its behaviours:
//! one of the focus ancestry keeps those of its commit ([`Kind`]).

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::num::NonZeroU32;
use std::ops::Deref;
use std::sync::Arc;

use verbatim_control_protocol as protocol;
use verbatim_model::class::NonEmptyString;
use verbatim_model::{Backend, Role, State, StateSet};
use verbatim_protocol::peer::batch::Subject;
use verbatim_protocol::peer::step::{Ancestors, Found};
use verbatim_protocol::peer::walk::{Steps, UpBy, WalkStop};
use verbatim_protocol::peer::{Identity, NodeApi, NodeRef, Plan};
use verbatim_rule_matcher::{ControlNumber, Copied, Judge, Outcome, Questions};
use verbatim_rule_types::{
    Change, Changed, ControlRule, FocusKind, LevelChange, ModuleName, Origin, Presentation,
    ProgramName, Rule, SpokenText, TextChange, TextSource, Transform,
};

use super::gaining::in_force;
use super::kind::{Correction, Given, Kind};
use super::{Asking, Left, Rounds, Trying, Wanted};
use crate::control_behaviours::behaviours::{Behaviours, Composed, Is, Judged};
use crate::features::announcement::{Name, Presented, ReadTexts};
use crate::features::{FailedReads, FocusRead, ParentRead};
use crate::machinery::commands_and_events::event_data::Silence;
use crate::machinery::cx::Cx;
use crate::machinery::focus::NewFocus;
use crate::machinery::object::{Control, UnruledControl};
use crate::machinery::reducer::ByRule;
use crate::machinery::settings_apps_and_rules::rules::Generation;

mod walked;

pub(in crate::machinery) use walked::{OnWalk, Walked};

/// What the rules make of a control, in their order, the lowest layer first: of one
/// property the last has its way, but for a text, of which each changes what the one before
/// left. Empty, none changes it. Made only here, by judging them.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Corrections(Vec<Correction<Makes>>);

/// A control as it was read, with what the rules made of just that read: what is kept and
/// said. An [`UnruledControl`] has been judged by no rule, so nothing presents it. One
/// that reads otherwise is judged again, whole ([`ruled`]); one kept, as an ancestor that a
/// new focus shares, stays as it is though the rules in force change.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct RuledControl {
    #[serde(flatten)]
    control: Control,
    kind: Kind,
    corrections: Corrections,
}

/// What a control is by its behaviours and the rules, whatever is read of it: what one
/// that is not kept is presented by.
#[derive(Clone, Debug)]
pub(crate) struct MadeOf {
    kind: Kind,
    corrections: Corrections,
}

impl MadeOf {
    /// One that no rule changes, of which these behaviours were `chosen`.
    pub(crate) fn chosen(chosen: Behaviours) -> Self {
        Self {
            kind: Kind::chosen(chosen),
            corrections: Corrections::none(),
        }
    }

    /// Its behaviours.
    pub(crate) const fn behaviours(&self) -> Behaviours {
        self.kind.composed().behaviours()
    }

    /// What it is presented as where it reads so.
    pub(crate) fn presents(
        &self,
        role: Option<Role>,
        states: StateSet,
        texts: ReadTexts,
    ) -> Presented {
        let corrections = &self.corrections;
        Presented::of_descendant((role, states), texts, self.behaviours(), corrections)
    }
}

/// A control to be judged, and where its behaviours are from.
pub(in crate::machinery) enum ToRule {
    /// One outside the focus ancestry, or about to enter it: chosen as it was read, for
    /// the rules to change.
    New(UnruledControl),
    /// One of the focus ancestry, read again: those it has had since its commit, which no
    /// rule is asked for ([`RuledControl::read_as`]).
    Kept(Control, Kind),
}

impl Deref for RuledControl {
    type Target = Control;
    fn deref(&self) -> &Control {
        &self.control
    }
}

impl RuledControl {
    /// One that no rule was asked of, for a fixture's commit.
    #[cfg(any(test, feature = "sim"))]
    pub(in crate::machinery) fn fixture(control: UnruledControl) -> Self {
        let (control, chosen) = control.into_parts();
        Self {
            control,
            kind: Kind::chosen(chosen),
            corrections: Corrections::none(),
        }
    }

    /// The same control, which reads as `control` now, with the behaviours it has.
    pub(in crate::machinery) fn read_as(&self, control: Control) -> ToRule {
        ToRule::Kept(control, self.kind.clone())
    }

    /// What it is by its behaviours and the rules.
    pub(crate) fn made_of(&self) -> MadeOf {
        MadeOf {
            kind: self.kind.clone(),
            corrections: self.corrections.clone(),
        }
    }

    /// Its behaviours, with the facts of each that keeps any.
    pub(in crate::machinery) const fn composed(&self) -> &Composed {
        self.kind.composed()
    }

    /// Its behaviours.
    pub(crate) fn behaviours(&self) -> Behaviours {
        self.composed().behaviours()
    }

    /// Whether it is an edit field, by its behaviours.
    pub(crate) fn is_edit_field(&self) -> bool {
        self.composed().edit().is_some()
    }

    /// What it is presented as.
    pub(in crate::machinery) fn presented(&self) -> Presented {
        self.presented_by(&self.read, self.text.as_deref())
    }

    /// What it is presented as where the reads that `failed` just now have nothing to
    /// say, whatever it holds of them, and its text, if it is a dialog described by one, is
    /// `text`.
    pub(in crate::machinery) fn presented_as(
        &self,
        failed: &FailedReads,
        text: Option<&str>,
    ) -> Presented {
        self.presented_by(&self.read.failing(failed), text)
    }

    fn presented_by(&self, read: &FocusRead, text: Option<&str>) -> Presented {
        let behaviours = Judged::chosen(self.behaviours());
        Presented::of(read, text, &self.placed, behaviours, &self.corrections)
    }

    /// What the rules changed of it, in the order applied, its behaviours first, as a
    /// report tells it.
    pub(crate) fn changed_by(&self) -> Vec<protocol::ChangedBy> {
        let corrected = self.corrections.0.iter();
        let corrected = corrected.map(|each| each.told(each.makes.told()));
        self.kind.changed_by().chain(corrected).collect()
    }

    /// Whether it is a dialog whose text may be said for its description: not where a rule
    /// says or clears that.
    pub(in crate::machinery) fn may_be_described_by_its_text(&self) -> bool {
        self.behaviours().has(Is::Dialog) && !self.corrections.say_the_description()
    }

    /// Writes the text of the dialog it is, which no rule is judged by.
    pub(in crate::machinery) fn set_text(&mut self, text: Option<String>) {
        self.control.text = text;
    }
}

/// Where a control's behaviours are from, as it is judged.
enum Choice {
    /// Chosen as it was read, with what the rules that match so far change.
    New(Kind),
    /// Kept from its commit: no rule changes them.
    Kept(Kind),
}

/// One change of one property, with nothing of it left to ask.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Makes {
    Text(SpokenText, TextMade),
    Role(Role),
    State(State, Change),
    Presentation(Presentation),
    Level(NonZeroU32),
    /// Whether it is announced as the focus enters it.
    AnnouncedAsContainer(bool),
    NoPosition,
}

/// What a text becomes.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum TextMade {
    Is(NonEmptyString),
    Nothing,
    Tidied(Transform),
}

impl TextMade {
    fn of(text: String) -> Self {
        NonEmptyString::new(text).map_or(Self::Nothing, Self::Is)
    }

    /// It as a report tells it.
    fn told(&self) -> protocol::TextMade {
        match self {
            Self::Is(text) => protocol::TextMade::Is(text.clone()),
            Self::Nothing => protocol::TextMade::Cleared,
            Self::Tidied(how) => protocol::TextMade::Tidied(*how),
        }
    }

    /// What `held` becomes, a phrase of Verbatim's own tidied as it is.
    fn make(&self, held: Option<Name>) -> Option<Name> {
        match self {
            Self::Is(text) => Some(Name::read(text.as_str().to_owned())),
            Self::Nothing => None,
            Self::Tidied(how) => match held {
                Some(name) => match name.text() {
                    Some(text) => Some(tidied(text, *how)).filter(|text| !text.is_empty()),
                    None => return Some(name),
                }
                .map(Name::read),
                None => None,
            },
        }
    }
}

fn tidied(text: &str, how: Transform) -> String {
    match how {
        // NVDA's `appModules/audacity.py` 19.
        Transform::StripAmpersand => text.replace('&', ""),
    }
}

impl Corrections {
    const fn none() -> Self {
        Self(Vec::new())
    }

    /// Whether they say the description themselves, whatever it was before them.
    fn say_the_description(&self) -> bool {
        self.0.iter().any(|each| match &each.makes {
            Makes::Text(SpokenText::Description, made) => match made {
                TextMade::Is(_) | TextMade::Nothing => true,
                TextMade::Tidied(_) => false,
            },
            Makes::Text(SpokenText::Name | SpokenText::Value, _)
            | Makes::Role(_)
            | Makes::State(..)
            | Makes::Presentation(_)
            | Makes::Level(_)
            | Makes::AnnouncedAsContainer(_)
            | Makes::NoPosition => false,
        })
    }

    /// Changes `presented`, what the application said with its behaviours' overrides.
    pub(crate) fn correct(&self, presented: &mut Presented) {
        for each in &self.0 {
            each.makes.correct(presented);
        }
    }
}

impl Makes {
    /// This change, as a report tells it.
    fn told(&self) -> protocol::PropertyChange {
        use protocol::PropertyChange;
        match self {
            Self::Text(SpokenText::Name, made) => PropertyChange::Name(made.told()),
            Self::Text(SpokenText::Description, made) => PropertyChange::Description(made.told()),
            Self::Text(SpokenText::Value, made) => PropertyChange::Value(made.told()),
            Self::Role(role) => PropertyChange::Role(*role),
            Self::State(state, change) => PropertyChange::State(*state, *change),
            Self::Level(level) => PropertyChange::Level(*level),
            Self::NoPosition => PropertyChange::PositionCleared,
            Self::Presentation(is) => PropertyChange::Presentation(*is),
            Self::AnnouncedAsContainer(is) => PropertyChange::AnnouncedAsContainer(*is),
        }
    }

    fn correct(&self, presented: &mut Presented) {
        let text = |held: Option<&str>, made: &TextMade| {
            let made = made.make(held.map(|text| Name::read(text.to_owned())));
            made.and_then(|made| made.text().map(str::to_owned))
        };
        match self {
            Self::Text(SpokenText::Name, made) => {
                let name = made.make(presented.name().cloned());
                presented.set_name(name);
            }
            Self::Text(SpokenText::Value, made) => {
                presented.set_value(text(presented.value(), made));
            }
            Self::Text(SpokenText::Description, made) => {
                presented.set_description(text(presented.description(), made));
            }
            Self::Role(role) => presented.set_role(Some(*role)),
            Self::State(state, change) => {
                let mut states: StateSet = presented.states();
                match change {
                    Change::Add => states.insert(*state),
                    Change::Remove => states.remove(*state),
                }
                presented.set_states(states);
            }
            Self::Presentation(is) => presented.set_presentation(*is),
            Self::Level(level) => presented.set_level(level.get()),
            Self::AnnouncedAsContainer(is) => presented.set_announced_as_container(*is),
            Self::NoPosition => presented.clear_position(),
        }
    }
}

/// Whether `rule` changes more of a control than its behaviours.
fn corrects(rule: &ControlRule) -> bool {
    let Changed {
        texts,
        role,
        presentation,
        level,
        announced_as_container,
        clears_position,
        states,
        behaviours: _,
    } = rule.changes.get();
    !texts.is_empty()
        || role.is_some()
        || presentation.is_some()
        || level.is_some()
        || announced_as_container.is_some()
        || *clears_position
        || !states.is_empty()
}

/// What a rule makes of a control: of its behaviours, those it takes away first, so that
/// one kind of editable text may take the other's place in one rule, and of the rest.
struct Made {
    given: Vec<Given>,
    makes: Vec<Makes>,
}

/// What `rule` makes of a control, `copied` for it: `None` where a text to copy was not
/// asked for, or where it names a behaviour that Core does not have yet, since a rule makes all of
/// its changes or none. A copied level that is no whole number from 1, or one too high for
/// any level, changes nothing alone. A file that names such a behaviour is refused as it loads
/// (`Supported::behaviours`).
fn made(rule: &ControlRule, copied: &Copied) -> Option<Made> {
    // By name with no `..`, so that a change that nothing here makes does not compile.
    let Changed {
        texts,
        role,
        presentation,
        level,
        announced_as_container,
        clears_position,
        states,
        behaviours,
    } = rule.changes.get();
    let mut given = Vec::new();
    for which in [Change::Remove, Change::Add] {
        let of_it = behaviours.iter();
        for (word, change) in of_it.filter(|(_, change)| **change == which) {
            given.push(Given((Is::named(*word)?, *change)));
        }
    }
    let mut makes = Vec::new();
    for (text, change) in texts {
        let made = match change {
            TextChange::Clear => TextMade::Nothing,
            TextChange::Transform(how) => TextMade::Tidied(*how),
            TextChange::Set(source, how) => {
                let is = match source {
                    TextSource::Written(written) => written.as_str(),
                    TextSource::Own(_) | TextSource::Of(..) => {
                        copied.texts.get(text)?.as_deref().unwrap_or_default()
                    }
                };
                TextMade::of(how.map_or_else(|| is.to_owned(), |how| tidied(is, how)))
            }
        };
        makes.push(Makes::Text(*text, made));
    }
    makes.extend(role.map(Makes::Role));
    makes.extend(
        states
            .iter()
            .map(|(state, change)| Makes::State(*state, *change)),
    );
    makes.extend(presentation.map(Makes::Presentation));
    let level = match level {
        Some(LevelChange::To(level)) => Some(*level),
        Some(LevelChange::From(_)) => {
            let level = copied.level.as_deref();
            level.and_then(|level| level.trim().parse().ok())
        }
        None => None,
    };
    makes.extend(level.map(Makes::Level));
    makes.extend(announced_as_container.map(Makes::AnnouncedAsContainer));
    makes.extend(clears_position.then_some(Makes::NoPosition));
    Some(Made { given, makes })
}

/// The control `read`, with what the rules in force make of it, which ask what its read
/// did not tell of `node`. With no node, a rule that has more to ask does nothing.
pub(in crate::machinery) async fn ruled(
    cx: &mut Cx,
    read: ToRule,
    node: Option<NodeRef>,
) -> Result<RuledControl, Left> {
    let by: Arc<Generation> = in_force(cx);
    let mut one = OnControl::new(cx, &by, read, node, ());
    judge_all::<_, ()>(cx, (&mut one, &[]), &mut [], None).await?;
    let (control, ()) = one.ruled();
    Ok(control)
}

/// What the rules make of `focus`, the control that the focus goes to, and of those
/// entered above it, `above`, the nearest first, each with its node by `node`, and the
/// rule that leaves out the focus's announcement, with how much it leaves out. What all of
/// them ask goes together. A control above that the listener read has no node, and is
/// found by its identity among those above the focus's.
///
/// The rules that leave out the more are asked first, since theirs stands where both match.
pub(in crate::machinery) async fn gained<K>(
    cx: &mut Cx,
    focus: NewFocus<UnruledControl>,
    above: Vec<(UnruledControl, K)>,
    node: impl Fn(&K) -> Option<NodeRef>,
) -> Result<Gained<K>, Left> {
    let by = in_force(cx);
    let below = focus.node().cloned();
    let mut of_focus = OnControl::of_focus(cx, &by, focus);
    let entered = above.into_iter().map(|(control, kept)| {
        let node = node(&kept);
        OnControl::new(cx, &by, ToRule::New(control), node, kept)
    });
    let mut entered: Vec<_> = entered.collect();
    let silences = [Silence::Everywhere, Silence::InSpeech];
    let beside = of_focus.ruling.iter().flat_map(|ruling| {
        let tried = silences.map(|silence| ruling.rounds.tried(Wanted::Silence(silence)));
        tried.into_iter().flatten()
    });
    let beside: Vec<_> = beside.collect();
    judge_all(cx, (&mut of_focus, &*beside), &mut entered, below).await?;
    let mut silenced = None;
    if let Some(ruling) = &mut of_focus.ruling {
        for silence in silences {
            if silenced.is_none() {
                let by = ruling.rounds.matching(cx, Wanted::Silence(silence)).await?;
                silenced = by.map(|by| (by, silence));
            }
        }
    }
    let (control, focus) = of_focus.ruled();
    Ok(Gained {
        focus: focus.with(|()| control),
        above: entered.into_iter().map(OnControl::ruled).collect(),
        silenced,
    })
}

/// What [`gained`] answers.
pub(in crate::machinery) struct Gained<K> {
    pub(in crate::machinery) focus: NewFocus<RuledControl>,
    pub(in crate::machinery) above: Vec<(RuledControl, K)>,
    pub(in crate::machinery) silenced: Option<(ByRule, Silence)>,
}

/// A control with the ruling on it, `None` where no rule is for it, and what it came with,
/// which goes back with it.
struct OnControl<'a, W> {
    control: Control,
    choice: Choice,
    ruling: Option<Ruling<'a>>,
    with: W,
}

/// The rules on one control, with what those that match so far make of it.
struct Ruling<'a> {
    rounds: Rounds<'a>,
    corrections: Corrections,
}

impl<'a> Ruling<'a> {
    const fn begun(rounds: Rounds<'a>) -> Self {
        Self {
            rounds,
            corrections: Corrections::none(),
        }
    }
}

impl<'a, W> OnControl<'a, W> {
    /// The rules of `by` on the control `read`, which came with `with`. Where none is on
    /// a control, no more than its program's modules is looked at.
    fn new(cx: &Cx, by: &'a Generation, read: ToRule, node: Option<NodeRef>, with: W) -> Self {
        let (control, choice) = match read {
            ToRule::New(control) => {
                let (control, chosen) = control.into_parts();
                (control, Choice::New(Kind::chosen(chosen)))
            }
            ToRule::Kept(control, kind) => (control, Choice::Kept(kind)),
        };
        let program = control.window().program.name();
        let is_ruled = by.control_rules(program).next().is_some();
        let rounds = is_ruled.then(|| Rounds::of_control(cx, by, &control, FocusKind::Focus, node));
        let ruling = rounds.flatten().map(Ruling::begun);
        Self {
            control,
            choice,
            ruling,
            with,
        }
    }

    /// The control with what was made of it, and what it came with.
    fn ruled(self) -> (RuledControl, W) {
        let made = self.ruling.map(|ruling| ruling.corrections);
        let (Choice::New(kind) | Choice::Kept(kind)) = self.choice;
        let control = RuledControl {
            control: self.control,
            kind,
            corrections: made.unwrap_or_else(Corrections::none),
        };
        (control, self.with)
    }

    /// Judges it again by all that is told, and answers what the rules still possible ask.
    /// The interface is the control's own, which is not its event's where a rule gave the
    /// focus of an MSAA window to an element.
    fn judge(&mut self) -> Option<(&mut Rounds<'a>, Option<Questions>)> {
        let backend = backend_of(self.control.api())?;
        let Ruling {
            rounds,
            corrections,
        } = self.ruling.as_mut()?;
        let (made, open) = rounds.corrected(backend, &mut self.choice);
        *corrections = made;
        Some((rounds, open))
    }
}

impl<'a> OnControl<'a, NewFocus<()>> {
    /// The rules of `by` on `focus`, those on its event among them.
    fn of_focus(cx: &Cx, by: &'a Generation, focus: NewFocus<UnruledControl>) -> Self {
        let ruling = Rounds::of_focus(cx, by, &focus).map(Ruling::begun);
        let (control, with) = focus.apart();
        let (control, chosen) = control.into_parts();
        Self {
            control,
            choice: Choice::New(Kind::chosen(chosen)),
            ruling,
            with,
        }
    }
}

/// Judges the control `first` and those of `above`, the nearest first. What the rules have
/// to ask goes together, with what `beside` has, other rules on the first; the nodes that
/// the listener did not keep are looked for above `below`, as far as the farthest of them.
async fn judge_all<'a, F, K>(
    cx: &mut Cx,
    (first, beside): (&mut OnControl<'a, F>, &[Trying<'a>]),
    above: &mut [OnControl<'a, K>],
    mut below: Option<NodeRef>,
) -> Result<(), Left> {
    loop {
        let of_first = first.judge();
        let mut farthest = None;
        let mut open = Vec::new();
        for (place, on) in above.iter_mut().enumerate() {
            if let Some((rounds, Some(asked))) = on.judge() {
                if matches!(rounds.asking, Asking::NoNode) {
                    let steps = u8::try_from(place.saturating_add(1)).ok();
                    farthest = steps.and_then(Steps::new);
                }
                open.push((rounds, asked));
            }
        }
        if let Some((rounds, asked)) = of_first
            && (asked.is_some() || !open.is_empty())
            && let Some(asked) = rounds.also_open(beside, asked)
        {
            open.insert(0, (rounds, asked));
        }
        if let Some(most) = farthest
            && let Some(below) = below.take()
        {
            Rounds::find_above(cx, (&below, most), &mut open).await?;
        }
        open.retain(|(rounds, _)| matches!(rounds.asking, Asking::Of { .. }));
        if open.is_empty() {
            return Ok(());
        }
        Rounds::ask_all(cx, open).await?;
    }
}

impl Generation {
    /// The rules on a control for the program `name`, lowest layer first, each with its
    /// module.
    fn control_rules<'a>(
        &'a self,
        name: Option<&ProgramName>,
    ) -> impl Iterator<Item = (&'a ModuleName, &'a Rule<ControlRule>)> {
        let modules = self.for_program(name);
        modules.flat_map(|(name, module)| module.control_rules.iter().map(move |rule| (name, rule)))
    }
}

impl<'a> Rounds<'a> {
    /// What the rules that match so far make of the control, and what the others ask that
    /// its read and its window did not tell. The control was read through `backend`. What
    /// they change of its behaviours is written in `choice`, but where those are kept:
    /// then a rule that changes nothing else is not judged.
    fn corrected(
        &mut self,
        backend: Backend,
        choice: &mut Choice,
    ) -> (Corrections, Option<Questions>) {
        let is_kept = matches!(choice, Choice::Kept(_));
        loop {
            let (corrections, given, open) =
                self.made(self.own, backend, |rule| !is_kept || corrects(rule));
            match open {
                Some(asked) if self.tell_window(&asked) => {}
                open => {
                    if let Choice::New(kind) = choice {
                        kind.give(given);
                    }
                    return (corrections, open);
                }
            }
        }
    }

    /// What the rules that `are_judged` and match so far make of the control `of`, read
    /// through `backend`, and of its behaviours, and what the others ask.
    fn made(
        &self,
        of: ControlNumber,
        backend: Backend,
        are_judged: impl Fn(&ControlRule) -> bool,
    ) -> (Corrections, Vec<Correction<Given>>, Option<Questions>) {
        // Every module that loads yet is built in.
        let judge = Judge::new(&self.table, Origin::BuiltIn);
        let (mut all, mut given, mut open) = (Vec::new(), Vec::new(), None);
        for (module, rule) in self.by.control_rules(self.program.as_ref()) {
            if !are_judged(&rule.rule) {
                continue;
            }
            match judge.control(of, &rule.rule, backend) {
                Outcome::Matched(copied) => {
                    let Some(made) = made(&rule.rule, &copied) else {
                        continue;
                    };
                    let id = &rule.id;
                    let makes = made.makes.into_iter();
                    all.extend(makes.map(|it| Correction::by_rule(module, id, it)));
                    let gives = made.given.into_iter();
                    given.extend(gives.map(|it| Correction::by_rule(module, id, it)));
                }
                Outcome::Not | Outcome::Unjudged(_) => {}
                Outcome::Open(asked) => open = Some(both(open, asked)),
            }
        }
        (Corrections(all), given, open)
    }

    /// `open` with what the rules `beside` have to ask of the control.
    fn also_open(&mut self, beside: &[Trying<'a>], open: Option<Questions>) -> Option<Questions> {
        loop {
            let judge = Judge::new(&self.table, Origin::BuiltIn);
            let mut more = None;
            for rule in beside {
                if let Outcome::Open(asked) = rule.judged(&judge, self.own, &self.happened) {
                    more = Some(both(more, asked));
                }
            }
            match more {
                Some(more) if self.tell_window(&more) => {}
                Some(more) => return Some(both(open, more)),
                None => return open,
            }
        }
    }

    /// Finds those of these controls that have no node among the `most` above `below`, to
    /// ask them: one request. Without an answer nothing more is asked of that outpost.
    async fn find_above(
        cx: &mut Cx,
        (below, most): (&NodeRef, Steps),
        open: &mut [(&mut Self, Questions)],
    ) -> Result<(), Left> {
        let mut plan = Plan::new();
        let walk = plan.add(Ancestors::<ParentRead> {
            start: Subject::from(below),
            up: UpBy::Container,
            include_start: false,
            stop: WalkStop {
                before: Vec::new(),
                at: None,
                most: Some(most),
            },
            set: PhantomData,
        });
        let walked = match cx.ask(below, plan).await {
            Ok(mut got) => got.get(walk),
            Err(why) => {
                let rounds = open.iter_mut().map(|(rounds, _)| &mut **rounds);
                return Self::unanswered(cx, why, below, rounds);
            }
        };
        let nodes = walked.map_or_else(|_| Vec::new(), |walked| walked.nodes);
        for (rounds, _) in open.iter_mut() {
            if !matches!(rounds.asking, Asking::NoNode) {
                continue;
            }
            let own = rounds.table.identity(rounds.own).cloned().flatten();
            let is_own =
                |found: &&Found<_, _>| Identity::same(found.identity.as_ref(), own.as_ref());
            if let Some(found) = nodes.iter().find(is_own) {
                rounds.asking = Asking::Of {
                    own: found.node.clone(),
                    others: BTreeMap::new(),
                };
                rounds.meet(rounds.own, found.node.clone());
            }
        }
        Ok(())
    }
}

/// The interface that a rule names a control of `api` by, `None` for a plain window, which
/// no rule is on.
const fn backend_of(api: NodeApi) -> Option<Backend> {
    match api {
        NodeApi::Uia => Some(Backend::Uia),
        NodeApi::Msaa | NodeApi::Ia2 => Some(Backend::Msaa),
        NodeApi::Window => None,
    }
}

/// What both ask.
fn both(open: Option<Questions>, asked: Questions) -> Questions {
    match open {
        Some(open) => open.and(asked),
        None => asked,
    }
}
