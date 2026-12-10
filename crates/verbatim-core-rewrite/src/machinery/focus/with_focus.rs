//! NVDA's `objectWithFocus` (`NVDAObjects/__init__.py` 351 to 368), which
//! the startup focus and the return to the user's desktop read the focus
//! by, and the startup focus job, NVDA's `_setInitialFocus` (`core.py` 422
//! to 435; `docs/design/live-focus.md`, section 6.9).

use verbatim_model::Backend;
use verbatim_model::peer::batch::{MAX_DEPTH, Redirect};
use verbatim_model::peer::plan::{of_focus, of_msaa_event};
use verbatim_model::request::MsaaIds;

use super::{ControlRead, Drawn, Job, Thing, window_api};
use crate::machinery::cx::Cx;
use crate::machinery::failure::{GaveUp, OrEmpty as _};
use crate::machinery::queue::last_focus::{QueuedFocus, RootWindow};
use crate::machinery::reducer::{Decision, NoObject};
use crate::machinery::work::{FocusWindowRead, Shell};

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

/// Queues the object with the focus as a focus, writing the last queued
/// focus, as NVDA queues `gainFocus` on `objectWithFocus()` with no repeat
/// test (`core.py` 433; `IAccessibleHandler/__init__.py` 812). When it finds
/// none, nothing joins and why is logged.
pub(in crate::machinery) async fn queue_object_with_focus(cx: &mut Cx) {
    match object_with_focus(cx).await {
        Ok((drawn, queued)) => cx.queue_focus(Job::drawn(drawn), queued),
        Err(none) => cx.with(false, |shared| shared.log(Decision::NoObject(none))),
    }
}

/// NVDA's `objectWithFocus`: the window from the foreground's thread, read
/// in Core's shell; then, in a program's window, its focused object read by
/// the program's outpost through the window's API, with its ancestors.
// TODO(port): `PlainAnswerer`'s desktop and ghost arms, answered in Core
// from the window's facts (`docs/design/rewrite/design.md`, "Peers"; ADR
// 0003, "A frozen window"), and the object's `focusRedirect`.
async fn object_with_focus(cx: &mut Cx) -> Result<(Drawn, QueuedFocus), NoObject> {
    let (facts, program) = match cx.blocking(Shell::focus_window()).await {
        Ok(FocusWindowRead::Program { facts, program }) => (facts, program),
        Ok(FocusWindowRead::Desktop(_) | FocusWindowRead::Ghost { .. }) => {
            return Err(NoObject::Plain);
        }
        // ADR 0003's ruling: a hung window is not asked.
        Ok(FocusWindowRead::Hung(_)) => return Err(NoObject::Hung),
        Ok(FocusWindowRead::Gone) => return Err(NoObject::Gone),
        Ok(FocusWindowRead::Unserved(_)) => return Err(NoObject::Unserved),
        Err(failed) => return Err(NoObject::Failed(failed)),
    };
    let handle = facts.window.handle;
    let root = RootWindow::Known(facts.root.handle);
    let api_of = Some(facts.as_ref());
    let window = Ok(Some(facts.clone()));
    let about = Thing::in_window(&window, program);
    let api = window_api(cx, &about, (handle, api_of)).await;
    let held = cx.with(false, |shared| shared.core.focus.held());
    let asked = match api.map_err(NoObject::Unread)? {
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
    let queued = QueuedFocus::Object {
        identity: reached.object.identity.clone(),
        root,
        role: reached.object.read.role().or_empty().copied(),
    };
    let drawn = Drawn {
        object: reached.object,
        line: reached.line,
        held: held.held,
    };
    Ok((drawn, queued))
}
