//! The foreground window's object, read before the focus inside it.

use verbatim_model::Backend;
use verbatim_protocol::peer::batch::Subject;
use verbatim_protocol::peer::step::{Found, Read as ReadStep};
use verbatim_protocol::peer::{
    CoreRef, Identity, MsaaNodeRef, NodeRef, NodeWindow, PlainWindow, UiaNode,
};

use super::candidate::window_api;
use crate::machinery::cx::Cx;
use crate::machinery::reducer::{Decision, NoObject};
use crate::machinery::thing::Thing;
use crate::machinery::work::{FocusWindowRead, Shell, StartWindow};

/// NVDA's `doPreGainFocus` at a difference level of 1 or less
/// (`eventHandler.py` 395 to 413): the object in front read live,
/// `objectInForeground`, else `outermost`, the ancestry's entry below the
/// desktop or the focus; written as the foreground object; then
/// `event_foreground`'s `cancelSpeech` (`NVDAObjects/__init__.py` 1382 to
/// 1388; `docs/design/live-focus.md`, section 6.4).
pub(super) async fn foreground_steps(cx: &mut Cx, outermost: (Option<Identity>, NodeWindow)) {
    let (identity, window) = match object_in_foreground(cx).await {
        Some(found) => (found.identity, found.window),
        None => outermost,
    };
    cx.change(move |core| core.foreground.set(identity, window));
    cx.stop_all_speech();
}

/// NVDA's `objectInForeground` (`NVDAObjects/__init__.py` 368 to 378): the
/// foreground window's object, through the API NVDA picks for it, or read
/// plain for the desktop window, a ghost or a hung window, as
/// `kwargsFromSuper` makes them (`NVDAObjects/window/__init__.py` 84 to 98).
/// `None` when it could not be read, which is logged.
async fn object_in_foreground(cx: &mut Cx) -> Option<Found<()>> {
    let front = cx
        .blocking(Shell::focus_window(StartWindow::Foreground))
        .await;
    let (about, subject) = match front {
        Ok(FocusWindowRead::Program { facts, program }) => {
            let handle = facts.window.handle;
            let window = Ok(Some(facts.clone()));
            let about = Thing::in_window(&window, program);
            match window_api(cx, &about, (handle, Some(facts.as_ref()))).await {
                Ok(backend) => {
                    let subject: Subject<NodeRef> = match backend {
                        Backend::Uia => Subject::<CoreRef<UiaNode>>::window(handle).into(),
                        Backend::Msaa => Subject::<MsaaNodeRef>::window(handle).into(),
                    };
                    (about, subject)
                }
                Err(why) => {
                    cx.with(false, |shared| {
                        shared.log(Decision::NoForeground(NoObject::Unread(why)));
                    });
                    return None;
                }
            }
        }
        Ok(
            FocusWindowRead::Desktop(window)
            | FocusWindowRead::Ghost {
                window,
                stands_for: _,
            }
            | FocusWindowRead::Hung(window),
        ) => (
            Thing::plain(),
            Subject::<CoreRef<PlainWindow>>::plain(window).into(),
        ),
        Ok(FocusWindowRead::Gone) => {
            cx.with(false, |shared| {
                shared.log(Decision::NoForeground(NoObject::Gone));
            });
            return None;
        }
        Ok(FocusWindowRead::ConsoleHostUnread(_)) => {
            cx.with(false, |shared| {
                shared.log(Decision::NoForeground(NoObject::ConsoleHostUnread));
            });
            return None;
        }
        Err(failed) => {
            cx.with(false, |shared| {
                shared.log(Decision::NoForeground(NoObject::Failed(failed)));
            });
            return None;
        }
    };
    match cx.ask(about, ReadStep::<()>::of(subject).with_node()).await {
        Ok(found) => Some(found),
        Err(why) => {
            cx.with(false, |shared| {
                shared.log(Decision::NoForeground(NoObject::Unread(why)));
            });
            None
        }
    }
}
