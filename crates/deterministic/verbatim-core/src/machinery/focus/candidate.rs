//! The object a focus event is about, by the API its window is read with.

use std::marker::PhantomData;

use verbatim_model::objects::MsaaIds;
use verbatim_model::{Backend, Role, State};
use verbatim_protocol::peer::batch::{Redirect, Subject};
use verbatim_protocol::peer::plan::of_msaa_event;
use verbatim_protocol::peer::step::{Ancestors, Found, Read as ReadStep};
use verbatim_protocol::peer::walk::{UpBy, WalkStop};
use verbatim_protocol::peer::walk_answers::CrossingWalkEnd;
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{Matcher, MsaaNodeRef, NodeRef, NotRead, Unanswered};
use verbatim_rule_types::MsaaKind;

use super::instance::Instance;
use super::reading::{NarrowRule, ProviderRead, read_and_commit};
use super::record::MOST_ANCESTORS;
use crate::features::CandidateRead;
use crate::machinery::cx::Cx;
use crate::machinery::failure::{GaveUp, OrEmpty as _};
use crate::machinery::gate::InWindow;
use crate::machinery::queue::last_focus::{CaretTarget, JoinRule, QueuedObject};
use crate::machinery::reducer::{Decision, Refusal};
use crate::machinery::rules::Generation;
use crate::machinery::rules::rounds::{Rounds, Tried, msaa};
use crate::machinery::thing::Thing;

/// Which of `processFocusNVDAEvent`'s tests a candidate takes: an MSAA
/// focus's, or none, as a foreground and a menu start queue with neither
/// (`IAccessibleHandler/__init__.py` 762 to 783, 893, 973).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::machinery) enum Tests {
    Focus,
    Forced,
    /// A menu start's: its object must be a menu (`processMenuStartWinEvent`,
    /// 963 to 965).
    MenuStart,
}

/// What became of a candidate the drain tried.
#[derive(Debug)]
pub(in crate::machinery) enum Candidate {
    /// Valid, and to be queued as the focus by this rule: its node alone, its
    /// ancestors read at its job's turn.
    Valid(JoinRule, NodeRef, QueuedObject),
    /// Valid, the last queued focus again: nothing is queued.
    Repeat,
    /// Not valid, so.
    Refused(Refusal),
    /// Not valid by a rule on its object, which this line names
    /// ([`Refusal::RuleByObject`]).
    RefusedBy(Box<Decision>),
}

impl Tests {
    /// The event whose candidate takes them.
    const fn kind(self) -> MsaaKind {
        match self {
            Self::Focus => MsaaKind::Focus,
            Self::Forced => MsaaKind::Foreground,
            Self::MenuStart => MsaaKind::MenuStart,
        }
    }
}

/// Tries the MSAA object `ids` names as the focus, in its window `window` that
/// `about` asks in, by NVDA's calls (`processFocusWinEvent` from 736,
/// `processFocusNVDAEvent` 762 to 783): the object made only outside a UI
/// Automation window (`winEventToNVDAEvent` 576 to 582), the list redirect for
/// a focus's, the repeat of the last queued focus and
/// `shouldAllowIAccessibleFocusEvent`, as `tests` says, with the rules that wait
/// for the object: a refusal before the repeat, as the event it refuses never
/// happened, what lets it repeat, and what trusts it in place of the walk. Only what those
/// judgements read is read, the object with no walk, so the last queued focus
/// is written as soon as the object is identified.
/// Each read is a machinery read, kept out of the running job's reads.
pub(in crate::machinery) async fn candidate(
    cx: &mut Cx,
    (ids, window, about): (MsaaIds, &WindowFacts, Thing),
    rules: &Generation,
    tests: Tests,
    redirect: Redirect,
) -> Candidate {
    match window_api(cx, &about, window, rules).await {
        Ok(Backend::Uia) => return Candidate::Refused(Refusal::UiaWindow),
        Ok(Backend::Msaa) => {}
        Err(why) => return Candidate::Refused(Refusal::Unread(why)),
    }
    let asked = of_msaa_event::<CandidateRead>(ids, redirect);
    let object = match cx.ask_prepared(about.clone(), asked).await {
        Ok(object) => object,
        Err(why) => return Candidate::Refused(Refusal::Unread(why)),
    };
    let role = object.read.role().or_empty().copied();
    if tests == Tests::MenuStart && role != Some(Role::Menu) {
        return Candidate::Refused(Refusal::NotMenu);
    }
    let tried = Tried {
        happened: Some(msaa(tests.kind(), ids.object, ids.child)),
        window: InWindow::Of(window),
        program: about.program_name(),
    };
    let mut rounds = Rounds::of(cx, rules, tried, &object);
    if let Some(rule) = rounds.refused(cx).await {
        return Candidate::RefusedBy(Box::new(rule));
    }
    let rule = match tests {
        Tests::Focus => match unforced(cx, &object, &mut rounds).await {
            Ok(rule) => rule,
            Err(Unforced::Repeat) => return Candidate::Repeat,
            Err(Unforced::NotFocused) => return Candidate::Refused(Refusal::NotFocused),
        },
        Tests::Forced => JoinRule::Foreground(ids),
        Tests::MenuStart => JoinRule::Unjudged,
    };
    let queued = QueuedObject::of(
        &object,
        window.root.handle,
        CaretTarget::of_object(&object.node),
    );
    Candidate::Valid(rule, object.node, queued)
}

/// Why an MSAA focus queued with no force is not queued.
pub(in crate::machinery) enum Unforced {
    /// It repeats the last queued focus.
    Repeat,
    /// Neither it nor an ancestor is focused.
    NotFocused,
}

/// NVDA's tests of an MSAA focus queued with no force
/// (`processFocusNVDAEvent`, `IAccessibleHandler/__init__.py` 767 to 772):
/// the repeat of the last queued focus, then
/// `shouldAllowIAccessibleFocusEvent` (`NVDAObjects/IAccessible/__init__.py`
/// 874 to 892): the object's own states, then, when it is not focused, its
/// ancestors' read live to the first focused one; a walk that failed finds
/// none, as NVDA's loop ends with no focused object. A rule that trusts the focus
/// is asked for one that does not say it is focused, and saves the walk, as NVDA's
/// override of the test does.
///
/// A rule that lets the focus repeat is asked for one alone that is a repeat by its
/// ids, or that its turn may find one by what it reads as. The answer is
/// the rule it joins by: one let in is judged no more, so that its turn does not
/// drop it either.
pub(in crate::machinery) async fn unforced(
    cx: &mut Cx,
    object: &Found<CandidateRead>,
    rounds: &mut Rounds<'_>,
) -> Result<JoinRule, Unforced> {
    let identity = object.identity.as_ref();
    let is_repeat = cx.with(false, |shared| {
        let core = &shared.core;
        core.queue.last_focus.repeated_by(identity, &core.focus)
    });
    if is_repeat && !rounds.lets_repeat(cx).await {
        return Err(Unforced::Repeat);
    }
    let focused = object
        .read
        .states()
        .or_empty()
        .is_some_and(|states| states.contains(State::Focused));
    // A walk that gave up shows no focused ancestor.
    let allowed = focused
        || rounds.trusted(cx).await
        || match rounds.is_below_focused() {
            Some(is_below) => is_below,
            None => focused_above(cx, &object.node)
                .await
                .is_ok_and(|above| above),
        };
    if !allowed {
        return Err(Unforced::NotFocused);
    }
    if is_repeat {
        return Ok(JoinRule::Unjudged);
    }
    // Asked last, so that no other focus joins between a "no" here and this one's
    // join, which asks the same.
    let may_repeat = cx.with(false, |shared| shared.may_repeat_item(identity));
    Ok(if may_repeat && rounds.lets_repeat(cx).await {
        JoinRule::Unjudged
    } else {
        JoinRule::MsaaFocus
    })
}

/// The API that reads the window whose facts are `window`, as NVDA's
/// `isUIAWindow` judges it (`IAccessibleHandler/__init__.py` 577): by the
/// rules `rules`, else by the verdict standing, else by its probe, asked of the
/// program `about` names.
pub(in crate::machinery) async fn window_api(
    cx: &mut Cx,
    about: &Thing,
    window: &WindowFacts,
    rules: &Generation,
) -> Result<Backend, NotRead> {
    let handle = window.window.handle;
    let api = rules
        .on(about.program_name())
        .backend(window)
        .or_else(|| cx.with(false, |shared| shared.core.verdict_on(handle)));
    if let Some(api) = api {
        return Ok(api);
    }
    // The probe is the window's own fact, read by its handle with no MSAA
    // object, as NVDA's `isUIAWindow` reads it: the request asks nothing that
    // needs one (`identity_asked` in the protocol's `step.rs`). The outpost answers it for
    // every window and fails the read of one gone: an answer without it is
    // malformed. A probe that timed out answers "no provider", as NVDA's
    // cancelled check does (`docs/parity/backends.md`, "The UIA provider
    // probe").
    let subject = Subject::<MsaaNodeRef>::window(handle);
    let read = cx
        .ask(about.clone(), ReadStep::<ProviderRead>::of(subject))
        .await?;
    let Ok(Some(&probe)) = read.provider() else {
        return Err(NotRead::Unanswered(Unanswered::Malformed));
    };
    // The reducer wrote it as the answer arrived; the caller is judged by
    // its own probe, as NVDA's check answers its own.
    Ok(probe.answer.backend())
}

/// The focus job of an object a path drew, NVDA's `gainFocus` on it: read
/// with its ancestors and committed at its turn, under ADR 0003's narrow
/// ordering rule, unless it repeats the committed focus queued as
/// `may_repeat`.
pub(super) async fn gain_drawn(
    cx: &mut Cx,
    (instance, node): (Instance, NodeRef),
    may_repeat: Option<Instance>,
) -> Result<(), GaveUp> {
    read_and_commit(cx, (instance, node), may_repeat, NarrowRule::Kept).await
}

/// Whether an ancestor of `node` is focused, its states read live up to the
/// first that is, as `shouldAllowIAccessibleFocusEvent` walks its parents,
/// by `parent` and not `container`
/// (`NVDAObjects/IAccessible/__init__.py` 874 to 892). NVDA's walk has no
/// limit; this one ends where a focus's ancestry does, at the most nodes its
/// request names, the focus ancestry's 99, NVDA's limit.
async fn focused_above(cx: &mut Cx, node: &NodeRef) -> Result<bool, GaveUp> {
    let walk = parents_of::<()>(node, Some(Matcher::HasState(State::Focused)));
    let ancestry = cx.ask(node, walk).await?;
    Ok(ancestry.end == CrossingWalkEnd::Matched)
}

/// The walk up from `node` by `parent`, to the first that holds `at` or to the most
/// that a focus's ancestry has, for the focused-state test and for the rules that
/// stand beside it.
pub(in crate::machinery) fn parents_of<S>(node: &NodeRef, at: Option<Matcher>) -> Ancestors<S> {
    Ancestors {
        start: Subject::from(node),
        up: UpBy::Parent,
        include_start: false,
        stop: WalkStop {
            before: Vec::new(),
            at,
            most: Some(MOST_ANCESTORS),
        },
        set: PhantomData,
    }
}
