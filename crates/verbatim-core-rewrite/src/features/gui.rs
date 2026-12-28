//! Verbatim's own windows opened by a command: NVDA's `script_showGui`
//! (`globalCommands.py` 2630 to 2637), which opens NVDA's menu, and the
//! scripts that open a page of its settings (3468 to 3525), and the one that
//! saves the settings (3725 to 3732). They live
//! here until the extensions phase places NVDA's global commands.

use verbatim_input::KeyUse;
use verbatim_settings::dialog::PageId;
#[cfg(test)]
use verbatim_settings::nvda::{Against, Nvda, Ours};

use super::CommandName;
use crate::machinery::commands::{Command, Flags, Pressed, Scope};
use crate::machinery::cx::Cx;
use crate::machinery::queue::Running;

/// The gesture that opens Verbatim's menu, NVDA+N's place in Verbatim
/// (`docs/parity/input.md`, "Spoken vocabulary and key layouts"), written as gestures are normalized.
pub const SHOW_GUI: &str = "kb:v+verbatim";

/// The scripts of Verbatim's own windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Script {
    /// `script_showGui`.
    ShowGui,
    /// `script_activateGeneralSettingsDialog`.
    ActivateGeneralSettingsDialog,
    /// `script_activateVoiceDialog`.
    ActivateVoiceDialog,
    /// `script_activateAudioSettingsDialog`.
    ActivateAudioSettingsDialog,
    /// `script_activateKeyboardSettingsDialog`.
    ActivateKeyboardSettingsDialog,
    /// `script_activateSynthesizerDialog`.
    ActivateSynthesizerDialog,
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
            Self::ActivateGeneralSettingsDialog => Against::Nvda(Nvda::same(
                "GlobalCommands.script_activateGeneralSettingsDialog",
            )),
            Self::ActivateVoiceDialog => {
                Against::Nvda(Nvda::same("GlobalCommands.script_activateVoiceDialog"))
            }
            Self::ActivateAudioSettingsDialog => Against::Nvda(Nvda::same(
                "GlobalCommands.script_activateAudioSettingsDialog",
            )),
            Self::ActivateKeyboardSettingsDialog => Against::Nvda(Nvda::same(
                "GlobalCommands.script_activateKeyboardSettingsDialog",
            )),
            Self::ActivateSynthesizerDialog => Against::Nvda(Nvda::same(
                "GlobalCommands.script_activateSynthesizerDialog",
            )),
            Self::SaveConfiguration => {
                Against::Nvda(Nvda::same("GlobalCommands.script_saveConfiguration"))
            }
        }
    }
}

/// The commands that open Verbatim's own windows, and the one that saves the settings.
pub const COMMANDS: &[Command] = &[
    Command::new(
        CommandName::Gui(Script::ShowGui),
        Scope::Global("show gui", show_gui),
        (&[SHOW_GUI], KeyUse::Swallowed),
        Flags::DEFAULT,
    ),
    Command::new(
        CommandName::Gui(Script::ActivateGeneralSettingsDialog),
        Scope::Global("activate general settings dialog", |cx, _press| {
            open_page(cx, PageId::general())
        }),
        (&["kb:control+g+verbatim"], KeyUse::Swallowed),
        Flags::DEFAULT,
    ),
    Command::new(
        CommandName::Gui(Script::ActivateVoiceDialog),
        Scope::Global("activate speech settings dialog", |cx, _press| {
            open_page(cx, PageId::speech())
        }),
        (&["kb:control+v+verbatim"], KeyUse::Swallowed),
        Flags::DEFAULT,
    ),
    Command::new(
        CommandName::Gui(Script::ActivateAudioSettingsDialog),
        Scope::Global("activate audio settings dialog", |cx, _press| {
            open_page(cx, PageId::audio())
        }),
        (&["kb:control+u+verbatim"], KeyUse::Swallowed),
        Flags::DEFAULT,
    ),
    Command::new(
        CommandName::Gui(Script::ActivateKeyboardSettingsDialog),
        Scope::Global("activate keyboard settings dialog", |cx, _press| {
            open_page(cx, PageId::keyboard())
        }),
        (&["kb:control+k+verbatim"], KeyUse::Swallowed),
        Flags::DEFAULT,
    ),
    Command::new(
        CommandName::Gui(Script::ActivateSynthesizerDialog),
        Scope::Global("activate synthesizer dialog", |cx, _press| {
            open_page(cx, PageId::synthesizer())
        }),
        (&["kb:control+s+verbatim"], KeyUse::Swallowed),
        Flags::DEFAULT,
    ),
    Command::new(
        CommandName::Gui(Script::SaveConfiguration),
        Scope::Global("save configuration", save_configuration),
        (&["kb:c+control+verbatim"], KeyUse::Swallowed),
        Flags::DEFAULT,
    ),
];

/// `script_showGui`: the menu is opened, NVDA's `gui.showGui`, which moves the
/// pointer to the desktop's centre and pops the menu there; Core's shell does
/// both as it applies the effect. NVDA's block while a modal dialog is open is
/// the GUI's own.
fn show_gui(mut cx: Cx, _press: Pressed) -> Running {
    Box::pin(async move {
        cx.show_menu();
        Ok(())
    })
}

/// NVDA's script of one page of its settings: the dialog is opened at `page`.
/// NVDA's block while a modal dialog is open is the GUI's own.
fn open_page(mut cx: Cx, page: PageId) -> Running {
    Box::pin(async move {
        cx.open_settings(page);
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
