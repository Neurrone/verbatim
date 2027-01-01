//! Verbatim's own windows opened by a command: NVDA's `script_showGui`
//! (`globalCommands.py` 2630 to 2637), which opens NVDA's menu, and the one that saves
//! the settings (3725 to 3732). They live here until the extensions phase places NVDA's global commands.

use verbatim_input::KeyUse;
use verbatim_settings::gui::{MenuAt, ToGui};
#[cfg(test)]
use verbatim_settings::nvda::{Against, Nvda, Ours};

use super::CommandName;
use crate::machinery::commands_and_events::commands::{Command, Flags, Pressed, Scope};
use crate::machinery::cx::Cx;
use crate::machinery::jobs::queue::Running;

/// The gesture that opens Verbatim's menu, NVDA+N's place in Verbatim
/// (`docs/parity/input.md`, "Spoken vocabulary and key layouts"), written as gestures are normalized.
pub const SHOW_GUI: &str = "kb:v+verbatim";

/// The scripts of Verbatim's own windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Script {
    /// `script_showGui`.
    ShowGui,
    /// `script_saveConfiguration`.
    SaveConfiguration,
}

#[cfg(test)]
impl Script {
    /// NVDA's keys it is checked against.
    pub(crate) const fn nvda(self) -> Against {
        match self {
            Self::ShowGui => Against::Nvda(Nvda::same("GlobalCommands.script_showGui").differs(
                "docs/parity/input.md#spoken-vocabulary-and-key-layouts",
                &[Ours::Keys(&["kb:v+verbatim"])],
            )),
            Self::SaveConfiguration => {
                Against::Nvda(Nvda::same("GlobalCommands.script_saveConfiguration"))
            }
        }
    }
}

/// NVDA's commands that Verbatim leaves out, each by its script, with the parity entry that
/// says why.
#[cfg(test)]
pub(crate) const LEFT_OUT: &[(&str, &str)] = &[
    (
        "GlobalCommands.script_activateGeneralSettingsDialog",
        SETTINGS_KEYS,
    ),
    ("GlobalCommands.script_activateVoiceDialog", SETTINGS_KEYS),
    (
        "GlobalCommands.script_activateAudioSettingsDialog",
        SETTINGS_KEYS,
    ),
    (
        "GlobalCommands.script_activateKeyboardSettingsDialog",
        SETTINGS_KEYS,
    ),
    (
        "GlobalCommands.script_activateSynthesizerDialog",
        SETTINGS_KEYS,
    ),
];

#[cfg(test)]
const SETTINGS_KEYS: &str = "docs/parity/system.md#keys-that-open-a-window-of-the-settings";

/// The command that opens Verbatim's menu, and the one that saves the settings.
pub const COMMANDS: &[Command] = &[
    Command::new(
        CommandName::Gui(Script::ShowGui),
        Scope::Global("show gui", show_gui),
        (&[SHOW_GUI], KeyUse::Swallowed),
        Flags::DEFAULT,
    ),
    Command::new(
        CommandName::Gui(Script::SaveConfiguration),
        Scope::Global("save configuration", save_configuration),
        (&["kb:c+control+verbatim"], KeyUse::Swallowed),
        Flags::DEFAULT,
    ),
];

/// `script_showGui`: the menu is opened, NVDA's `gui.showGui` (`gui/__init__.py`
/// 202 to 207, 939 to 940), which moves the
/// pointer to the desktop's centre and pops the menu there; Core's shell does
/// both as it applies the effect. NVDA's block while a modal dialog is open is
/// the GUI's own.
fn show_gui(mut cx: Cx, _press: Pressed) -> Running {
    Box::pin(async move {
        cx.tell_gui(ToGui::Menu(MenuAt::CentreOfDesktop));
        Ok(())
    })
}

/// `script_saveConfiguration`: the file is saved, and what became of that is told once
/// the saver has written it or failed.
fn save_configuration(mut cx: Cx, _press: Pressed) -> Running {
    Box::pin(async move {
        cx.save_configuration();
        Ok(())
    })
}
