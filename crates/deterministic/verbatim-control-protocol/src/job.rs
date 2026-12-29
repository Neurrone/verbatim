//! What an entry of Core's queue is about, for [`Frame::JobStarted`](super::Frame::JobStarted).

use serde::{Deserialize, Serialize};
use verbatim_model::WindowHandle;
use verbatim_protocol::peer::{NoAnswer, ProcessKey, ServedBy};

use super::state::says_the_same;

/// What an entry is about, as far as its job held it as it started.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum JobPlace {
    /// A window, and what serves it.
    Window {
        /// What serves it.
        served_by: ServedBy,
        /// The window.
        window: WindowHandle,
    },
    /// A program, with no window named.
    Program(ProcessKey),
    /// A program whose event's window could not be read.
    WindowUnread {
        /// The program.
        program: ProcessKey,
        /// Why.
        why: NoAnswer,
    },
    /// The entry names no program and no window.
    Nowhere,
}

/// Whether two places say the same, field for field.
impl PartialEq for JobPlace {
    fn eq(&self, other: &Self) -> bool {
        match (*self, *other) {
            (
                Self::Window { served_by, window },
                Self::Window {
                    served_by: other_served_by,
                    window: other_window,
                },
            ) => window == other_window && says_the_same(served_by, other_served_by),
            (Self::Program(one), Self::Program(other)) => one == other,
            (
                Self::WindowUnread { program, why },
                Self::WindowUnread {
                    program: other_program,
                    why: other_why,
                },
            ) => program == other_program && why == other_why,
            (Self::Nowhere, Self::Nowhere) => true,
            (
                Self::Window { .. } | Self::Program(_) | Self::WindowUnread { .. } | Self::Nowhere,
                _,
            ) => false,
        }
    }
}
