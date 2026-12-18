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

#[cfg(test)]
mod tests {
    use verbatim_model::Pid;

    use super::*;

    /// Two places are equal only when every field is.
    #[test]
    fn two_places_are_equal_when_every_field_is() {
        let key = |pid| ProcessKey::Unopenable(Pid::known(pid).expect("a process"));
        let window = |served_by, window| JobPlace::Window { served_by, window };
        let unread = |program, why| JobPlace::WindowUnread { program, why };
        let places = [
            window(ServedBy::Process(key(5)), WindowHandle::of::<3>()),
            window(ServedBy::Process(key(5)), WindowHandle::of::<4>()),
            window(ServedBy::Process(key(6)), WindowHandle::of::<3>()),
            window(ServedBy::Unreadable, WindowHandle::of::<3>()),
            window(ServedBy::Plain, WindowHandle::of::<3>()),
            JobPlace::Program(key(5)),
            JobPlace::Program(key(6)),
            unread(key(5), NoAnswer::Gone),
            unread(key(5), NoAnswer::Defect),
            unread(key(6), NoAnswer::Gone),
            JobPlace::Nowhere,
        ];
        for (index, one) in places.iter().enumerate() {
            for (other_index, other) in places.iter().enumerate() {
                assert_eq!(one == other, index == other_index, "{one:?}, {other:?}");
            }
        }
    }
}
