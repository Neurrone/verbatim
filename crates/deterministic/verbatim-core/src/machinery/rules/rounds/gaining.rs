//! The rules on a focus about to be committed, at its turn: which control gets it instead,
//! and then how much of that one's announcement is left out. The rules in force judge
//! both, by the ids of the control itself, not those of an event on the list around it.
//! The committed focus is still the one before.

use std::sync::Arc;

use verbatim_protocol::peer::{Identity, NodeApi, NodeRef};
use verbatim_rule_matcher::{Answer, Happened, Judge, Redirect, Told};
use verbatim_rule_types::{FocusKind, Text, UiaPlainKind};

use super::super::source::{Does, done_on};
use super::{
    Asking, Brought, Corrections, FocusRounds, Left, Rounds, Wanted, element_told, msaa_found,
    msaa_kind,
};
use crate::machinery::cx::Cx;
use crate::machinery::failure::OrEmpty as _;
use crate::machinery::focus::NewFocus;
use crate::machinery::object::Control;
use crate::machinery::reducer::ByRule;
use crate::machinery::rules::Generation;
use crate::machinery::what::Silence;

/// The control that a rule gives a focus to, another than the one that reported it.
#[derive(Debug)]
pub(in crate::machinery) struct Target {
    pub(in crate::machinery) by: ByRule,
    /// `None` for a control that nothing tells from another.
    pub(in crate::machinery) identity: Option<Identity>,
    pub(in crate::machinery) node: NodeRef,
}

/// The control that gets `focus` in its place; `None` where it stays, as it does while no
/// rule that matches finds one, and where its own node, from which the way to any other
/// begins, was not found.
pub(in crate::machinery) async fn redirected(
    cx: &mut Cx,
    focus: &NewFocus,
) -> Result<Option<Target>, Left> {
    let by = in_force(cx);
    match (focus.node(), Rounds::of_focus(cx, &by, focus)) {
        (Some(_), Some(mut rounds)) => rounds.target(cx).await,
        (None, _) | (_, None) => Ok(None),
    }
}

/// What the rules make of `focus`, the control that the focus goes to, and the rule that
/// leaves out its announcement, with how much it leaves out. A request that the first
/// makes asks for the second too.
///
/// The rules that leave out the more are asked first, since theirs stands where both match.
pub(in crate::machinery) async fn gained(
    cx: &mut Cx,
    focus: &NewFocus,
) -> Result<(Corrections, Option<(ByRule, Silence)>), Left> {
    let by = in_force(cx);
    let Some(mut rounds) = Rounds::of_focus(cx, &by, focus) else {
        return Ok((Corrections::NONE, None));
    };
    let silences = [Silence::Everywhere, Silence::InSpeech];
    let beside = silences.map(Wanted::Silence).into_iter();
    let beside: Vec<_> = beside.flat_map(|wanted| rounds.tried(wanted)).collect();
    let corrections = rounds
        .corrections(cx, focus.control().api(), &beside, None)
        .await?;
    for silence in silences {
        if let Some(by) = rounds.matching(cx, Wanted::Silence(silence)).await? {
            return Ok((corrections, Some((by, silence))));
        }
    }
    Ok((corrections, None))
}

pub(super) fn in_force(cx: &Cx) -> Arc<Generation> {
    cx.with(false, |shared| Arc::clone(shared.core.rules.newest()))
}

impl<'a> Rounds<'a> {
    /// The rules of `by` on `focus`, told what its read gave; `None` for NVDA's plain
    /// window, which no event names.
    fn of_focus(cx: &Cx, by: &'a Generation, focus: &'a NewFocus) -> Option<Self> {
        let node = focus.node().cloned();
        Self::of_control(cx, by, focus.control(), focus.kind(), node)
    }

    /// The same of any control as it was read, at `node`. No event is about one: a rule on
    /// a control names nothing that an event carries, so it is judged as a focus on it.
    pub(super) fn of_control(
        cx: &Cx,
        by: &'a Generation,
        focus: &'a Control,
        kind: FocusKind,
        node: Option<NodeRef>,
    ) -> Option<Self> {
        let api = focus.api();
        let happened = match (api, kind) {
            (NodeApi::Window, _) => return None,
            (NodeApi::Uia, FocusKind::Focus) => Happened::Uia(UiaPlainKind::Focus),
            // An element has the others only from an MSAA object that gave it its focus.
            (NodeApi::Uia, FocusKind::Foreground | FocusKind::MenuStart) => {
                Happened::MsaaToElement(msaa_kind(kind))
            }
            (NodeApi::Msaa | NodeApi::Ia2, _) => {
                let ids = focus.identity.as_ref().and_then(Identity::event_ids);
                msaa_found(msaa_kind(kind), ids)
            }
        };
        let (read, window) = (&focus.read, focus.window());
        let brought = Brought::Read {
            facts: None,
            raw: read.raw_window().or_empty().cloned(),
        };
        let judged = (happened, window.program.name(), brought);
        let about = (focus.identity.clone(), window, node);
        let mut rounds = Rounds::on(cx, by, judged, about);
        rounds.tell_kind(
            read.role().or_empty().copied(),
            read.states().or_empty().copied(),
        );
        for (text, read) in [
            (Text::Name, read.name()),
            (Text::Value, read.value()),
            (Text::Description, read.description()),
        ] {
            let is = match read {
                Err(_) if api == NodeApi::Uia => Some(String::new()),
                read => read.or_empty().cloned(),
            };
            rounds.tell([Told::Text(text, Answer::Is(is))]);
        }
        if let Some(facts) = focus.class.uia() {
            rounds.tell(element_told(facts, focus));
        }
        Some(rounds)
    }

    /// The control that a rule gives the focus to. Where several match, the last in
    /// their order has its way, so each waits for the answers to those after it.
    async fn target(&mut self, cx: &mut Cx) -> Result<Option<Target>, Left> {
        let rules = self.by.event_rules(self.program).filter_map(|on| {
            let rule = &on.rule.rule;
            let redirects = done_on(rule, &self.happened) == Some(Does::Redirects);
            Some((on, Redirect::of(rule).filter(|_| redirects)?))
        });
        let mut rules: Vec<_> = rules.collect();
        rules.reverse();
        for rule in &rules {
            let judged = |judge: &Judge<'_>, own, happened: &Happened, rule: &(_, Redirect<'_>)| {
                judge.redirect(own, rule.1, happened)
            };
            let one = std::slice::from_ref(rule);
            let Some(((on, _), to)) = self.first(cx, one, judged).await? else {
                continue;
            };
            // A path can lead back to where it began: the focus then stays.
            let node = match &self.asking {
                Asking::Of { others, .. } => others.get(&to).cloned(),
                Asking::Failed => None,
            };
            let Some(node) = node else {
                return Ok(None);
            };
            return Ok(Some(Target {
                by: self.by_rule(on.module, &on.rule.id),
                identity: self.table.identity(to).cloned().flatten(),
                node,
            }));
        }
        Ok(None)
    }
}

impl<N> FocusRounds<'_, N> {
    /// The control that a rule gives the focus to in the object's place.
    pub(in crate::machinery) async fn goes_to(
        &mut self,
        cx: &mut Cx,
    ) -> Result<Option<Target>, Left> {
        self.rounds.target(cx).await
    }
}
