//! NVDA's `objectWithFocus` (`NVDAObjects/__init__.py` 351 to 368), which the
//! startup focus and the return to the user's desktop read the focus by, and
//! the startup focus job, NVDA's `_setInitialFocus` (`core.py` 422 to 435),
//! and the retake, once a listener is replaced or changes its rules. Each reads
//! the object alone; its ancestors are read at its job's turn.

use std::sync::Arc;

use verbatim_model::objects::{MsaaIds, objid};
use verbatim_model::{Backend, Role, State, WindowHandle};
use verbatim_protocol::peer::batch::Redirect;
use verbatim_protocol::peer::plan::{focus_of, of_msaa_event, of_plain};
use verbatim_protocol::peer::step::{Found, Read};
use verbatim_protocol::peer::window::WindowFacts;

use super::{Job, RetakenAfter, Thing, Unforced, unforced, window_api};
use crate::features::CandidateRead;
use crate::machinery::cx::Cx;
use crate::machinery::failure::{GaveUp, OrEmpty as _, WorkFailed};
use crate::machinery::queue::Jobs;
use crate::machinery::queue::last_focus::{
    CaretEvents, CaretTarget, JoinRule, LastQueuedFocus, QueuedObject,
};
use crate::machinery::reducer::{Decision, NoObject, Refusal};
use crate::machinery::rules::Generation;
use crate::machinery::work::{FocusWindowRead, Shell, StartWindow};

/// NVDA's `_setInitialFocus`: nothing when a focus is committed; otherwise the
/// object with the focus, queued as a focus with no repeat test. NVDA tests once,
/// before its one read, that none was queued ([`focus_is_first`] says how that
/// differs), so a focus told during the read is said first and the object read
/// after it.
///
/// No other read of the focus follows until the next focus event, so where the
/// window, or the object with the focus in it, has gone, whichever read here
/// finds it, the focus is read once more, where NVDA reads once. The check is
/// made again before that read: a focus told meanwhile is where the focus went,
/// and is said once.
pub(super) async fn initial(mut cx: Cx) -> Result<(), GaveUp> {
    if focus_is_first(&mut cx) {
        return Ok(());
    }
    let mut read = object_with_focus(&mut cx).await;
    if let Err(none) = &read
        && none.gone()
    {
        cx.note(Decision::NoObject(none.clone()));
        if focus_is_first(&mut cx) {
            return Ok(());
        }
        read = object_with_focus(&mut cx).await;
    }
    queue_read(&mut cx, read);
    Ok(())
}

/// Whether a focus leaves the startup's job none to read now: one is committed,
/// or one waits, behind which the job is then queued again. NVDA asks whether one
/// was queued (`core.py` 427), since each it queues becomes its focus object. One
/// here can give up, of which nothing is said, and the startup then reads the
/// focus.
fn focus_is_first(cx: &mut Cx) -> bool {
    if cx.queued(Jobs::focus_waits) {
        cx.queue(Job::initial());
        return true;
    }
    cx.with(false, |shared| shared.core.focus.focused().is_some())
}

/// NVDA's `_fakeFocus`: run only while the commit held when it was queued
/// stays, since any commit drops it; the object
/// with the focus queued as a focus, tested as an MSAA focus with no force
/// is (`processFocusNVDAEvent`), and a UI Automation one with none. A focus
/// told but not committed is no reason not to queue it, as NVDA compares the
/// focus object alone.
pub(super) async fn fake(mut cx: Cx) -> Result<(), GaveUp> {
    let (object, queued, api) = match object_with_focus(&mut cx).await {
        Ok(found) => found,
        Err(none) => {
            not_queued(&mut cx, Decision::NoObject(none));
            return Ok(());
        }
    };
    let rule = match api {
        Served::Api(Backend::Msaa) => JoinRule::MsaaFocus,
        Served::Api(Backend::Uia) | Served::Plain => JoinRule::Unjudged,
    };
    if matches!(rule, JoinRule::MsaaFocus) {
        let why = match unforced(&mut cx, &object).await {
            Ok(()) => None,
            Err(Unforced::Repeat) => Some(Decision::Repeat),
            Err(Unforced::NotFocused) => Some(Decision::Refused(Refusal::NotFocused)),
        };
        if let Some(why) = why {
            not_queued(&mut cx, why);
            return Ok(());
        }
    }
    cx.queue_focus_by(rule, queued, object.node);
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
/// window").
pub(super) async fn retake(mut cx: Cx, after: RetakenAfter) -> Result<(), GaveUp> {
    if cx.queued(Jobs::focus_waits) {
        cx.queue(Job::retake(after));
        return Ok(());
    }
    read_again(&mut cx, &after).await;
    if let RetakenAfter::Reload(said) = after {
        cx.with(true, |shared| shared.say_all_in_turn(said));
    }
    Ok(())
}

/// The read of [`retake`], at its turn. The last queued focus is written only
/// after a new listener: after a change of rules it is what was last queued
/// still, and an event a hung application held back is compared with it.
async fn read_again(cx: &mut Cx, after: &RetakenAfter) {
    let writes = matches!(after, RetakenAfter::NewListener);
    if in_open_menu(cx).await {
        cx.note(Decision::Repeat);
        return;
    }
    let read = match focus_window(cx).await {
        Ok(FocusWindowRead::Hung(_)) => Err(NoObject::Hung),
        window => object_in(cx, window).await,
    };
    if cx.queued(Jobs::focus_waits) {
        cx.note(Decision::Skipped);
        return;
    }
    match read {
        Ok((object, queued, _)) => {
            if cx.with(false, |shared| {
                shared.core.focus.is_focus(object.identity.as_ref())
            }) {
                if writes {
                    cx.with(false, |shared| {
                        LastQueuedFocus::retaken(&mut shared.core, Some(queued));
                    });
                }
                cx.note(Decision::Repeat);
            } else {
                cx.queue_focus(queued, object.node);
            }
        }
        // Where the focus is now is not known, so no later one repeats it.
        Err(none) => {
            if writes {
                cx.with(false, |shared| {
                    LastQueuedFocus::retaken(&mut shared.core, None);
                });
            }
            cx.note(Decision::NoObject(none));
        }
    }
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
        Ok((object, queued, _)) => cx.queue_focus(queued, object.node),
        Err(none) => not_queued(cx, Decision::NoObject(none)),
    }
}

/// The focus was read and nothing is queued, for `why`, which is logged and told
/// to the last queued focus.
fn not_queued(cx: &mut Cx, why: Decision) {
    cx.with(false, |shared| {
        shared.core.queue.last_focus.not_joined(&why);
    });
    cx.note(why);
}

/// How the object with the focus was read: through an API, or as NVDA's
/// plain `Window`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Served {
    Api(Backend),
    Plain,
}

/// The object with the focus, what it is queued as and how it was read, or why
/// there is none.
type WithFocus = Result<(Found<CandidateRead>, QueuedObject, Served), NoObject>;

/// The window with the focus, from the foreground's thread, read in Core's
/// shell.
async fn focus_window(cx: &mut Cx) -> Result<FocusWindowRead, WorkFailed> {
    cx.blocking(Shell::focus_window(StartWindow::Focus)).await
}

/// NVDA's `objectWithFocus`: the window from the foreground's thread, read in
/// Core's shell; then, in a program's window, its focused object read by the
/// program's outpost through the window's API, and that API; the desktop
/// window, a ghost or a hung window read as NVDA's plain `Window` by the focus
/// listener's plain worker (`NVDAObjects/window/__init__.py` 84 to 98). The object is read with
/// its node and what its judgements read, its ancestors at its job's turn.
// TODO(port): the object's `focusRedirect`.
async fn object_with_focus(cx: &mut Cx) -> WithFocus {
    let window = focus_window(cx).await;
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
    pub(super) async fn of(
        cx: &mut Cx,
        found: Result<FocusWindowRead, WorkFailed>,
    ) -> Result<Self, NoObject> {
        let (facts, program, owner) = match found.map_err(NoObject::Failed)? {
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
async fn object_in(cx: &mut Cx, window: Result<FocusWindowRead, WorkFailed>) -> WithFocus {
    let (facts, about, api) = match AskedAs::of(cx, window).await? {
        AskedAs::Object(facts, about, api) => (facts, about, api),
        AskedAs::Plain(window) => return plain_with_focus(cx, window).await,
    };
    let handle = facts.window.handle;
    let root = facts.root.handle;
    let asked = match api {
        Backend::Uia => focus_of::<CandidateRead>(),
        Backend::Msaa => of_msaa_event::<CandidateRead>(client(handle), Redirect::FocusChain),
    };
    let object = cx
        .ask_prepared(about, asked)
        .await
        .map_err(NoObject::Unread)?;
    let rules = in_force(cx);
    let caret = match api {
        Backend::Uia => {
            let window = &object.window;
            // The read asks for no control id: Core knows this window's alone.
            let id = (window.handle == handle).then_some(facts.window.control_id);
            let class = object.read.of_element(rules.on(window.program.name()), id);
            CaretTarget::of_element(&class, Some(window))
        }
        Backend::Msaa => CaretTarget::of_object(&object.node),
    };
    let queued = QueuedObject::of(&object, root, caret);
    Ok((object, queued, Served::Api(api)))
}

/// The rules in force, by which what no event brought is judged.
fn in_force(cx: &Cx) -> Arc<Generation> {
    cx.with(false, |shared| Arc::clone(shared.core.rules.newest()))
}

/// The object by which MSAA's focus in `window` is reached, down its chain of
/// focused children.
pub(super) const fn client(window: WindowHandle) -> MsaaIds {
    MsaaIds {
        window,
        object: objid::CLIENT,
        child: 0,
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
    let queued = QueuedObject::of(
        &object,
        object.window.top_level,
        CaretTarget::Judged(CaretEvents::Takes),
    );
    Ok((object, queued, Served::Plain))
}
