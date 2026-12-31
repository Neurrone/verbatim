//! Key strokes the keyboard hook held or deferred, as Core's unsent
//! keys keep them and name them to the shell to send.
//! The
//! shell keeps none of its own: it sends
//! what Core names, with one `SendInput`, and at exit releases the keys
//! Core lists that Windows still has down. Beside them, the tag on the keys
//! that Verbatim sends for itself, which the GUI writes and the hook reads.

use serde::{Deserialize, Serialize};

use crate::GestureId;
pub use crate::windows_numbers::key::VK_PACKET;

/// The `dwExtraInfo` Verbatim puts on keys it injects for its own purposes
/// (the Control tap that lets it take the foreground). The hook leaves
/// speech alone for them, as NVDA ignores the keys it injects itself; keys
/// injected on a user's behalf, such as the end-to-end harness's, carry no
/// tag and cancel speech like typed ones.
pub const OWN_INPUT_TAG: usize = 0x5642_544D;

/// The key a held or deferred transition came from, for the application
/// to be sent it again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stroke {
    /// The virtual-key code; [`VK_PACKET`] for a character typed as
    /// Unicode, whose UTF-16 unit is the scan code.
    pub vk: u16,
    /// The hardware scan code.
    pub scan_code: u32,
    /// Whether it is an extended key (the arrows and the navigation block).
    pub extended: bool,
    /// Its place among the hook's unsent keys, counted from 1, which the key
    /// carries when it is sent so the hook knows it has reached the
    /// application.
    pub sequence: u32,
}

impl Stroke {
    /// Whether it is a character typed as Unicode, which leaves no key
    /// down.
    #[must_use]
    pub const fn is_unicode(self) -> bool {
        self.vk == VK_PACKET
    }
}

/// A modifier of a held key's gesture, pressed around it when it is sent
/// and not already down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Modifier {
    /// Shift.
    Shift,
    /// Control.
    Control,
    /// Alt.
    Alt,
}

/// A caret key the hook held back, with its gesture's modifiers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldStroke {
    /// The key.
    pub stroke: Stroke,
    /// Its gesture's modifiers, in the order Shift, Control, Alt.
    pub modifiers: Vec<Modifier>,
}

impl HeldStroke {
    /// The caret key held as `gesture`, its stroke `stroke`, with the
    /// gesture's modifiers, which are pressed around it only where they are
    /// no longer down when it is sent.
    #[must_use]
    pub fn of(gesture: &GestureId, stroke: Stroke) -> Self {
        Self {
            stroke,
            modifiers: modifiers_of(gesture),
        }
    }
}

/// The Shift, Control and Alt a gesture names, in that order.
fn modifiers_of(gesture: &GestureId) -> Vec<Modifier> {
    let mut modifiers: Vec<Modifier> = gesture
        .parts()
        .filter_map(|part| match part {
            "shift" => Some(Modifier::Shift),
            "control" => Some(Modifier::Control),
            "alt" => Some(Modifier::Alt),
            _ => None,
        })
        .collect();
    modifiers.sort_unstable();
    modifiers
}

/// One transition Core names for the shell to send, in order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SentTransition {
    /// A held key: sent as its gesture is, its modifiers not down pressed
    /// first and released after, its press and its release.
    Held(HeldStroke),
    /// A transition deferred behind a held key.
    Deferred {
        /// The key.
        stroke: Stroke,
        /// A press, or else a release.
        pressed: bool,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In the order they are pressed, Shift, Control then Alt, whatever the
    /// gesture's own order, which sorts its parts by name.
    #[test]
    fn a_gestures_modifiers_are_its_shift_control_and_alt() {
        let of = |name: &str| modifiers_of(&GestureId::parse(name).expect("a gesture"));
        assert_eq!(of("kb:rightarrow"), Vec::<Modifier>::new());
        assert_eq!(
            of("kb:shift+control+leftarrow"),
            [Modifier::Shift, Modifier::Control]
        );
        assert_eq!(of("kb:control+backspace"), [Modifier::Control]);
        assert_eq!(
            of("kb:alt+shift+leftarrow"),
            [Modifier::Shift, Modifier::Alt]
        );
    }

    /// A held caret key carries its stroke and its gesture's modifiers in
    /// the order they are pressed, Shift, Control then Alt, whatever the
    /// gesture's own order.
    #[test]
    fn a_held_key_carries_its_stroke_and_its_modifiers_in_order() {
        let stroke = Stroke {
            vk: 0x25,
            scan_code: 0x4B,
            extended: true,
            sequence: 3,
        };
        let gesture = GestureId::parse("kb:alt+shift+leftarrow").expect("a gesture");
        assert_eq!(
            HeldStroke::of(&gesture, stroke),
            HeldStroke {
                stroke,
                modifiers: vec![Modifier::Shift, Modifier::Alt],
            }
        );
    }
}
