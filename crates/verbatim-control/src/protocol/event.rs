//! What an entry of Core's queue is about, for [`Frame::Event`](super::Frame::Event).

use serde::{Deserialize, Serialize};
use verbatim_model::WindowHandle;
use verbatim_protocol::peer::{NoAnswer, ProcessKey, ServedBy};

use super::state::says_the_same;

/// What an entry is about, as far as its job held it as it started.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum EventPlace {
    /// A window, and what serves it.
    Window {
        /// What serves it.
        program: ServedBy,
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
impl PartialEq for EventPlace {
    fn eq(&self, other: &Self) -> bool {
        match (*self, *other) {
            (
                Self::Window { program, window },
                Self::Window {
                    program: other_program,
                    window: other_window,
                },
            ) => window == other_window && says_the_same(program, other_program),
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
        let window = |program, window| EventPlace::Window { program, window };
        let unread = |program, why| EventPlace::WindowUnread { program, why };
        let places = [
            window(ServedBy::Process(key(5)), WindowHandle::of::<3>()),
            window(ServedBy::Process(key(5)), WindowHandle::of::<4>()),
            window(ServedBy::Process(key(6)), WindowHandle::of::<3>()),
            window(ServedBy::Unreadable, WindowHandle::of::<3>()),
            window(ServedBy::Plain, WindowHandle::of::<3>()),
            EventPlace::Program(key(5)),
            EventPlace::Program(key(6)),
            unread(key(5), NoAnswer::Gone),
            unread(key(5), NoAnswer::Defect),
            unread(key(6), NoAnswer::Gone),
            EventPlace::Nowhere,
        ];
        for (index, one) in places.iter().enumerate() {
            for (other_index, other) in places.iter().enumerate() {
                assert_eq!(one == other, index == other_index, "{one:?}, {other:?}");
            }
        }
    }
}
