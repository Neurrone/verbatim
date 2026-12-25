//! The object a focus event is about, by the API its window is read with.

use std::marker::PhantomData;

use verbatim_model::objects::MsaaIds;
use verbatim_model::{Backend, Role, State, WindowHandle};
use verbatim_protocol::peer::batch::{Redirect, Subject};
use verbatim_protocol::peer::plan::of_msaa_event;
use verbatim_protocol::peer::step::{Ancestors, Found, Read as ReadStep};
use verbatim_protocol::peer::walk::{UpBy, WalkStop};
use verbatim_protocol::peer::walk_answers::CrossingWalkEnd;
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{Matcher, MsaaNodeRef, NodeRef, NotRead, Unanswered};

use super::instance::Instance;
use super::judge::class_backend;
use super::reading::{NarrowRule, ProviderRead, read_and_commit};
use super::record::MOST_ANCESTORS;
use crate::features::CandidateRead;
use crate::machinery::cx::Cx;
use crate::machinery::failure::{GaveUp, OrEmpty as _};
use crate::machinery::queue::last_focus::{CaretTarget, QueuedObject};
use crate::machinery::reducer::Refusal;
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
    /// Valid, and to be queued as the focus: its node alone, its ancestors
    /// read at its job's turn.
    Valid(NodeRef, QueuedObject),
    /// Valid, the last queued focus again: nothing is queued.
    Repeat,
    /// Not valid, so.
    Refused(Refusal),
}

/// Tries the MSAA object `ids` names as the focus, in its window `window` that
/// `about` asks in, by NVDA's calls (`processFocusWinEvent` from 736,
/// `processFocusNVDAEvent` 762 to 783): the object made only outside a UI
/// Automation window (`winEventToNVDAEvent` 576 to 582), the list redirect for
/// a focus's, the repeat of the last queued focus and
/// `shouldAllowIAccessibleFocusEvent`, as `tests` says. Only what those
/// judgements read is read, the object with no walk, so the last queued focus
/// is written as soon as the object is identified.
/// Each read is a machinery read, kept out of the running job's reads.
pub(in crate::machinery) async fn candidate(
    cx: &mut Cx,
    (ids, window, about): (MsaaIds, Option<&WindowFacts>, Thing),
    tests: Tests,
    redirect: Redirect,
) -> Candidate {
    match window_api(cx, &about, (ids.window, window)).await {
        Ok(Backend::Uia) => return Candidate::Refused(Refusal::UiaWindow),
        Ok(Backend::Msaa) => {}
        Err(why) => return Candidate::Refused(Refusal::Unread(why)),
    }
    let asked = of_msaa_event::<CandidateRead>(ids, redirect);
    let object = match cx.ask_prepared(about, asked).await {
        Ok(object) => object,
        Err(why) => return Candidate::Refused(Refusal::Unread(why)),
    };
    if tests == Tests::Focus {
        match unforced(cx, &object).await {
            Ok(()) => {}
            Err(Unforced::Repeat) => return Candidate::Repeat,
            Err(Unforced::NotFocused) => return Candidate::Refused(Refusal::NotFocused),
        }
    }
    let role = object.read.role().or_empty().copied();
    if tests == Tests::MenuStart && role != Some(Role::Menu) {
        return Candidate::Refused(Refusal::NotMenu);
    }
    let root = window.map_or(object.window.top_level, |facts| facts.root.handle);
    let queued = QueuedObject::of(&object, root, CaretTarget::of_object(&object.node));
    Candidate::Valid(object.node, queued)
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
/// none, as NVDA's loop ends with no focused object.
pub(in crate::machinery) async fn unforced(
    cx: &mut Cx,
    object: &Found<CandidateRead>,
) -> Result<(), Unforced> {
    let identity = object.identity.as_ref();
    if cx.with(false, |shared| {
        let core = &shared.core;
        core.queue.last_focus.repeated_by(identity, &core.focus)
    }) {
        return Err(Unforced::Repeat);
    }
    let focused = object
        .read
        .states()
        .or_empty()
        .is_some_and(|states| states.contains(State::Focused));
    // A walk that gave up shows no focused ancestor.
    let allowed = focused
        || focused_above(cx, &object.node)
            .await
            .is_ok_and(|above| above);
    if allowed {
        Ok(())
    } else {
        Err(Unforced::NotFocused)
    }
}

/// The API that reads `handle`, whose facts are `window`, as NVDA's
/// `isUIAWindow` judges it (`IAccessibleHandler/__init__.py` 577): by its
/// class, else by the verdict standing, else by its probe, asked of the program
/// `about` names. A window whose element is the focus held is asked as any: one
/// that dropped its provider may have a focus of its MSAA object next, and the
/// focus held is the one before it.
pub(in crate::machinery) async fn window_api(
    cx: &mut Cx,
    about: &Thing,
    (handle, window): (WindowHandle, Option<&WindowFacts>),
) -> Result<Backend, NotRead> {
    match standing(cx, handle, window) {
        Some(api) => Ok(api),
        None => probed(cx, about, handle).await,
    }
}

/// The same for an event that is no focus and no foreground change. A window whose
/// element is the focus held is not probed: a browser's caret events ask at each
/// key, and the key's wait waits for the answer. NVDA asks again each half second
/// (`UIAHandler/__init__.py` 1368 to 1381), and took that focus only from a window
/// judged to be UI Automation's (1534 to 1541), so its answer is another only
/// where the window has dropped its provider since; then an MSAA event in it is
/// left out until its next focus is committed (Claude, 2026-12-25).
pub(in crate::machinery) async fn event_window_api(
    cx: &mut Cx,
    about: &Thing,
    (handle, window): (WindowHandle, Option<&WindowFacts>),
) -> Result<Backend, NotRead> {
    if let Some(api) = standing(cx, handle, window) {
        return Ok(api);
    }
    if cx.with(false, |shared| shared.core.focus.is_element_of(handle)) {
        return Ok(Backend::Uia);
    }
    probed(cx, about, handle).await
}

/// What decides it with nothing asked: the window's class, else the verdict
/// standing.
fn standing(cx: &Cx, handle: WindowHandle, window: Option<&WindowFacts>) -> Option<Backend> {
    class_backend(window).or_else(|| cx.with(false, |shared| shared.core.verdict_on(handle)))
}

/// What the window's probe says.
async fn probed(cx: &mut Cx, about: &Thing, handle: WindowHandle) -> Result<Backend, NotRead> {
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
/// ordering rule.
pub(super) async fn gain_drawn(
    cx: &mut Cx,
    instance: Instance,
    node: NodeRef,
) -> Result<(), GaveUp> {
    read_and_commit(cx, (instance, node), NarrowRule::Kept).await
}

/// Whether an ancestor of `node` is focused, its states read live up to the
/// first that is, as `shouldAllowIAccessibleFocusEvent` walks its parents,
/// by `parent` and not `container`
/// (`NVDAObjects/IAccessible/__init__.py` 874 to 892). NVDA's walk has no
/// limit; this one ends where a focus's ancestry does, at the most nodes its
/// request names, the focus ancestry's 99, NVDA's limit.
async fn focused_above(cx: &mut Cx, node: &NodeRef) -> Result<bool, GaveUp> {
    let walk = Ancestors::<()> {
        start: Subject::from(node),
        up: UpBy::Parent,
        include_start: false,
        stop: WalkStop {
            before: Vec::new(),
            at: Some(Matcher::HasState(State::Focused)),
            most: Some(MOST_ANCESTORS),
        },
        set: PhantomData,
    };
    let ancestry = cx.ask(node, walk).await?;
    Ok(ancestry.end == CrossingWalkEnd::Matched)
}
