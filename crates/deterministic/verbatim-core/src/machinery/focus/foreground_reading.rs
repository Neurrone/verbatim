//! The foreground window's object, read before the focus inside it.

use verbatim_model::Backend;
use verbatim_protocol::peer::batch::Subject;
use verbatim_protocol::peer::step::Read as ReadStep;
use verbatim_protocol::peer::{CoreRef, MsaaNodeRef, NodeRef, PlainWindow, UiaNode};

use super::with_focus::AskedAs;
use crate::machinery::control::{ControlRef, Lasting};
use crate::machinery::cx::Cx;
use crate::machinery::jobs::work::{FocusWindow, StartWindow};
use crate::machinery::processes::question_subject::Thing;
use crate::machinery::reducer::{Decision, NoObject};

/// NVDA's `doPreGainFocus` at a difference level of 1 or less
/// (`eventHandler.py` 395 to 413): the object in front read live,
/// `objectInForeground`, else the outermost control of the ancestry, its entry below
/// the desktop or the focus; written as the foreground object; then
/// `event_foreground`'s `cancelSpeech` (`NVDAObjects/__init__.py` 1382 to 1388).
pub(super) async fn foreground_steps(cx: &mut Cx) {
    let read = object_in_foreground(cx).await;
    match read {
        Ok(found) => cx.change(move |core| {
            (core.holders).change(|all| all.foreground.set_read(&mut all.controls, found));
        }),
        Err(why) => {
            cx.note(Decision::NoForeground(why));
            // Only the focus's job commits, so it is the ancestry that it committed.
            cx.change(|core| {
                core.holders.change(|all| {
                    if let Some(outermost) = all.focus.outermost() {
                        all.foreground.set_shared(outermost.into_any());
                    }
                });
            });
        }
    }
    cx.stop_all_speech();
}

/// NVDA's `objectInForeground` (`NVDAObjects/__init__.py` 368 to 378): the
/// foreground window's object, through the API NVDA picks for it, or read
/// plain for the desktop window, a ghost or a hung window, as
/// `kwargsFromSuper` makes them (`NVDAObjects/window/__init__.py` 84 to 98).
async fn object_in_foreground(cx: &mut Cx) -> Result<ControlRef<()>, NoObject> {
    let front = cx.blocking(FocusWindow(StartWindow::Foreground)).await??;
    let (about, subject): (_, Subject<NodeRef>) = match AskedAs::of(cx, front).await? {
        AskedAs::Object(facts, about, api) => {
            let handle = facts.window.handle;
            let subject = match api {
                Backend::Uia => Subject::<CoreRef<UiaNode>>::window(handle).into(),
                Backend::Msaa => Subject::<MsaaNodeRef>::window(handle).into(),
            };
            (about, subject)
        }
        AskedAs::Plain(window) => (
            Thing::plain(),
            Subject::<CoreRef<PlainWindow>>::plain(window).into(),
        ),
    };
    let read = ReadStep::<()>::of(subject).with_node();
    let found = cx.ask(about, read).await.map_err(NoObject::Unread)?;
    Ok(ControlRef::new(
        found.identity,
        Lasting::read_in(found.window),
        (),
    ))
}
