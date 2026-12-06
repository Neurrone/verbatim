//! The acts outside the batch: what Core's shell does to Windows itself,
//! through no step a reader runs (`docs/design/rewrite/design.md`, "What
//! Core may ask" and "The replayed Windows"). Each is a row of the real-API
//! matrix ([`crate::matrix`]).

/// Declares the acts and their list together, so the list holds every act.
macro_rules! acts {
    ($( $(#[$doc:meta])* $act:ident ),+ $(,)?) => {
        /// An act outside the batch.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Act {
            $( $(#[$doc])* $act, )+
        }

        impl Act {
            /// Every act, in declaration order.
            pub const ALL: &'static [Act] = &[$( Act::$act, )+];
        }
    };
}

acts! {
    /// Core's `SendInput` of a held stroke, from its key line, with every
    /// transition deferred behind it.
    SendHeldStroke,
    /// Forcing the foreground back onto a window after one of Verbatim's
    /// own popups.
    ForceForeground,
}
