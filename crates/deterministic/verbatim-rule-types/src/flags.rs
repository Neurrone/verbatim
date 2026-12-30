//! The facts of a focus that are true or false, each one row.

use crate::known::{Request, Says};

/// Makes [`FocusFlag`].
macro_rules! flags {
    (Focus { $($focus:ident = $focus_name:literal: $focus_says:ident, $focus_request:ident;)+ }) => {
        crate::names! {
            /// A fact of an MSAA focus, before it is accepted, that is true or false.
            #[derive(serde::Serialize, serde::Deserialize)]
            FocusFlag { $($focus = $focus_name,)+ }
        }

        impl FocusFlag {
            /// What a test of it says of the control.
            #[must_use]
            pub const fn says(self) -> Says {
                match self { $(Self::$focus => Says::$focus_says,)+ }
            }

            /// Whether asking for it is a request of its own, which the control's
            /// other facts do not come with.
            #[must_use]
            pub const fn is_own_request(self) -> bool {
                match self { $(Self::$focus => Request::$focus_request.is_own(),)+ }
            }
        }
    };
}

// A row: the flag's name in a rule file; what a test of it says of the control; and
// which request answers it.
flags! {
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
