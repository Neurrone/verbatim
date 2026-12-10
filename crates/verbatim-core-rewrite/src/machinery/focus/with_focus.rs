//! NVDA's `objectWithFocus` (`NVDAObjects/__init__.py` 351 to 368), which
//! the startup focus and the return to the user's desktop read the focus
//! by, and the startup focus job, NVDA's `_setInitialFocus` (`core.py` 422
//! to 435; `docs/design/live-focus.md`, section 6.9).

use verbatim_model::peer::batch::{MAX_DEPTH, Redirect};
use verbatim_model::peer::plan::{of_focus, of_msaa_event, of_plain};
use verbatim_model::request::MsaaIds;
use verbatim_model::{Backend, WindowHandle};

use super::{ControlRead, Drawn, Job, Thing, Unforced, unforced, window_api};
use crate::machinery::cx::Cx;
use crate::machinery::failure::{GaveUp, OrEmpty as _};
use crate::machinery::queue::last_focus::{CaretTarget, QueuedFocus, RootWindow};
use crate::machinery::reducer::{Decision, NoObject, Refusal};
use crate::machinery::work::{FocusWindowRead, Relation, Shell};

/// `OBJID_CLIENT`.
const CLIENT: i32 = -4;

/// NVDA's `_setInitialFocus`: nothing when a focus has been queued since
/// Core started; otherwise the object with the focus, queued as a focus
/// with no repeat test.
pub(super) async fn initial(mut cx: Cx) -> Result<(), GaveUp> {
    if cx.with(false, |shared| shared.core.queue.last_focus.is_set()) {
        return Ok(());
    }
    queue_object_with_focus(&mut cx).await;
    Ok(())
}

/// NVDA's `_fakeFocus`: run only while the commit held when it was queued
/// stays, since any commit drops it; the object
/// with the focus queued as a focus, tested as an MSAA focus with no force
/// is (`processFocusNVDAEvent`), and a UI Automation one with none.
pub(super) async fn fake(mut cx: Cx) -> Result<(), GaveUp> {
    let (drawn, queued, api) = match object_with_focus(&mut cx).await {
        Ok(found) => found,
        Err(none) => {
            cx.with(false, |shared| shared.log(Decision::NoObject(none)));
            return Ok(());
        }
    };
    let msaa = match api {
        Served::Api(Backend::Msaa) => true,
        Served::Api(Backend::Uia) | Served::Plain => false,
    };
    if msaa {
        let why = match unforced(&mut cx, &drawn.object, &drawn.line).await {
            Ok(()) => None,
            Err(Unforced::Repeat) => Some(Decision::Repeat),
            Err(Unforced::NotFocused) => Some(Decision::Refused(Refusal::NotFocused)),
        };
        if let Some(why) = why {
            cx.with(false, |shared| shared.log(why));
            return Ok(());
        }
    }
    cx.queue_focus(Job::drawn(drawn), queued);
    Ok(())
}

/// Queues the object with the focus as a focus, writing the last queued
/// focus, as NVDA queues `gainFocus` on `objectWithFocus()` with no repeat
/// test (`core.py` 433; `IAccessibleHandler/__init__.py` 812). When it finds
/// none, nothing joins and why is logged.
pub(in crate::machinery) async fn queue_object_with_focus(cx: &mut Cx) {
    match object_with_focus(cx).await {
        Ok((drawn, queued, _)) => cx.queue_focus(Job::drawn(drawn), queued),
        Err(none) => cx.with(false, |shared| shared.log(Decision::NoObject(none))),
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
/// the program's outpost through the window's API, with its ancestors, and
/// that API; the desktop window or a ghost read as NVDA's plain `Window` by
/// the focus listener's plain worker (`NVDAObjects/window/__init__.py` 84 to
/// 98; `docs/design/live-focus.md`, section 8.5).
// TODO(port): the object's `focusRedirect`.
async fn object_with_focus(cx: &mut Cx) -> Result<(Drawn, QueuedFocus, Served), NoObject> {
    let (facts, program) = match cx.blocking(Shell::focus_window(Relation::Focus)).await {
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
    let root = RootWindow::Known(facts.root.handle);
    let api_of = Some(facts.as_ref());
    let window = Ok(Some(facts.clone()));
    let about = Thing::in_window(&window, program);
    let api = window_api(cx, &about, (handle, api_of)).await;
    let held = cx.with(false, |shared| shared.core.focus.held());
    let api = api.map_err(NoObject::Unread)?;
    let asked = match api {
        Backend::Uia => of_focus::<ControlRead>(held.until.clone(), MAX_DEPTH),
        Backend::Msaa => {
            let ids = MsaaIds {
                window: handle,
                object: CLIENT,
                child: 0,
            };
            of_msaa_event::<ControlRead>(ids, Redirect::FocusChain, held.until.clone(), MAX_DEPTH)
        }
    };
    let reached = cx
        .ask_prepared(about, asked)
        .await
        .map_err(NoObject::Unread)?;
    let role = reached.object.read.role().or_empty().copied();
    let caret = match api {
        Backend::Uia => CaretTarget::of_element(&reached.object.read.caret()),
        Backend::Msaa => CaretTarget::Takes,
    };
    let queued = QueuedFocus::Object {
        identity: reached.object.identity.clone(),
        root,
        role,
        caret,
    };
    let drawn = Drawn {
        object: reached.object,
        line: reached.line,
        held: held.held,
    };
    Ok((drawn, queued, Served::Api(api)))
}

/// The object with the focus in `window`, the desktop window or a ghost,
/// read as NVDA's plain `Window`, which no repeat test compares, so it has
/// no identity (`docs/design/live-focus.md`, section 8.5).
async fn plain_with_focus(
    cx: &mut Cx,
    window: WindowHandle,
) -> Result<(Drawn, QueuedFocus, Served), NoObject> {
    let held = cx.with(false, |shared| shared.core.focus.held());
    let asked = of_plain::<ControlRead>(window, held.until.clone(), MAX_DEPTH);
    let reached = cx
        .ask_prepared(Thing::plain(), asked)
        .await
        .map_err(NoObject::Unread)?;
    let queued = QueuedFocus::Object {
        identity: None,
        root: RootWindow::Known(reached.object.window.top_level),
        role: reached.object.read.role().or_empty().copied(),
        caret: CaretTarget::Takes,
    };
    let drawn = Drawn {
        object: reached.object,
        line: reached.line,
        held: held.held,
    };
    Ok((drawn, queued, Served::Plain))
}
