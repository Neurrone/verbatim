//! The facts of a control, and of a focus, that are true or false, each one row.

use crate::known::{MsaaKnown, Says, UiaKnown};

/// Makes [`ControlFlag`] and [`FocusFlag`]. A flag of a control that one interface
/// alone has needs a new group.
macro_rules! flags {
    (
        Control { $($control:ident = $control_name:literal:
            $uia_known:ident, $msaa_known:ident, $control_says:ident;)+ }
        Focus { $($focus:ident = $focus_name:literal: $focus_says:ident;)+ }
    ) => {
        crate::names! {
            /// A fact of a control that is true or false, in both interfaces.
            #[derive(serde::Serialize, serde::Deserialize)]
            ControlFlag { $($control = $control_name,)+ }

            /// The same of an MSAA focus before it is accepted.
            #[derive(serde::Serialize, serde::Deserialize)]
            FocusFlag { $($focus = $focus_name,)+ }
        }

        impl ControlFlag {
            /// The earliest that UI Automation has it.
            #[must_use]
            pub const fn uia_known(self) -> UiaKnown {
                match self { $(Self::$control => UiaKnown::$uia_known,)+ }
            }

            /// The earliest that MSAA has it.
            #[must_use]
            pub const fn msaa_known(self) -> MsaaKnown {
                match self { $(Self::$control => MsaaKnown::$msaa_known,)+ }
            }

            /// What a test of it says of the control.
            #[must_use]
            pub const fn says(self) -> Says {
                match self { $(Self::$control => Says::$control_says,)+ }
            }
        }

        impl FocusFlag {
            /// What a test of it says of the control.
            #[must_use]
            pub const fn says(self) -> Says {
                match self { $(Self::$focus => Says::$focus_says,)+ }
            }
        }
    };
}

// A row: the flag's name in a rule file; for a control's, when UI Automation has it
// and when MSAA does; and what a test of it says of the control, which is `Asks`
// for one read on demand. No test finds a wrong `Event`: a rule judged as the event
// arrives would load, though the event does not bring the flag.
flags! {
    Control {
        // It fills its window.
        IsWindowContent = "is-window-content": Event, Event, Which;
    }
    // Each is known by the one read before the focus is accepted.
    Focus {
        // The object is the committed focus.
        IsCurrentFocus = "is-current-focus": Nothing;
        // The committed focus is in the object's window.
        InCurrentFocusWindow = "in-current-focus-window": Nothing;
        // The object says that something inside it has the focus.
        FocusInside = "focus-inside": Asks;
        // The object's window has the keyboard focus of its own thread.
        WindowFocused = "window-focused": Nothing;
    }
}
