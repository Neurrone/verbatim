//! The rules on a control as it is read: what they make of it, kept beside what the
//! application said of it. A copy, like every match, is of what the application said,
//! whatever other rules make of its source.
//!
//! A control of a program with no rule on controls costs a look at its modules, and one
//! that its own read rules out of every rule costs their ruling: neither costs a request.
//! A request that fails leaves the rules it was for undone, and those that matched before
//! it stand. Rules begun later apply from the control's next read, and a control keeps its
//! behaviours until it is read whole again ([`Kind`]).

use std::borrow::Borrow;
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
use verbatim_rule_matcher::{Copied, Judge, Outcome, Questions};
use verbatim_rule_types::{
    Behaviour, Change, Changed, ControlRule, FocusKind, LevelChange, ModuleName, Origin,
    Presentation, ProgramName, RoleName, Rule, RuleId, SpokenText, StateName, TextChange,
    TextSource, Transform,
};

use super::gaining::in_force;
use super::{Asking, Left, Rounds, Trying, Wanted};
use crate::features::announcement::{Name, Presented};
use crate::features::{FailedReads, FocusRead, ParentRead};
use crate::machinery::cx::Cx;
use crate::machinery::focus::NewFocus;
use crate::machinery::object::Control;
use crate::machinery::reducer::ByRule;
use crate::machinery::rules::Generation;
use crate::machinery::what::Silence;
use crate::objects::behaviours::{self, Behaviours, Composed, Judged};

/// What the rules make of a control, in their order, the lowest layer first: of one
/// property the last has its way, but for a text, of which each changes what the one before
/// left. Empty, none changes it. Made only here, by judging them.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Corrections(Vec<Correction>);

/// A control as it was read, with what the rules made of just that read: what is kept and
/// said. A [`Control`] by itself has been judged by no rule, so nothing presents it. One
/// that reads otherwise is judged again, whole ([`ruled`]); one kept, as an ancestor that a
/// new focus shares, stays as it is though the rules in force change.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct RuledControl {
    #[serde(flatten)]
    control: Control,
    /// Its behaviours: those chosen of it, with what the rules in `given` made of them
    /// as it was last read whole.
    pub(in crate::machinery) composed: Composed,
    given: Vec<Correction<Given>>,
    corrections: Corrections,
}

/// The behaviours that a control has, and which rules changed them. Of the focus and what
/// it entered they stand until each is read whole again, as an NVDA object keeps its
/// classes, whatever a change that it tells makes the rules match.
pub(in crate::machinery) struct Kind {
    composed: Composed,
    given: Vec<Correction<Given>>,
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
    pub(in crate::machinery) fn fixture(control: Control) -> Self {
        let choice = Choice::Chosen(Vec::new());
        Self::new(control, choice, Corrections::none())
    }

    fn new(control: Control, choice: Choice, corrections: Corrections) -> Self {
        let Kind { composed, given } = match choice {
            Choice::Chosen(given) => {
                let changes = given.iter().map(|each| each.makes.0);
                let has = behaviours::changed(control.chosen, changes);
                Kind {
                    composed: Composed::new(has),
                    given,
                }
            }
            Choice::Kept(kind) => kind,
        };
        Self {
            control,
            composed,
            given,
            corrections,
        }
    }

    /// Its behaviours, for it to keep as it is read again.
    pub(in crate::machinery) fn kind(&self) -> Kind {
        Kind {
            composed: self.composed.clone(),
            given: self.given.clone(),
        }
    }

    /// Its behaviours.
    pub(crate) fn behaviours(&self) -> Behaviours {
        self.composed.behaviours()
    }

    /// Whether it is an edit field, by its behaviours.
    pub(crate) fn is_edit_field(&self) -> bool {
        self.composed.edit().is_some()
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
    /// report tells it: each
    /// change beside what the application said, which its read alone holds.
    pub(crate) fn changed_by(&self) -> Vec<protocol::ChangedBy> {
        let given = self.given.iter().map(|each| {
            let Given((behaviour, change)) = each.makes;
            each.told(protocol::PropertyChange::Behaviour(behaviour, change))
        });
        let corrected = self.corrections.0.iter();
        let corrected = corrected.map(|each| each.told(each.makes.told_of(&self.control)));
        given.chain(corrected).collect()
    }

    /// Writes the text of the dialog it is, which no rule is judged by.
    pub(in crate::machinery) fn set_text(&mut self, text: Option<String>) {
        self.control.text = text;
    }
}

/// One change, with the rule that makes it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Correction<M = Makes> {
    module: ModuleName,
    rule: RuleId,
    makes: M,
}

/// A behaviour added or taken away.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Given((Behaviour, Change));

impl<M> Correction<M> {
    /// It as a report tells it, its change told as `change`.
    fn told(&self, change: protocol::PropertyChange) -> protocol::ChangedBy {
        protocol::ChangedBy {
            module: self.module.clone(),
            rule: self.rule.clone(),
            change,
        }
    }
}

/// Where a control's behaviours are from.
enum Choice {
    /// Chosen now, the control read whole, with what the rules that match so far change.
    Chosen(Vec<Correction<Given>>),
    /// Kept from when it was last read whole: no rule changes them.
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

    /// Changes `presented`, what the application said with its behaviours' overrides.
    pub(crate) fn correct(&self, presented: &mut Presented) {
        for each in &self.0 {
            each.makes.correct(presented);
        }
    }
}

impl Makes {
    /// This change of `control`, as a report tells it.
    fn told_of(&self, control: &Control) -> protocol::PropertyChange {
        use protocol::PropertyChange;
        match self {
            Self::Text(SpokenText::Name, made) => PropertyChange::Name(made.told()),
            Self::Text(SpokenText::Description, made) => PropertyChange::Description(made.told()),
            Self::Text(SpokenText::Value, made) => PropertyChange::Value {
                said: control.read.value().map(Option::<&_>::cloned),
                made: made.told(),
            },
            Self::Role(role) => PropertyChange::Role(*role),
            Self::State(state, change) => PropertyChange::State(*state, *change),
            Self::Level(made) => PropertyChange::Level {
                said: (control.placed.level_read())
                    .map_or(protocol::LevelSaid::NotAsked, protocol::LevelSaid::Read),
                made: *made,
            },
            Self::NoPosition => PropertyChange::PositionCleared {
                position_in_set: control.read.position_in_set().map(Option::<&_>::copied),
                set_size: control.read.set_size().map(Option::<&_>::copied),
            },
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

/// What `rule` changes of a control's behaviours, those it takes away first, so that one
/// kind of editable text may take the other's place in one rule.
fn given(rule: &ControlRule) -> impl Iterator<Item = Given> {
    let all = &rule.changes.get().behaviours;
    [Change::Remove, Change::Add].into_iter().flat_map(|which| {
        let of_it = all.iter().filter(move |(_, change)| **change == which);
        of_it.map(|(behaviour, change)| Given((*behaviour, *change)))
    })
}

/// What `rule` makes of a control, but for its behaviours, `copied` for it: `None` where a text to copy was not
/// asked for, since a rule makes all of its changes or none. A copied level that is no
/// whole number from 1, or one too high for any level, changes nothing alone. A role or a state that Verbatim cannot say yet is
/// refused as the file loads (`Supported::planned_names`).
fn made(rule: &ControlRule, copied: &Copied) -> Option<Vec<Makes>> {
    let changed = rule.changes.get();
    let mut makes = Vec::new();
    for (text, change) in &changed.texts {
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
    match &changed.role {
        Some(RoleName::Model(role)) => makes.push(Makes::Role(*role)),
        Some(RoleName::Planned(_)) => return None,
        None => {}
    }
    for (state, change) in &changed.states {
        match state {
            StateName::Model(state) => makes.push(Makes::State(*state, *change)),
            StateName::Planned(_) => return None,
        }
    }
    makes.extend(changed.presentation.map(Makes::Presentation));
    let level = match &changed.level {
        Some(LevelChange::To(level)) => Some(*level),
        Some(LevelChange::From(_)) => {
            let level = copied.level.as_deref();
            level.and_then(|level| level.trim().parse().ok())
        }
        None => None,
    };
    makes.extend(level.map(Makes::Level));
    let container = changed.announced_as_container;
    makes.extend(container.map(Makes::AnnouncedAsContainer));
    makes.extend(changed.clears_position.then_some(Makes::NoPosition));
    Some(makes)
}

/// `control`, read whole now, with what the rules in force make of it, which ask what its
/// read did not tell of `node`. With no node, a rule that has more to ask does nothing.
///
/// One of the focus ancestry has `kept` the behaviours it had: no rule is asked for them.
pub(in crate::machinery) async fn ruled(
    cx: &mut Cx,
    control: Control,
    kept: Option<Kind>,
    node: Option<NodeRef>,
) -> Result<RuledControl, Left> {
    let choice = kept.map_or_else(|| Choice::Chosen(Vec::new()), Choice::Kept);
    let by: Arc<Generation> = in_force(cx);
    let mut one = OnControl::new(cx, &by, control, choice, node);
    judge_all::<_, ()>(cx, (&mut one, &[]), &mut [], None).await?;
    Ok(one.ruled())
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
    focus: NewFocus,
    above: Vec<(Control, K)>,
    node: impl Fn(&K) -> Option<NodeRef>,
) -> Result<Gained<K>, Left> {
    let by = in_force(cx);
    let below = focus.node().cloned();
    let mut of_focus = OnControl {
        control: focus.control(),
        choice: Choice::Chosen(Vec::new()),
        ruling: Rounds::of_focus(cx, &by, &focus).map(Ruling::begun),
    };
    let entered = above.into_iter().map(|(control, kept)| {
        let node = node(&kept);
        let choice = Choice::Chosen(Vec::new());
        (OnControl::new(cx, &by, control, choice, node), kept)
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
    let mut corrections = Corrections::none();
    let choice = of_focus.choice;
    if let Some(mut ruling) = of_focus.ruling {
        for silence in silences {
            if silenced.is_none() {
                let by = ruling.rounds.matching(cx, Wanted::Silence(silence)).await?;
                silenced = by.map(|by| (by, silence));
            }
        }
        corrections = ruling.corrections;
    }
    let entered = entered.into_iter().map(|(on, kept)| (on.ruled(), kept));
    Ok(Gained {
        focus: focus.with(|control| RuledControl::new(control, choice, corrections)),
        above: entered.collect(),
        silenced,
    })
}

/// What [`gained`] answers.
pub(in crate::machinery) struct Gained<K> {
    pub(in crate::machinery) focus: NewFocus<RuledControl>,
    pub(in crate::machinery) above: Vec<(RuledControl, K)>,
    pub(in crate::machinery) silenced: Option<(ByRule, Silence)>,
}

/// A control with the ruling on it, `None` where no rule is for it.
struct OnControl<'a, C> {
    control: C,
    choice: Choice,
    ruling: Option<Ruling<'a>>,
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

impl<'a> OnControl<'a, Control> {
    /// The rules of `by` on `control`, whose program's modules alone are looked at where
    /// none has a rule on one.
    fn new(
        cx: &Cx,
        by: &'a Generation,
        control: Control,
        choice: Choice,
        node: Option<NodeRef>,
    ) -> Self {
        let program = control.window().program.name();
        let is_ruled = by.control_rules(program).next().is_some();
        let rounds = is_ruled.then(|| Rounds::of_control(cx, by, &control, FocusKind::Focus, node));
        let ruling = rounds.flatten().map(Ruling::begun);
        Self {
            control,
            choice,
            ruling,
        }
    }

    /// The control with what was made of it.
    fn ruled(self) -> RuledControl {
        let made = self.ruling.map(|ruling| ruling.corrections);
        let made = made.unwrap_or_else(Corrections::none);
        RuledControl::new(self.control, self.choice, made)
    }
}

impl<'a, C: Borrow<Control>> OnControl<'a, C> {
    /// Judges it again by all that is told, and answers what the rules still possible ask.
    /// The interface is the control's own, which is not its event's where a rule gave the
    /// focus of an MSAA window to an element.
    fn judge(&mut self) -> Option<(&mut Rounds<'a>, Option<Questions>)> {
        let backend = match self.control.borrow().api() {
            NodeApi::Uia => Backend::Uia,
            NodeApi::Msaa | NodeApi::Ia2 => Backend::Msaa,
            NodeApi::Window => return None,
        };
        let Ruling {
            rounds,
            corrections,
        } = self.ruling.as_mut()?;
        let (made, open) = rounds.corrected(backend, &mut self.choice);
        *corrections = made;
        Some((rounds, open))
    }
}

/// Judges the control `first` and those of `above`, the nearest first. What the rules have
/// to ask goes together, with what `beside` has, other rules on the first; the nodes that
/// the listener did not keep are looked for above `below`, as far as the farthest of them.
async fn judge_all<'a, C: Borrow<Control>, K>(
    cx: &mut Cx,
    (first, beside): (&mut OnControl<'a, C>, &[Trying<'a>]),
    above: &mut [(OnControl<'a, Control>, K)],
    mut below: Option<NodeRef>,
) -> Result<(), Left> {
    loop {
        let of_first = first.judge();
        let mut farthest = None;
        let mut open = Vec::new();
        for (place, (on, _)) in above.iter_mut().enumerate() {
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
        loop {
            // Every module that loads yet is built in.
            let judge = Judge::new(&self.table, Origin::BuiltIn);
            let (mut all, mut open) = (Vec::new(), None);
            if let Choice::Chosen(given) = choice {
                given.clear();
            }
            for (module, rule) in self.by.control_rules(self.program.as_ref()) {
                if matches!(choice, Choice::Kept(_)) && !corrects(&rule.rule) {
                    continue;
                }
                match judge.control(self.own, &rule.rule, backend) {
                    Outcome::Matched(copied) => {
                        let Some(makes) = made(&rule.rule, &copied) else {
                            continue;
                        };
                        let id = &rule.id;
                        all.extend(makes.into_iter().map(|it| by_rule(module, id, it)));
                        if let Choice::Chosen(so_far) = choice {
                            so_far.extend(given(&rule.rule).map(|it| by_rule(module, id, it)));
                        }
                    }
                    Outcome::Not | Outcome::Unjudged(_) => {}
                    Outcome::Open(asked) => open = Some(both(open, asked)),
                }
            }
            match open {
                Some(asked) if self.tell_window(&asked) => {}
                open => return (Corrections(all), open),
            }
        }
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

fn by_rule<M>(module: &ModuleName, rule: &RuleId, makes: M) -> Correction<M> {
    Correction {
        module: module.clone(),
        rule: rule.clone(),
        makes,
    }
}

/// What both ask.
fn both(open: Option<Questions>, asked: Questions) -> Questions {
    match open {
        Some(open) => open.and(asked),
        None => asked,
    }
}
