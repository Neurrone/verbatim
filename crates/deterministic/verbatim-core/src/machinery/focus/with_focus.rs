//! NVDA's `objectWithFocus` (`NVDAObjects/__init__.py` 351 to 368), which the
//! startup focus and the return to the user's desktop read the focus by, and
//! the startup focus job, NVDA's `_setInitialFocus` (`core.py` 422 to 435),
//! and the retake, once a listener is replaced or changes its rules. Each reads
//! the object alone; its ancestors are read at its job's turn.

use std::sync::Arc;

use verbatim_model::objects::{CHILDID_SELF, MsaaIds, objid};
use verbatim_model::{Backend, Role, State, WindowHandle};
use verbatim_protocol::peer::batch::Redirect;
use verbatim_protocol::peer::plan::{focus_of, of_msaa_event, of_plain};
use verbatim_protocol::peer::step::{Found, Read};
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{Identity, NodeRef, NotRead};
use verbatim_rule_types::FocusKind;

use super::{Job, MsaaFocus, RetakenAfter, Thing, Unforced, window_api};
use crate::features::CandidateRead;
use crate::machinery::cx::Cx;
use crate::machinery::failure::{GaveUp, OrEmpty as _};
use crate::machinery::queue::Jobs;
use crate::machinery::queue::last_focus::{Joining, LastQueuedFocus, ReadObject};
use crate::machinery::reducer::{ByRule, Decision, NoObject};
use crate::machinery::rules::Generation;
use crate::machinery::rules::rounds::{FocusRounds, Left, Tried};
use crate::machinery::work::{FocusWindow, FocusWindowRead, StartWindow};

/// NVDA's `_setInitialFocus`: the object with the focus, queued as a focus with no
/// repeat test. NVDA reads nothing where one was queued before its one read
/// ([`focus_is_first`] says how that differs), so a focus told during the read is said
/// first and the object read after it.
///
/// No other read of the focus follows until the next focus event, so where the
/// window, or the object with the focus in it, has gone, whichever read here
/// finds it, the focus is read once more, where NVDA reads once. The check is
/// made again before that read, so a focus told meanwhile is said once.
pub(super) async fn initial(mut cx: Cx) -> Result<(), GaveUp> {
    if focus_is_first(&mut cx).await {
        return Ok(());
    }
    let mut read = object_with_focus(&mut cx).await;
    if let Err(none) = &read
        && none.gone()
    {
        cx.note(Decision::NoObject(none.clone()));
        if focus_is_first(&mut cx).await {
            return Ok(());
        }
        read = object_with_focus(&mut cx).await;
    }
    queue_read(&mut cx, read);
    Ok(())
}

/// Whether a focus came before the startup's own: one waits, behind which the job is
/// then queued again, or one is committed, with which the object with the focus is then
/// compared. The hooks tell of windows before the first listener's registration is made,
/// and the listener lets go of the UI Automation focuses that come before it, so the
/// committed focus can be older than one that no one told. NVDA adds its handlers before
/// its hooks (`core.py` 896 and 904), so it asks only whether a focus was queued
/// (`core.py` 427), each of which becomes its focus object. One here can give up, of
/// which nothing is said, and the startup then reads the focus. A focus queued during
/// the comparison can be such a window too, so the job is queued again behind it.
async fn focus_is_first(cx: &mut Cx) -> bool {
    if cx.queued(Jobs::focus_waits) {
        cx.queue(Job::initial());
        return true;
    }
    let committed = cx.with(false, |shared| shared.core.focus.focused().is_some());
    if committed && let Err(Overtaken) = read_again(cx, LastQueued::Kept).await {
        cx.queue(Job::initial());
    }
    committed
}

/// NVDA's `_fakeFocus`: run only while the commit held when it was queued
/// stays, since any commit drops it; the object
/// with the focus queued as a focus, tested as an MSAA focus with no force
/// is (`processFocusNVDAEvent`), and a UI Automation one with none. A focus
/// told but not committed is no reason not to queue it, as NVDA compares the
/// focus object alone. The rules that wait for an MSAA object are judged on it, and
/// no others, since NVDA makes this focus past what judges the event alone
/// (`IAccessibleHandler/__init__.py` 991 to 1002).
pub(super) async fn fake(mut cx: Cx) -> Result<(), GaveUp> {
    let (object, facts) = match object_with_focus(&mut cx).await {
        Ok(found) => found,
        Err(none) => {
            not_queued(&mut cx, Decision::NoObject(none));
            return Ok(());
        }
    };
    let rules = in_force(&cx);
    // The rules on a UI Automation focus are not judged here, nor its repeat.
    let Found {
        node,
        window,
        identity,
        read,
    } = object;
    let joining = match node {
        NodeRef::Msaa(node) => {
            let object = Found {
                node,
                window,
                identity,
                read,
            };
            let tried = msaa_tried(facts.as_deref(), &object);
            let rounds = FocusRounds::of(&cx, &rules, tried, &object);
            let judged = match rounds.refused(&mut cx).await {
                Ok(Ok(let_in)) => {
                    MsaaFocus::after_menu(&mut cx, let_in)
                        .await
                        .map_err(|why| match why {
                            Unforced::Repeat => Decision::Repeat,
                            Unforced::Refused(why) => Decision::Refused(why),
                        })
                }
                Ok(Err(by)) => Err(Decision::by_object(by)),
                Err(left) => Err(Decision::Refused(left.into())),
            };
            match judged {
                Ok(focus) => Joining::MsaaFocus(focus),
                Err(why) => {
                    not_queued(&mut cx, why);
                    return Ok(());
                }
            }
        }
        node @ (NodeRef::Uia(_) | NodeRef::Window(_)) => {
            let object = Found {
                node,
                window,
                identity,
                read,
            };
            Joining::WithFocus(ReadObject::of(&object, &rules))
        }
    };
    cx.join_focus(joining);
    Ok(())
}

/// The focus read again once a listener that replaced another is registered,
/// since a focus that moved while none heard was told by no one (ADR 0003,
/// "Limits accepted"), or once the listener changed its rules, since a focus
/// told by both APIs can have been refused once by each side's. The committed object is kept in silence (ADR 0001, "One
/// ordered focus queue"), and any other is queued as a focus. A focus told
/// during the read is newer and wins. One queued before it can be older, drawn
/// by a read begun before the listener ended, so this runs behind it. While a
/// menu is open the focus is in it, not on the object with the focus. NVDA
/// has no such read, so a hung window is left unread (ADR 0003, "A frozen
/// window"). A refusal of a focus by any rule holds of it too, or it would speak
/// what was refused as the event came: the committed focus then stays. The object that a
/// rule gives the focus to is the one compared, as its event's would be.
pub(super) async fn retake(mut cx: Cx, after: RetakenAfter) -> Result<(), GaveUp> {
    if cx.queued(Jobs::focus_waits) {
        cx.queue(Job::retake(after));
        return Ok(());
    }
    let last_queued = match after {
        RetakenAfter::NewListener => LastQueued::Written,
        RetakenAfter::Reload(_) => LastQueued::Kept,
    };
    // The focus queued meanwhile is taken as the newer one.
    let (Ok(()) | Err(Overtaken)) = read_again(&mut cx, last_queued).await;
    if let RetakenAfter::Reload(said) = after {
        cx.with(true, |shared| shared.say_all_in_turn(said));
    }
    Ok(())
}

/// What a read of the focus that queues nothing does to the last queued focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LastQueued {
    /// It is written as the committed focus, or as none: the listener that heard the
    /// MSAA events ended, so one may have been missed.
    Written,
    /// It is what was last queued still, since no MSAA event was missed: an event a hung
    /// application held back, or raises again, is compared with it.
    Kept,
}

/// A focus was queued while the focus was read again, so nothing became of what was read.
struct Overtaken;

/// The committed focus compared with the object that has the focus now, as [`retake`]
/// says, at its turn.
async fn read_again(cx: &mut Cx, last_queued: LastQueued) -> Result<(), Overtaken> {
    let writes = last_queued == LastQueued::Written;
    if in_open_menu(cx).await {
        cx.note(Decision::Repeat);
        return Ok(());
    }
    // The user may have been elsewhere; a new listener may have missed it too.
    let none_queued = |cx: &mut Cx, why| {
        if writes {
            cx.with(false, |shared| {
                LastQueuedFocus::retaken(&mut shared.core, None);
            });
        }
        not_queued(cx, why);
    };
    let read = match focus_window(cx).await {
        Ok(FocusWindowRead::Hung(_)) => Err(NoObject::Hung),
        Ok(window) => object_in(cx, window).await,
        Err(none) => Err(none),
    };
    if cx.queued(Jobs::focus_waits) {
        cx.note(Decision::Skipped);
        return Err(Overtaken);
    }
    match read {
        Ok((object, facts)) => {
            let judged = read_again_judged(cx, facts.as_deref(), &object).await;
            // A focus told during the rules' request is newer too.
            if cx.queued(Jobs::focus_waits) {
                cx.note(Decision::Skipped);
                return Err(Overtaken);
            }
            match judged {
                Ok(ReadAgain::Stands) => {
                    if writes {
                        let read = ReadObject::of(&object, &in_force(cx));
                        cx.with(false, |shared| {
                            LastQueuedFocus::retaken(&mut shared.core, Some(read));
                        });
                    }
                    cx.note(Decision::Repeat);
                }
                Ok(ReadAgain::Refused(by)) => none_queued(cx, Decision::by_object(by)),
                Ok(ReadAgain::Another) => queue_found(cx, &object),
                Err(left) => {
                    let unread = NotRead::Unanswered(left.into());
                    none_queued(cx, Decision::NoObject(NoObject::Unread(unread)));
                }
            }
        }
        // Where the focus is now is not known, so no later one repeats it.
        Err(none) => none_queued(cx, Decision::NoObject(none)),
    }
    Ok(())
}

/// Whether the committed focus is an MSAA menu still open or its selected item.
/// Windows gives a menu no window's focus, so the object with the focus is then
/// the control behind it. A closed menu's window is gone, and its object says
/// that it is invisible; an item says that it is focused only while selected.
async fn in_open_menu(cx: &mut Cx) -> bool {
    let menu = cx.with(false, |shared| {
        let menu = shared.core.queue.last_focus.is_menu();
        menu.then(|| shared.core.focus.node()).flatten()
    });
    let Some(menu) = menu else {
        return false;
    };
    let Ok(read) = cx.one(&menu, Read::<CandidateRead>::of).await else {
        return false;
    };
    read.states().or_empty().is_some_and(|states| {
        if read.role().or_empty() == Some(&Role::Menu) {
            !states.contains(State::Invisible)
        } else {
            states.contains(State::Focused)
        }
    })
}

/// Queues the object with the focus as a focus, writing the last queued
/// focus, as NVDA queues `gainFocus` on `objectWithFocus()` with no repeat
/// test (`core.py` 433; `IAccessibleHandler/__init__.py` 812). When it finds
/// none, nothing joins and why is logged.
pub(in crate::machinery) async fn queue_object_with_focus(cx: &mut Cx) {
    let read = object_with_focus(cx).await;
    queue_read(cx, read);
}

/// Queues the object read as a focus, or logs why there is none.
fn queue_read(cx: &mut Cx, read: WithFocus) {
    match read {
        Ok((object, _)) => queue_found(cx, &object),
        Err(none) => not_queued(cx, Decision::NoObject(none)),
    }
}

/// Queues `object` as a focus.
fn queue_found(cx: &mut Cx, object: &Found<CandidateRead>) {
    let object = ReadObject::of(object, &in_force(cx));
    cx.queue_focus(object);
}

/// The focus was read and nothing is queued, for `why`, which is logged and told
/// to the last queued focus.
fn not_queued(cx: &mut Cx, why: Decision) {
    cx.with(false, |shared| {
        shared.core.queue.last_focus.not_joined(&why);
    });
    cx.note(why);
}

/// `object`, read in the window with the focus, whose facts are `facts` if it is a
/// program's, as the rules on a focus try it: by its own ids, and by those facts only if
/// it is in that window. `None` for NVDA's plain `Window`, which no event could name.
fn tried<'a>(
    facts: Option<&'a WindowFacts>,
    object: &'a Found<CandidateRead>,
) -> Option<Tried<'a>> {
    match object.node {
        NodeRef::Uia(_) => {
            let window = facts.filter(|facts| facts.window.handle == object.window.handle);
            Some(Tried::uia(window, object.window.program.name()))
        }
        NodeRef::Msaa(_) => Some(msaa_tried(facts, object)),
        NodeRef::Window(_) => None,
    }
}

/// What the object with the focus, read again, is to the committed focus.
enum ReadAgain {
    /// The same, itself or as the control that a rule gives the focus to.
    Stands,
    Refused(ByRule),
    Another,
}

/// What the object that a program answers has the focus is to the committed focus.
pub(super) enum Compared<'a> {
    /// The same, at this node: itself, or the control that a rule gives the focus to.
    Same(NodeRef),
    /// Another, with the rules on it.
    Another(Box<FocusRounds<'a>>),
    /// Another, NVDA's plain `Window`, on which there is no rule.
    AnotherWindow,
}

/// Which of them `object` is, in the window of `facts` if those are known, by the rules
/// `rules`.
pub(super) async fn compared<'a>(
    cx: &mut Cx,
    rules: &'a Generation,
    (facts, object): (Option<&'a WindowFacts>, &'a Found<CandidateRead>),
) -> Result<Compared<'a>, Left> {
    let is_focus = |cx: &Cx, identity: Option<&Identity>| {
        cx.with(false, |shared| shared.core.focus.is_focus(identity))
    };
    if is_focus(cx, object.identity.as_ref()) {
        return Ok(Compared::Same(object.node.clone()));
    }
    let Some(tried) = tried(facts, object) else {
        return Ok(Compared::AnotherWindow);
    };
    let mut rounds = FocusRounds::of(cx, rules, tried, object);
    if let Some(target) = rounds.goes_to(cx).await?
        && is_focus(cx, target.identity.as_ref())
    {
        return Ok(Compared::Same(target.node));
    }
    Ok(Compared::Another(Box::new(rounds)))
}

/// Which of them `object` is, in the window of `facts`, by the rules in force.
async fn read_again_judged(
    cx: &mut Cx,
    facts: Option<&WindowFacts>,
    object: &Found<CandidateRead, NodeRef>,
) -> Result<ReadAgain, Left> {
    let rules = in_force(cx);
    let rounds = match compared(cx, &rules, (facts, object)).await? {
        Compared::Same(_) => return Ok(ReadAgain::Stands),
        Compared::AnotherWindow => return Ok(ReadAgain::Another),
        Compared::Another(rounds) => rounds,
    };
    let refused = rounds.refused_at_all(cx).await?;
    Ok(refused.map_or(ReadAgain::Another, ReadAgain::Refused))
}

/// The same of an MSAA object.
fn msaa_tried<'a, N>(
    facts: Option<&'a WindowFacts>,
    object: &'a Found<CandidateRead, N>,
) -> Tried<'a> {
    let window = facts.filter(|facts| facts.window.handle == object.window.handle);
    let ids = object.identity.as_ref().and_then(Identity::event_ids);
    Tried::msaa(FocusKind::Focus, ids, window, object.window.program.name())
}

/// The object with the focus and the facts of the window with the
/// focus if it is a program's, or why there is none.
type WithFocus = Result<(Found<CandidateRead>, Option<Box<WindowFacts>>), NoObject>;

/// The window with the focus, from the foreground's thread, read in Core's
/// shell.
async fn focus_window(cx: &mut Cx) -> Result<FocusWindowRead, NoObject> {
    Ok(cx.blocking(FocusWindow(StartWindow::Focus)).await??)
}

/// NVDA's `objectWithFocus`: the window from the foreground's thread, read in
/// Core's shell; then, in a program's window, its focused object read by the
/// program's outpost through the window's API, and that API; the desktop
/// window, a ghost or a hung window read as NVDA's plain `Window` by the focus
/// listener's plain worker (`NVDAObjects/window/__init__.py` 84 to 98). The object is read with
/// its node and what its judgements read, its ancestors at its job's turn.
async fn object_with_focus(cx: &mut Cx) -> WithFocus {
    let window = focus_window(cx).await?;
    object_in(cx, window).await
}

/// What the window with the focus, or the one in front, is asked as: what
/// `kwargsFromSuper` makes of it (`NVDAObjects/window/__init__.py` 84 to 98).
pub(super) enum AskedAs {
    /// A program's window, of these facts: an object of this API.
    Object(Box<WindowFacts>, Thing, Backend),
    /// The desktop window, a ghost or a hung window: NVDA's plain `Window`.
    Plain(WindowHandle),
}

impl AskedAs {
    /// What the window Core's shell found is asked as.
    pub(super) async fn of(cx: &mut Cx, found: FocusWindowRead) -> Result<Self, NoObject> {
        let (facts, program, owner) = match found {
            FocusWindowRead::Program {
                facts,
                program,
                owner,
            } => (facts, program, owner),
            FocusWindowRead::Desktop(window)
            | FocusWindowRead::Ghost {
                window,
                stands_for: _,
            }
            | FocusWindowRead::Hung(window) => return Ok(Self::Plain(window)),
            FocusWindowRead::Gone => return Err(NoObject::Gone),
            FocusWindowRead::ConsoleHostUnread(_) => return Err(NoObject::ConsoleHostUnread),
        };
        // Recorded as the drain records the program of an event's window.
        let program = cx.with(true, |shared| shared.program_read(program.key));
        let about = Thing::in_window(&facts, program, owner);
        let rules = in_force(cx);
        let api = window_api(cx, &about, &facts, &rules)
            .await
            .map_err(NoObject::Unread)?;
        Ok(Self::Object(facts, about, api))
    }
}

/// The object with the focus in `window`, as [`object_with_focus`] reads it.
async fn object_in(cx: &mut Cx, window: FocusWindowRead) -> WithFocus {
    let (facts, about, api) = match AskedAs::of(cx, window).await? {
        AskedAs::Object(facts, about, api) => (facts, about, api),
        AskedAs::Plain(window) => return plain_with_focus(cx, window).await,
    };
    let handle = facts.window.handle;
    let object = match api {
        Backend::Uia => cx.ask_prepared(about, focus_of::<CandidateRead>()).await,
        Backend::Msaa => {
            let asked = of_msaa_event::<CandidateRead>(client(handle), Redirect::FocusChain);
            cx.ask_prepared(about, asked).await.map(Found::from)
        }
    };
    let object = object.map_err(NoObject::Unread)?;
    Ok((object, Some(facts)))
}

/// The rules in force, by which what no event brought is judged.
pub(super) fn in_force(cx: &Cx) -> Arc<Generation> {
    cx.with(false, |shared| Arc::clone(shared.core.rules.newest()))
}

/// The object by which MSAA's focus in `window` is reached, down its chain of
/// focused children.
pub(super) const fn client(window: WindowHandle) -> MsaaIds {
    MsaaIds {
        window,
        object: objid::CLIENT,
        child: CHILDID_SELF,
    }
}

/// The object with the focus in `window`, the desktop window, a ghost or a hung
/// window, read as NVDA's plain `Window`, which no repeat test compares.
async fn plain_with_focus(cx: &mut Cx, window: WindowHandle) -> WithFocus {
    let asked = of_plain::<CandidateRead>(window);
    let object = cx
        .ask_prepared(Thing::plain(), asked)
        .await
        .map_err(NoObject::Unread)?;
    Ok((object, None))
}
