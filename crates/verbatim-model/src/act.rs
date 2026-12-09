//! The acts outside the batch: what Core's shell does to Windows itself,
//! through no step a reader runs (`docs/design/rewrite/design.md`, "What
//! Core may ask" and "The replayed Windows"). Each is a row of the real-API
//! matrix ([`crate::matrix`]). The rewritten Core's exhaustive match from
//! each of its effects and shell work to its act, and that match's test,
//! keep the list to the acts Core makes (`machinery/acts.rs` in
//! `verbatim-core-rewrite`).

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
    /// Core's `SendInput` of a chord a command emulates: its modifiers, its
    /// key's press and its release.
    PressChord,
    /// Putting text on the clipboard.
    WriteClipboard,
    /// Opening a file, folder or address.
    Open,
    /// Moving the mouse pointer.
    MovePointer,
    /// A left click at a point of an object in the foreground, the pointer
    /// moved there and back, as NVDA's review position's `activate`
    /// (`textInfos/__init__.py` 724 to 738).
    Click,
}
