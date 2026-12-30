//! The object a focus event is about, by the API its window is read with.

use std::marker::PhantomData;

use verbatim_model::objects::{CHILDID_SELF, MsaaIds, objid};
use verbatim_model::{Backend, Role, State, WindowHandle};
use verbatim_protocol::peer::batch::{Redirect, Subject};
use verbatim_protocol::peer::plan::{Plan, of_msaa_event};
use verbatim_protocol::peer::step::{Ancestors, Found, Read as ReadStep, ReadMsaaNode};
use verbatim_protocol::peer::walk::{UpBy, WalkStop};
use verbatim_protocol::peer::walk_answers::CrossingWalkEnd;
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{
    Identity, Matcher, MsaaNodeRef, NodeRef, NotRead, ReadAs, Unanswered,
};
use verbatim_rule_types::FocusKind;

use super::reading::ProviderRead;
use super::record::MOST_ANCESTORS;
use super::with_focus::client;
use crate::features::CandidateRead;
use crate::machinery::cx::Cx;
use crate::machinery::failure::{GaveUp, OrEmpty as _};
use crate::machinery::queue::last_focus::{
    FoundBy, Joining, MenuStart, ReadObject, Swapped, SwappedRead,
};
use crate::machinery::reducer::{ByRule, Decision, NoObject, Refusal, Ruled};
use crate::machinery::rules::Generation;
use crate::machinery::rules::rounds::{FocusRounds, Left, Tried, Unrefused};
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
    MenuStart(MenuStart),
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

/// An MSAA object that NVDA queues by `processFocusNVDAEvent`
/// (`IAccessibleHandler/__init__.py` 762 to 783). A repeat by ids alone was judged
/// once the object was read. Only its own tests make one, of the one object that no rule
/// refused, so that what they answered of an object is never beside another.
#[derive(Debug)]
pub(in crate::machinery) struct MsaaFocus {
    object: ReadObject<MsaaNodeRef>,
    /// Whether it may repeat the last queued focus, which its turn judges: not where a
    /// rule lets it repeat (`isDuplicateIAccessibleEvent`'s overrides), so that its
    /// turn does not drop it.
    may_repeat: bool,
    from: FoundBy,
}

impl MsaaFocus {
    /// The object with the focus, read after a menu, if it passes the tests of
    /// [`unforced`].
    pub(in crate::machinery) async fn after_menu(
        cx: &mut Cx,
        mut let_in: Unrefused<'_, MsaaNodeRef>,
    ) -> Result<Self, Unforced> {
        unforced(cx, &mut let_in).await?;
        Ok(queued(cx, let_in, FoundBy::AfterMenu).await?)
    }

    /// The object, whether its turn judges it a repeat, and how it was found.
    pub(in crate::machinery) fn into_parts(self) -> (ReadObject<MsaaNodeRef>, bool, FoundBy) {
        (self.object, self.may_repeat, self.from)
    }
}

/// A valid candidate.
#[derive(Debug)]
pub(in crate::machinery) enum Drawn {
    /// The object of a foreground with these event ids.
    Foreground(MsaaIds, ReadObject<MsaaNodeRef>),
    /// The object of this menu start.
    MenuStart(MenuStart, ReadObject<MsaaNodeRef>),
    /// The object of a focus, or what was read in its place.
    MsaaFocus(MsaaFocus),
}

impl Drawn {
    /// It as it joins.
    pub(in crate::machinery) fn joining(self) -> Joining {
        match self {
            Self::Foreground(ids, object) => Joining::Foreground { ids, object },
            Self::MenuStart(start, object) => Joining::MenuStart { start, object },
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
            Self::MenuStart(_) => FocusKind::MenuStart,
        }
    }

    /// Whether a list's focused child is read in its place: a focus's alone, as
    /// NVDA's focus handler redirects it.
    const fn redirect(self) -> Redirect {
        match self {
            Self::Focus => Redirect::ListChild,
            Self::Forced | Self::MenuStart(_) => Redirect::No,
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
    if matches!(tests, Tests::MenuStart(_)) && role != Some(Role::Menu) {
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
        Tests::Forced | Tests::MenuStart(_) => Ok(None),
    };
    match inner {
        Err(left) => return left.into(),
        Ok(Some(Inner::InPlace(content))) => return inner_judged(cx, *content, rules).await,
        Ok(Some(Inner::Item)) => return Candidate::Refused(Refusal::InnerItem),
        Ok(None) => {}
    }
    let mut let_in = match rounds.refused(cx).await {
        Ok(Ok(let_in)) => let_in,
        Ok(Err(by)) => return Candidate::RefusedByRule(by),
        Err(left) => return left.into(),
    };
    Candidate::Valid(match tests {
        Tests::Focus => {
            if let Err(why) = unforced(cx, &mut let_in).await {
                return why.into();
            }
            match queued(cx, let_in, FoundBy::Event).await {
                Ok(focus) => Drawn::MsaaFocus(focus),
                Err(left) => return left.into(),
            }
        }
        Tests::Forced => Drawn::Foreground(ids, let_in.queued()),
        Tests::MenuStart(start) => Drawn::MenuStart(start, let_in.queued()),
    })
}

/// What becomes of `content`, which is in the place of a control, by the rules `rules` and the tests of a focus on it: with no test
/// of its focused state, since that control said that it is focused and is its parent in
/// NVDA.
async fn inner_judged(cx: &mut Cx, content: Content, rules: &Generation) -> Candidate {
    let Content {
        facts,
        object,
        swapped,
    } = content;
    let mut let_in = match inner_refused(cx, (&facts, &object), rules).await {
        Ok(Ok(let_in)) => let_in,
        Ok(Err(by)) => return Candidate::RefusedByRule(by),
        Err(left) => return left.into(),
    };
    if let Err(why) = unrepeated(cx, &mut let_in).await {
        return why.into();
    }
    match queued(cx, let_in, FoundBy::InPlace(swapped)).await {
        Ok(focus) => Candidate::Valid(Drawn::MsaaFocus(focus)),
        Err(left) => left.into(),
    }
}

/// `object`, the content of the window inside of `facts`, once no rule refused it.
async fn inner_refused<'a, N: Clone + Into<NodeRef>>(
    cx: &mut Cx,
    (facts, object): (&'a WindowFacts, &'a Found<CandidateRead, N>),
    rules: &'a Generation,
) -> Result<Result<Unrefused<'a, N>, ByRule>, Left> {
    let ids = client(facts.window.handle).event_ids();
    let program = object.window.program.name();
    let tried = Tried::msaa(FocusKind::Focus, Some(ids), Some(facts), program);
    FocusRounds::of(cx, rules, tried, object).refused(cx).await
}

/// What the window with the keyboard focus gives in a control's place.
enum Inner {
    /// An item with the focus of a list there, which refuses the focus.
    Item,
    InPlace(Box<Content>),
}

/// The content of the window with the keyboard focus, of `facts`, with what it takes of
/// the control whose place it is in.
struct Content {
    facts: Box<WindowFacts>,
    object: Found<CandidateRead, MsaaNodeRef>,
    swapped: Swapped,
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
/// `ids` are the event's, by which NVDA says whether a list there is asked for its item
/// with the focus (747 to 758): a list view of an event on a window's content, or any
/// list of one on child 0. NVDA makes that item an object of the event's own window
/// (`event_windowHandle=window`), whose class for the dialog refuses the focus while the
/// keyboard is in another (`msOffice.py` 21 to 26). The item is said from the list's own
/// event alone.
async fn inner_content(
    cx: &mut Cx,
    ids: MsaaIds,
    rounds: &mut FocusRounds<'_, MsaaNodeRef>,
) -> Result<Option<Inner>, Left> {
    let object = rounds.object();
    if !says_focused(object) {
        return Ok(None);
    }
    let Some(rule) = rounds.uses_inner_window(cx).await? else {
        return Ok(None);
    };
    let window = object.window.handle;
    let facts = match focus_inside(cx, window).await {
        Ok(Some(facts)) => facts,
        Ok(None) => return Ok(None),
        Err(why) => {
            cx.note(Decision::NoObject(why));
            return Ok(None);
        }
    };
    let mut there = rounds.in_window(cx, &facts);
    if there.uses_inner_window(cx).await?.is_some() {
        return Ok(None);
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
    let control = NodeRef::from(object.node.clone());
    let mut plan = Plan::new();
    let content = plan.add(ReadMsaaNode::<CandidateRead>::of(content));
    let taken = plan.add(ReadStep::<SwappedRead>::of(Subject::from(&control)));
    let mut got = match cx.ask(&control, plan).await {
        Ok(got) => got,
        Err(why) => {
            cx.note(Decision::RulesUnjudged(why));
            return if why == Unanswered::Left {
                Err(Left)
            } else {
                Ok(None)
            };
        }
    };
    let (content, taken) = match (got.get(content), got.get(taken)) {
        (Ok(content), Ok(taken)) => (content, taken),
        (Err(why), _) | (_, Err(why)) => {
            cx.note(Decision::NoObject(NoObject::Unread(NotRead::Step(why))));
            return Ok(None);
        }
    };
    cx.note(Decision::ByRule(rule, Ruled::InnerWindow));
    let found = content.identity.as_ref().and_then(Identity::event_ids);
    if found.is_some_and(|ids| ids.child != CHILDID_SELF) {
        return Ok(Some(Inner::Item));
    }
    Ok(Some(Inner::InPlace(Box::new(Content {
        facts,
        object: content,
        swapped: Swapped {
            read: taken,
            window,
        },
    }))))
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
    /// So: neither it nor an ancestor is focused.
    Refused(Refusal),
}

impl From<Left> for Refusal {
    /// The object's rules have no answer, as its read has none then.
    fn from(left: Left) -> Self {
        Self::Unread(NotRead::Unanswered(left.into()))
    }
}

impl From<Left> for Candidate {
    fn from(left: Left) -> Self {
        Self::Refused(left.into())
    }
}

impl From<Left> for Unforced {
    fn from(left: Left) -> Self {
        Self::Refused(left.into())
    }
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
/// ids, or that its turn may find one by what it reads as.
async fn unforced(cx: &mut Cx, let_in: &mut Unrefused<'_, MsaaNodeRef>) -> Result<(), Unforced> {
    unrepeated(cx, let_in).await?;
    let object = let_in.object();
    // A walk that gave up shows no focused ancestor.
    let allowed = says_focused(object)
        || let_in.trusted(cx).await?
        || match let_in.is_below_focused() {
            Some(is_below) => is_below,
            None => focused_above(cx, &object.node.clone().into())
                .await
                .is_ok_and(|above| above),
        };
    if !allowed {
        return Err(Unforced::Refused(Refusal::NotFocused));
    }
    Ok(())
}

/// Tells of a focus that repeats the last queued one by its ids, if no rule lets it.
async fn unrepeated<N>(cx: &mut Cx, let_in: &mut Unrefused<'_, N>) -> Result<(), Unforced> {
    let identity = let_in.object().identity.as_ref();
    let is_repeat = cx.with(false, |shared| {
        let core = &shared.core;
        core.queue.last_focus.repeated_by(identity, &core.focus)
    });
    if is_repeat && !let_in.lets_repeat(cx).await? {
        return Err(Unforced::Repeat);
    }
    Ok(())
}

/// The focus on the object that passed its tests. Its turn may find it a repeat, but where
/// it could and a rule lets it.
async fn queued(
    cx: &mut Cx,
    mut let_in: Unrefused<'_, MsaaNodeRef>,
    from: FoundBy,
) -> Result<MsaaFocus, Left> {
    // Asked last, so that no other focus joins between a "no" here and this one's
    // join, which asks the same.
    let identity = let_in.object().identity.as_ref();
    let could = cx.with(false, |shared| shared.may_repeat_item(identity));
    let may_repeat = !(could && let_in.lets_repeat(cx).await?);
    Ok(MsaaFocus {
        object: let_in.queued(),
        may_repeat,
        from,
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

/// Whether an ancestor of `node` is focused, its states read live up to the
/// first that is, as `shouldAllowIAccessibleFocusEvent` walks its parents,
/// by `parent` and not `container`
/// (`NVDAObjects/IAccessible/__init__.py` 874 to 892). NVDA's walk has no
/// limit; this one ends where a focus's ancestry does, at the most nodes its
/// request names, the focus ancestry's 99, NVDA's limit.
async fn focused_above(cx: &mut Cx, node: &NodeRef) -> Result<bool, GaveUp> {
    let at = Some(Matcher::HasState(State::Focused));
    let walk = parents_of::<()>(node, UpBy::Parent, at, PhantomData);
    let ancestry = cx.ask(node, walk).await?;
    Ok(ancestry.end == CrossingWalkEnd::Matched)
}

/// The walk from `node` up by `up`, to the first that holds `at` or to the most
/// that a focus's ancestry has, for the focused-state test and for the rules that
/// stand beside it.
pub(in crate::machinery) fn parents_of<S: ReadAs>(
    node: &NodeRef,
    up: UpBy,
    at: Option<Matcher>,
    set: S::Asked,
) -> Ancestors<S> {
    Ancestors {
        start: Subject::from(node),
        up,
        include_start: false,
        stop: WalkStop {
            before: Vec::new(),
            at,
            most: Some(MOST_ANCESTORS),
        },
        set,
    }
}
