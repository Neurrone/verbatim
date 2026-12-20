//! Verbatim's own windows opened by a command: NVDA's `script_showGui`
//! (`globalCommands.py` 2630 to 2637), which opens NVDA's menu. It lives
//! here until the extensions phase places NVDA's global commands.

use verbatim_protocol::peer::EventKind;

use super::CommandName;
use crate::machinery::commands::{Command, Flags, Pressed, Scope};
use crate::machinery::cx::Cx;
use crate::machinery::failure::GaveUp;
use crate::machinery::queue::{Entry, Running};
use crate::machinery::started::StartedPlace;

/// The gesture that opens Verbatim's menu, NVDA+N's place in Verbatim
/// (`docs/parity/input.md`, "Spoken vocabulary and key layouts"), written as gestures are normalized. The
/// hook's table takes it from here.
pub const SHOW_GUI: &str = "kb:v+verbatim";

/// The scripts of Verbatim's own windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Script {
    /// `script_showGui`.
    ShowGui,
}

/// The commands that open Verbatim's own windows.
pub const COMMANDS: &[Command] = &[Command::new(
    CommandName::Gui(Script::ShowGui),
    Scope::Global(|press| Job { press }.into()),
    &[SHOW_GUI],
    Flags::DEFAULT,
)];

/// The job of a press that opens Verbatim's menu.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Job {
    #[serde(with = "crate::machinery::saved::held")]
    press: Pressed,
}

impl Job {
    /// The job of the fixture's press, for a test of a job Core saves.
    #[cfg(test)]
    pub(crate) const fn fixture() -> Self {
        Self {
            press: Pressed::fixture(),
        }
    }

    /// The press it was bound to.
    pub(crate) const fn pressed(&self) -> &Pressed {
        &self.press
    }
}

impl From<Job> for super::Job {
    fn from(job: Job) -> Self {
        Self::Gui(job)
    }
}

impl Entry for Job {
    fn name(&self) -> &'static str {
        "show gui"
    }

    fn about(&self) -> (Option<EventKind>, StartedPlace) {
        (None, StartedPlace::Nowhere)
    }

    /// `script_showGui`: the menu is opened, NVDA's `gui.showGui`, which
    /// moves the pointer to the desktop's centre and pops the menu there;
    /// Core's shell does both as it applies the effect. NVDA's block while a
    /// modal dialog is open is the GUI's own.
    fn run(self, mut cx: Cx) -> Running {
        Box::pin(async move {
            cx.show_menu();
            Ok::<(), GaveUp>(())
        })
    }
}
