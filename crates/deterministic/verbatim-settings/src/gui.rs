//! What Core tells the GUI's thread ([`ToGui`]) and what that answers, declared here
//! once: Core, the GUI and the recording carry the same values.

use serde::{Deserialize, Serialize};

use crate::dialog::ToDialog;

/// What Core tells the GUI's thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToGui {
    /// Pop Verbatim's menu, here.
    Menu(MenuAt),
    /// What the settings dialog is told, boxed so that an effect stays small.
    Dialog(Box<ToDialog>),
}

impl From<ToDialog> for ToGui {
    fn from(told: ToDialog) -> Self {
        Self::Dialog(Box::new(told))
    }
}

/// Where the menu pops: NVDA's two ways (`gui/__init__.py` 202 to 207 and 763 to
/// 775).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MenuAt {
    /// At the desktop's centre: the pointer is moved there first, and the menu
    /// pops at it, as NVDA's `showGui` does for NVDA+N.
    CentreOfDesktop,
    /// At the pointer, as a click on the tray icon pops it.
    Pointer,
}

/// Whether a post reached the GUI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[must_use]
pub enum MenuPosted {
    /// The GUI's channel took it.
    Taken,
    /// The GUI's loop had returned and dropped its channel.
    Ended,
}

/// How the wait for the GUI's end ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[must_use]
pub enum MenuEnded {
    /// The GUI has removed its tray icon and ended its nested loops, or its loop had
    /// already returned.
    Gone,
    /// Its bound came first.
    TimedOut,
}
