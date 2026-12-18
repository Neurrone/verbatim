//! Verbatim's own program's built-in module, NVDA's own app module
//! (`appModules/nvda.py`), for Core's own process: chosen by that one test, as
//! NVDA loads the module for its own process
//! (`books/dev/src/explanation/design/focus-in-core.md`, "Verbatim's own
//! program").
// TODO(port): the extensions phase's program-rule layer (`Rules::loaded`)
// takes this file as its first module.

use verbatim_model::{Role, State};
use verbatim_protocol::peer::{NodeWindow, ProcessKey, ProcessRun};

use super::FocusRead;
use crate::machinery::cx::Cx;
use crate::machinery::events::{Because, Ended, Verdict};
use crate::machinery::what::{Gained, On, StateChange};

/// The name NVDA gives its tray menu, `buildVersion.name`
/// (`buildVersion.py` 65), Verbatim's own.
const NAME: &str = "Verbatim";

/// `event_NVDAObject_init` (198 to 202): a popup menu of Verbatim's own
/// program is named "Verbatim", as NVDA names its tray menu at the object's
/// creation. Its one popup menu is its tray menu, so every one of its popup
/// menus is that menu (Claude, 2026-12-10).
// TODO(port): `isNvdaMenu` (184 to 196) judges the menu by its identity,
// once Verbatim's own windows have a second popup menu.
pub(crate) fn named(read: FocusRead, window: &NodeWindow, own: ProcessRun) -> FocusRead {
    if !is_own(window, own) || !matches!(read.role(), Ok(Some(Role::Menu))) {
        return read;
    }
    let mut fields = read.into_fields();
    fields.name = Ok(Some(NAME.to_owned()));
    FocusRead::new(fields)
}

/// Whether `window` is served by Core's own process.
fn is_own(window: &NodeWindow, own: ProcessRun) -> bool {
    window.process.is(ProcessKey::Run(own))
}

/// `event_gainFocus` (204 to 207): a focus on an invisible object of
/// unknown role in Verbatim's own program says nothing.
#[expect(clippy::missing_errors_doc, reason = "it never fails")]
pub async fn gain_focus(cx: &mut Cx, on: &On, focus: &Gained) -> Result<Verdict, Ended> {
    let presented = focus.presented();
    Ok(silenced(
        cx,
        on,
        presented.role(),
        presented.states().contains(State::Invisible),
    ))
}

/// `event_stateChange` (209 to 210), the same handler.
#[expect(clippy::missing_errors_doc, reason = "it never fails")]
pub async fn state_change(cx: &mut Cx, on: &On, change: &StateChange) -> Result<Verdict, Ended> {
    let presented = change.presented();
    Ok(silenced(
        cx,
        on,
        presented.role(),
        presented.states().contains(State::Invisible),
    ))
}

/// Stops the event on an invisible control of unknown role in Core's own
/// process. A role whose read failed is `None`, never unknown, so a failed
/// read is never silenced.
fn silenced(cx: &Cx, on: &On, role: Option<Role>, invisible: bool) -> Verdict {
    if role != Some(Role::Unknown) || !invisible {
        return Verdict::Pass;
    }
    let own = on.ancestry_entry().is_some_and(|at| {
        cx.read_for(
            |core, at| {
                core.focus
                    .served_at(at)
                    .is_some_and(|served| served.is(ProcessKey::Run(core.own)))
            },
            at,
        )
    });
    if own {
        Verdict::stop(Because::OwnProgram)
    } else {
        Verdict::Pass
    }
}
