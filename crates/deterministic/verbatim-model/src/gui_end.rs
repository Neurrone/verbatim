//! How the end of the GUI's thread came, as the GUI tells Core's shell and as the
//! recording holds it.

use serde::{Deserialize, Serialize};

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
