//! The read of a focus and its ancestry, before it is committed.

use std::marker::PhantomData;

use verbatim_model::window::Same;
use verbatim_protocol::peer::batch::Subject;
use verbatim_protocol::peer::plan::Handle;
use verbatim_protocol::peer::step::{
    Ancestors, CrossingWalkAnswer, Found, Read as ReadStep, ReadMsaaNode, ReadNode,
};
use verbatim_protocol::peer::walk::{Steps, UpBy, WalkStop};
use verbatim_protocol::peer::walk_answers::CrossingWalkEnd;
use verbatim_protocol::peer::{
    CoreRef, Failure, MsaaNodeRef, NodeRef, NotRead, PlainWindow, Plan, StepFailed, Unanswered,
    property_set, props,
};

use super::commit::corrected;
use super::last_queued_focus::{MayRepeat, Started, Swapped};
use super::record::{Kept, MOST_ANCESTORS, Walk};
use super::rule_rounds::{lets_repeat, redirected};
use super::{Commit, Instance, NewFocus, Ran, commit_and_run, left_of, pumped_watch};
use crate::features::{EnteredRead, FocusedRead};
use crate::machinery::cx::Cx;
use crate::machinery::jobs::failure::GaveUp;
use crate::machinery::object::UnruledControl;
use crate::machinery::processes::question_subject::Thing;
use crate::machinery::reducer::{ByRule, Decision, Redirection, Ruled, Stayed};

property_set! {
    /// What an MSAA focus's window is asked when no verdict on it stands.
    pub(super) struct ProviderRead, ProviderReadFields { provider: props::UiaProvider }
}

/// The ancestry a walk that read none commits, by its failure, one arm each: the
/// focus's own parent read with no window to go on from, as NVDA's chain goes
/// on to the desktop, commits no ancestors; a due passed ends the job with
/// nothing committed, `None`; anything else is a broken rule, which ends it
/// logged.
pub(super) fn read_no_ancestry<S, N>(
    failed: StepFailed,
) -> Result<Option<CrossingWalkAnswer<S, N>>, GaveUp> {
    match failed {
        StepFailed::NotThere | StepFailed::Failed(Failure::Call(_)) => {
            Ok(Some(CrossingWalkAnswer {
                nodes: Vec::new(),
                end: CrossingWalkEnd::Exhausted,
                probes: Vec::new(),
            }))
        }
        StepFailed::Failed(Failure::PastDue) => Ok(None),
        StepFailed::Failed(Failure::Defect | Failure::NoUnit) | StepFailed::Refused(_) => {
            Err(failed.into())
        }
    }
}

/// A node to commit as the focus, and so whether its commit runs ADR 0003's narrow
/// ordering rule, the committed focus's watch pumped when the walk met it.
#[derive(Debug)]
pub(super) enum ToCommit {
    /// The object of a foreground or a menu start, which keeps the rule.
    Started(MsaaNodeRef, Started),
    /// The object of a focus, or with the focus, which keeps it too.
    Focus(NodeRef),
    /// A focus in the place of this control: it has that one's name and
    /// shortcut to everything that reads it, and its ancestors begin with the content of
    /// that one's window. That one's own parent is not asked, since the answer is wrong
    /// (`NVDAObjects/IAccessible/msOffice.py` 38 to 48).
    InPlace(MsaaNodeRef, Swapped),
    /// That of [`Cx::focus_now`], NVDA's `executeEvent`, which skips the rule.
    Now(NodeRef),
}

impl ToCommit {
    /// Its node.
    fn node(&self) -> NodeRef {
        match self {
            Self::Started(node, _) | Self::InPlace(node, _) => node.clone().into(),
            Self::Focus(node) | Self::Now(node) => node.clone(),
        }
    }

    /// The control that it is in the place of, if it is in one's.
    const fn in_place(&self) -> Option<&Swapped> {
        match self {
            Self::InPlace(_, swapped) => Some(swapped),
            Self::Started(..) | Self::Focus(_) | Self::Now(_) => None,
        }
    }

    /// Whether its commit runs the ordering rule.
    const fn is_narrow(&self) -> bool {
        match self {
            Self::Started(..) | Self::Focus(_) | Self::InPlace(..) => true,
            Self::Now(_) => false,
        }
    }
}

/// The read of the focus itself in the request of [`read_and_commit`].
enum Asked {
    Started(Handle<ReadMsaaNode<FocusedRead>>, Started),
    Focus(Handle<ReadNode<FocusedRead>>),
}

/// Reads the node of `focus` and its ancestors up to the ancestry held, and
/// commits it, as
/// NVDA's `doPreGainFocus` reads the focus's ancestors as the event runs
/// (`eventHandler.py` 386, `api.py` 80 to 150): read again when another
/// commit replaced that ancestry during the read or the watch's pump. One on the
/// control of the committed focus, queued as `may_repeat`, that reads the same ends here,
/// neither committed nor said ([`Focus::repeated`](super::Focus::repeated)), unless a
/// rule lets it repeat.
pub(super) async fn read_and_commit(
    cx: &mut Cx,
    (instance, focus): (Instance, ToCommit),
    may_repeat: MayRepeat,
) -> Result<(), GaveUp> {
    // Whether this commit tried ran the committed focus's waiting watch
    // items: once per commit tried, as in `gain_element`.
    let mut pumped = false;
    loop {
        let Some(commit) = read(cx, instance, &focus).await? else {
            return Ok(());
        };
        let focused = Redirected::of(cx, commit).await?;
        if let Some(last) = focused.on_control_of(cx, may_repeat).await?
            && focused.repeats(cx, instance, last).await?
        {
            if let Some((by, came)) = focused.handed.by_rule() {
                cx.note(Decision::ByRule(by, Ruled::Redirected(came)));
            }
            cx.note(Decision::Repeat);
            return Ok(());
        }
        if focus.is_narrow() && focused.pump(cx, &mut pumped).await == Pumped::Replaced {
            continue;
        }
        if commit_and_run(cx, focused).await? == Ran::Stale {
            // Another focus was committed: its watch is not the one pumped.
            pumped = false;
            continue;
        }
        return Ok(());
    }
}

/// A focus as it is committed: read, and given by the rules to the control that they say
/// gets it, whose commit this then is. Only the step that asks the
/// rules makes one, so nothing is committed, or left unsaid, for the control that merely
/// reported the focus. It is made once for each try, so a focus is moved once.
pub(super) struct Redirected {
    commit: Commit,
    handed: Handed,
}

/// Whether a rule gave a focus to another control.
enum Handed {
    /// None does.
    No,
    /// This one does, and the focus stayed all the same, for this.
    Stayed(ByRule, Stayed),
    /// This one did: the commit is of the control that got it.
    Went {
        by: ByRule,
        /// The one that reported it.
        reporter: Box<NewFocus>,
    },
}

impl Handed {
    /// The rule that gives it to another control, if one does, and what came of that.
    fn by_rule(self) -> Option<(ByRule, Redirection)> {
        match self {
            Self::No => None,
            Self::Stayed(by, why) => Some((by, Redirection::Stayed(why))),
            Self::Went { by, reporter: _ } => Some((by, Redirection::Went)),
        }
    }
}

impl Redirected {
    /// The focus read as `commit`, or the control that a rule
    /// gives it to, as NVDA executes the event on `focusRedirect` (`eventHandler.py` 329
    /// to 331). It stays where no rule finds one, and where the one found no longer answers
    /// or is not known to be in the same program.
    ///
    /// # Errors
    ///
    /// That the user left the program, which stopped answering.
    pub(super) async fn of(cx: &mut Cx, commit: Commit) -> Result<Self, GaveUp> {
        let Some(target) = redirected(cx, &commit.focus).await? else {
            return Ok(Self {
                commit,
                handed: Handed::No,
            });
        };
        let to = ToCommit::Focus(target.node);
        let process = |of: &Commit| of.focus.control().window().process;
        let why = match read(cx, commit.instance, &to).await {
            Ok(Some(went)) => match process(&went).same_process(process(&commit)) {
                Same::Yes => {
                    let focus = went.focus.for_reporter(&commit.focus);
                    return Ok(Self {
                        commit: Commit { focus, ..went },
                        handed: Handed::Went {
                            by: target.by,
                            reporter: Box::new(commit.focus),
                        },
                    });
                }
                Same::No => Stayed::OtherProgram,
                Same::Unknown => Stayed::ProgramUnread,
            },
            Ok(None) => Stayed::TimeUsedUp,
            Err(why) if why == Unanswered::Left.into() => return Err(why),
            Err(why) => Stayed::Unread(why),
        };
        Ok(Self {
            commit,
            handed: Handed::Stayed(target.by, why),
        })
    }

    /// The focus of `may_repeat`, if this one is on the control of that one. The ids
    /// that its event named say so of the control that reported it. One that a rule
    /// handed it on to has no event's ids, so its reader is asked, by NVDA's `==`,
    /// whether it is the committed focus.
    ///
    /// # Errors
    ///
    /// That the user left the program, which stopped answering.
    async fn on_control_of(
        &self,
        cx: &mut Cx,
        may_repeat: MayRepeat,
    ) -> Result<Option<Instance>, GaveUp> {
        let went = matches!(self.handed, Handed::Went { .. });
        let last = match may_repeat {
            MayRepeat::Item(last) if !went => return Ok(Some(last)),
            MayRepeat::Item(last) | MayRepeat::Other(last) if went => last,
            MayRepeat::Nothing | MayRepeat::Allowed | MayRepeat::Item(_) | MayRepeat::Other(_) => {
                return Ok(None);
            }
        };
        let known = cx.read_for(|core, last| core.focus.known_as(*last), last);
        let Some((node, known)) = self.commit.focus.node().zip(known) else {
            return Ok(None);
        };
        let is_it = Ancestors::<()> {
            start: Subject::from(node),
            up: UpBy::Container,
            include_start: true,
            stop: WalkStop {
                before: vec![known],
                at: None,
                most: Some(Steps::of::<1>()),
            },
            set: PhantomData,
        };
        match cx.ask(node, is_it).await {
            Ok(walk) => Ok(matches!(walk.end, CrossingWalkEnd::Before(_)).then_some(last)),
            Err(why @ NotRead::Unanswered(Unanswered::Left)) => Err(why.into()),
            Err(NotRead::Unanswered(_) | NotRead::Step(_)) => Ok(None),
        }
    }

    /// Whether it says nothing that `last`, the committed focus on the same control, did
    /// not, and so that one stands for it, as `instance`. A rule on the control that
    /// reported it or on the one that it goes to may let it be said again. The rules are
    /// asked only of a focus that would go unsaid, so that no other pays for them.
    ///
    /// # Errors
    ///
    /// That the user left the program, which stopped answering.
    async fn repeats(
        &self,
        cx: &mut Cx,
        instance: Instance,
        last: Instance,
    ) -> Result<bool, GaveUp> {
        let new = &self.commit.focus;
        if !cx.with(false, |shared| {
            shared.core.focus.is_repeated(last, new.control())
        }) {
            return Ok(false);
        }
        let reporter = match &self.handed {
            Handed::Went { by: _, reporter } => Some(&**reporter),
            Handed::No | Handed::Stayed(..) => None,
        };
        for focus in reporter.into_iter().chain([new]) {
            if let Some(by) = lets_repeat(cx, focus).await? {
                cx.note(Decision::ByRule(by, Ruled::Repeats));
                return Ok(false);
            }
        }
        // Judged once more, since a rule may have asked, and waited.
        Ok(cx.with(true, |shared| {
            shared.core.focus.repeated(last, (instance, new.control()))
        }))
    }

    /// Runs the committed focus's waiting changes if this one is inside it, once for
    /// each commit tried: the narrow ordering rule (ADR 0003).
    pub(super) async fn pump(&self, cx: &mut Cx, pumped: &mut bool) -> Pumped {
        pump(cx, self.commit.met, pumped).await
    }

    /// Its commit, each control's kind chosen by its parent, and what a rule did with it, to
    /// be logged once it is committed.
    pub(super) fn corrected(self, cx: &Cx) -> (Commit, Option<(ByRule, Redirection)>) {
        (corrected(cx, self.commit), self.handed.by_rule())
    }
}

/// Whether the ancestry that a focus was read against is the one held still, once the
/// committed focus's waiting changes have run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pumped {
    Held,
    /// Another focus was committed, so it is read again.
    Replaced,
}

/// [`Redirected::pump`] of a focus whose walk met the place `met` of the ancestry held.
pub(super) async fn pump(cx: &mut Cx, met: Option<usize>, pumped: &mut bool) -> Pumped {
    if !*pumped
        && met == Some(0)
        && let Some(mark) = cx.read(pumped_watch)
    {
        *pumped = true;
        cx.run_watch_pending(mark.pump()).await;
        if !cx.still(&mark) {
            return Pumped::Replaced;
        }
    }
    Pumped::Held
}

/// Reads the node of `focus` and its ancestors, up to the ancestry held, as the commit of
/// it; `None` when the job's due has passed.
async fn read(cx: &mut Cx, instance: Instance, focus: &ToCommit) -> Result<Option<Commit>, GaveUp> {
    let (node, in_place) = (focus.node(), focus.in_place());
    let held = cx.read(|core| core.focus.held());
    let mut plan = Plan::new();
    let read = match focus {
        ToCommit::Started(node, by) => {
            let read = plan.add(ReadMsaaNode::of(Subject::from(node)));
            Asked::Started(read, *by)
        }
        ToCommit::Focus(_) | ToCommit::InPlace(..) | ToCommit::Now(_) => {
            Asked::Focus(plan.add(ReadStep::of(Subject::from(&node)).with_node()))
        }
    };
    let ancestry = plan.add(Ancestors::<EnteredRead> {
        start: in_place.map_or_else(
            || Subject::from(&node),
            |of| Subject::<MsaaNodeRef>::window(of.window).into(),
        ),
        up: UpBy::Container,
        include_start: in_place.is_some(),
        stop: held.stop(MOST_ANCESTORS),
        set: PhantomData,
    });
    let mut got = cx.ask(&node, plan).await?;
    let new = match read {
        Asked::Started(read, by) => NewFocus::started(made(got.get(read)?)?, by, cx),
        Asked::Focus(read) => {
            let mut found = made(got.get(read)?)?;
            if let Some(of) = in_place {
                let name = of.read.name().map(Option::<&_>::cloned);
                let shortcut = of.read.shortcut().map(Option::<&_>::cloned);
                found.read = found.read.called(name, shortcut);
            }
            NewFocus::focus(found, cx)
        }
    };
    let ancestry = match got.get(ancestry) {
        Ok(ancestry) => ancestry,
        Err(failed) => match read_no_ancestry(failed)? {
            Some(ancestry) => ancestry,
            None => return Ok(None),
        },
    };
    let mut end = ancestry.end;
    let walked = ancestry.nodes.into_iter().map(|found| {
        let node = Kept::Node(found.node.clone());
        (UnruledControl::of(found, cx), node)
    });
    let mut walked: Vec<_> = walked.collect();
    // A plain focus below another window is only a hung window's, read by
    // `with_focus::object_with_focus`.
    // TODO(port): go on so from a hung window met above any other focus.
    if matches!(node, NodeRef::Window(_)) {
        end = match plain_above(cx, &held, &mut walked, end).await? {
            Some(end) => end,
            None => return Ok(None),
        };
    }
    let met = held.held.met(end)?;
    Ok(Some(Commit {
        instance,
        focus: new,
        walked,
        met,
        end,
        held: held.held,
    }))
}

/// `found`, if NVDA would have made an object of what was read.
fn made<N>(found: Found<FocusedRead, N>) -> Result<Found<FocusedRead, N>, GaveUp> {
    match found.read.unmade() {
        Some(why) => Err(why.into()),
        None => Ok(found),
    }
}

/// Goes on with a plain window's walk, which ended at `end`, adding the
/// windows above to `walked`, each read as NVDA's plain `Window` by the
/// listener's plain worker, as `Window._get_parent` makes each hung one
/// (`NVDAObjects/window/__init__.py` 287 to 293), up to a plain window held,
/// which the worker finds by its handle: where the walk ends then, or
/// `None` when the job's due has passed. One whose own thread answers is read
/// plain too, where NVDA reads it through its API (`docs/parity/focus-events.md`,
/// "Reads of the focus NVDA makes itself").
async fn plain_above(
    cx: &mut Cx,
    held: &Walk,
    walked: &mut Vec<(UnruledControl, Kept)>,
    mut end: CrossingWalkEnd,
) -> Result<Option<CrossingWalkEnd>, GaveUp> {
    while let CrossingWalkEnd::PlainFrom(window) = end {
        let Some(left) = left_of(MOST_ANCESTORS, walked.len()) else {
            return Ok(Some(CrossingWalkEnd::Most));
        };
        let window = || Subject::<CoreRef<PlainWindow>>::plain(window);
        let mut plan = Plan::new();
        let read = plan.add(ReadStep::<EnteredRead>::of(window()).with_node());
        let above = plan.add(Ancestors::<EnteredRead> {
            start: window().into(),
            up: UpBy::Container,
            include_start: false,
            stop: held.stop(left),
            set: PhantomData,
        });
        let mut got = cx.ask(Thing::plain(), plan).await?;
        let both = match got.get(read) {
            Ok(found) => got.get(above).map(|above| (found, above.end)),
            Err(failed) => Err(failed),
        };
        end = match both {
            Ok((found, above)) => {
                let node = Kept::Node(found.node.clone());
                walked.push((UnruledControl::of(found, cx), node));
                above
            }
            // A window gone since ends the chain, as a parent not read does.
            Err(failed) => match read_no_ancestry::<EnteredRead, NodeRef>(failed)? {
                Some(none) => none.end,
                None => return Ok(None),
            },
        };
    }
    Ok(Some(end))
}
