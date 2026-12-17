//! NVDA's `objectWithFocus` (`NVDAObjects/__init__.py` 351 to 368), which
//! the startup focus and the return to the user's desktop read the focus
//! by, and the startup focus job, NVDA's `_setInitialFocus` (`core.py` 422
//! to 435; `docs/design/live-focus.md`, section 6.9). Each reads the object
//! alone; its ancestors are read at its job's turn (section 13.2).

use verbatim_model::objects::{MsaaIds, objid};
use verbatim_model::{Backend, WindowHandle};
use verbatim_protocol::peer::batch::Redirect;
use verbatim_protocol::peer::plan::{focus_of, of_msaa_event, of_plain};
use verbatim_protocol::peer::step::Found;

use super::{Job, Thing, Unforced, unforced, window_api};
use crate::features::CandidateRead;
use crate::machinery::cx::Cx;
use crate::machinery::failure::{GaveUp, OrEmpty as _};
use crate::machinery::queue::last_focus::{CaretTarget, JoinRule, QueuedFocus};
use crate::machinery::reducer::{Decision, NoObject, Refusal};
use crate::machinery::work::{FocusWindowRead, Shell, StartWindow};

/// NVDA's `_setInitialFocus`: nothing when a focus has been queued since
/// Core started; otherwise the object with the focus, queued as a focus
/// with no repeat test, unless one was queued while it was read
/// ([`JoinRule::Startup`]).
pub(super) async fn initial(mut cx: Cx) -> Result<(), GaveUp> {
    // Asked only to save the read: the rule decides as the focus joins.
    if cx.with(false, |shared| shared.core.queue.last_focus.is_set()) {
        return Ok(());
    }
    queue_object_with_focus(&mut cx, &JoinRule::Startup).await;
    Ok(())
}

/// NVDA's `_fakeFocus`: run only while the commit held when it was queued
/// stays, since any commit drops it; the object
/// with the focus queued as a focus, tested as an MSAA focus with no force
/// is (`processFocusNVDAEvent`), and a UI Automation one with none, unless a
/// focus was told before it joined ([`JoinRule::Fake`]).
pub(super) async fn fake(mut cx: Cx) -> Result<(), GaveUp> {
    let since = cx.with(false, |shared| shared.core.focus.this_commit());
    let (object, queued, api) = match object_with_focus(&mut cx).await {
        Ok(found) => found,
        Err(none) => {
            cx.note(Decision::NoObject(none));
            return Ok(());
        }
    };
    let msaa = match api {
        Served::Api(Backend::Msaa) => true,
        Served::Api(Backend::Uia) | Served::Plain => false,
    };
    if msaa {
        let why = match unforced(&mut cx, &object).await {
            Ok(()) => None,
            Err(Unforced::Repeat) => Some(Decision::Repeat),
            Err(Unforced::NotFocused) => Some(Decision::Refused(Refusal::NotFocused)),
        };
        if let Some(why) = why {
            cx.note(why);
            return Ok(());
        }
    }
    cx.queue_focus(&JoinRule::Fake { since }, (queued, Job::drawn(object.node)));
    Ok(())
}

/// Queues the object with the focus as a focus, writing the last queued
/// focus, as NVDA queues `gainFocus` on `objectWithFocus()` with no repeat
/// test (`core.py` 433; `IAccessibleHandler/__init__.py` 812), if `rule`
/// allows it as it joins. When it finds none, nothing joins and why is
/// logged.
pub(in crate::machinery) async fn queue_object_with_focus(cx: &mut Cx, rule: &JoinRule) {
    match object_with_focus(cx).await {
        Ok((object, queued, _)) => cx.queue_focus(rule, (queued, Job::drawn(object.node))),
        Err(none) => cx.note(Decision::NoObject(none)),
    }
}

/// How the object with the focus was read: through an API, or as NVDA's
/// plain `Window`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Served {
    Api(Backend),
    Plain,
}

/// NVDA's `objectWithFocus`: the window from the foreground's thread, read
/// in Core's shell; then, in a program's window, its focused object read by
/// the program's outpost through the window's API, and that API; the
/// desktop window or a ghost read as NVDA's plain `Window` by the focus
/// listener's plain worker (`NVDAObjects/window/__init__.py` 84 to 98;
/// `docs/design/live-focus.md`, section 8.5). The object is read with its
/// node and what its judgements read, its ancestors at its job's turn.
// TODO(port): the object's `focusRedirect`.
async fn object_with_focus(
    cx: &mut Cx,
) -> Result<(Found<CandidateRead>, QueuedFocus, Served), NoObject> {
    let (facts, program) = match cx.blocking(Shell::focus_window(StartWindow::Focus)).await {
        Ok(FocusWindowRead::Program { facts, program }) => (facts, program),
        Ok(
            FocusWindowRead::Desktop(window)
            | FocusWindowRead::Ghost {
                window,
                stands_for: _,
            },
        ) => return plain_with_focus(cx, window).await,
        // ADR 0003's ruling: a hung window is not asked.
        Ok(FocusWindowRead::Hung(_)) => return Err(NoObject::Hung),
        Ok(FocusWindowRead::Gone) => return Err(NoObject::Gone),
        Ok(FocusWindowRead::ConsoleHostUnread(_)) => return Err(NoObject::ConsoleHostUnread),
        Err(failed) => return Err(NoObject::Failed(failed)),
    };
    let handle = facts.window.handle;
    let root = facts.root.handle;
    let api_of = Some(facts.as_ref());
    let window = Ok(Some(facts.clone()));
    let about = Thing::in_window(&window, program);
    let api = window_api(cx, &about, (handle, api_of)).await;
    let api = api.map_err(NoObject::Unread)?;
    let asked = match api {
        Backend::Uia => focus_of::<CandidateRead>(),
        Backend::Msaa => {
            let ids = MsaaIds {
                window: handle,
                object: objid::CLIENT,
                child: 0,
            };
            of_msaa_event::<CandidateRead>(ids, Redirect::FocusChain)
        }
    };
    let object = cx
        .ask_prepared(about, asked)
        .await
        .map_err(NoObject::Unread)?;
    let role = object.read.role().or_empty().copied();
    let caret = match api {
        Backend::Uia => CaretTarget::of_element(&object.read.caret()),
        Backend::Msaa => CaretTarget::Takes,
    };
    let queued = QueuedFocus::Object {
        identity: object.identity.clone(),
        root,
        role,
        caret,
    };
    Ok((object, queued, Served::Api(api)))
}

/// The object with the focus in `window`, the desktop window or a ghost,
/// read as NVDA's plain `Window`, which no repeat test compares, so it has
/// no identity (`docs/design/live-focus.md`, section 8.5).
async fn plain_with_focus(
    cx: &mut Cx,
    window: WindowHandle,
) -> Result<(Found<CandidateRead>, QueuedFocus, Served), NoObject> {
    let asked = of_plain::<CandidateRead>(window);
    let object = cx
        .ask_prepared(Thing::plain(), asked)
        .await
        .map_err(NoObject::Unread)?;
    let queued = QueuedFocus::Object {
        identity: None,
        root: object.window.top_level,
        role: object.read.role().or_empty().copied(),
        caret: CaretTarget::Takes,
    };
    Ok((object, queued, Served::Plain))
}
