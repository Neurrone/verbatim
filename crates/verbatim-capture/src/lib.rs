//! World capture: what a world needs of Windows and the applications, read at
//! each event and written as `verbatim-world`'s lines. Its guide is
//! `books/dev/src/reference/crates/verbatim-capture.md`.

pub mod capture;
pub mod clipboard;
pub mod clock;
pub mod controls;
pub mod desktop;
pub mod elements;
pub mod facts;
pub mod hooks;
pub mod markers;
pub mod msaa;
pub mod names;
pub mod objects;
pub mod said;
#[cfg(test)]
mod testing;
pub mod text;
pub mod uia;
pub mod variant;
