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
use verbatim_protocol::peer::{
    EventKind, Identity, Matcher, MsaaNodeRef, NodeRef, NotRead, ReadAs, Unanswered,
};
use verbatim_rule_types::FocusKind;

use super::instance::Instance;
use super::reading::{ProviderRead, ToCommit, read_and_commit};
use super::record::MOST_ANCESTORS;
use super::with_focus::client;
use crate::features::CandidateRead;
use crate::machinery::cx::Cx;
use crate::machinery::failure::{GaveUp, OrEmpty as _};
use crate::machinery::queue::last_focus::{
    CaretTarget, FoundBy, JoinRule, Joining, MsaaFocus, QueuedObject, Swapped, SwappedRead,
};
use crate::machinery::reducer::{ByRule, Decision, NoObject, Refusal};
use crate::machinery::rules::Generation;
use crate::machinery::rules::rounds::{FocusRounds, Tried, Unrefused};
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
    /// Valid, and to be queued as the focus: its node alone, its ancestors read at
    /// its job's turn.
    Valid(Drawn),
    /// Valid, the last queued focus again: nothing is queued.
    Repeat,
    /// Not valid, so.
    Refused(Refusal),
    /// Not valid by this rule on its object.
    RefusedByRule(ByRule),
}

/// A valid candidate.
#[derive(Debug)]
pub(in crate::machinery) enum Drawn {
    /// The object of a foreground or a menu start, joining by this rule.
    Object(JoinRule, NodeRef, QueuedObject),
    /// The object of a focus, or what was read in its place.
    MsaaFocus(MsaaFocus),
}

impl Drawn {
    /// It as it joins, chosen from an event of the kind `event`.
    pub(in crate::machinery) fn joining(self, event: EventKind) -> Joining {
        match self {
            Self::Object(rule, node, object) => Joining::Drawn {
                rule,
                object,
                node,
                event: Some(event),
            },
            Self::MsaaFocus(focus) => Joining::MsaaFocus(focus),
        }
    }
}

impl Tests {
    /// The event whose candidate takes them.
    const fn kind(self) -> FocusKind {
        match self {
            Self::Focus => FocusKind::Focus,
            Self::Forced => FocusKind::Foreground,
            Self::MenuStart => FocusKind::MenuStart,
        }
    }

    /// Whether a list's focused child is read in its place: a focus's alone, as
    /// NVDA's focus handler redirects it.
    const fn redirect(self) -> Redirect {
        match self {
            Self::Focus => Redirect::ListChild,
            Self::Forced | Self::MenuStart => Redirect::No,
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
) -> Candidate {
    match window_api(cx, &about, window, rules).await {
        Ok(Backend::Uia) => return Candidate::Refused(Refusal::UiaWindow),
        Ok(Backend::Msaa) => {}
        Err(why) => return Candidate::Refused(Refusal::Unread(why)),
    }
    let asked = of_msaa_event::<CandidateRead>(ids, tests.redirect());
    let object = match cx.ask_prepared(about.clone(), asked).await {
        Ok(object) => object,
        Err(why) => return Candidate::Refused(Refusal::Unread(why)),
    };
    let role = object.read.role().or_empty().copied();
    if tests == Tests::MenuStart && role != Some(Role::Menu) {
        return Candidate::Refused(Refusal::NotMenu);
    }
    let tried = Tried::msaa(
        tests.kind(),
        Some(ids.event_ids()),
        Some(window),
        about.program_name(),
    );
    let mut rounds = FocusRounds::of(cx, rules, tried, &object);
    let inner = match tests {
        Tests::Focus => inner_content(cx, ids, &mut rounds).await,
        Tests::Forced | Tests::MenuStart => None,
    };
    if let Some((facts, inner)) = inner {
        return inner_judged(cx, (&facts, inner), rules).await;
    }
    let mut let_in = match rounds.refused(cx).await {
        Ok(let_in) => let_in,
        Err(by) => return Candidate::RefusedByRule(by),
    };
    let rule = match tests {
        Tests::Focus => return focus_judged(cx, &mut let_in, window).await,
        Tests::Forced => JoinRule::Foreground(ids),
        Tests::MenuStart => JoinRule::Unjudged,
    };
    let node = let_in.object().node.clone();
    Candidate::Valid(Drawn::Object(rule, node, queued(&let_in, window)))
}

/// What becomes of the object of `let_in`, of the window `window`, that a focus event
/// is about, by the tests of a focus.
async fn focus_judged(cx: &mut Cx, let_in: &mut Unrefused<'_>, window: &WindowFacts) -> Candidate {
    match unforced(cx, let_in).await {
        Ok((node, may_repeat)) => Candidate::Valid(Drawn::MsaaFocus(MsaaFocus {
            object: queued(let_in, window),
            node,
            may_repeat,
            from: FoundBy::Event,
        })),
        Err(why) => why.into(),
    }
}

/// What the object of `let_in`, of the window `window`, is queued as.
fn queued<N: Clone + Into<NodeRef>>(
    let_in: &Unrefused<'_, N>,
    window: &WindowFacts,
) -> QueuedObject {
    let object = let_in.object();
    let caret = CaretTarget::of_object(&object.node.clone().into());
    QueuedObject::of(object, window.root.handle, caret)
}

/// What becomes of the content of a window inside, the one of `facts`, by the rules
/// `rules` and the tests of a focus on it: with no test of its focused state where it is
/// in the place of a control, which said that it is focused and is its parent in NVDA.
async fn inner_judged(
    cx: &mut Cx,
    (facts, inner): (&WindowFacts, Inner),
    rules: &Generation,
) -> Candidate {
    match inner {
        Inner::Item(object) => match inner_refused(cx, (facts, &object), rules).await {
            Ok(mut let_in) => focus_judged(cx, &mut let_in, facts).await,
            Err(by) => Candidate::RefusedByRule(by),
        },
        Inner::InPlace(object, swapped) => {
            let mut let_in = match inner_refused(cx, (facts, &object), rules).await {
                Ok(let_in) => let_in,
                Err(by) => return Candidate::RefusedByRule(by),
            };
            if let Err(why) = unrepeated(cx, &mut let_in).await {
                return why.into();
            }
            let may_repeat = may_repeat(cx, &mut let_in).await;
            Candidate::Valid(Drawn::MsaaFocus(MsaaFocus {
                object: queued(&let_in, facts),
                node: object.node.clone(),
                may_repeat,
                from: FoundBy::InPlace(swapped),
            }))
        }
    }
}

/// `object`, the content of the window inside of `facts`, once no rule refused it.
async fn inner_refused<'a, N: Clone + Into<NodeRef>>(
    cx: &mut Cx,
    (facts, object): (&'a WindowFacts, &'a Found<CandidateRead, N>),
    rules: &'a Generation,
) -> Result<Unrefused<'a, N>, ByRule> {
    let ids = client(facts.window.handle).event_ids();
    let program = object.window.program.name();
    let tried = Tried::msaa(FocusKind::Focus, Some(ids), Some(facts), program);
    FocusRounds::of(cx, rules, tried, object).refused(cx).await
}

/// What the window with the keyboard focus gives in a control's place.
enum Inner {
    /// The item with the focus of a list there, which takes nothing of the control.
    Item(Found<CandidateRead>),
    /// The window's content, with what it takes of the control.
    InPlace(Found<CandidateRead, MsaaNodeRef>, Swapped),
}

/// The window with the keyboard focus and its content, if a rule puts that in the place
/// of the object of `rounds`, NVDA's `SDMChild` (`IAccessibleHandler/__init__.py` 603 to 609,
/// `NVDAObjects/IAccessible/msOffice.py` 67 to 85): the object says that it is
/// focused, and that window lies inside its own and is not one the rule would match in turn.
///
/// The object keeps its place where the window goes, hangs or gives no answer before
/// its content is read, as where NVDA makes no object of it. After that the content is
/// the focus, and a window that goes ends it as it does any: its job gives up, with
/// what was taken from it.
///
/// `ids` are the event's, by which NVDA says whether a list there has its item with the
/// focus taken instead (747 to 758): a list view of an event on a window's content, or
/// any list of one on child 0. NVDA makes that item anew, so it keeps its own name,
/// shortcut and containers, and its focused state is tested.
async fn inner_content(
    cx: &mut Cx,
    ids: MsaaIds,
    rounds: &mut FocusRounds<'_>,
) -> Option<(Box<WindowFacts>, Inner)> {
    let object = rounds.object();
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
    let mut there = rounds.in_window(cx, &facts);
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
    let found = content.identity.as_ref().and_then(Identity::event_ids);
    let is_item = found.is_some_and(|ids| ids.child != CHILDID_SELF);
    let inner = if is_item {
        Inner::Item(content)
    } else {
        let NodeRef::Msaa(node) = content.node else {
            // The read of an MSAA event's object answers no other.
            cx.note(Decision::RulesUnjudged(Unanswered::Malformed));
            return None;
        };
        let content = Found {
            node,
            window: content.window,
            identity: content.identity,
            read: content.read,
        };
        let read = taken;
        Inner::InPlace(content, Swapped { read, window })
    };
    cx.note(Decision::InnerWindowByRule(rule));
    Some((facts, inner))
}

/// The facts of the window with the keyboard focus, if it is inside `within`.
async fn focus_inside(
    cx: &mut Cx,
    within: WindowHandle,
) -> Result<Option<Box<WindowFacts>>, NoObject> {
    Ok(cx.blocking(FocusInside(within)).await??)
}

/// Whether `object` says that it is focused.
fn says_focused<N>(object: &Found<CandidateRead, N>) -> bool {
    let states = object.read.states().or_empty();
    states.is_some_and(|states| states.contains(State::Focused))
}

/// Why an MSAA focus queued with no force is not queued.
pub(in crate::machinery) enum Unforced {
    /// It repeats the last queued focus.
    Repeat,
    /// So: neither it nor an ancestor is focused, or its read answered no MSAA object.
    Refused(Refusal),
}

impl From<Unforced> for Candidate {
    fn from(why: Unforced) -> Self {
        match why {
            Unforced::Repeat => Self::Repeat,
            Unforced::Refused(why) => Self::Refused(why),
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
/// ids, or that its turn may find one by what it reads as. The answer is its node and
/// [`MsaaFocus::may_repeat`].
pub(in crate::machinery) async fn unforced(
    cx: &mut Cx,
    let_in: &mut Unrefused<'_>,
) -> Result<(MsaaNodeRef, bool), Unforced> {
    unrepeated(cx, let_in).await?;
    let object = let_in.object();
    // A walk that gave up shows no focused ancestor.
    let allowed = says_focused(object)
        || let_in.trusted(cx).await
        || match let_in.is_below_focused() {
            Some(is_below) => is_below,
            None => focused_above(cx, &object.node)
                .await
                .is_ok_and(|above| above),
        };
    if !allowed {
        return Err(Unforced::Refused(Refusal::NotFocused));
    }
    let NodeRef::Msaa(node) = &object.node else {
        // The read of an MSAA event's object answers no other.
        let why = NotRead::Unanswered(Unanswered::Malformed);
        return Err(Unforced::Refused(Refusal::Unread(why)));
    };
    Ok((node.clone(), may_repeat(cx, let_in).await))
}

/// Tells of a focus that repeats the last queued one by its ids, if no rule lets it.
async fn unrepeated<N>(cx: &mut Cx, let_in: &mut Unrefused<'_, N>) -> Result<(), Unforced> {
    let identity = let_in.object().identity.as_ref();
    let is_repeat = cx.with(false, |shared| {
        let core = &shared.core;
        core.queue.last_focus.repeated_by(identity, &core.focus)
    });
    if is_repeat && !let_in.lets_repeat(cx).await {
        return Err(Unforced::Repeat);
    }
    Ok(())
}

/// Whether its turn may find the focus a repeat: always, but where it could and a rule
/// lets it.
async fn may_repeat<N>(cx: &mut Cx, let_in: &mut Unrefused<'_, N>) -> bool {
    // Asked last, so that no other focus joins between a "no" here and this one's
    // join, which asks the same.
    let identity = let_in.object().identity.as_ref();
    let may_repeat = cx.with(false, |shared| shared.may_repeat_item(identity));
    !(may_repeat && let_in.lets_repeat(cx).await)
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
    read_and_commit(cx, (instance, ToCommit::Queued(node)), may_repeat).await
}

/// Whether an ancestor of `node` is focused, its states read live up to the
/// first that is, as `shouldAllowIAccessibleFocusEvent` walks its parents,
/// by `parent` and not `container`
/// (`NVDAObjects/IAccessible/__init__.py` 874 to 892). NVDA's walk has no
/// limit; this one ends where a focus's ancestry does, at the most nodes its
/// request names, the focus ancestry's 99, NVDA's limit.
async fn focused_above(cx: &mut Cx, node: &NodeRef) -> Result<bool, GaveUp> {
    let walk = parents_of::<()>(node, Some(Matcher::HasState(State::Focused)), PhantomData);
    let ancestry = cx.ask(node, walk).await?;
    Ok(ancestry.end == CrossingWalkEnd::Matched)
}

/// The walk up from `node` by `parent`, to the first that holds `at` or to the most
/// that a focus's ancestry has, for the focused-state test and for the rules that
/// stand beside it.
pub(in crate::machinery) fn parents_of<S: ReadAs>(
    node: &NodeRef,
    at: Option<Matcher>,
    set: S::Asked,
) -> Ancestors<S> {
    Ancestors {
        start: Subject::from(node),
        up: UpBy::Parent,
        include_start: false,
        stop: WalkStop {
            before: Vec::new(),
            at,
            most: Some(MOST_ANCESTORS),
        },
        set,
    }
}
