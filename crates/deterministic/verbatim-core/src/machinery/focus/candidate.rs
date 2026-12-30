//! The object a focus event is about, by the API its window is read with.

use std::marker::PhantomData;

use verbatim_model::objects::{CHILDID_SELF, MsaaIds, objid};
use verbatim_model::{Backend, Role, State, WindowHandle};
use verbatim_protocol::peer::batch::{Redirect, Subject};
use verbatim_protocol::peer::plan::{Plan, of_msaa_event};
use verbatim_protocol::peer::step::{Ancestors, Found, Read as ReadStep};
use verbatim_protocol::peer::walk::{UpBy, WalkStop};
use verbatim_protocol::peer::walk_answers::CrossingWalkEnd;
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{Identity, Matcher, MsaaNodeRef, NodeRef, NotRead, Unanswered};
use verbatim_rule_types::MsaaKind;

use super::instance::Instance;
use super::reading::{NarrowRule, ProviderRead, read_and_commit};
use super::record::MOST_ANCESTORS;
use super::with_focus::client;
use crate::features::CandidateRead;
use crate::machinery::cx::Cx;
use crate::machinery::failure::{GaveUp, OrEmpty as _};
use crate::machinery::gate::InWindow;
use crate::machinery::queue::last_focus::{
    CaretTarget, JoinRule, QueuedObject, Swapped, SwappedRead,
};
use crate::machinery::reducer::{Decision, NoObject, Refusal};
use crate::machinery::rules::Generation;
use crate::machinery::rules::rounds::{Rounds, Tried, msaa};
use crate::machinery::thing::Thing;
use crate::machinery::work::FocusInside;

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
/// happened, what lets it repeat, and what trusts it in place of the walk. A rule may
/// first put the content of a window inside in its place ([`inner_content`]), and
/// then all of these judge that content and not the object. Only what those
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
    let mut rounds = Rounds::of(cx, rules, tried.clone(), &object);
    let inner = match tests {
        Tests::Focus => inner_content(cx, (&object, ids), (rules, tried), &mut rounds).await,
        Tests::Forced | Tests::MenuStart => None,
    };
    if let Some(inner) = inner {
        return inner_judged(cx, inner, rules).await;
    }
    if let Some(rule) = rounds.refused(cx).await {
        return Candidate::RefusedBy(Box::new(rule));
    }
    let rule = match tests {
        Tests::Focus => match unforced(cx, &object, &mut rounds).await {
            Ok(rule) => rule,
            Err(why) => return why.into(),
        },
        Tests::Forced => JoinRule::Foreground(ids),
        Tests::MenuStart => JoinRule::Unjudged,
    };
    valid(rule, object, window)
}

/// `object`, of the window `window`, to be queued by `rule`.
fn valid(rule: JoinRule, object: Found<CandidateRead>, window: &WindowFacts) -> Candidate {
    let caret = CaretTarget::of_object(&object.node);
    let queued = QueuedObject::of(&object, window.root.handle, caret);
    Candidate::Valid(rule, object.node, queued)
}

/// What becomes of the content of a window inside, by the rules `rules` and the tests of
/// a focus on it: with no test of its focused state where it is in the place of a
/// control, which said that it is focused and is its parent in NVDA.
async fn inner_judged(cx: &mut Cx, inner: Inner, rules: &Generation) -> Candidate {
    let (facts, object, swapped) = inner;
    let ids = client(facts.window.handle);
    let tried = Tried {
        happened: Some(msaa(MsaaKind::Focus, ids.object, ids.child)),
        window: InWindow::Of(&facts),
        program: object.window.program.name(),
    };
    let mut rounds = Rounds::of(cx, rules, tried, &object);
    if let Some(rule) = rounds.refused(cx).await {
        return Candidate::RefusedBy(Box::new(rule));
    }
    let rule = match swapped {
        None => unforced(cx, &object, &mut rounds).await,
        Some(swapped) => match unrepeated(cx, &object, &mut rounds).await {
            Ok(()) => Ok(JoinRule::InPlaceOf {
                swapped,
                may_repeat: may_repeat(cx, &object, &mut rounds).await,
            }),
            Err(why) => Err(why),
        },
    };
    match rule {
        Ok(rule) => valid(rule, object, &facts),
        Err(why) => why.into(),
    }
}

/// The window with the keyboard focus, its content and what that takes from the
/// control in whose place it comes, which an item of a list there does not.
type Inner = (Box<WindowFacts>, Found<CandidateRead>, Option<Swapped>);

/// The content of the window with the keyboard focus, if a rule puts it in the place
/// of `object`, NVDA's `SDMChild` (`IAccessibleHandler/__init__.py` 603 to 609,
/// `NVDAObjects/IAccessible/msOffice.py` 67 to 85): `object` says that it is focused,
/// and that window lies inside its own and is not one the rule would match in turn.
///
/// `object` keeps its place where the window goes, hangs or gives no answer before
/// its content is read, as where NVDA makes no object of it. After that the content is
/// the focus, and a window that goes ends it as it does any: its job gives up, with
/// what was taken from `object`.
///
/// `ids` are the event's, by which NVDA says whether a list there has its item with the
/// focus taken instead (747 to 758): a list view of an event on a window's content, or
/// any list of one on child 0. NVDA makes that item anew, so it keeps its own name,
/// shortcut and containers, and its focused state is tested.
async fn inner_content(
    cx: &mut Cx,
    (object, ids): (&Found<CandidateRead>, MsaaIds),
    (rules, tried): (&Generation, Tried<'_>),
    rounds: &mut Rounds<'_>,
) -> Option<Inner> {
    if !says_focused(object) {
        return None;
    }
    let rule = rounds.uses_inner_window(cx).await?;
    let window = object.window.handle;
    let facts = match focus_inside(cx, window).await {
        Ok(facts) => facts?,
        Err(why) => {
            cx.note(Decision::NoObject(why));
            return None;
        }
    };
    let there = Tried {
        window: InWindow::Of(&facts),
        ..tried
    };
    let mut there = Rounds::of(cx, rules, there, object);
    if there.uses_inner_window(cx).await.is_some() {
        return None;
    }
    let class = facts.window.raw.class.name();
    let is_list_view = class.is_some_and(|class| class.contains("SysListView32"));
    let is_redirected = ids.child == CHILDID_SELF || (ids.object == objid::CLIENT && is_list_view);
    let redirect = if is_redirected {
        Redirect::ListChild
    } else {
        Redirect::No
    };
    let content = Subject::<MsaaNodeRef>::event(client(facts.window.handle), redirect);
    let mut plan = Plan::new();
    let content = plan.add(ReadStep::<CandidateRead>::of(content).with_node());
    let taken = plan.add(ReadStep::<SwappedRead>::of(Subject::from(&object.node)));
    let mut got = match cx.ask(&object.node, plan).await {
        Ok(got) => got,
        Err(why) => {
            cx.note(Decision::RulesUnjudged(why));
            return None;
        }
    };
    let (content, taken) = (got.get(content).ok()?, got.get(taken).ok()?);
    cx.note(rule);
    let found = content.identity.as_ref().and_then(Identity::event_ids);
    let is_item = found.is_some_and(|ids| ids.child != CHILDID_SELF);
    let swapped = (!is_item).then_some(Swapped {
        read: taken,
        window,
    });
    Some((facts, content, swapped))
}

/// The facts of the window with the keyboard focus, if it is inside `within`.
async fn focus_inside(
    cx: &mut Cx,
    within: WindowHandle,
) -> Result<Option<Box<WindowFacts>>, NoObject> {
    Ok(cx.blocking(FocusInside(within)).await??)
}

/// Whether `object` says that it is focused.
fn says_focused(object: &Found<CandidateRead>) -> bool {
    let states = object.read.states().or_empty();
    states.is_some_and(|states| states.contains(State::Focused))
}

/// Why an MSAA focus queued with no force is not queued.
pub(in crate::machinery) enum Unforced {
    /// It repeats the last queued focus.
    Repeat,
    /// Neither it nor an ancestor is focused.
    NotFocused,
}

impl From<Unforced> for Candidate {
    fn from(why: Unforced) -> Self {
        match why {
            Unforced::Repeat => Self::Repeat,
            Unforced::NotFocused => Self::Refused(Refusal::NotFocused),
        }
    }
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
    unrepeated(cx, object, rounds).await?;
    // A walk that gave up shows no focused ancestor.
    let allowed = says_focused(object)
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
    Ok(if may_repeat(cx, object, rounds).await {
        JoinRule::MsaaFocus
    } else {
        JoinRule::Unjudged
    })
}

/// Tells of a focus that repeats the last queued one by its ids, if no rule lets it.
async fn unrepeated(
    cx: &mut Cx,
    object: &Found<CandidateRead>,
    rounds: &mut Rounds<'_>,
) -> Result<(), Unforced> {
    let identity = object.identity.as_ref();
    let is_repeat = cx.with(false, |shared| {
        let core = &shared.core;
        core.queue.last_focus.repeated_by(identity, &core.focus)
    });
    if is_repeat && !rounds.lets_repeat(cx).await {
        return Err(Unforced::Repeat);
    }
    Ok(())
}

/// Whether its turn may find the focus a repeat: always, but where it could and a rule
/// lets it.
async fn may_repeat(cx: &mut Cx, object: &Found<CandidateRead>, rounds: &mut Rounds<'_>) -> bool {
    // Asked last, so that no other focus joins between a "no" here and this one's
    // join, which asks the same.
    let identity = object.identity.as_ref();
    let may_repeat = cx.with(false, |shared| shared.may_repeat_item(identity));
    !(may_repeat && rounds.lets_repeat(cx).await)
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
