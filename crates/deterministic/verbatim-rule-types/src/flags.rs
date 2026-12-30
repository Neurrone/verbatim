//! The facts of a control, and of a focus, that are true or false, each one row.

use crate::known::{MsaaKnown, Request, Says, UiaKnown};

/// Makes [`ControlFlag`] and [`FocusFlag`]. A flag of a control that one interface
/// alone has needs a new group.
macro_rules! flags {
    (
        Control { $($control:ident = $control_name:literal:
            $uia_known:ident, $msaa_known:ident, $control_says:ident, $control_request:ident;)+ }
        Focus { $($focus:ident = $focus_name:literal: $focus_says:ident, $focus_request:ident;)+ }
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

            /// Whether asking for it is a request of its own, which the control's
            /// other facts do not come with.
            #[must_use]
            pub const fn is_own_request(self) -> bool {
                match self { $(Self::$control => Request::$control_request.is_own(),)+ }
            }
        }

        impl FocusFlag {
            /// What a test of it says of the control.
            #[must_use]
            pub const fn says(self) -> Says {
                match self { $(Self::$focus => Says::$focus_says,)+ }
            }

            /// See [`ControlFlag::is_own_request`].
            #[must_use]
            pub const fn is_own_request(self) -> bool {
                match self { $(Self::$focus => Request::$focus_request.is_own(),)+ }
            }
        }
    };
}

// A row: the flag's name in a rule file; for a control's, when UI Automation has it
// and when MSAA does; what a test of it says of the control; and which request
// answers it.
flags! {
    Control {
        // It fills its window.
        IsWindowContent = "is-window-content": Event, Event, Which, Shared;
    }
    // Each is known by the one read before the focus is accepted.
    Focus {
        // The object is the committed focus.
        IsCurrentFocus = "is-current-focus": Nothing, Shared;
        // The committed focus is in the object's window.
        InCurrentFocusWindow = "in-current-focus-window": Nothing, Shared;
        // The object says that something inside it has the focus.
        FocusInside = "focus-inside": Asks, Own;
        // The object's window has the keyboard focus of its own thread.
        WindowFocused = "window-focused": Nothing, Shared;
    }
}
