//! The rules on a control as it is read: what they make of it, kept beside what the
//! application said of it. A copy, like every match, is of what the application said,
//! whatever other rules make of its source.
//!
//! A program with no rule on a control of its interface costs a look at its modules and
//! no request. A request that fails leaves the rules it was for undone, and those that
//! matched before it stand. Rules begun later apply from the control's next read.

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::num::NonZeroU32;
use std::sync::Arc;

use verbatim_model::class::NonEmptyString;
use verbatim_model::{Backend, Role, State, StateSet};
use verbatim_protocol::peer::batch::Subject;
use verbatim_protocol::peer::step::Ancestors;
use verbatim_protocol::peer::walk::{UpBy, WalkStop};
use verbatim_protocol::peer::{Identity, NodeApi, NodeRef, Plan, Unanswered};
use verbatim_rule_matcher::{Copied, Judge, Outcome, Questions};
use verbatim_rule_types::{
    Change, ControlRule, FocusKind, LevelChange, ModuleName, Origin, Presentation, ProgramName,
    RoleName, Rule, RuleId, SpokenText, StateName, TextChange, TextSource, Transform,
};

use super::gaining::in_force;
use super::{Asking, Left, Put, Rounds, Trying};
use crate::features::ParentRead;
use crate::features::announcement::{Name, Presented};
use crate::machinery::cx::Cx;
use crate::machinery::object::Control;
use crate::machinery::reducer::Decision;
use crate::machinery::rules::Generation;

/// What the rules make of a control, in their order, the lowest layer first: of one
/// property the last has its way, but for a text, of which each changes what the one before
/// left. What the application had said is the control's own read. Empty, none changes it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Corrections(Vec<Correction>);

/// One change, with the rule that makes it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Correction {
    module: ModuleName,
    rule: RuleId,
    makes: Makes,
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
    /// Of a control that no rule changes, or that none is judged of.
    pub(crate) const NONE: Self = Self(Vec::new());

    /// Changes `presented`, what the application said with its behaviours' overrides.
    pub(crate) fn correct(&self, presented: &mut Presented) {
        for each in &self.0 {
            each.makes.correct(presented);
        }
    }
}

impl Makes {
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

/// What `rule` makes of a control, `copied` for it: `None` where it names a role or a state
/// that Verbatim cannot say yet, or a level past any, since a rule makes all of its changes
/// or none. A copied level that is no whole number changes nothing alone.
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
        Some(LevelChange::To(level)) => Some(NonZeroU32::try_from(*level).ok()?),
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

/// Where the rules on a control ask what its read did not tell.
#[derive(Clone, Debug)]
pub(in crate::machinery) enum AskedAt {
    /// The control's node.
    Node(NodeRef),
    /// The outpost that keeps this node below it: the listener read the control, and
    /// keeps nothing for Core. It is found by its identity among those above.
    Above(NodeRef),
    /// Nowhere, so a rule with more to ask does nothing.
    Nowhere,
}

/// What the rules in force make of `control`, read now.
pub(in crate::machinery) async fn corrections(
    cx: &mut Cx,
    control: &Control,
    at: AskedAt,
) -> Result<Corrections, Left> {
    let by: Arc<Generation> = in_force(cx);
    let (node, above) = match at {
        AskedAt::Node(node) => (Some(node), None),
        AskedAt::Above(below) => (None, Some(below)),
        AskedAt::Nowhere => (None, None),
    };
    // A look at the modules, before the table is made.
    if by
        .control_rules(control.window().program.name())
        .next()
        .is_none()
    {
        return Ok(Corrections::NONE);
    }
    match Rounds::of_control(cx, &by, control, FocusKind::Focus, node) {
        Some(mut rounds) => rounds.corrections(cx, control.api(), &[], above).await,
        None => Ok(Corrections::NONE),
    }
}

impl Generation {
    /// The rules on a control for the program `name`, lowest layer first, each with its
    /// module.
    fn control_rules<'a>(
        &'a self,
        name: Option<&ProgramName>,
    ) -> impl Iterator<Item = (&'a ModuleName, &'a Rule<ControlRule>)> {
        let modules = self.modules.iter();
        let modules = modules.filter(move |(_, module)| module.applications.include(name));
        modules.flat_map(|(name, module)| module.control_rules.iter().map(move |rule| (name, rule)))
    }
}

impl<'a> Rounds<'a> {
    /// What the rules on a control make of this one, of the API `api`: every rule is
    /// asked for at once, and `beside`, other rules on it, with them.
    pub(super) async fn corrections(
        &mut self,
        cx: &mut Cx,
        api: NodeApi,
        beside: &[Trying<'a>],
        mut above: Option<NodeRef>,
    ) -> Result<Corrections, Left> {
        let backend = match api {
            NodeApi::Uia => Backend::Uia,
            NodeApi::Msaa | NodeApi::Ia2 => Backend::Msaa,
            NodeApi::Window => return Ok(Corrections::NONE),
        };
        let rules: Vec<_> = self.by.control_rules(self.program).collect();
        loop {
            // Every module that loads yet is built in.
            let judge = Judge::new(&self.table, Origin::BuiltIn);
            let mut open: Option<Questions> = None;
            let mut all = Vec::new();
            for (module, rule) in &rules {
                match judge.control(self.own, &rule.rule, backend) {
                    Outcome::Matched(copied) => {
                        let makes = made(&rule.rule, &copied).into_iter().flatten();
                        all.extend(makes.map(|makes| Correction {
                            module: (*module).clone(),
                            rule: rule.id.clone(),
                            makes,
                        }));
                    }
                    Outcome::Not | Outcome::Unjudged(_) => {}
                    Outcome::Open(asked) => {
                        open = Some(match open {
                            Some(open) => open.and(asked),
                            None => asked,
                        });
                    }
                }
            }
            let Some(mut asked) = open else {
                return Ok(Corrections(all));
            };
            for rule in beside {
                if let Outcome::Open(more) = rule.judged(&judge, self.own, &self.happened) {
                    asked = asked.and(more);
                }
            }
            if self.tell_window(&asked) {
                continue;
            }
            if let Some(below) = above.take() {
                self.find_above(cx, &below).await?;
            }
            if self.answer(cx, asked).await? == Put::NoAnswer {
                return Ok(Corrections(all));
            }
        }
    }

    /// Finds the control among those above `below`, to ask it: one request, whose failure
    /// leaves it with no node.
    async fn find_above(&mut self, cx: &mut Cx, below: &NodeRef) -> Result<(), Left> {
        let mut plan = Plan::new();
        let walk = plan.add(Ancestors::<ParentRead> {
            start: Subject::from(below),
            up: UpBy::Container,
            include_start: false,
            stop: WalkStop {
                before: Vec::new(),
                at: None,
                most: None,
            },
            set: PhantomData,
        });
        let walked = match cx.ask(below, plan).await {
            Ok(mut got) => got.get(walk),
            Err(why) => {
                cx.note(Decision::RulesUnjudged(why));
                return if why == Unanswered::Left {
                    Err(Left)
                } else {
                    Ok(())
                };
            }
        };
        let own = self.table.identity(self.own).cloned().flatten();
        let mut nodes = walked.into_iter().flat_map(|walked| walked.nodes);
        let found = nodes.find(|found| Identity::same(found.identity.as_ref(), own.as_ref()));
        if let Some(found) = found {
            self.asking = Asking::Of {
                own: found.node.clone(),
                others: BTreeMap::new(),
            };
            self.meet(self.own, found.node);
        }
        Ok(())
    }
}
