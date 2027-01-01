//! Verbatim's own program's built-in module, NVDA's own app module
//! (`appModules/nvda.py`), for Core's own process: chosen by that one test, as
//! NVDA loads the module for its own process.
// Its rules on events are in `extensions/builtin/verbatim/module.toml`.

use crate::features::announcement::{Name, Presented};

/// The name NVDA gives its tray menu, `buildVersion.name`
/// (`buildVersion.py` 65), Verbatim's own.
const NAME: &str = "Verbatim";

/// `event_NVDAObject_init` (198 to 202): a popup menu of Verbatim's own
/// program ([`Is::OwnMenu`](crate::control_behaviours::behaviours::Is::OwnMenu)) is named
/// "Verbatim", as NVDA names its tray menu at the object's
/// creation. Its one popup menu is its tray menu, so every one of its popup
/// menus is that menu (Claude, 2026-12-10).
// TODO(port): `isNvdaMenu` (184 to 196) judges the menu by its identity,
// once Verbatim's own windows have a second popup menu.
pub(crate) fn menu(presented: &mut Presented) {
    presented.set_name(Some(Name::read(NAME.to_owned())));
}
