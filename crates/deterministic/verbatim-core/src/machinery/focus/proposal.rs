//! One focus, from when it joins Core's queue, or a handler executes it, to its one
//! ending.
//!
//! Only a [`Proposal`]'s way to its ending makes a [`Redirected`], and only that gives the
//! [`FromProposal`] that `Shared::commit_focus` takes, so that no other job commits a focus.
//! Two ways round it stay open to the files of `focus`, since Rust lets a module name only
//! those around it as its users: `Focus::commit`, the record's own write, and
//! `LastQueuedFocus::gave_up`, which only [`Proposal::settle`] calls.

use std::convert::Infallible;
use std::marker::PhantomData;
use std::sync::Arc;

use verbatim_model::window::Same;
use verbatim_protocol::peer::batch::{Known, Subject};
use verbatim_protocol::peer::step::Ancestors;
use verbatim_protocol::peer::walk::{Steps, UpBy, WalkStop};
use verbatim_protocol::peer::walk_answers::CrossingWalkEnd;
use verbatim_protocol::peer::{
    CoreRef, EventKind, MsaaNodeRef, NodeRef, NodeWindow, NotRead, Token, UiaFocusTell, Unanswered,
};

use super::commit::{Commit, Committed, NewFocus, corrected};
use super::gaining::commit_and_run;
use super::last_queued_focus::{FoundBy, MayRepeat, Started};
use super::reading::{ToRead, heard, read};
use super::rule_rounds::{lets_repeat, redirected};
use super::{Instance, pumped_watch};
use crate::machinery::commands_and_events::event::{Event, EventElement};
use crate::machinery::cx::Cx;
use crate::machinery::jobs::failure::GaveUp;
use crate::machinery::object::Control;
use crate::machinery::processes::question_subject::window_of;
use crate::machinery::reducer::started::{About, place_of_node};
use crate::machinery::reducer::{ByRule, Decision, Redirection, Ruled, Stayed};
use crate::machinery::settings_apps_and_rules::rules::Generation;

/// One focus proposed.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct Proposal {
    instance: Instance,
    of: Proposed,
}

/// What a focus proposed is, by how Core came to it. The object of any but the first is a
/// node, read with its ancestors at the job's turn, as `doPreGainFocus` reads them
/// (`eventHandler.py` 386).
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(super) enum Proposed {
    /// A UI Automation focus.
    Told(Box<Event<EventElement>>),
    /// The object of a foreground or a menu start, queued as NVDA queues `gainFocus`
    /// on an object it built.
    Started(
        #[serde(with = "crate::machinery::saved::held")] MsaaNodeRef,
        Started,
    ),
    /// An MSAA focus, with how it was found and the focus it may repeat.
    Msaa(
        #[serde(with = "crate::machinery::saved::held")] MsaaNodeRef,
        FoundBy,
        MayRepeat,
    ),
    /// The object with the focus, which no event named, or the one that a handler
    /// executes a focus on.
    Found(#[serde(with = "crate::machinery::saved::held")] NodeRef),
}

/// What a proposal that did not give up came to. Each is the committed focus now, unless a
/// focus executed inside its events replaced it. `R` is what a repeat comes to,
/// [`Infallible`] for a focus that is compared with none.
pub(super) enum Settled<R> {
    /// It was committed, and its events ran.
    Committed(Committed),
    /// It was committed and nothing was said of it, since a read that its announcement
    /// needs had no answer, as that of its text.
    // TODO(port): the recovery from hung programs says it once its program answers.
    Unsaid(Committed),
    /// It is on the control of the committed focus and reads the same, so that one stands
    /// for it.
    Repeats(R),
}

impl Proposed {
    /// The focus of `tell`, a UI Automation focus on the element of `token` that the
    /// listener judged by `rules`.
    pub(super) fn told(
        (tell, rules): (UiaFocusTell, Arc<Generation>),
        token: CoreRef<Token>,
    ) -> Self {
        let element = EventElement::new(token, Some(tell.element.identity()));
        Self::Told(Box::new(Event::of_focus(tell, element, rules)))
    }

    /// The focus that it may repeat.
    const fn may_repeat(&self) -> MayRepeat {
        match self {
            Self::Msaa(_, _, may_repeat) => *may_repeat,
            Self::Told(_) | Self::Started(..) | Self::Found(_) => MayRepeat::Nothing,
        }
    }

    /// It and its ancestors up to the ancestry held, read as the commit of `instance`.
    /// `None` when another commit replaced that ancestry meanwhile. With it, the nodes of
    /// that ancestry to hold until the commit is over, which only [`heard`] gives: those
    /// of a UI Automation focus are held so long only because the recordings have when each
    /// node was let go, and those made before have it then.
    async fn read(
        &self,
        cx: &mut Cx,
        instance: Instance,
        pump: &mut Pump,
    ) -> Result<Option<(Commit, Vec<Known>)>, GaveUp> {
        let node = match self {
            Self::Told(event) => return heard(cx, instance, event, pump).await,
            Self::Started(node, by) => ToRead::Started(node, *by),
            Self::Msaa(node, FoundBy::InPlace(swapped), _) => ToRead::InPlace(node, swapped),
            Self::Msaa(node, FoundBy::Event | FoundBy::AfterMenu, _) => {
                ToRead::Focus(node.clone().into())
            }
            Self::Found(node) => ToRead::Focus(node.clone()),
        };
        let commit = read(cx, instance, node).await?;
        Ok(Some((commit, Vec::new())))
    }
}

impl Proposal {
    /// A proposal of `of`, queued or executed as `instance`.
    pub(super) const fn new(instance: Instance, of: Proposed) -> Self {
        Self { instance, of }
    }

    /// What it is queued as.
    pub(super) const fn instance(&self) -> Instance {
        self.instance
    }

    /// Whether an event told it, rather than Core finding it.
    pub(super) const fn is_told(&self) -> bool {
        match &self.of {
            Proposed::Told(_)
            | Proposed::Started(..)
            | Proposed::Msaa(_, FoundBy::Event | FoundBy::InPlace(_), _) => true,
            Proposed::Msaa(_, FoundBy::AfterMenu, _) | Proposed::Found(_) => false,
        }
    }

    /// The window of the focus or foreground event that told it, where one did
    /// and named one.
    pub(super) fn told_in(&self) -> Option<NodeWindow> {
        match &self.of {
            Proposed::Told(event) => window_of(event.window(), event.program()),
            Proposed::Msaa(node, FoundBy::Event | FoundBy::InPlace(_), _)
            | Proposed::Started(node, Started::Foreground) => node.object().window().cloned(),
            Proposed::Msaa(_, FoundBy::AfterMenu, _)
            | Proposed::Started(_, Started::Menu(_))
            | Proposed::Found(_) => None,
        }
    }

    /// What its job is about.
    pub(super) fn about(&self) -> About {
        let (event, node) = match &self.of {
            Proposed::Told(event) => return About::event(event),
            Proposed::Started(node, by) => (Some(by.event()), &node.clone().into()),
            Proposed::Msaa(node, FoundBy::Event | FoundBy::InPlace(_), _) => {
                (Some(EventKind::MsaaFocus), &node.clone().into())
            }
            Proposed::Msaa(node, FoundBy::AfterMenu, _) => (None, &node.clone().into()),
            Proposed::Found(node) => (None, node),
        };
        About {
            event,
            place: place_of_node(node),
        }
    }

    /// Runs it at its turn in the queue.
    pub(super) async fn run(self, mut cx: Cx) -> Result<(), GaveUp> {
        match self.settle(&mut cx, Pump::Due, Some(())).await? {
            Settled::Committed(_) | Settled::Unsaid(_) | Settled::Repeats(()) => Ok(()),
        }
    }

    /// Proposes `node` and runs it now, as [`Cx::focus_now`] does: it joins no queue, so
    /// the last queued focus stays, and the committed focus's waiting changes are not run.
    /// It is committed whatever it repeats.
    pub(super) async fn execute(cx: &mut Cx, node: NodeRef) -> Result<Settled<Infallible>, GaveUp> {
        let proposal = cx.with(false, |shared| {
            Self::new(shared.core.new_instance(), Proposed::Found(node))
        });
        proposal.settle(cx, Pump::Skipped, None).await
    }

    /// Its one ending. One that gave up leaves the focus told again to be read, and is no
    /// repeat.
    async fn settle<R: Copy>(
        self,
        cx: &mut Cx,
        pump: Pump,
        repeat: Option<R>,
    ) -> Result<Settled<R>, GaveUp> {
        let settled = self.committed(cx, pump, repeat).await;
        if settled.is_err() {
            cx.with(false, |shared| {
                shared.core.queue.last_focus.gave_up(self.instance);
            });
        }
        settled
    }

    /// Reads it and its ancestors up to the ancestry held, and commits it, as
    /// NVDA's `doPreGainFocus` does as the event runs (`eventHandler.py` 386, `api.py` 80
    /// to 150): read again when another commit replaced that ancestry meanwhile. One that
    /// repeats the committed focus ([`Focus::repeated`](super::Focus::repeated)) is not
    /// committed, unless a rule lets it repeat, and comes to `repeat`; without one it is
    /// not compared.
    async fn committed<R: Copy>(
        &self,
        cx: &mut Cx,
        mut pump: Pump,
        repeat: Option<R>,
    ) -> Result<Settled<R>, GaveUp> {
        loop {
            let Some((commit, _held)) = self.of.read(cx, self.instance, &mut pump).await? else {
                continue;
            };
            let focused = Redirected::of(cx, commit).await?;
            if let Some(repeat) = repeat
                && let Some(last) = focused.on_control_of(cx, self.of.may_repeat()).await?
                && focused.repeats(cx, last).await?
            {
                if let Some((by, came)) = focused.handed.by_rule() {
                    cx.note(Decision::ByRule(by, Ruled::Redirected(came)));
                }
                cx.note(Decision::Repeat);
                return Ok(Settled::Repeats(repeat));
            }
            // The control it went to may be inside where the reporter was not.
            if !pump.run(cx, focused.commit.met).await {
                continue;
            }
            if let Some(settled) = commit_and_run(cx, focused).await? {
                return Ok(settled);
            }
            pump.again();
        }
    }
}

/// Whether the commit tried runs the committed focus's waiting changes first, ADR 0003's
/// narrow ordering rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pump {
    /// It does, once it is known to be inside that focus.
    Due,
    /// It did: once for each commit tried.
    Ran,
    /// It does not, as a focus that a handler executes, which NVDA's `executeEvent` runs
    /// inside the event it is in.
    Skipped,
}

impl Pump {
    /// Runs them if they are due and the focus, whose walk met the place `met` of the
    /// ancestry held, is inside the committed one. Whether that ancestry is held still: if
    /// not, another focus was committed, and this one is read again.
    #[must_use]
    pub(super) async fn run(&mut self, cx: &mut Cx, met: Option<usize>) -> bool {
        if *self == Self::Due
            && met == Some(0)
            && let Some(mark) = cx.read(pumped_watch)
        {
            *self = Self::Ran;
            cx.run_watch_pending(mark.pump()).await;
            return cx.still(&mark);
        }
        true
    }

    /// Another focus was committed: its watch is not the one pumped.
    fn again(&mut self) {
        if *self == Self::Ran {
            *self = Self::Due;
        }
    }
}

/// A focus as it is committed: read, and given by the rules to the control that they say
/// gets it, whose commit this then is. Only the step that asks the rules makes one, so
/// nothing is committed, or left unsaid, for the control that merely reported the focus. It
/// is made once for each try, so a focus is moved once.
pub(super) struct Redirected {
    commit: Commit,
    handed: Handed,
}

/// A proof that a commit is a [`Proposal`]'s: [`Redirected::corrected`] alone makes one.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct FromProposal(());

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
    /// The focus read as `commit`, or the control that a rule gives it to, as NVDA
    /// executes the event on `focusRedirect` (`eventHandler.py` 329 to 331). It stays where
    /// the one found no longer answers or is not known to be in the same program.
    ///
    /// # Errors
    ///
    /// That the user left the program, which stopped answering.
    async fn of(cx: &mut Cx, commit: Commit) -> Result<Self, GaveUp> {
        let Some(target) = redirected(cx, &commit.focus).await? else {
            return Ok(Self {
                commit,
                handed: Handed::No,
            });
        };
        let process = |of: &Commit| of.focus.control().window().process;
        let why = match read(cx, commit.instance, ToRead::Focus(target.node)).await {
            Ok(went) => match process(&went).same_process(process(&commit)) {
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
        let known = cx.read_for(|core, last| core.focus().known_as(*last), last);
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
    /// not, and so that one stands for it, as this one's instance. A rule on the control that
    /// reported it or on the one that it goes to may let it be said again. The rules are
    /// asked only of a focus that would go unsaid, so that no other pays for them.
    ///
    /// # Errors
    ///
    /// That the user left the program, which stopped answering.
    async fn repeats(&self, cx: &mut Cx, last: Instance) -> Result<bool, GaveUp> {
        let (instance, new) = (self.commit.instance, &self.commit.focus);
        if !cx.with(false, |shared| {
            shared.core.focus().is_repeated(last, new.control())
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
            let control: (_, &Control) = (instance, new.control());
            (shared.core.holders).change(|all| all.focus.repeated(&all.controls, last, control))
        }))
    }

    /// Its commit, each control's kind chosen by its parent, and what a rule did with it, to
    /// be logged once it is committed.
    pub(super) fn corrected(
        self,
        cx: &Cx,
    ) -> (Commit, Option<(ByRule, Redirection)>, FromProposal) {
        let commit = corrected(cx, self.commit);
        (commit, self.handed.by_rule(), FromProposal(()))
    }
}

#[cfg(test)]
impl Cx {
    /// Commits `node` as [`Self::focus_now`] does, and says what that came to.
    pub(crate) async fn focus_settles(&mut self, node: NodeRef) -> Result<&'static str, GaveUp> {
        Ok(match Proposal::execute(self, node).await? {
            Settled::Committed(_) => "Committed",
            Settled::Unsaid(_) => "Unsaid",
        })
    }
}
