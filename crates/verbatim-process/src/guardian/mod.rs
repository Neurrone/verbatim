//! What the guardian alone asks of Windows (ADR 0010, "The guardian"), behind safe
//! types, so that its own crate holds no unsafe code.
//!
//! - [`pipe`]: the instance pipe, the guardian's server end and a launch's
//!   client end.
//! - [`window`]: the guardian's hidden window and its one wait, the screen
//!   reader flag and the clock the guardian judges by.
//! - [`folder`]: a recording's folder, as the guardian and a launch reach it.

pub mod folder;
pub mod pipe;
pub mod window;
